//! Extended (NFSv4-style) ACLs on macOS, read and written as text.

use crate::unix::c_path;
use nodh_core::{NodhError, Result};
use std::ffi::CString;
use std::path::Path;

/// `acl_type_t` for the ACLs macOS actually implements.
///
/// There are no POSIX draft ACLs on macOS — the model is NFSv4-style and this is the
/// only type worth asking a file for.
const ACL_TYPE_EXTENDED: libc::c_uint = 0x0000_0100;

// The macOS ACL API lives in libSystem and has no bindings in the `libc` crate, so the
// four calls `nodh` needs are declared here.
//
// The `_link_np` variants act on a symlink itself rather than on its target, for the
// same reason `extra_stat` uses `lstat`: a symlink is backed up as a link, so its own
// ACL is the one that belongs in the index.
unsafe extern "C" {
    fn acl_get_link_np(path: *const libc::c_char, acl_type: libc::c_uint) -> *mut libc::c_void;
    fn acl_set_link_np(
        path: *const libc::c_char,
        acl_type: libc::c_uint,
        acl: *mut libc::c_void,
    ) -> libc::c_int;
    fn acl_init(count: libc::c_int) -> *mut libc::c_void;
    fn acl_from_text(text: *const libc::c_char) -> *mut libc::c_void;
    fn acl_to_text(acl: *mut libc::c_void, len: *mut libc::ssize_t) -> *mut libc::c_char;
    fn acl_free(obj: *mut libc::c_void) -> libc::c_int;
}

/// Reads an entry's own ACL in textual form, or `None` if it has none.
///
/// A filesystem that cannot store ACLs, and a file that simply has none, both come back
/// as `None`: `acl_get_link_np` returns NULL for both, and the difference is not one a
/// backup can act on. Failing here instead would make every file on exFAT unbackable.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the path contains an interior NUL. Reading itself
/// does not fail.
pub fn read_acl(path: &Path) -> Result<Option<String>> {
    let c = c_path(path)?;

    // SAFETY: `c` is a valid NUL-terminated string that outlives the call. The returned
    // `acl_t` is either NULL or an allocation this function owns and frees below.
    let acl = unsafe { acl_get_link_np(c.as_ptr(), ACL_TYPE_EXTENDED) };
    if acl.is_null() {
        return Ok(None);
    }

    // SAFETY: `acl` is the live, non-NULL handle from the call above. `acl_to_text`
    // reads it and returns either NULL or a NUL-terminated string this function owns.
    let text_ptr = unsafe { acl_to_text(acl, std::ptr::null_mut()) };

    let text = if text_ptr.is_null() {
        None
    } else {
        // SAFETY: a non-NULL `acl_to_text` result is a NUL-terminated C string that
        // stays valid until it is freed, which happens on the next line.
        let owned = unsafe { std::ffi::CStr::from_ptr(text_ptr) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: `acl(3)` specifies `acl_free` as the deallocator for an `acl_to_text`
        // result, and this is the only free of this pointer.
        unsafe { acl_free(text_ptr.cast()) };
        Some(owned)
    };

    // SAFETY: `acl` is still live and exclusively owned here; this is its only free.
    unsafe { acl_free(acl) };

    // An ACL that renders as nothing is no ACL, and storing `Some("")` would make
    // `meta_differs_from` report a change on every run.
    Ok(text.filter(|t| !t.trim().is_empty()))
}

/// Applies a textual ACL, replacing whatever the entry currently has.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if `text` is not a parseable ACL, and
/// [`NodhError::Destination`] if the filesystem refuses to store it — which is the
/// ordinary outcome on exFAT and is handled by offloading, not by failing the file.
pub fn write_acl(path: &Path, text: &str) -> Result<()> {
    let c = c_path(path)?;
    let c_text = CString::new(text).map_err(|_| NodhError::Validation {
        message: "ACL text contains an interior NUL byte".to_owned(),
    })?;

    // SAFETY: `c_text` is a valid NUL-terminated string that outlives the call. The
    // result is either NULL or an allocation this function owns and frees below.
    let acl = unsafe { acl_from_text(c_text.as_ptr()) };
    if acl.is_null() {
        return Err(NodhError::Validation {
            message: format!("could not parse the stored ACL for {}", path.display()),
        });
    }

    // SAFETY: `c` and `acl` are both live and valid for the duration of the call.
    let rc = unsafe { acl_set_link_np(c.as_ptr(), ACL_TYPE_EXTENDED, acl) };
    // Captured before `acl_free`, which may itself set errno.
    let err = std::io::Error::last_os_error();

    // SAFETY: `acl` is the live handle from `acl_from_text`; this is its only free.
    unsafe { acl_free(acl) };

    if rc != 0 {
        return Err(NodhError::destination_io(path, err));
    }
    Ok(())
}

/// Removes an entry's ACL by setting an empty one.
///
/// Needed because reapplying metadata has to be able to take an ACL *away*: a
/// destination file that carries an ACL its source no longer has is not a mirror.
///
/// There is no `acl_delete_link_np` on macOS — `sys/acl.h` declares
/// `acl_delete_def_file` and marks it "not supported", and nothing else deletes an
/// extended ACL. Setting a zero-entry ACL is how it is actually done.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] if the path contains an interior NUL, and
/// [`NodhError::Destination`] if the filesystem refuses the write. A filesystem with no
/// ACLs at all accepts this as a no-op.
pub fn clear_acl(path: &Path) -> Result<()> {
    let c = c_path(path)?;
    // Read before write, as rsync's `set_acl` does: most entries have no ACL, and
    // reading one is cheaper than writing the empty one. Not skipped on the grounds
    // that nodh just created the file: a new file inherits entries from a folder
    // whose ACL says so, and clearing those is this function's job.
    if has_no_acl(path, &c) {
        return Ok(());
    }

    // SAFETY: `acl_init` allocates a zero-entry ACL this function owns and frees below,
    // or returns NULL if it cannot.
    let empty = unsafe { acl_init(0) };
    if empty.is_null() {
        return Err(NodhError::destination_io(
            path,
            std::io::Error::last_os_error(),
        ));
    }

    // SAFETY: `c` and `empty` are both live and valid for the duration of the call.
    let rc = unsafe { acl_set_link_np(c.as_ptr(), ACL_TYPE_EXTENDED, empty) };
    // Captured before `acl_free`, which may itself set errno.
    let err = std::io::Error::last_os_error();

    // SAFETY: `empty` is the live handle from `acl_init`; this is its only free.
    unsafe { acl_free(empty) };

    if rc != 0 {
        return Err(NodhError::destination_io(path, err));
    }
    Ok(())
}

/// Whether the entry at `path` certainly has no extended ACL. Only the answer the
/// system gives for exactly that, `ENOENT` on an entry that exists, counts. Any other
/// failure is `false`, so the caller writes the empty ACL as it would without the check.
fn has_no_acl(path: &Path, c: &std::ffi::CStr) -> bool {
    // SAFETY: as in `read_acl`.
    let acl = unsafe { acl_get_link_np(c.as_ptr(), ACL_TYPE_EXTENDED) };
    if acl.is_null() {
        let errno = std::io::Error::last_os_error().raw_os_error();
        // `ENOENT` also means a missing entry. Then the write below fails and reports
        // it, as it did before this check existed.
        return errno == Some(libc::ENOENT) && std::fs::symlink_metadata(path).is_ok();
    }
    // SAFETY: `acl` is the live, non-NULL handle from the call above; its only free.
    unsafe { acl_free(acl) };
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn an_acl_round_trips_through_text() {
        // The ACL is set with `chmod +a` rather than a hand-written string because the
        // text `acl_from_text` accepts is not the text `ls -le` prints: it carries the
        // principal's GUID, as in
        // `group:ABCDEFAB-CDEF-ABCD-EFAB-CDEF0000000C:everyone:12:deny:delete`.
        // What matters for a backup is that whatever `acl_to_text` produces can be fed
        // straight back to `acl_from_text`, which is what this asserts.
        let dir = std::env::temp_dir().join(format!("nodh-sys-acl-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("a.txt");
        fs::write(&path, b"x").unwrap();

        assert_eq!(read_acl(&path).unwrap(), None, "a fresh file has no ACL");

        let ok = std::process::Command::new("chmod")
            .arg("+a")
            .arg("everyone deny delete")
            .arg(&path)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "chmod +a failed, so there is nothing to round-trip");

        let text = read_acl(&path).unwrap().expect("ACL was not read back");
        assert!(text.contains("everyone"), "{text}");
        assert!(text.contains("deny"), "{text}");

        clear_acl(&path).unwrap();
        assert_eq!(
            read_acl(&path).unwrap(),
            None,
            "clear_acl left an ACL behind"
        );

        // Reapplying exactly what was read is the restore path, and it must be accepted.
        write_acl(&path, &text).unwrap();
        assert_eq!(read_acl(&path).unwrap().as_deref(), Some(text.as_str()));

        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn an_unparseable_acl_is_a_validation_error_not_a_crash() {
        let path = std::env::temp_dir().join(format!("nodh-sys-badacl-{}.txt", std::process::id()));
        fs::write(&path, b"x").unwrap();
        let err = write_acl(&path, "this is not an ACL").unwrap_err();
        assert_eq!(err.exit_code(), 2, "{err}");
        fs::remove_file(&path).ok();
    }

    #[test]
    fn reading_an_acl_from_a_missing_path_is_none_not_an_error() {
        // A filesystem with no ACL support and a file that has none are both NULL from
        // `acl_get_link_np`, and neither is a reason to fail a backup.
        assert_eq!(read_acl(Path::new("/definitely/not/here")).unwrap(), None);
    }

    #[test]
    fn clear_acl_removes_an_inherited_acl_from_a_new_file() {
        // The case the read-before-write must not skip: nodh just created the file, and
        // it still has an ACL, inherited from its folder.
        let dir = std::env::temp_dir().join(format!("nodh-sys-inherit-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let ok = std::process::Command::new("chmod")
            .arg("+a")
            .arg("everyone allow read,file_inherit")
            .arg(&dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "chmod +a failed");
        let path = dir.join("new.txt");
        fs::write(&path, b"x").unwrap();
        assert!(
            read_acl(&path).unwrap().is_some(),
            "the file inherited no ACL"
        );

        clear_acl(&path).unwrap();
        assert_eq!(read_acl(&path).unwrap(), None);
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn only_an_existing_entry_without_an_acl_skips_the_clear() {
        let path = std::env::temp_dir().join(format!("nodh-sys-noacl-{}.txt", std::process::id()));
        fs::write(&path, b"x").unwrap();
        assert!(has_no_acl(&path, &c_path(&path).unwrap()));
        clear_acl(&path).unwrap();

        // A missing entry also reads as `ENOENT`, but it is not skipped: the write
        // reports it, as it did before the check.
        let missing = Path::new("/definitely/not/here");
        assert!(!has_no_acl(missing, &c_path(missing).unwrap()));
        assert!(clear_acl(missing).is_err());
        fs::remove_file(&path).ok();
    }
}

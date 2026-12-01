//! The rule for user-chosen handles, shared by locations and flows.
//!
//! One rule for both, in one place: a name is what the user types
//! (`nodh backup nightly`), what appears in a log line as `flow=nightly`, and what
//! becomes a directory under the destination's `data/`. Two nouns with two slightly
//! different rules would mean the third of those three could break for one of them.

use crate::error::{NodhError, Result};
use std::path::Path;

/// Longest accepted name, in bytes.
///
/// Names are typed at a prompt and printed in tables; past this they stop being
/// handles and start being paragraphs.
pub const MAX_NAME_LEN: usize = 64;

/// Checks a user-chosen name.
///
/// The rules are narrow on purpose. Allowing slashes would make the directory-name use
/// above ambiguous. Spaces are allowed in the body, but not as the leading or trailing
/// character — a trailing space is invisible in most UI and easy to paste-corrupt, and
/// a name is still typed as a bare CLI argument (`nodh backup nightly`), so one containing
/// a space needs quoting there (`nodh backup "Personal HDD"`). Case is accepted as typed —
/// ASCII letters of either case are allowed — but note the name still becomes a
/// directory under the destination's `data/`: two names differing only in case (`Drive`
/// and `drive`) collide on a case-insensitive filesystem (the default for APFS). Callers
/// that enforce uniqueness should compare names case-insensitively to catch this before
/// the collision happens on disk.
///
/// # Errors
///
/// Returns [`NodhError::Validation`] naming the specific rule that failed.
pub fn validate(name: &str) -> Result<()> {
    let invalid = |message: String| NodhError::Validation { message };

    if name.is_empty() {
        return Err(invalid("enter a name".to_owned()));
    }
    if name.len() > MAX_NAME_LEN {
        return Err(invalid(format!(
            "use a shorter name. Names can be up to {MAX_NAME_LEN} characters, and this \
             one is {}",
            name.len()
        )));
    }
    if !name.chars().next().is_some_and(is_leading) {
        return Err(invalid(
            "start the name with a letter or a digit".to_owned(),
        ));
    }
    if name.ends_with(' ') {
        return Err(invalid(
            "remove the space at the end of the name".to_owned(),
        ));
    }
    if let Some(bad) = name.chars().find(|c| !is_body(*c)) {
        return Err(invalid(format!(
            "a name can't contain \"{bad}\". Use only letters, digits, spaces, \"-\" and \"_\""
        )));
    }
    Ok(())
}

/// Derives a default name from a path's last component.
///
/// `/Volumes/My HDD` becomes `my-hdd`. Naming is a chore, and a tool that demands one
/// before it will do anything has added a step for no reason — but the result is only
/// a default, and a collision is resolved by the caller, because only the caller knows
/// what is already taken.
///
/// Falls back to `location` for a path with no usable final component, such as `/`.
/// The fallback is not cosmetic: the result of this function is fed straight to
/// [`validate`], so a name it would reject cannot be produced here.
#[must_use]
pub fn slug(path: &Path) -> String {
    let raw = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();

    let mut out = String::with_capacity(raw.len());
    let mut last_was_dash = false;
    for c in raw.chars() {
        if is_leading(c) {
            out.push(c);
            last_was_dash = false;
        } else if !out.is_empty() && !last_was_dash {
            out.push('-');
            last_was_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }

    if out.is_empty() || !out.starts_with(is_leading) {
        return "location".to_owned();
    }
    out
}

/// Whether `c` may begin a name.
fn is_leading(c: char) -> bool {
    c.is_ascii_alphabetic() || c.is_ascii_digit()
}

/// Whether `c` may appear anywhere in a name.
fn is_body(c: char) -> bool {
    is_leading(c) || c == '-' || c == '_' || c == ' '
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn good_names_are_accepted() {
        for name in [
            "docs",
            "hdd2",
            "my-drive",
            "a_b",
            "9lives",
            "Upper",
            "MyHDD",
            "Personal HDD",
        ] {
            validate(name).unwrap_or_else(|e| panic!("{name:?} rejected: {e}"));
        }
    }

    #[test]
    fn bad_names_say_which_rule_they_broke() {
        let cases = [
            ("", "enter a name"),
            ("-leading", "start the name with"),
            ("_leading", "start the name with"),
            (" leading", "start the name with"),
            ("trailing ", "space at the end"),
            ("has/slash", "can't contain \"/\""),
            ("caf\u{e9}", "can't contain \"\u{e9}\""),
        ];
        for (name, want) in cases {
            let err = validate(name).unwrap_err();
            assert!(
                err.to_string().contains(want),
                "{name:?}: wanted {want:?}, got {err}"
            );
        }
        let long = "a".repeat(MAX_NAME_LEN + 1);
        assert!(validate(&long).unwrap_err().to_string().contains("64"));
        validate(&"a".repeat(MAX_NAME_LEN)).unwrap();
    }

    #[test]
    fn slugs_are_derived_from_the_last_component() {
        assert_eq!(slug(Path::new("/Volumes/My HDD")), "my-hdd");
        assert_eq!(slug(Path::new("/Users/uttam/Documents")), "documents");
        assert_eq!(slug(Path::new("/Volumes/Backup_2024")), "backup-2024");
    }

    #[test]
    fn a_derived_slug_is_always_a_valid_name() {
        // The default has to pass the same check the user's own input does, or
        // `nodh location add` fails on a name it invented itself.
        for path in [
            "/",
            "/Volumes/_scratch",
            "/Volumes/---",
            "/Volumes/\u{1f4b8}",
            "/Volumes/2TB Seagate!!",
            "/Users/uttam/.hidden",
        ] {
            let slug = slug(Path::new(path));
            validate(&slug)
                .unwrap_or_else(|e| panic!("slug {slug:?} from {path:?} is invalid: {e}"));
        }
    }

    #[test]
    fn slugs_collapse_runs_of_separators() {
        assert_eq!(slug(Path::new("/Volumes/a   b")), "a-b");
        assert_eq!(slug(Path::new("/Volumes/a--b--")), "a-b");
    }
}

//! Paths as text with `/` between components on every OS.
//!
//! S3 keys, and anything else that names a file to another machine, use `/`. On Windows
//! a relative path such as `photos\2024\a.jpg` would otherwise become one key with
//! backslashes in it, and a Mac listing the bucket would see one file, not two folders.

use std::borrow::Cow;
use std::path::{MAIN_SEPARATOR, Path};

/// `path` as text, with the native separator replaced by `/`. Borrowed and unchanged
/// where `/` is already the separator, so macOS and Linux keep a `\` that is part of a
/// file name.
#[must_use]
pub fn to_slash_lossy(path: &Path) -> Cow<'_, str> {
    let text = path.to_string_lossy();
    if MAIN_SEPARATOR == '/' || !text.contains(MAIN_SEPARATOR) {
        return text;
    }
    Cow::Owned(text.replace(MAIN_SEPARATOR, "/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_joined_with_slashes() {
        let path = Path::new("photos").join("2024").join("a.jpg");
        assert_eq!(to_slash_lossy(&path), "photos/2024/a.jpg");
    }

    #[test]
    fn a_path_that_needs_no_change_is_borrowed() {
        assert!(matches!(
            to_slash_lossy(Path::new("a.jpg")),
            Cow::Borrowed(_)
        ));
    }
}

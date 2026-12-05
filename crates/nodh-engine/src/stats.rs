//! Totals for the Dashboard: how much is protected, how much is verified, and what kind
//! of files they are.
//!
//! One pass over every regular file in the catalog. It reads the catalog only, so it
//! works with every drive unplugged.

use nodh_core::Result;
use nodh_core::meta::FileState;
use nodh_index::Connection;
use nodh_index::store::{runs, stats};
use std::collections::BTreeMap;

/// The kind of a file, from its name extension. Only for showing totals: nothing in
/// nodh treats a file differently because of its category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FileCategory {
    /// Still images and camera raw files.
    Photos,
    /// Video files.
    Videos,
    /// Text, office documents, PDF, and e-books.
    Documents,
    /// Audio files.
    Music,
    /// Source code and data files that programs read.
    Code,
    /// Compressed archives and disk images.
    Archives,
    /// Everything else, including files with no extension.
    Other,
}

impl FileCategory {
    /// Every category, in the order an overview shows them.
    pub const ALL: [Self; 7] = [
        Self::Photos,
        Self::Videos,
        Self::Documents,
        Self::Music,
        Self::Code,
        Self::Archives,
        Self::Other,
    ];

    /// A stable lowercase name for the category, for the app and for JSON.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Photos => "photos",
            Self::Videos => "videos",
            Self::Documents => "documents",
            Self::Music => "music",
            Self::Code => "code",
            Self::Archives => "archives",
            Self::Other => "other",
        }
    }
}

/// The longest extension [`category_of`] knows ("numbers"). Longer ones are "Other".
const MAX_EXTENSION: usize = 7;

/// The category of a file from the extension of its last path part, case ignored.
///
/// Takes raw bytes because paths in the catalog are not always UTF-8. Runs once per file
/// in the catalog, so it lowercases into a stack buffer instead of allocating.
#[must_use]
pub fn category_of(rel_path: &[u8]) -> FileCategory {
    let name = rel_path
        .rsplit(|byte| *byte == b'/' || *byte == b'\\')
        .next()
        .unwrap_or(rel_path);
    let Some(dot) = name.iter().rposition(|byte| *byte == b'.') else {
        return FileCategory::Other;
    };
    // ".bashrc" is a hidden file with no extension, not a file of type "bashrc".
    if dot == 0 {
        return FileCategory::Other;
    }
    let extension = &name[dot + 1..];
    if extension.is_empty() || extension.len() > MAX_EXTENSION {
        return FileCategory::Other;
    }
    let mut buffer = [0_u8; MAX_EXTENSION];
    let lower = &mut buffer[..extension.len()];
    lower.copy_from_slice(extension);
    lower.make_ascii_lowercase();

    match &*lower {
        b"jpg" | b"jpeg" | b"png" | b"gif" | b"heic" | b"heif" | b"webp" | b"tif" | b"tiff"
        | b"bmp" | b"raw" | b"dng" | b"cr2" | b"cr3" | b"nef" | b"arw" | b"orf" | b"rw2"
        | b"raf" | b"psd" | b"svg" | b"avif" => FileCategory::Photos,
        b"mp4" | b"mov" | b"m4v" | b"avi" | b"mkv" | b"wmv" | b"webm" | b"mts" | b"m2ts"
        | b"3gp" | b"mpg" | b"mpeg" => FileCategory::Videos,
        b"pdf" | b"doc" | b"docx" | b"xls" | b"xlsx" | b"ppt" | b"pptx" | b"odt" | b"ods"
        | b"odp" | b"pages" | b"numbers" | b"key" | b"txt" | b"rtf" | b"md" | b"csv" | b"epub"
        | b"tex" => FileCategory::Documents,
        b"mp3" | b"m4a" | b"aac" | b"flac" | b"wav" | b"aiff" | b"aif" | b"ogg" | b"opus"
        | b"wma" => FileCategory::Music,
        b"rs" | b"ts" | b"tsx" | b"js" | b"jsx" | b"py" | b"rb" | b"go" | b"java" | b"kt"
        | b"swift" | b"c" | b"h" | b"cc" | b"cpp" | b"hpp" | b"cs" | b"php" | b"sh" | b"html"
        | b"css" | b"scss" | b"json" | b"toml" | b"yaml" | b"yml" | b"xml" | b"sql" | b"ipynb" => {
            FileCategory::Code
        }
        b"zip" | b"tar" | b"gz" | b"tgz" | b"bz2" | b"xz" | b"zst" | b"7z" | b"rar" | b"dmg"
        | b"iso" | b"img" => FileCategory::Archives,
        _ => FileCategory::Other,
    }
}

/// A file count and a byte total.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Total {
    /// How many files.
    pub files: i64,
    /// Their size at the source, in bytes.
    pub bytes: i64,
}

impl Total {
    fn add(&mut self, bytes: i64) {
        self.files += 1;
        self.bytes += bytes.max(0);
    }
}

/// The files of one flow, split by state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlowStats {
    /// The flow.
    pub flow_id: i64,
    /// Read back from the destination and checked.
    pub verified: Total,
    /// Copied, not yet read back.
    pub copied: Total,
    /// Waiting for a copy, or a copy was in progress.
    pub pending: Total,
    /// The last copy failed.
    pub failed: Total,
    /// Gone from the source. The backup copy is still kept.
    pub deleted_from_source: Total,
}

impl FlowStats {
    fn add(&mut self, state: FileState, bytes: i64) {
        match state {
            FileState::Verified => self.verified.add(bytes),
            FileState::Copied => self.copied.add(bytes),
            FileState::Pending | FileState::Copying => self.pending.add(bytes),
            FileState::Failed => self.failed.add(bytes),
            FileState::DeletedFromSource => self.deleted_from_source.add(bytes),
        }
    }
}

/// Totals across the whole catalog.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CatalogStats {
    /// One entry per flow that has files, by flow id.
    pub flows: Vec<FlowStats>,
    /// Protected files (copied or verified) by category, in [`FileCategory::ALL`] order.
    /// Categories with no files are left out.
    pub categories: Vec<(FileCategory, Total)>,
    /// When the latest complete verify of any flow finished, RFC 3339.
    pub last_verified_at: Option<String>,
}

/// Adds up every regular file in the catalog, in one pass.
///
/// # Errors
///
/// Returns an error if the catalog cannot be read.
pub fn catalog_stats(conn: &Connection) -> Result<CatalogStats> {
    let mut flows: BTreeMap<i64, FlowStats> = BTreeMap::new();
    let mut categories: BTreeMap<FileCategory, Total> = BTreeMap::new();

    stats::for_each_file_size(conn, &mut |row| {
        flows
            .entry(row.flow_id)
            .or_insert_with(|| FlowStats {
                flow_id: row.flow_id,
                ..FlowStats::default()
            })
            .add(row.state, row.size);
        if matches!(row.state, FileState::Copied | FileState::Verified) {
            categories
                .entry(category_of(row.rel_path))
                .or_default()
                .add(row.size);
        }
    })?;

    Ok(CatalogStats {
        flows: flows.into_values().collect(),
        categories: categories.into_iter().collect(),
        last_verified_at: stats::latest_complete(conn, runs::KIND_VERIFY)?,
    })
}

/// A value that changes whenever [`catalog_stats`] can return something new. Cache the
/// stats and compute them again only when this changes.
///
/// # Errors
///
/// Returns an error if the catalog cannot be read.
pub fn change_marker(conn: &Connection) -> Result<String> {
    stats::change_marker(conn)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn category_comes_from_the_last_extension_case_ignored() {
        assert_eq!(category_of(b"2024/IMG_0001.HEIC"), FileCategory::Photos);
        assert_eq!(category_of(b"clips/trip.mov"), FileCategory::Videos);
        assert_eq!(category_of(b"tax/return.2025.pdf"), FileCategory::Documents);
        assert_eq!(category_of(b"music/song.flac"), FileCategory::Music);
        assert_eq!(category_of(b"src/main.rs"), FileCategory::Code);
        assert_eq!(category_of(b"old/backup.tar.gz"), FileCategory::Archives);
        assert_eq!(category_of(b"windows\\notes.TXT"), FileCategory::Documents);
    }

    #[test]
    fn names_without_an_extension_are_other() {
        assert_eq!(category_of(b"Makefile"), FileCategory::Other);
        assert_eq!(category_of(b"home/.bashrc"), FileCategory::Other);
        assert_eq!(category_of(b"photos.d/README"), FileCategory::Other);
        assert_eq!(category_of(b"odd/\xff.\xfe"), FileCategory::Other);
        assert_eq!(category_of(b"data.unknownext"), FileCategory::Other);
    }
}

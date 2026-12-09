use std::path::Path;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use walkdir::WalkDir;

use crate::filter::Filter;
use crate::paths::relative_string;
use crate::{Error, Progress, Result};

/// A file found while scanning a folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    /// Path relative to the scanned folder, with `/` separators.
    pub path: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<DateTime<Utc>>,
}

/// Something that could not be read while scanning (a folder without permission,
/// a failing sector, ...). The files involved could not be checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct Scan {
    pub files: Vec<FileEntry>,
    pub issues: Vec<Issue>,
    /// Symbolic links and junctions are listed but not followed or compared.
    pub skipped_links: u64,
}

/// Lists the files under `root` (read-only: only directory listings and metadata are
/// read). Folders whose relative path is in `exclude` are skipped entirely.
pub fn scan_folder(
    root: &Path,
    filter: &Filter,
    exclude: &[String],
    progress: &Progress,
) -> Result<Scan> {
    if !root.is_dir() {
        return Err(Error::NotAFolder(root.to_path_buf()));
    }

    let mut scan = Scan::default();
    let walker = WalkDir::new(root)
        .follow_links(false)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            if entry.depth() == 0 || !entry.file_type().is_dir() {
                return true;
            }
            let rel = relative_string(root, entry.path()).unwrap_or_default();
            let name = entry.file_name().to_string_lossy();
            !filter.is_ignored(&rel, &name) && !exclude.contains(&rel)
        });

    for item in walker {
        progress.check()?;
        let entry = match item {
            Ok(entry) => entry,
            Err(err) => {
                let path = err
                    .path()
                    .and_then(|p| relative_string(root, p))
                    .unwrap_or_default();
                let message = match err.io_error() {
                    Some(io) => io.to_string(),
                    None => err.to_string(),
                };
                scan.issues.push(Issue { path, message });
                continue;
            }
        };
        if entry.depth() == 0 || entry.file_type().is_dir() {
            continue;
        }
        if entry.file_type().is_symlink() {
            scan.skipped_links += 1;
            continue;
        }

        let Some(rel) = relative_string(root, entry.path()) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy();
        if !filter.wants_file(&rel, &name) {
            continue;
        }
        match entry.metadata() {
            Ok(meta) => {
                let size = meta.len();
                progress.add_files(1);
                progress.add_bytes(size);
                if scan.files.len().is_multiple_of(64) {
                    progress.set_current(&rel);
                }
                scan.files.push(FileEntry {
                    path: rel,
                    size,
                    modified: meta.modified().ok().map(DateTime::<Utc>::from),
                });
            }
            Err(err) => scan.issues.push(Issue {
                path: rel,
                message: match err.io_error() {
                    Some(io) => io.to_string(),
                    None => err.to_string(),
                },
            }),
        }
    }
    Ok(scan)
}

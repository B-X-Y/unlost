use std::fs::{self, File};
use std::io::{BufReader, BufWriter, Write};
use std::path::Path;
use std::sync::OnceLock;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::filter::{Filter, FilterOptions};
use crate::hash::{hash_file, HashAlgorithm};
use crate::parallel::for_each_parallel;
use crate::paths::join_relative;
use crate::scan::{scan_folder, Issue};
use crate::{Error, Progress, Result};

/// Value of [`Manifest::format`], identifying Unlost manifest files.
pub const MANIFEST_FORMAT: &str = "unlost-manifest";
const MANIFEST_VERSION: u32 = 1;

/// A saved fingerprint of a folder: every file's path, size and content hash.
///
/// A manifest lets a backup be verified later without the originals, for example
/// after the memory card has been formatted, or years later to detect bit rot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format: String,
    pub version: u32,
    pub tool_version: String,
    pub created_at: DateTime<Utc>,
    /// The folder that was fingerprinted (for information only).
    pub root: String,
    pub algorithm: HashAlgorithm,
    pub file_count: u64,
    pub total_bytes: u64,
    pub files: Vec<ManifestEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestEntry {
    /// Path relative to the root, with `/` separators.
    pub path: String,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<DateTime<Utc>>,
    /// Lowercase hex digest.
    pub hash: String,
}

#[derive(Debug, Clone)]
pub struct ManifestOutcome {
    pub manifest: Manifest,
    /// Files and folders that could not be read and are therefore not in the manifest.
    pub issues: Vec<Issue>,
}

/// Fingerprints every file under `root`, reading each file once (read-only).
pub fn create_manifest(
    root: &Path,
    algorithm: HashAlgorithm,
    filter: &FilterOptions,
    parallel_files: usize,
    progress: &Progress,
) -> Result<ManifestOutcome> {
    let filter = Filter::new(filter)?;
    progress.begin_stage("Listing files", 0, 0);
    let scan = scan_folder(root, &filter, &[], progress)?;
    if scan.files.is_empty() && scan.issues.is_empty() {
        return Err(Error::NoOriginals);
    }
    let total_bytes: u64 = scan.files.iter().map(|f| f.size).sum();
    progress.begin_stage(
        format!("Fingerprinting with {}", algorithm.label()),
        scan.files.len() as u64,
        total_bytes,
    );

    let hashes: Vec<OnceLock<Result<String, String>>> =
        scan.files.iter().map(|_| OnceLock::new()).collect();
    for_each_parallel(parallel_files.clamp(1, 32), scan.files.len(), |i| {
        let file = &scan.files[i];
        progress.set_current(&file.path);
        let outcome =
            join_relative(root, &file.path).and_then(|p| hash_file(&p, algorithm, progress));
        let result = match outcome {
            Err(Error::Cancelled) => return false,
            Ok(hash) => Ok(hash),
            Err(e) => Err(e.short_message()),
        };
        let _ = hashes[i].set(result);
        progress.add_files(1);
        true
    });
    progress.check()?;

    let mut issues = scan.issues;
    let mut files = Vec::with_capacity(scan.files.len());
    for (file, hash) in scan.files.into_iter().zip(hashes) {
        match hash.into_inner() {
            Some(Ok(hash)) => files.push(ManifestEntry {
                path: file.path,
                size: file.size,
                modified: file.modified,
                hash,
            }),
            Some(Err(message)) => issues.push(Issue {
                path: file.path,
                message,
            }),
            None => issues.push(Issue {
                path: file.path,
                message: "not read".into(),
            }),
        }
    }

    Ok(ManifestOutcome {
        manifest: Manifest {
            format: MANIFEST_FORMAT.into(),
            version: MANIFEST_VERSION,
            tool_version: crate::VERSION.into(),
            created_at: Utc::now(),
            root: root.display().to_string(),
            algorithm,
            file_count: files.len() as u64,
            total_bytes: files.iter().map(|f| f.size).sum(),
            files,
        },
        issues,
    })
}

impl Manifest {
    pub fn load(path: &Path) -> Result<Self> {
        let invalid = |message: String| Error::Manifest {
            path: path.to_path_buf(),
            message,
        };
        let file = File::open(path).map_err(|e| Error::io(path, e))?;
        let manifest: Manifest = serde_json::from_reader(BufReader::new(file))
            .map_err(|e| invalid(format!("not a valid Unlost manifest ({e})")))?;
        if manifest.format != MANIFEST_FORMAT {
            return Err(invalid(format!("unexpected format `{}`", manifest.format)));
        }
        if manifest.version != MANIFEST_VERSION {
            return Err(invalid(format!(
                "unsupported manifest version {}",
                manifest.version
            )));
        }
        let mut remaining = manifest.total_bytes;
        for entry in &manifest.files {
            remaining = remaining
                .checked_sub(entry.size)
                .ok_or_else(|| invalid("file sizes exceed the recorded total".into()))?;
            if entry.hash.len() != 64 || !entry.hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                return Err(invalid(format!("invalid hash for {}", entry.path)));
            }
        }
        if remaining != 0 || manifest.files.len() as u64 != manifest.file_count {
            return Err(invalid(
                "file count or byte total disagrees with the file list".into(),
            ));
        }
        Ok(manifest)
    }

    /// Writes the manifest as JSON. Writes to a temporary file first so an existing
    /// manifest is never left half-written.
    pub fn save(&self, path: &Path) -> Result<()> {
        write_atomically(path, |out| {
            serde_json::to_writer_pretty(&mut *out, self).map_err(std::io::Error::other)?;
            out.write_all(b"\n")
        })
    }

    /// A checksum list in the format of `b3sum` / `sha256sum`, usable with their
    /// `--check` option from inside the fingerprinted folder.
    pub fn checksum_list(&self) -> String {
        let mut text = String::new();
        for file in &self.files {
            text.push_str(&file.hash);
            text.push_str("  ");
            text.push_str(&file.path);
            text.push('\n');
        }
        text
    }
}

/// Writes `path` via a sibling temporary file that is renamed into place.
pub(crate) fn write_atomically(
    path: &Path,
    write: impl FnOnce(&mut BufWriter<File>) -> std::io::Result<()>,
) -> Result<()> {
    let file_name = path
        .file_name()
        .ok_or_else(|| Error::Invalid(format!("not a file path: {}", path.display())))?;
    let mut tmp_name = file_name.to_owned();
    tmp_name.push(".tmp");
    let tmp = path.with_file_name(tmp_name);

    let result = (|| {
        let mut out = BufWriter::new(File::create(&tmp)?);
        write(&mut out)?;
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(&tmp);
        return Err(Error::io(path, e));
    }
    Ok(())
}

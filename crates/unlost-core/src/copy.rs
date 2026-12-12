use std::fs;
use std::io::{self, Seek, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::hash::{hash_reader, open_read_only, read_chunks, HashAlgorithm, Hasher};
use crate::output::PendingFile;
use crate::paths::join_relative;
use crate::scan::Issue;
use crate::{Error, Progress, Result};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CopyOutcome {
    pub algorithm: HashAlgorithm,
    /// Files copied and confirmed identical to the original by hash.
    pub copied: Vec<String>,
    pub bytes_copied: u64,
    /// Files that already existed in the backup. They are never overwritten.
    pub skipped_existing: Vec<String>,
    pub failed: Vec<Issue>,
    /// True if the job was cancelled before every file was handled.
    pub cancelled: bool,
}

/// Copies the given files (paths relative to `source_root`, `/`-separated) into
/// `dest_root`, keeping the folder structure.
///
/// - Source files are opened read-only.
/// - Existing files in the backup are never overwritten.
/// - Each file is written to a temporary `*.unlost-partial` file, flushed to disk,
///   read back and hash-compared with the original, and only then renamed into
///   place. A copy that does not match is deleted and reported as failed.
/// - The original's modification time is kept.
pub fn copy_missing(
    source_root: &Path,
    dest_root: &Path,
    paths: &[String],
    algorithm: HashAlgorithm,
    progress: &Progress,
) -> Result<CopyOutcome> {
    if !source_root.is_dir() {
        return Err(Error::NotAFolder(source_root.to_path_buf()));
    }
    if !dest_root.is_dir() {
        return Err(Error::NotAFolder(dest_root.to_path_buf()));
    }
    let source = fs::canonicalize(source_root).map_err(|e| Error::io(source_root, e))?;
    let backup = fs::canonicalize(dest_root).map_err(|e| Error::io(dest_root, e))?;
    if source.starts_with(&backup) || backup.starts_with(&source) {
        return Err(Error::Invalid(
            "Copying requires separate folders. Neither folder can contain the other.".into(),
        ));
    }

    let sizes: Vec<u64> = paths
        .iter()
        .map(|rel| {
            join_relative(&source, rel)
                .ok()
                .and_then(|p| fs::metadata(p).ok())
                .map_or(0, |m| m.len())
        })
        .collect();
    // Each file is read twice: once to copy it, once to check the copy.
    progress.begin_stage(
        "Copying missing files",
        paths.len() as u64,
        sizes.iter().sum::<u64>() * 2,
    );

    let mut outcome = CopyOutcome {
        algorithm,
        ..CopyOutcome::default()
    };
    for rel in paths {
        if progress.is_cancelled() {
            outcome.cancelled = true;
            break;
        }
        progress.set_current(rel);
        match copy_one(&source, &backup, rel, algorithm, progress) {
            Ok(Some(bytes)) => {
                outcome.copied.push(rel.clone());
                outcome.bytes_copied += bytes;
            }
            Ok(None) => outcome.skipped_existing.push(rel.clone()),
            Err(Error::Cancelled) => {
                outcome.cancelled = true;
                break;
            }
            Err(e) => outcome.failed.push(Issue {
                path: rel.clone(),
                message: e.short_message(),
            }),
        }
        progress.add_files(1);
    }
    Ok(outcome)
}

/// Copies one file. `Ok(None)` means the target already existed and was left alone.
fn copy_one(
    source_root: &Path,
    dest_root: &Path,
    rel: &str,
    algorithm: HashAlgorithm,
    progress: &Progress,
) -> Result<Option<u64>> {
    let src = join_relative(source_root, rel)?;
    let dst = join_relative(dest_root, rel)?;
    if fs::symlink_metadata(&dst).is_ok() {
        return Ok(None);
    }
    let meta = fs::symlink_metadata(&src).map_err(|e| Error::io(&src, e))?;
    if !meta.is_file() {
        return Err(Error::Invalid(format!("{rel} is not a regular file")));
    }
    let mut input = open_read_only(&src)?;
    if let Some((folders, _)) = rel.rsplit_once('/') {
        create_backup_folders(dest_root, folders)?;
    }
    let mut pending = PendingFile::new(&dst, false)?;
    let file = pending.file.as_file_mut();
    let mut hasher = Hasher::new(algorithm);
    read_chunks(&mut input, &src, progress, |chunk| {
        hasher.update(chunk);
        file.write_all(chunk).map_err(|e| Error::io(&dst, e))
    })?;
    if let Ok(modified) = meta.modified() {
        let _ = file.set_modified(modified);
    }
    file.sync_all()
        .and_then(|()| file.rewind())
        .map_err(|e| Error::io(&dst, e))?;
    if hash_reader(file, &dst, algorithm, progress)? != hasher.finish() {
        return Err(Error::Invalid(format!(
            "The {} hash of the copy did not match the original.",
            algorithm.label()
        )));
    }
    progress.check()?;
    pending.publish()?;
    Ok(Some(meta.len()))
}

// The scanner skips links. Check each directory before creating children so a
// link or junction in a backup cannot redirect them into the originals.
fn create_backup_folders(root: &Path, folders: &str) -> Result<()> {
    let mut dir = root.to_path_buf();
    for name in folders.split('/') {
        dir.push(name);
        match fs::symlink_metadata(&dir) {
            Ok(metadata) => {
                let resolved = fs::canonicalize(&dir).map_err(|e| Error::io(&dir, e))?;
                if !metadata.is_dir() || !resolved.starts_with(root) {
                    return Err(Error::Invalid(format!(
                        "Cannot copy through {}",
                        dir.display()
                    )));
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                fs::create_dir(&dir).map_err(|e| Error::io(&dir, e))?;
            }
            Err(e) => return Err(Error::io(&dir, e)),
        }
    }
    Ok(())
}

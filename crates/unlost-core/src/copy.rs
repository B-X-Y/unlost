use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::filter::PARTIAL_SUFFIX;
use crate::hash::{hash_file, open_read_only, read_chunks, HashAlgorithm, Hasher};
use crate::paths::{is_within, join_relative};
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
    if is_within(dest_root, source_root) {
        return Err(Error::Invalid(
            "The backup folder is inside the source folder. Unlost never writes into the source, so it will not copy there."
                .into(),
        ));
    }

    let sizes: Vec<u64> = paths
        .iter()
        .map(|rel| {
            join_relative(source_root, rel)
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
        match copy_one(source_root, dest_root, rel, algorithm, progress) {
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
    let meta = fs::metadata(&src).map_err(|e| Error::io(&src, e))?;
    if !meta.is_file() {
        return Err(Error::Invalid(format!("{rel} is not a regular file")));
    }
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent).map_err(|e| Error::io(parent, e))?;
    }

    let tmp = partial_path(&dst);
    // Left over from an interrupted copy; it is our own temporary file.
    let _ = fs::remove_file(&tmp);

    let result = (|| {
        let original_hash = write_copy(&src, &tmp, &meta, algorithm, progress)?;
        let copy_hash = hash_file(&tmp, algorithm, progress)?;
        if original_hash != copy_hash {
            return Err(Error::Invalid(format!(
                "the copy did not match the original when read back ({} differs) and was removed; the backup drive may be failing",
                algorithm.label()
            )));
        }
        if fs::symlink_metadata(&dst).is_ok() {
            return Err(Error::Invalid(
                "a file with this name appeared in the backup during the copy; it was left untouched".into(),
            ));
        }
        fs::rename(&tmp, &dst).map_err(|e| Error::io(&dst, e))?;
        Ok(meta.len())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result.map(Some)
}

/// Streams `src` into a new file at `tmp`, hashing the bytes as they pass.
fn write_copy(
    src: &Path,
    tmp: &Path,
    meta: &fs::Metadata,
    algorithm: HashAlgorithm,
    progress: &Progress,
) -> Result<String> {
    let mut input = open_read_only(src)?;
    let mut output = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(tmp)
        .map_err(|e| Error::io(tmp, e))?;
    let mut hasher = Hasher::new(algorithm);
    read_chunks(&mut input, src, progress, |chunk| {
        hasher.update(chunk);
        output.write_all(chunk).map_err(|e| Error::io(tmp, e))
    })?;
    if let Ok(modified) = meta.modified() {
        // Best effort: some file systems cannot store it.
        let _ = output.set_modified(modified);
    }
    output.sync_all().map_err(|e| Error::io(tmp, e))?;
    Ok(hasher.finish())
}

fn partial_path(dst: &Path) -> PathBuf {
    let mut name = dst.file_name().unwrap_or_default().to_owned();
    name.push(PARTIAL_SUFFIX);
    dst.with_file_name(name)
}

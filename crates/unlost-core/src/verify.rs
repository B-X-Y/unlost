use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::thread;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::filter::{Filter, FilterOptions};
use crate::hash::{hash_file, HashAlgorithm};
use crate::manifest::Manifest;
use crate::parallel::for_each_parallel;
use crate::paths::{join_relative, nested_relative, same_folder, MatchOptions};
use crate::scan::{scan_folder, FileEntry, Issue};
use crate::{Error, Progress, Result};

/// How thoroughly files are compared.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VerifyMode {
    /// Compare names and sizes only. Fast (no file contents are read) and catches
    /// missing and truncated files, but not damaged files of the right size.
    Quick,
    /// Also read every file on both sides and compare content hashes. Catches
    /// silent corruption; takes as long as reading all the data.
    #[default]
    Hash,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct VerifyOptions {
    pub mode: VerifyMode,
    /// Used in [`VerifyMode::Hash`]. When the source is a manifest, the manifest's
    /// algorithm is used instead.
    pub algorithm: HashAlgorithm,
    pub filter: FilterOptions,
    pub matching: MatchOptions,
    /// Files read at the same time on each drive. 1 suits hard drives and memory
    /// cards; SSDs can go higher.
    pub parallel_files: usize,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        Self {
            mode: VerifyMode::Hash,
            algorithm: HashAlgorithm::Blake3,
            filter: FilterOptions::default(),
            matching: MatchOptions::default(),
            parallel_files: 1,
        }
    }
}

/// Where the originals come from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "path", rename_all = "lowercase")]
pub enum Source {
    /// A folder with the original files (a memory card, a working drive, ...).
    Folder(PathBuf),
    /// A manifest saved earlier with [`crate::create_manifest`].
    Manifest(PathBuf),
}

impl Source {
    pub fn path(&self) -> &Path {
        match self {
            Source::Folder(p) | Source::Manifest(p) => p,
        }
    }
}

/// Outcome for one file. Ordered from most to least serious.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FileStatus {
    /// In the source but not in the backup.
    Missing,
    /// Same name and size, different contents.
    Corrupted,
    /// Same name, different size (often an interrupted copy).
    SizeMismatch,
    /// Could not be read on one side, so it could not be checked.
    Unreadable,
    /// In the backup but not in the source. Not a problem by itself.
    Extra,
    /// Present in the backup and identical as far as the chosen mode can tell.
    Match,
}

impl FileStatus {
    pub fn is_problem(self) -> bool {
        !matches!(self, FileStatus::Extra | FileStatus::Match)
    }

    pub fn label(self) -> &'static str {
        match self {
            FileStatus::Missing => "Missing",
            FileStatus::Corrupted => "Corrupted",
            FileStatus::SizeMismatch => "Size differs",
            FileStatus::Unreadable => "Unreadable",
            FileStatus::Extra => "Only in backup",
            FileStatus::Match => "OK",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileResult {
    /// Relative path (as named in the source, or in the backup for extra files).
    pub path: String,
    pub status: FileStatus,
    /// The backup's path when it differs from `path` (only in letter case or Unicode form).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dest_path: Option<String>,
    pub source_size: Option<u64>,
    pub dest_size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dest_hash: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub source_files: u64,
    pub source_bytes: u64,
    pub matched: u64,
    pub matched_bytes: u64,
    pub missing: u64,
    pub missing_bytes: u64,
    pub corrupted: u64,
    pub size_mismatch: u64,
    pub unreadable: u64,
    pub extra: u64,
    pub extra_bytes: u64,
    /// Folders in the backup that could not be listed.
    pub scan_issues: u64,
}

impl Summary {
    /// Number of files (and unlistable folders) that need attention.
    pub fn problems(&self) -> u64 {
        self.missing + self.corrupted + self.size_mismatch + self.unreadable + self.scan_issues
    }

    pub fn is_ok(&self) -> bool {
        self.source_files != 0 && self.problems() == 0
    }
}

/// Result of checking one backup folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DestinationReport {
    pub path: PathBuf,
    pub summary: Summary,
    /// Folders in the backup that could not be listed.
    pub issues: Vec<Issue>,
    /// Problems first, then extra files, then matches; by path within each group.
    pub files: Vec<FileResult>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifyReport {
    pub tool_version: String,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    pub source: Source,
    /// The options actually used (the algorithm comes from the manifest, if any).
    pub options: VerifyOptions,
    pub source_files: u64,
    pub source_bytes: u64,
    /// Parts of the source that could not be listed; their files were not checked.
    pub source_issues: Vec<Issue>,
    pub destinations: Vec<DestinationReport>,
}

impl VerifyReport {
    /// True when every source file is confirmed present (and identical, for hash
    /// mode) in every backup.
    pub fn is_ok(&self) -> bool {
        self.source_files != 0
            && self.source_issues.is_empty()
            && !self.destinations.is_empty()
            && self.destinations.iter().all(|d| d.summary.is_ok())
    }
}

/// The source side of a comparison.
struct Originals<'a> {
    root: Option<&'a Path>,
    files: Vec<FileEntry>,
    keys: Vec<String>,
    /// For each file, the earlier file whose name it clashes with under the
    /// chosen matching rules.
    clashes: Vec<Option<usize>>,
    /// Content hashes, filled on first use and shared between destinations.
    hashes: Vec<OnceLock<Result<String, String>>>,
    issues: Vec<Issue>,
}

/// Compares the source against each backup folder in `destinations`.
///
/// Source files are only read, never modified. In hash mode each source file is
/// read at most once, however many destinations there are.
pub fn verify(
    source: &Source,
    destinations: &[PathBuf],
    options: &VerifyOptions,
    progress: &Progress,
) -> Result<VerifyReport> {
    let started_at = Utc::now();
    if destinations.is_empty() {
        return Err(Error::Invalid(
            "Choose at least one backup folder to check.".into(),
        ));
    }
    for dest in destinations {
        if !dest.is_dir() {
            return Err(Error::NotAFolder(dest.clone()));
        }
    }
    let mut options = options.clone();
    options.parallel_files = options.parallel_files.clamp(1, 32);
    let filter = Filter::new(&options.filter)?;

    let originals = load_originals(source, destinations, &filter, &mut options, progress)?;
    // An unreadable source still needs a report with the original scan errors.
    if originals.files.is_empty() && originals.issues.is_empty() {
        return Err(Error::NoOriginals);
    }
    let source_files = originals.files.len() as u64;
    let source_bytes = originals.files.iter().map(|f| f.size).sum();

    let mut reports = Vec::with_capacity(destinations.len());
    for (index, dest) in destinations.iter().enumerate() {
        let suffix = if destinations.len() > 1 {
            format!(" (backup {} of {})", index + 1, destinations.len())
        } else {
            String::new()
        };
        reports.push(check_destination(
            &originals, dest, &filter, &options, &suffix, progress,
        )?);
    }

    Ok(VerifyReport {
        tool_version: crate::VERSION.to_string(),
        started_at,
        finished_at: Utc::now(),
        source: source.clone(),
        options,
        source_files,
        source_bytes,
        source_issues: originals.issues,
        destinations: reports,
    })
}

fn load_originals<'a>(
    source: &'a Source,
    destinations: &[PathBuf],
    filter: &Filter,
    options: &mut VerifyOptions,
    progress: &Progress,
) -> Result<Originals<'a>> {
    let (root, files, known_hashes, issues) = match source {
        Source::Folder(root) => {
            if !root.is_dir() {
                return Err(Error::NotAFolder(root.clone()));
            }
            if destinations.iter().any(|d| same_folder(d, root)) {
                return Err(Error::Invalid(
                    "The source and the backup are the same folder.".into(),
                ));
            }
            // A backup folder inside the source must not be counted as originals.
            let exclude: Vec<String> = destinations
                .iter()
                .filter_map(|d| nested_relative(d, root))
                .collect();
            progress.begin_stage("Listing original files", 0, 0);
            let scan = scan_folder(root, filter, &exclude, progress)?;
            let hashes = vec![None; scan.files.len()];
            (Some(root.as_path()), scan.files, hashes, scan.issues)
        }
        Source::Manifest(path) => {
            progress.begin_stage("Reading manifest", 0, 0);
            let manifest = Manifest::load(path)?;
            options.algorithm = manifest.algorithm;
            let mut files = Vec::new();
            let mut hashes = Vec::new();
            for entry in manifest.files {
                let name = entry.path.rsplit('/').next().unwrap_or(&entry.path);
                if filter.wants_file(&entry.path, name) {
                    files.push(FileEntry {
                        path: entry.path,
                        size: entry.size,
                        modified: entry.modified,
                    });
                    hashes.push(Some(entry.hash));
                }
            }
            (None, files, hashes, Vec::new())
        }
    };

    let keys: Vec<String> = files
        .iter()
        .map(|f| options.matching.key(&f.path))
        .collect();
    let mut first_with_key: HashMap<&str, usize> = HashMap::with_capacity(keys.len());
    let clashes = keys
        .iter()
        .enumerate()
        .map(|(i, key)| match first_with_key.get(key.as_str()) {
            Some(&first) => Some(first),
            None => {
                first_with_key.insert(key, i);
                None
            }
        })
        .collect();
    let hashes = known_hashes
        .into_iter()
        .map(|known| {
            let cell = OnceLock::new();
            if let Some(hash) = known {
                let _ = cell.set(Ok(hash));
            }
            cell
        })
        .collect();

    Ok(Originals {
        root,
        files,
        keys,
        clashes,
        hashes,
        issues,
    })
}

/// A pair of same-named, same-sized files whose contents still need comparing.
struct HashJob {
    source: usize,
    dest: usize,
    result: usize,
}

fn check_destination(
    originals: &Originals<'_>,
    dest_root: &Path,
    filter: &Filter,
    options: &VerifyOptions,
    suffix: &str,
    progress: &Progress,
) -> Result<DestinationReport> {
    progress.begin_stage(format!("Listing backup files{suffix}"), 0, 0);
    // If the source lives inside this backup folder, it is not part of the backup.
    let exclude: Vec<String> = originals
        .root
        .and_then(|root| nested_relative(root, dest_root))
        .into_iter()
        .collect();
    let scan = scan_folder(dest_root, filter, &exclude, progress)?;
    let copies = scan.files;

    let mut copy_by_key: HashMap<String, usize> = HashMap::with_capacity(copies.len());
    for (i, copy) in copies.iter().enumerate() {
        copy_by_key
            .entry(options.matching.key(&copy.path))
            .or_insert(i);
    }

    let mut used = vec![false; copies.len()];
    let mut results = Vec::with_capacity(originals.files.len() + 16);
    let mut jobs = Vec::new();
    for (s, original) in originals.files.iter().enumerate() {
        let mut result = FileResult {
            path: original.path.clone(),
            status: FileStatus::Missing,
            dest_path: None,
            source_size: Some(original.size),
            dest_size: None,
            source_hash: None,
            dest_hash: None,
            message: None,
        };
        if let Some(first) = originals.clashes[s] {
            result.status = FileStatus::Unreadable;
            result.message = Some(format!(
                "Has the same name as \"{}\" under the current name-matching settings, so it cannot be paired with a backup file.",
                originals.files[first].path
            ));
        } else if let Some(&d) = copy_by_key.get(&originals.keys[s]) {
            used[d] = true;
            let copy = &copies[d];
            if copy.path != original.path {
                result.dest_path = Some(copy.path.clone());
            }
            result.dest_size = Some(copy.size);
            if copy.size != original.size {
                result.status = FileStatus::SizeMismatch;
                result.message = Some(if copy.size < original.size {
                    "The backup copy is smaller; the copy was probably interrupted.".into()
                } else {
                    "The backup copy is larger than the original.".into()
                });
            } else {
                result.status = FileStatus::Match;
                if options.mode == VerifyMode::Hash {
                    jobs.push(HashJob {
                        source: s,
                        dest: d,
                        result: results.len(),
                    });
                }
            }
        }
        results.push(result);
    }
    for (d, copy) in copies.iter().enumerate() {
        if !used[d] {
            results.push(FileResult {
                path: copy.path.clone(),
                status: FileStatus::Extra,
                dest_path: None,
                source_size: None,
                dest_size: Some(copy.size),
                source_hash: None,
                dest_hash: None,
                message: None,
            });
        }
    }

    if !jobs.is_empty() {
        let copy_hashes = hash_pairs(
            originals, dest_root, &copies, &jobs, options, suffix, progress,
        )?;
        for (job, copy_hash) in jobs.iter().zip(copy_hashes) {
            let original_hash = originals.hashes[job.source]
                .get()
                .cloned()
                .unwrap_or_else(|| Err("not read".into()));
            let result = &mut results[job.result];
            match (original_hash, copy_hash) {
                (Err(e), _) => {
                    result.status = FileStatus::Unreadable;
                    result.message = Some(format!("Could not read the original: {e}"));
                }
                (_, Err(e)) => {
                    result.status = FileStatus::Unreadable;
                    result.message = Some(format!("Could not read the backup copy: {e}"));
                }
                (Ok(original), Ok(copy)) => {
                    if original != copy {
                        result.status = FileStatus::Corrupted;
                        result.message = Some(
                            "Contents differ: the backup copy is damaged, or the original changed after it was copied."
                                .into(),
                        );
                    }
                    result.source_hash = Some(original);
                    result.dest_hash = Some(copy);
                }
            }
        }
    }

    results.sort_by(|a, b| a.status.cmp(&b.status).then_with(|| a.path.cmp(&b.path)));
    let summary = summarize(&results, scan.issues.len() as u64);
    Ok(DestinationReport {
        path: dest_root.to_path_buf(),
        summary,
        issues: scan.issues,
        files: results,
    })
}

/// Hashes both sides of each job. Source and backup are read at the same time (they
/// are normally on different drives), each with `parallel_files` readers.
fn hash_pairs(
    originals: &Originals<'_>,
    dest_root: &Path,
    copies: &[FileEntry],
    jobs: &[HashJob],
    options: &VerifyOptions,
    suffix: &str,
    progress: &Progress,
) -> Result<Vec<Result<String, String>>> {
    let algorithm = options.algorithm;
    let threads = options.parallel_files;
    let pending_originals: Vec<usize> = jobs
        .iter()
        .map(|job| job.source)
        .filter(|&s| originals.hashes[s].get().is_none())
        .collect();
    let bytes_total = pending_originals
        .iter()
        .map(|&s| originals.files[s].size)
        .sum::<u64>()
        + jobs.iter().map(|job| copies[job.dest].size).sum::<u64>();
    progress.begin_stage(
        format!("Comparing contents with {}{suffix}", algorithm.label()),
        jobs.len() as u64,
        bytes_total,
    );

    let copy_hashes: Vec<OnceLock<Result<String, String>>> =
        jobs.iter().map(|_| OnceLock::new()).collect();
    let hash_into =
        |cell: &OnceLock<Result<String, String>>, path: Result<PathBuf>, display: &str| -> bool {
            progress.set_current(display);
            let outcome = path.and_then(|path| hash_file(&path, algorithm, progress));
            match outcome {
                Err(Error::Cancelled) => false,
                Ok(hash) => {
                    let _ = cell.set(Ok(hash));
                    true
                }
                Err(e) => {
                    let _ = cell.set(Err(e.short_message()));
                    true
                }
            }
        };

    thread::scope(|scope| {
        if let Some(root) = originals.root {
            let pending = &pending_originals;
            let hash_into = &hash_into;
            scope.spawn(move || {
                for_each_parallel(threads, pending.len(), |i| {
                    let s = pending[i];
                    let file = &originals.files[s];
                    hash_into(
                        &originals.hashes[s],
                        join_relative(root, &file.path),
                        &file.path,
                    )
                });
            });
        }
        for_each_parallel(threads, jobs.len(), |k| {
            let copy = &copies[jobs[k].dest];
            let keep_going = hash_into(
                &copy_hashes[k],
                join_relative(dest_root, &copy.path),
                &copy.path,
            );
            progress.add_files(1);
            keep_going
        });
    });
    progress.check()?;

    Ok(copy_hashes
        .into_iter()
        .map(|cell| cell.into_inner().unwrap_or_else(|| Err("not read".into())))
        .collect())
}

fn summarize(results: &[FileResult], scan_issues: u64) -> Summary {
    let mut s = Summary {
        scan_issues,
        ..Summary::default()
    };
    for r in results {
        if let Some(size) = r.source_size {
            s.source_files += 1;
            s.source_bytes += size;
        }
        match r.status {
            FileStatus::Match => {
                s.matched += 1;
                s.matched_bytes += r.source_size.unwrap_or(0);
            }
            FileStatus::Missing => {
                s.missing += 1;
                s.missing_bytes += r.source_size.unwrap_or(0);
            }
            FileStatus::Corrupted => s.corrupted += 1,
            FileStatus::SizeMismatch => s.size_mismatch += 1,
            FileStatus::Unreadable => s.unreadable += 1,
            FileStatus::Extra => {
                s.extra += 1;
                s.extra_bytes += r.dest_size.unwrap_or(0);
            }
        }
    }
    s
}

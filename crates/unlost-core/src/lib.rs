//! Unlost core: checks that a backup is a complete, undamaged copy of the originals.
//!
//! The originals (the *source*) are only ever opened for reading. Nothing in this
//! crate creates, changes, renames or deletes anything inside a source folder; the
//! only writes are the optional [`copy_missing`] (into the backup folder) and saving
//! manifests and reports to paths the caller chooses.
//!
//! The main entry points are:
//! - [`verify`]: compare a source folder (or a saved [`Manifest`]) against one or
//!   more backup folders, by name and size ([`VerifyMode::Quick`]) or by content
//!   hash ([`VerifyMode::Hash`]).
//! - [`create_manifest`]: fingerprint a folder so it can be verified later, for
//!   example after the memory card has been formatted.
//! - [`copy_missing`]: copy files that are missing from a backup, checking each copy.

mod copy;
mod error;
mod filter;
mod hash;
mod manifest;
mod output;
mod parallel;
mod paths;
mod progress;
mod report;
mod scan;
mod verify;

pub use copy::{copy_missing, CopyOutcome};
pub use error::{Error, Result};
pub use filter::{Filter, FilterOptions, DEFAULT_IGNORE, PARTIAL_SUFFIX};
pub use hash::{hash_file, HashAlgorithm, Hasher};
pub use manifest::{
    create_manifest, Manifest, ManifestEntry, ManifestOutcome, ManifestOutput, MANIFEST_FORMAT,
};
pub use paths::{ensure_outside, is_within, join_relative, MatchOptions};
pub use progress::{Progress, ProgressSnapshot};
pub use report::{write_report, ReportFormat};
pub use scan::{scan_folder, FileEntry, Issue, Scan};
pub use verify::{
    verify, DestinationReport, FileResult, FileStatus, Source, Summary, VerifyMode, VerifyOptions,
    VerifyReport,
};

/// Version of this library, recorded in manifests and reports.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

use std::collections::HashSet;
use std::path::Path;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// System and housekeeping files that operating systems create on drives and cards.
/// They are not photos, are often missing from (or added to) copies, and would only
/// produce noise in a report.
pub const DEFAULT_IGNORE: &[&str] = &[
    ".DS_Store",
    "._*",
    ".Spotlight-V100",
    ".Trashes",
    ".fseventsd",
    ".TemporaryItems",
    ".DocumentRevisions-V100",
    "Thumbs.db",
    "ehthumbs.db",
    "desktop.ini",
    "$RECYCLE.BIN",
    "System Volume Information",
];

/// Suffix of the temporary file written while a copy is in progress. Such files are
/// always skipped when scanning.
pub const PARTIAL_SUFFIX: &str = ".unlost-partial";

/// Which files take part in a comparison.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct FilterOptions {
    /// Glob patterns of files and folders to skip, matched case-insensitively.
    /// A pattern without `/` matches a file or folder name anywhere (`*.tmp`,
    /// `Thumbs.db`); a pattern with `/` matches the path from the top folder
    /// (`DCIM/CANONMSC`). Empty lines and lines starting with `#` are ignored.
    pub ignore: Vec<String>,
    /// When not empty, only files with one of these extensions are included
    /// (`cr3`, `.ARW` and `*.jpg` are all accepted).
    pub only_extensions: Vec<String>,
}

impl Default for FilterOptions {
    fn default() -> Self {
        Self {
            ignore: DEFAULT_IGNORE.iter().map(|s| s.to_string()).collect(),
            only_extensions: Vec::new(),
        }
    }
}

/// A compiled [`FilterOptions`].
#[derive(Debug, Clone)]
pub struct Filter {
    names: GlobSet,
    paths: GlobSet,
    extensions: Option<HashSet<String>>,
}

impl Filter {
    pub fn new(options: &FilterOptions) -> Result<Self> {
        let mut names = GlobSetBuilder::new();
        let mut paths = GlobSetBuilder::new();
        for raw in &options.ignore {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let normalized = trimmed.replace('\\', "/");
            let anchored = normalized.starts_with('/');
            let pattern = normalized.trim_matches('/');
            if pattern.is_empty() {
                continue;
            }
            let glob = GlobBuilder::new(pattern)
                .case_insensitive(true)
                .literal_separator(true)
                .build()
                .map_err(|e| Error::Pattern {
                    pattern: trimmed.to_string(),
                    message: e.kind().to_string(),
                })?;
            if anchored || pattern.contains('/') {
                paths.add(glob);
            } else {
                names.add(glob);
            }
        }

        let extensions: HashSet<String> = options
            .only_extensions
            .iter()
            .flat_map(|item| item.split([',', ';', ' ']))
            .map(|ext| {
                ext.trim()
                    .trim_start_matches('*')
                    .trim_start_matches('.')
                    .to_lowercase()
            })
            .filter(|ext| !ext.is_empty())
            .collect();

        let build = |builder: GlobSetBuilder| {
            builder.build().map_err(|e| Error::Pattern {
                pattern: String::new(),
                message: e.to_string(),
            })
        };
        Ok(Self {
            names: build(names)?,
            paths: build(paths)?,
            extensions: (!extensions.is_empty()).then_some(extensions),
        })
    }

    /// Whether a file or folder is excluded by the ignore patterns.
    /// `rel_path` uses `/` separators; `name` is its last component.
    pub fn is_ignored(&self, rel_path: &str, name: &str) -> bool {
        name.ends_with(PARTIAL_SUFFIX) || self.names.is_match(name) || self.paths.is_match(rel_path)
    }

    /// Whether a file takes part in the comparison.
    pub fn wants_file(&self, rel_path: &str, name: &str) -> bool {
        if self.is_ignored(rel_path, name) {
            return false;
        }
        match &self.extensions {
            None => true,
            Some(allowed) => Path::new(name)
                .extension()
                .is_some_and(|ext| allowed.contains(&ext.to_string_lossy().to_lowercase())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn filter(ignore: &[&str], only: &[&str]) -> Filter {
        Filter::new(&FilterOptions {
            ignore: ignore.iter().map(|s| s.to_string()).collect(),
            only_extensions: only.iter().map(|s| s.to_string()).collect(),
        })
        .unwrap()
    }

    #[test]
    fn default_ignores_system_files() {
        let f = Filter::new(&FilterOptions::default()).unwrap();
        assert!(f.is_ignored("DCIM/.DS_Store", ".DS_Store"));
        assert!(f.is_ignored("._IMG_0001.CR3", "._IMG_0001.CR3"));
        assert!(f.is_ignored("a/THUMBS.DB", "THUMBS.DB"));
        assert!(f.is_ignored("System Volume Information", "System Volume Information"));
        assert!(!f.is_ignored("DCIM/IMG_0001.CR3", "IMG_0001.CR3"));
    }

    #[test]
    fn partial_copies_are_always_ignored() {
        let f = filter(&[], &[]);
        assert!(f.is_ignored("a/IMG.CR3.unlost-partial", "IMG.CR3.unlost-partial"));
    }

    #[test]
    fn name_and_path_patterns() {
        let f = filter(&["*.tmp", "DCIM/MISC", "/top.txt", "# comment", "  "], &[]);
        assert!(f.is_ignored("x/y/file.TMP", "file.TMP"));
        assert!(f.is_ignored("DCIM/MISC", "MISC"));
        assert!(!f.is_ignored("other/DCIM/MISC", "MISC"));
        assert!(f.is_ignored("top.txt", "top.txt"));
        assert!(!f.is_ignored("sub/top.txt", "top.txt"));
    }

    #[test]
    fn extension_filter_is_lenient() {
        let f = filter(&[], &["CR3", ".arw", "*.jpg", "nef, dng"]);
        assert!(f.wants_file("a/IMG.cr3", "IMG.cr3"));
        assert!(f.wants_file("a/IMG.ARW", "IMG.ARW"));
        assert!(f.wants_file("IMG.JPG", "IMG.JPG"));
        assert!(f.wants_file("IMG.dng", "IMG.dng"));
        assert!(!f.wants_file("IMG.xmp", "IMG.xmp"));
        assert!(!f.wants_file("README", "README"));
    }

    #[test]
    fn bad_pattern_is_reported() {
        let err = Filter::new(&FilterOptions {
            ignore: vec!["[".into()],
            only_extensions: vec![],
        })
        .unwrap_err();
        assert!(matches!(err, Error::Pattern { .. }));
    }
}

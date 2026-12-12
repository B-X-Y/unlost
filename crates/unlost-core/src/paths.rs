use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::{Error, Result};

/// How file names in the source are paired with file names in a backup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct MatchOptions {
    /// Treat `IMG_0001.JPG` and `img_0001.jpg` as the same file.
    pub ignore_case: bool,
    /// Treat composed and decomposed Unicode names as the same file. macOS often
    /// stores `é` as `e` + a combining accent, so names copied between Mac and
    /// Windows can differ byte-for-byte while looking identical.
    pub normalize_unicode: bool,
}

impl Default for MatchOptions {
    fn default() -> Self {
        Self {
            ignore_case: false,
            normalize_unicode: true,
        }
    }
}

impl MatchOptions {
    /// The key two paths must share to be considered the same file.
    pub fn key(&self, rel_path: &str) -> String {
        let key: String = if self.normalize_unicode {
            rel_path.nfc().collect()
        } else {
            rel_path.to_owned()
        };
        if self.ignore_case {
            key.to_lowercase()
        } else {
            key
        }
    }
}

/// `path` relative to `root`, with `/` separators.
pub(crate) fn relative_string(root: &Path, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(root).ok()?;
    let parts: Vec<String> = rel
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(parts.join("/"))
}

/// Joins a `/`-separated relative path onto `root`, refusing anything that could
/// point outside `root` (`..`, absolute paths, drive letters, alternate streams).
pub fn join_relative(root: &Path, rel: &str) -> Result<PathBuf> {
    let unsafe_path = || Error::Invalid(format!("unsafe relative path: {rel:?}"));
    let mut out = root.to_path_buf();
    for part in rel.split('/') {
        if part.is_empty() || part == "." || part == ".." {
            return Err(unsafe_path());
        }
        if cfg!(windows) && part.contains(['\\', ':']) {
            return Err(unsafe_path());
        }
        out.push(part);
    }
    Ok(out)
}

/// Resolves `path` to an absolute, canonical form even if its last components do not
/// exist yet (like a report file that is about to be written).
fn canonical_lenient(path: &Path) -> Option<PathBuf> {
    let absolute = std::path::absolute(path).ok()?;
    let mut existing = absolute.as_path();
    let mut missing = Vec::new();
    loop {
        let mut canonical = match fs::canonicalize(existing) {
            Ok(path) => path,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                missing.push(existing.file_name()?.to_owned());
                existing = existing.parent()?;
                continue;
            }
            Err(_) => return None,
        };
        canonical.extend(missing.into_iter().rev());
        return Some(canonical);
    }
}

/// Whether `path` is `folder` itself or somewhere inside it. Follows links and
/// resolves `..`, so differently-written paths to the same place are recognised.
pub fn is_within(path: &Path, folder: &Path) -> bool {
    match (canonical_lenient(path), canonical_lenient(folder)) {
        (Some(path), Some(folder)) => path.starts_with(folder),
        _ => false,
    }
}

/// A write needs proof that its target is outside the protected file or tree.
pub fn ensure_outside(path: &Path, protected: &Path) -> Result<()> {
    let Some(target) = canonical_lenient(path) else {
        return Err(Error::Invalid(format!(
            "Cannot resolve the output path {}",
            path.display()
        )));
    };
    let boundary = fs::canonicalize(protected).map_err(|e| Error::io(protected, e))?;
    if target.starts_with(boundary) {
        Err(Error::Invalid(format!(
            "Cannot save {}. Unlost never writes to {} during this operation. Choose a different location.",
            path.display(),
            protected.display()
        )))
    } else {
        Ok(())
    }
}

/// If `inner` is strictly inside `outer`, its path relative to `outer`.
pub(crate) fn nested_relative(inner: &Path, outer: &Path) -> Option<String> {
    let inner = fs::canonicalize(inner).ok()?;
    let outer = fs::canonicalize(outer).ok()?;
    if inner == outer {
        return None;
    }
    relative_string(&outer, &inner)
}

/// Whether two existing paths are the same folder.
pub(crate) fn same_folder(a: &Path, b: &Path) -> bool {
    matches!((fs::canonicalize(a), fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        let plain = MatchOptions {
            ignore_case: false,
            normalize_unicode: false,
        };
        let loose = MatchOptions {
            ignore_case: true,
            normalize_unicode: true,
        };
        let composed = "Caf\u{e9}/IMG.JPG";
        let decomposed = "Cafe\u{301}/img.jpg";
        assert_ne!(plain.key(composed), plain.key(decomposed));
        assert_eq!(loose.key(composed), loose.key(decomposed));
        assert_eq!(MatchOptions::default().key("Cafe\u{301}"), "Caf\u{e9}");
    }

    #[test]
    fn join_relative_rejects_escapes() {
        let root = Path::new("root");
        assert_eq!(
            join_relative(root, "a/b.jpg").unwrap(),
            root.join("a").join("b.jpg")
        );
        for bad in ["../x", "a/../../x", "/etc/passwd", "", "a//b", "./a"] {
            assert!(join_relative(root, bad).is_err(), "{bad}");
        }
        if cfg!(windows) {
            assert!(join_relative(root, "C:/x").is_err());
            assert!(join_relative(root, "a\\..\\..\\x").is_err());
            assert!(join_relative(root, "photo.jpg:stream").is_err());
        }
    }

    #[test]
    fn within() {
        let dir = tempfile::tempdir().unwrap();
        let inner = dir.path().join("inner");
        fs::create_dir(&inner).unwrap();
        assert!(is_within(&inner, dir.path()));
        assert!(is_within(&inner.join("not-yet/report.csv"), dir.path()));
        assert!(is_within(&inner.join("..").join("x.json"), dir.path()));
        assert!(!is_within(dir.path(), &inner));
        assert!(ensure_outside(&inner.join("a.json"), &inner).is_err());
        assert!(ensure_outside(&dir.path().join("a.json"), &inner).is_ok());
        assert_eq!(
            nested_relative(&inner, dir.path()).as_deref(),
            Some("inner")
        );
        assert_eq!(nested_relative(dir.path(), &inner), None);
    }
}

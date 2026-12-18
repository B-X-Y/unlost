use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use tempfile::{NamedTempFile, TempPath};

use crate::{Error, Result, PARTIAL_SUFFIX};

/// Keep all writes on a new file until publication. In particular, truncating
/// an existing output could also change an original linked to that file.
pub(crate) struct PendingFile {
    pub file: NamedTempFile,
    target: PathBuf,
    replace: bool,
}

impl PendingFile {
    pub fn new(path: &Path, replace: bool) -> Result<Self> {
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let directory = fs::canonicalize(parent).map_err(|e| Error::io(parent, e))?;
        let name = path
            .file_name()
            .ok_or_else(|| Error::Invalid(format!("Choose a file name for {}", path.display())))?;
        let target = directory.join(name);
        let existing = check_output(&target, replace)?;
        let mut builder = tempfile::Builder::new();
        builder.prefix(".unlost-").suffix(PARTIAL_SUFFIX);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Apply the normal umask at creation and respect narrower permissions
            // on an existing report, fingerprint or checksum list.
            let mode = existing
                .as_ref()
                .map_or(0o666, |m| m.permissions().mode() & 0o666);
            builder.permissions(fs::Permissions::from_mode(mode));
        }
        let file = builder
            .tempfile_in(directory)
            .map_err(|e| Error::io(path, e))?;
        Ok(Self {
            file,
            target,
            replace: existing.is_some(),
        })
    }

    pub fn write(
        &mut self,
        write: impl FnOnce(&mut BufWriter<&File>) -> io::Result<()>,
    ) -> Result<()> {
        let mut out = BufWriter::new(self.file.as_file());
        write(&mut out)
            .and_then(|()| out.flush())
            .and_then(|()| self.file.as_file().sync_all())
            .map_err(|e| Error::io(&self.target, e))
    }

    pub fn publish(self) -> Result<()> {
        self.persist().map(drop)
    }

    fn persist(self) -> Result<File> {
        let result = if self.replace {
            self.file.persist(&self.target)
        } else {
            self.file.persist_noclobber(&self.target)
        };
        result.map_err(|e| Error::io(self.target, e.error))
    }

    /// Publish the checksum list first. Keep the previous contents available
    /// until the fingerprint has also been renamed into place.
    pub fn publish_pair(self, fingerprint: Self) -> Result<()> {
        let path = self.target.clone();
        let previous = if self.replace {
            let mut old = File::open(&path).map_err(|e| Error::io(&path, e))?;
            let mut backup = Self::new(&path, true)?;
            backup.write(|out| io::copy(&mut old, out).map(drop))?;
            Some(backup.file.into_temp_path())
        } else {
            None
        };
        let published = self.persist()?;
        fingerprint
            .publish()
            .map_err(|error| rollback_checksum_list(&path, published, previous, error))
    }
}

fn rollback_checksum_list(
    path: &Path,
    published: File,
    mut previous: Option<TempPath>,
    error: Error,
) -> Error {
    let recovery = previous.as_mut().map(|backup| {
        backup.disable_cleanup(true);
        backup.to_path_buf()
    });
    let rollback = (|| -> io::Result<()> {
        // A concurrent writer may already have replaced our list.
        if same_file::Handle::from_file(published)? != same_file::Handle::from_path(path)? {
            return Err(io::Error::other(
                "the checksum list was replaced by another writer",
            ));
        }
        if let Some(backup) = previous {
            backup.persist(path).map_err(|e| e.error)
        } else {
            fs::remove_file(path)
        }
    })();
    if let Err(reason) = rollback {
        let mut message = format!(
            "{error}. Could not roll back the checksum list at {}: {reason}",
            path.display()
        );
        if let Some(backup) = recovery {
            message.push_str(&format!(". Previous list kept at {}", backup.display()));
        }
        return Error::Invalid(message);
    }
    error
}

pub(crate) fn check_output(path: &Path, replace: bool) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => Err(Error::Invalid(format!(
            "Choose a regular file for {}. Folders and links cannot be replaced.",
            path.display()
        ))),
        Ok(_) if !replace => Err(Error::Invalid(format!(
            "{} already exists. Choose another name or pass --force to replace it.",
            path.display()
        ))),
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(Error::io(path, e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_preserves_another_writers_list_and_reports_the_recovery_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ref.b3");
        let mut backup = NamedTempFile::new_in(dir.path()).unwrap();
        backup.write_all(b"old").unwrap();
        let recovery = backup.path().to_owned();
        let published = PendingFile::new(&path, false).unwrap().persist().unwrap();
        fs::rename(&path, dir.path().join("displaced.b3")).unwrap();
        fs::write(&path, b"another writer").unwrap();
        let error = rollback_checksum_list(
            &path,
            published,
            Some(backup.into_temp_path()),
            Error::Invalid("fingerprint failed".into()),
        );
        assert!(error.to_string().contains(&recovery.display().to_string()));
        assert_eq!(fs::read(recovery).unwrap(), b"old");
        assert_eq!(fs::read(path).unwrap(), b"another writer");
    }

    #[test]
    fn late_fingerprint_conflict_restores_or_removes_the_checksum_list() {
        for replace in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let list = dir.path().join("ref.b3");
            let json = dir.path().join("ref.json");
            if replace {
                fs::write(&list, b"old").unwrap();
            }
            let mut sums = PendingFile::new(&list, replace).unwrap();
            sums.write(|out| out.write_all(b"new")).unwrap();
            let fingerprint = PendingFile::new(&json, false).unwrap();
            fs::write(&json, b"another writer").unwrap();
            assert!(sums.publish_pair(fingerprint).is_err());
            assert_eq!(fs::read(&json).unwrap(), b"another writer");
            if replace {
                assert_eq!(fs::read(&list).unwrap(), b"old");
            } else {
                assert!(!list.exists());
            }
            assert_eq!(
                fs::read_dir(dir.path()).unwrap().count(),
                1 + usize::from(replace)
            );
        }
    }

    #[test]
    fn publishing_a_new_file_does_not_replace_a_late_arrival() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("late");
        let mut output = PendingFile::new(&path, false).unwrap();
        output.write(|out| out.write_all(b"pending")).unwrap();
        fs::write(&path, b"other writer").unwrap();
        assert!(output.publish().is_err());
        assert_eq!(fs::read(path).unwrap(), b"other writer");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

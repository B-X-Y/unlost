use std::fs::{self, File};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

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
        let result = if self.replace {
            self.file.persist(&self.target)
        } else {
            self.file.persist_noclobber(&self.target)
        };
        result
            .map(|_| ())
            .map_err(|e| Error::io(self.target, e.error))
    }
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

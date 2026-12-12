use std::cell::RefCell;
use std::fmt;
use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::path::Path;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use sha2::Digest;

use crate::{Error, Progress, Result};

/// Content hash used for full verification.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HashAlgorithm {
    /// Very fast cryptographic hash; usually faster than the drive can deliver data.
    #[default]
    Blake3,
    /// The widely supported standard; compatible with `sha256sum` and most tools.
    Sha256,
}

impl HashAlgorithm {
    pub const ALL: [HashAlgorithm; 2] = [HashAlgorithm::Blake3, HashAlgorithm::Sha256];

    /// Identifier used in files and on the command line.
    pub fn as_str(self) -> &'static str {
        match self {
            HashAlgorithm::Blake3 => "blake3",
            HashAlgorithm::Sha256 => "sha256",
        }
    }

    /// Human-readable name.
    pub fn label(self) -> &'static str {
        match self {
            HashAlgorithm::Blake3 => "BLAKE3",
            HashAlgorithm::Sha256 => "SHA-256",
        }
    }

    /// Extension conventionally used for checksum lists (`b3sum` / `sha256sum`).
    pub fn checksum_extension(self) -> &'static str {
        match self {
            HashAlgorithm::Blake3 => "b3",
            HashAlgorithm::Sha256 => "sha256",
        }
    }
}

impl fmt::Display for HashAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl FromStr for HashAlgorithm {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        match s
            .trim()
            .to_ascii_lowercase()
            .replace(['-', '_'], "")
            .as_str()
        {
            "blake3" | "b3" => Ok(HashAlgorithm::Blake3),
            "sha256" => Ok(HashAlgorithm::Sha256),
            other => Err(format!(
                "unknown hash algorithm `{other}` (use blake3 or sha256)"
            )),
        }
    }
}

enum State {
    Blake3(Box<blake3::Hasher>),
    Sha256(sha2::Sha256),
}

/// Incremental hasher for one [`HashAlgorithm`].
pub struct Hasher(State);

impl Hasher {
    pub fn new(algorithm: HashAlgorithm) -> Self {
        Hasher(match algorithm {
            HashAlgorithm::Blake3 => State::Blake3(Box::default()),
            HashAlgorithm::Sha256 => State::Sha256(sha2::Sha256::new()),
        })
    }

    pub fn update(&mut self, data: &[u8]) {
        match &mut self.0 {
            State::Blake3(h) => {
                h.update(data);
            }
            State::Sha256(h) => h.update(data),
        }
    }

    /// The digest as lowercase hex.
    pub fn finish(self) -> String {
        match self.0 {
            State::Blake3(h) => h.finalize().to_hex().to_string(),
            State::Sha256(h) => to_hex(&h.finalize()),
        }
    }
}

fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut hex = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        hex.push(DIGITS[usize::from(byte >> 4)] as char);
        hex.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    hex
}

const BUFFER_SIZE: usize = 1 << 20;

thread_local! {
    static BUFFER: RefCell<Vec<u8>> = RefCell::new(vec![0; BUFFER_SIZE]);
}

/// Runs `f` with this thread's reusable 1 MiB read buffer. Must not be nested.
pub(crate) fn with_buffer<R>(f: impl FnOnce(&mut [u8]) -> R) -> R {
    BUFFER.with_borrow_mut(|buf| f(buf))
}

/// Opens a file for reading only. Every read of source files goes through here.
pub(crate) fn open_read_only(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_SEQUENTIAL_SCAN: u32 = 0x0800_0000;
        options.custom_flags(FILE_FLAG_SEQUENTIAL_SCAN);
    }
    options.open(path).map_err(|e| Error::io(path, e))
}

/// Reads `file` to the end in chunks, passing each to `sink` and counting it in
/// `progress`. Stops with [`Error::Cancelled`] when the job is cancelled.
pub(crate) fn read_chunks(
    file: &mut File,
    path: &Path,
    progress: &Progress,
    mut sink: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    with_buffer(|buf| loop {
        progress.check()?;
        let n = match file.read(buf) {
            Ok(0) => return Ok(()),
            Ok(n) => n,
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(Error::io(path, e)),
        };
        sink(&buf[..n])?;
        progress.add_bytes(n as u64);
    })
}

/// Hashes a file's contents, opening it read-only.
pub fn hash_file(path: &Path, algorithm: HashAlgorithm, progress: &Progress) -> Result<String> {
    hash_reader(&mut open_read_only(path)?, path, algorithm, progress)
}

pub(crate) fn hash_reader(
    file: &mut File,
    path: &Path,
    algorithm: HashAlgorithm,
    progress: &Progress,
) -> Result<String> {
    let mut hasher = Hasher::new(algorithm);
    read_chunks(file, path, progress, |chunk| {
        hasher.update(chunk);
        Ok(())
    })?;
    Ok(hasher.finish())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_digests() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("abc.txt");
        std::fs::write(&path, b"abc").unwrap();
        let progress = Progress::new();
        assert_eq!(
            hash_file(&path, HashAlgorithm::Sha256, &progress).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hash_file(&path, HashAlgorithm::Blake3, &progress).unwrap(),
            "6437b3ac38465133ffb63b75273a8db548c558465d79db03fd359c6cd5bd9d85"
        );
        assert_eq!(progress.snapshot().bytes_done, 6);
    }

    #[test]
    fn parse_names() {
        assert_eq!(
            "SHA-256".parse::<HashAlgorithm>().unwrap(),
            HashAlgorithm::Sha256
        );
        assert_eq!(
            "b3".parse::<HashAlgorithm>().unwrap(),
            HashAlgorithm::Blake3
        );
        assert!("md5".parse::<HashAlgorithm>().is_err());
    }
}

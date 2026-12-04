//! Atomic blob publication in a trusted local directory.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::str::FromStr;

use sha2::{Digest, Sha256};

const MAX_BLOB_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArtifactId([u8; 32]);

impl fmt::Display for ArtifactId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for byte in self.0 {
            write!(formatter, "{byte:02x}")?;
        }
        Ok(())
    }
}

impl ArtifactId {
    pub(crate) fn from_sha256(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    /// Return the SHA-256 address of these bytes.
    pub fn of(bytes: &[u8]) -> Self {
        Self::from_sha256(Sha256::digest(bytes).into())
    }
}

impl FromStr for ArtifactId {
    type Err = io::Error;

    fn from_str(text: &str) -> io::Result<Self> {
        let invalid = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "artifact ID must be 64 lowercase hexadecimal digits",
            )
        };
        if text.len() != 64
            || !text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
        {
            return Err(invalid());
        }
        let mut bytes = [0; 32];
        for (byte, pair) in bytes.iter_mut().zip((0..64).step_by(2)) {
            *byte = u8::from_str_radix(&text[pair..pair + 2], 16).map_err(|_| invalid())?;
        }
        Ok(Self(bytes))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ArtifactRef {
    pub id: ArtifactId,
    pub byte_len: usize,
}

#[derive(Debug)]
pub struct ArtifactStore {
    root: PathBuf,
}

impl ArtifactStore {
    /// The caller supplies an existing local directory reserved for artifacts.
    pub fn open(root: &Path) -> io::Result<Self> {
        let root = root.canonicalize()?;
        if !root.is_dir() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "artifact root is not a directory",
            ));
        }
        Ok(Self { root })
    }

    pub fn publish(&self, bytes: &[u8]) -> io::Result<ArtifactRef> {
        if bytes.len() > MAX_BLOB_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "artifact exceeds 64 KiB",
            ));
        }
        let id = ArtifactId::of(bytes);
        let target = self.path(id);

        let mut staged = tempfile::NamedTempFile::new_in(&self.root)?;
        staged.write_all(bytes)?;
        staged.as_file().sync_all()?;

        // Install a complete blob with no overwrite, even when publishers race.
        match staged.persist_noclobber(&target) {
            Ok(_) => {}
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                drop(error.file);
                if self.read(id)? != bytes {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "existing artifact differs from the bytes being published",
                    ));
                }
            }
            Err(error) => return Err(error.error),
        }
        File::open(&self.root)?.sync_all()?;
        Ok(ArtifactRef {
            id,
            byte_len: bytes.len(),
        })
    }

    pub fn read(&self, id: ArtifactId) -> io::Result<Vec<u8>> {
        let path = self.path(id);
        let metadata = fs::symlink_metadata(&path)?;
        if !metadata.is_file() || metadata.len() > MAX_BLOB_BYTES as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "artifact path contains an invalid blob",
            ));
        }

        let mut bytes = Vec::new();
        File::open(path)?
            .take(MAX_BLOB_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_BLOB_BYTES || ArtifactId::of(&bytes) != id {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "artifact bytes do not match the address",
            ));
        }
        Ok(bytes)
    }

    fn path(&self, id: ArtifactId) -> PathBuf {
        self.root.join(format!("{id}.blob"))
    }
}

//! Atomic blob publication in a trusted local directory.

use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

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
        let id = ArtifactId(Sha256::digest(bytes).into());
        let target = self.root.join(format!("{id}.blob"));

        let mut staged = tempfile::NamedTempFile::new_in(&self.root)?;
        staged.write_all(bytes)?;
        staged.as_file().sync_all()?;

        // Install a complete blob with no overwrite, even when publishers race.
        match staged.persist_noclobber(&target) {
            Ok(_) => {}
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => {
                drop(error.file);
                verify_existing(&target, bytes)?;
            }
            Err(error) => return Err(error.error),
        }
        File::open(&self.root)?.sync_all()?;
        Ok(ArtifactRef {
            id,
            byte_len: bytes.len(),
        })
    }
}

fn verify_existing(target: &Path, expected: &[u8]) -> io::Result<()> {
    let metadata = fs::symlink_metadata(target)?;
    if !metadata.is_file() || metadata.len() != expected.len() as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "artifact path contains an invalid blob",
        ));
    }
    let mut actual = Vec::new();
    File::open(target)?
        .take(expected.len() as u64 + 1)
        .read_to_end(&mut actual)?;
    if actual != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "artifact bytes do not match the address",
        ));
    }
    Ok(())
}

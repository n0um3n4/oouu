//! Verify the bytes of a reviewed local evaluation candidate.

use std::io::{self, Read};
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::artifact::ArtifactId;

const SMALL_MANIFEST: &str = include_str!("../../../models/catalog/qwen2.5-0.5b-q4-k-m.json");
const REFERENCE_MANIFEST: &str = include_str!("../../../models/catalog/qwen2.5-1.5b-q4-k-m.json");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CpuCandidate {
    Small,
    Reference,
}

impl FromStr for CpuCandidate {
    type Err = &'static str;

    fn from_str(name: &str) -> Result<Self, Self::Err> {
        match name {
            "qwen2.5-0.5b-q4-k-m" => Ok(Self::Small),
            "qwen2.5-1.5b-q4-k-m" => Ok(Self::Reference),
            _ => Err("unknown CPU evaluation candidate"),
        }
    }
}

impl CpuCandidate {
    pub const fn cli_name(self) -> &'static str {
        match self {
            Self::Small => "qwen2.5-0.5b-q4-k-m",
            Self::Reference => "qwen2.5-1.5b-q4-k-m",
        }
    }

    pub fn manifest(self) -> Result<ModelCandidate, serde_json::Error> {
        serde_json::from_str(self.manifest_source())
    }

    pub fn manifest_digest(self) -> ArtifactId {
        ArtifactId::of(self.manifest_source().as_bytes())
    }

    fn manifest_source(self) -> &'static str {
        match self {
            Self::Small => SMALL_MANIFEST,
            Self::Reference => REFERENCE_MANIFEST,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Qualification {
    Candidate,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ModelCandidate {
    schema_version: u32,
    id: String,
    publisher: String,
    revision: String,
    license_id: String,
    qualification: Qualification,
    filename: String,
    url: String,
    size_bytes: u64,
    sha256: String,
}

#[derive(Debug, Serialize)]
pub struct VerifiedCandidate<'catalog> {
    pub candidate: &'catalog ModelCandidate,
    pub verified_size_bytes: u64,
}

pub fn evaluation_candidate() -> Result<ModelCandidate, serde_json::Error> {
    CpuCandidate::Small.manifest()
}

pub fn evaluation_candidates() -> Result<[ModelCandidate; 2], serde_json::Error> {
    Ok([evaluation_candidate()?, CpuCandidate::Reference.manifest()?])
}

impl ModelCandidate {
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn artifact_name(&self) -> String {
        format!("{}.gguf", self.sha256)
    }

    pub const fn size_bytes(&self) -> u64 {
        self.size_bytes
    }

    pub fn verify_bytes(&self, input: impl Read) -> io::Result<VerifiedCandidate<'_>> {
        let expected: ArtifactId = self.sha256.parse()?;
        let readable = self.size_bytes.checked_add(1).ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "model byte length is out of range",
            )
        })?;
        let mut hash = Sha256::new();
        let mut input = input.take(readable);
        let mut buffer = [0; 64 * 1024];
        let mut length = 0;
        loop {
            let count = input.read(&mut buffer)?;
            if count == 0 {
                break;
            }
            hash.update(&buffer[..count]);
            length += count as u64;
        }
        if length != self.size_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "the {} model byte length must be {} bytes",
                    self.id, self.size_bytes
                ),
            ));
        }
        let actual = ArtifactId::from_sha256(hash.finalize().into());
        if actual != expected {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "model SHA-256 differs from the catalog",
            ));
        }
        Ok(VerifiedCandidate {
            candidate: self,
            verified_size_bytes: length,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_exact_size_and_digest_and_bounds_reads() {
        let mut candidate = evaluation_candidate().unwrap();
        candidate.size_bytes = 3;
        candidate.sha256 =
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into();
        assert_eq!(
            candidate
                .verify_bytes(b"abc".as_slice())
                .unwrap()
                .verified_size_bytes,
            3
        );
        for bytes in [b"ab".as_slice(), b"abcd", b"abd"] {
            assert_eq!(
                candidate.verify_bytes(bytes).unwrap_err().kind(),
                io::ErrorKind::InvalidData
            );
        }
        let mut extra = b"abcdef".as_slice();
        assert!(candidate.verify_bytes(&mut extra).is_err());
        assert_eq!(extra, b"ef");

        candidate.size_bytes = u64::MAX;
        assert_eq!(
            candidate
                .verify_bytes(b"abc".as_slice())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
}

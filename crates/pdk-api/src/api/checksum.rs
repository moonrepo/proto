use serde::de::{IntoDeserializer, value};
use serde::{Deserialize, Serialize};
use std::fmt::{self, Debug};
use std::str::FromStr;
use thiserror::Error;

/// Errors that may occur from within a plugin.
#[derive(Error, Debug)]
pub enum ChecksumError {
    #[error("Checksum algorithm is not defined.")]
    MissingAlgorithm,

    #[error("Checksum hash for algorithm {kind} is empty.")]
    MissingHash { kind: ChecksumAlgorithm },

    #[error("Unknown or unsupported checksum algorithm {kind}.")]
    UnsupportedAlgorithm { kind: String },
}

/// Supported checksum algorithms.
// Keep in order from the weakest to the strongest, as this is what `Ord` compares
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[cfg_attr(feature = "schematic", derive(schematic::Schematic))]
#[serde(rename_all = "lowercase")]
pub enum ChecksumAlgorithm {
    Md5,
    Sha1,
    Sha256,
    Sha512,
}

impl ChecksumAlgorithm {
    /// Length of a hash, as a hexadecimal string.
    pub fn hash_len(&self) -> usize {
        match self {
            Self::Md5 => 32,
            Self::Sha1 => 40,
            Self::Sha256 => 64,
            Self::Sha512 => 128,
        }
    }

    /// Whether the value is a hexadecimal string with the length of a hash.
    /// Algorithms may share a length, so it can be valid for multiple.
    pub fn is_valid_hash(&self, value: &str) -> bool {
        value.len() == self.hash_len() && value.bytes().all(|byte| byte.is_ascii_hexdigit())
    }

    /// Whether the algorithm is a hash that is not collision resistant.
    pub fn is_weak(&self) -> bool {
        matches!(self, Self::Md5 | Self::Sha1)
    }

    /// Whether downloads are locked with the algorithm when it's what verified them.
    /// Otherwise they're locked with SHA-256. An older proto fails to load a lockfile with
    /// an algorithm that it doesn't know, so only list one that has been supported for long.
    pub fn locks_downloads(&self) -> bool {
        matches!(self, Self::Sha256 | Self::Sha512)
    }
}

impl fmt::Display for ChecksumAlgorithm {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Writes the name of the variant
        self.serialize(f)
    }
}

impl FromStr for ChecksumAlgorithm {
    type Err = ChecksumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        // Uses the same names as when formatting, so that a checksum that
        // was written to a lockfile can always be read again
        Self::deserialize(value.into_deserializer()).map_err(|_: value::Error| {
            ChecksumError::UnsupportedAlgorithm {
                kind: value.to_owned(),
            }
        })
    }
}

/// Represents a checksum for a specific algorithm.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(into = "String", try_from = "String")]
pub struct Checksum {
    /// Algorithm.
    pub algo: ChecksumAlgorithm,

    /// File hash.
    pub hash: String,
}

impl Checksum {
    pub fn md5(hash: String) -> Self {
        Self {
            algo: ChecksumAlgorithm::Md5,
            hash,
        }
    }

    pub fn sha1(hash: String) -> Self {
        Self {
            algo: ChecksumAlgorithm::Sha1,
            hash,
        }
    }

    pub fn sha256(hash: String) -> Self {
        Self {
            algo: ChecksumAlgorithm::Sha256,
            hash,
        }
    }

    pub fn sha512(hash: String) -> Self {
        Self {
            algo: ChecksumAlgorithm::Sha512,
            hash,
        }
    }
}

impl FromStr for Checksum {
    type Err = ChecksumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        if !value.contains(':') {
            if value.len() == ChecksumAlgorithm::Sha256.hash_len() {
                return Ok(Self::sha256(value.to_owned()));
            } else if value.len() == ChecksumAlgorithm::Sha512.hash_len() {
                return Ok(Self::sha512(value.to_owned()));
            }
        }

        let Some((tag, hash)) = value.split_once(':') else {
            return Err(ChecksumError::MissingAlgorithm);
        };

        let algo = tag.parse()?;

        // Otherwise 2 checksums without a hash would be equal
        if hash.trim().is_empty() {
            return Err(ChecksumError::MissingHash { kind: algo });
        }

        Ok(Self {
            algo,
            hash: hash.to_owned(),
        })
    }
}

impl TryFrom<String> for Checksum {
    type Error = ChecksumError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::from_str(&value)
    }
}

impl fmt::Display for Checksum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.algo, self.hash)
    }
}

#[allow(clippy::from_over_into)]
impl Into<String> for Checksum {
    fn into(self) -> String {
        self.to_string()
    }
}

#[cfg(feature = "schematic")]
impl schematic::Schematic for Checksum {
    fn schema_name() -> Option<String> {
        Some("Checksum".into())
    }

    fn build_schema(mut schema: schematic::SchemaBuilder) -> schematic::Schema {
        schema.string_default()
    }
}

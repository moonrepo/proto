#![allow(unused_assignments)]

use crate::config_error::ProtoConfigError;
use crate::verify::ProtoVerifyError;
use starbase_styles::{Style, Stylize};
use starbase_utils::fs::FsError;
use starbase_utils::toml::TomlError;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Error, Debug, miette::Diagnostic)]
pub enum ProtoLockError {
    #[diagnostic(transparent)]
    #[error(transparent)]
    Config(#[from] Box<ProtoConfigError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Fs(#[from] Box<FsError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Toml(#[from] Box<TomlError>),

    #[diagnostic(code(proto::install::failed_rehash))]
    #[error(
        "Failed to hash {} with the algorithm of its locked checksum, so the download cannot be verified.",
        .path.style(Style::Path),
    )]
    FailedRehash {
        path: PathBuf,
        #[source]
        error: Box<ProtoVerifyError>,
    },

    #[diagnostic(
        code(proto::lock::symlink),
        help = "Replace the symbolic link with a copy of the file it points to."
    )]
    #[error(
        "Unable to write lockfile {}, as it's a symbolic link.",
        .path.style(Style::Path),
    )]
    SymlinkedLockfile { path: PathBuf },

    #[diagnostic(
        code(proto::install::mismatched_checksum),
        help = "Is this install legitimate?"
    )]
    #[error(
        "Checksum mismatch! Received {} but expected {}.",
        .checksum.style(Style::Hash),
        .lockfile_checksum.style(Style::Hash),
    )]
    MismatchedChecksum {
        checksum: String,
        lockfile_checksum: String,
    },

    #[diagnostic(
        code(proto::install::mismatched_checksum),
        help = "Is this install legitimate?"
    )]
    #[error(
        "Checksum mismatch for {}! Received {} but expected {}.",
        .source_url.style(Style::Url),
        .checksum.style(Style::Hash),
        .lockfile_checksum.style(Style::Hash),
    )]
    MismatchedChecksumWithSource {
        checksum: String,
        lockfile_checksum: String,
        source_url: String,
    },

    #[diagnostic(
        code(proto::install::immutable_lockfile),
        help = "Run `proto install` without `--immutable-lockfile` to populate the lockfile, then commit the changes."
    )]
    #[error(
        "Lockfile is immutable, but is missing a record for {} {}. The lockfile is either not enabled or out of date.",
        .tool.style(Style::Id),
        .spec.style(Style::Hash),
    )]
    ImmutableMissingRecord { tool: String, spec: String },

    #[diagnostic(
        code(proto::install::immutable_lockfile),
        help = "Run `proto install` without `--immutable-lockfile` on this platform to record its checksum, then commit the changes."
    )]
    #[error(
        "Lockfile is immutable, but is missing a record for {} {} on {}. Only other platforms have locked this version, so the download cannot be verified.",
        .tool.style(Style::Id),
        .spec.style(Style::Hash),
        .platform,
    )]
    ImmutableMissingPlatformRecord {
        tool: String,
        spec: String,
        platform: String,
    },

    #[diagnostic(
        code(proto::install::immutable_lockfile),
        help = "Run `proto install` without `--immutable-lockfile` on this machine to record the checksum of its build, then commit the changes."
    )]
    #[error(
        "Lockfile is immutable, but is missing a record for {} {} with the {} build on {}. Only other builds of this version have been locked for this platform, so the download cannot be verified.",
        .tool.style(Style::Id),
        .spec.style(Style::Hash),
        .variant.style(Style::Symbol),
        .platform,
    )]
    ImmutableMissingVariantRecord {
        tool: String,
        spec: String,
        platform: String,
        variant: String,
    },

    #[diagnostic(
        code(proto::install::immutable_lockfile),
        help = "Run `proto lock`, or `proto install` without `--immutable-lockfile` on this platform, to record its checksum, then commit the changes."
    )]
    #[error(
        "Lockfile is immutable, but the record for {} {} on {} has no checksum, so the download cannot be verified.",
        .tool.style(Style::Id),
        .spec.style(Style::Hash),
        .platform,
    )]
    ImmutableMissingChecksum {
        tool: String,
        spec: String,
        platform: String,
    },

    #[diagnostic(code(proto::install::mismatched_arch))]
    #[error(
        "System architecture mismatch! Received {} but expected {}.",
        .arch.style(Style::Hash),
        .lockfile_arch.style(Style::Hash),
    )]
    MismatchedArch { arch: String, lockfile_arch: String },

    #[diagnostic(code(proto::install::mismatched_os))]
    #[error(
        "Operating system mismatch! Received {} but expected {}.",
        .os.style(Style::Hash),
        .lockfile_os.style(Style::Hash),
    )]
    MismatchedOs { os: String, lockfile_os: String },

    #[diagnostic(code(proto::install::mismatched_libc))]
    #[error(
        "System libc mismatch! Received {} but expected {}.",
        .libc.style(Style::Hash),
        .lockfile_libc.style(Style::Hash),
    )]
    MismatchedLibc { libc: String, lockfile_libc: String },
}

impl ProtoLockError {
    /// Create a mismatched checksum error, which includes the URL that was
    /// downloaded, if there is one.
    pub(super) fn mismatched_checksum(
        source: Option<&String>,
        checksum: String,
        lockfile_checksum: String,
    ) -> Self {
        match source {
            Some(source) => Self::MismatchedChecksumWithSource {
                checksum,
                lockfile_checksum,
                source_url: source.to_owned(),
            },
            None => Self::MismatchedChecksum {
                checksum,
                lockfile_checksum,
            },
        }
    }
}

impl From<ProtoConfigError> for ProtoLockError {
    fn from(e: ProtoConfigError) -> ProtoLockError {
        ProtoLockError::Config(Box::new(e))
    }
}

impl From<FsError> for ProtoLockError {
    fn from(e: FsError) -> ProtoLockError {
        ProtoLockError::Fs(Box::new(e))
    }
}

impl From<TomlError> for ProtoLockError {
    fn from(e: TomlError) -> ProtoLockError {
        ProtoLockError::Toml(Box::new(e))
    }
}

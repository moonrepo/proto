use super::build_error::ProtoBuildError;
use super::locate_error::ProtoLocateError;
use super::lock_error::ProtoLockError;
use crate::checksum::ProtoChecksumError;
use crate::config_error::ProtoConfigError;
use crate::utils::archive::ProtoArchiveError;
use crate::utils::process::ProtoProcessError;
use starbase_styles::{Style, Stylize, apply_style_tags};
use starbase_utils::fs::FsError;
use starbase_utils::hash::HashError;
use starbase_utils::net::NetError;
use std::path::PathBuf;
use thiserror::Error;
use tokio::task::JoinError;
use warpgate::{WarpgateHttpClientError, WarpgatePluginError};

#[derive(Error, Debug, miette::Diagnostic)]
pub enum ProtoInstallError {
    #[diagnostic(transparent)]
    #[error(transparent)]
    Archive(#[from] Box<ProtoArchiveError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Build(#[from] Box<ProtoBuildError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Checksum(#[from] Box<ProtoChecksumError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Config(#[from] Box<ProtoConfigError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Fs(#[from] Box<FsError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Hash(#[from] Box<HashError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    HttpClient(#[from] Box<WarpgateHttpClientError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Net(#[from] Box<NetError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Locate(#[from] Box<ProtoLocateError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Lock(#[from] Box<ProtoLockError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Plugin(#[from] Box<WarpgatePluginError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Process(#[from] Box<ProtoProcessError>),

    #[diagnostic(code(proto::install::failed))]
    #[error("Failed to install {tool}. {}", apply_style_tags(.error))]
    FailedInstall { tool: String, error: String },

    #[diagnostic(
        code(proto::install::failed),
        help("Verify the archive/build manually and try again.")
    )]
    #[error(
        "Failed to install {tool}. The expected directory or executables do not exist at {}.",
        .dir.style(Style::Path)
    )]
    FailedInstallNoFiles { tool: String, dir: PathBuf },

    #[diagnostic(
        code(proto::install::missing_executable),
        help = "The archive may not contain the {prefix} directory, which the plugin expects to be removed from the unpacked paths."
    )]
    #[error(
        "Failed to install {tool}, as its executable {} does not exist after unpacking.",
        .path.style(Style::Path),
    )]
    MissingExecutableWithPrefix {
        tool: String,
        path: PathBuf,
        prefix: String,
    },

    #[diagnostic(code(proto::install::failed_join))]
    #[error("Failed to verify a tool download in the background.")]
    FailedJoin {
        #[source]
        error: Box<JoinError>,
    },

    #[diagnostic(code(proto::uninstall::failed))]
    #[error("Failed to uninstall {tool}. {}", apply_style_tags(.error))]
    FailedUninstall { tool: String, error: String },

    #[diagnostic(code(proto::install::invalid_checksum))]
    #[error(
        "Checksum has failed for {} ({}), which was verified against {}.",
        .download.style(Style::Path),
        .hash.style(Style::Hash),
        .checksum.style(Style::Path),
    )]
    InvalidChecksum {
        hash: String,
        checksum: PathBuf,
        download: PathBuf,
    },

    #[diagnostic(code(proto::install::invalid_file_name))]
    #[error(
        "Unable to download a file for {tool}, as its name {} doesn't end with a file name.",
        .name.style(Style::File),
    )]
    InvalidFileName { tool: String, name: String },

    #[diagnostic(code(proto::install::prebuilt_unsupported))]
    #[error("Downloading a pre-built is not supported for {tool}. Try building from source by passing {}.", "--build".style(Style::Shell))]
    UnsupportedDownloadPrebuilt { tool: String },

    #[diagnostic(code(proto::install::build_unsupported))]
    #[error("Building from source is not supported for {tool}. Try downloading a pre-built by passing {}.", "--no-build".style(Style::Shell))]
    UnsupportedBuildFromSource { tool: String },

    #[diagnostic(code(proto::offline))]
    #[error("Internet connection required, unable to download, install, or run tools.")]
    RequiredInternetConnection,

    #[diagnostic(
        code(proto::install::insecure_url),
        help = "Use an https:// URL (for example with the url-rewrites setting), or allow insecure URLs with the http.allow-insecure-urls setting."
    )]
    #[error(
        "Unable to download {} for {tool}, as it's an insecure http:// URL, which can be tampered with in transit.",
        .url.style(Style::Url),
    )]
    InsecureUrl { tool: String, url: String },
}

impl From<ProtoArchiveError> for ProtoInstallError {
    fn from(e: ProtoArchiveError) -> ProtoInstallError {
        ProtoInstallError::Archive(Box::new(e))
    }
}

impl From<ProtoBuildError> for ProtoInstallError {
    fn from(e: ProtoBuildError) -> ProtoInstallError {
        ProtoInstallError::Build(Box::new(e))
    }
}

impl From<ProtoChecksumError> for ProtoInstallError {
    fn from(e: ProtoChecksumError) -> ProtoInstallError {
        ProtoInstallError::Checksum(Box::new(e))
    }
}

impl From<WarpgateHttpClientError> for ProtoInstallError {
    fn from(e: WarpgateHttpClientError) -> ProtoInstallError {
        ProtoInstallError::HttpClient(Box::new(e))
    }
}

impl From<ProtoConfigError> for ProtoInstallError {
    fn from(e: ProtoConfigError) -> ProtoInstallError {
        ProtoInstallError::Config(Box::new(e))
    }
}

impl From<FsError> for ProtoInstallError {
    fn from(e: FsError) -> ProtoInstallError {
        ProtoInstallError::Fs(Box::new(e))
    }
}

impl From<HashError> for ProtoInstallError {
    fn from(e: HashError) -> ProtoInstallError {
        ProtoInstallError::Hash(Box::new(e))
    }
}

impl From<ProtoLocateError> for ProtoInstallError {
    fn from(e: ProtoLocateError) -> ProtoInstallError {
        ProtoInstallError::Locate(Box::new(e))
    }
}

impl From<ProtoLockError> for ProtoInstallError {
    fn from(e: ProtoLockError) -> ProtoInstallError {
        ProtoInstallError::Lock(Box::new(e))
    }
}

impl From<NetError> for ProtoInstallError {
    fn from(e: NetError) -> ProtoInstallError {
        ProtoInstallError::Net(Box::new(e))
    }
}

impl From<WarpgatePluginError> for ProtoInstallError {
    fn from(e: WarpgatePluginError) -> ProtoInstallError {
        ProtoInstallError::Plugin(Box::new(e))
    }
}

impl From<ProtoProcessError> for ProtoInstallError {
    fn from(e: ProtoProcessError) -> ProtoInstallError {
        ProtoInstallError::Process(Box::new(e))
    }
}

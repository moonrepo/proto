use crate::config_error::ProtoConfigError;
use thiserror::Error;
use warpgate::WarpgateHttpClientError;

#[derive(Error, Debug, miette::Diagnostic)]
pub enum ProtoEnvError {
    #[diagnostic(transparent)]
    #[error(transparent)]
    Config(#[from] Box<ProtoConfigError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    HttpClient(#[from] Box<WarpgateHttpClientError>),

    #[diagnostic(code(proto::env::home_dir))]
    #[error("Unable to determine your home directory.")]
    MissingHomeDir,

    #[diagnostic(code(proto::env::working_dir))]
    #[error("Unable to determine current working directory!")]
    MissingWorkingDir,
}

impl From<ProtoConfigError> for ProtoEnvError {
    fn from(e: ProtoConfigError) -> ProtoEnvError {
        ProtoEnvError::Config(Box::new(e))
    }
}

impl From<WarpgateHttpClientError> for ProtoEnvError {
    fn from(e: WarpgateHttpClientError) -> ProtoEnvError {
        ProtoEnvError::HttpClient(Box::new(e))
    }
}

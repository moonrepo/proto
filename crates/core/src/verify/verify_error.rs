use proto_pdk_api::{ChecksumAlgorithm, VerifierError};
use starbase_styles::{Style, Stylize};
use starbase_utils::fs::FsError;
use std::io;
use thiserror::Error;

#[derive(Error, Debug, miette::Diagnostic)]
pub enum ProtoVerifyError {
    #[diagnostic(transparent)]
    #[error(transparent)]
    Fs(#[from] Box<FsError>),

    #[diagnostic(code(proto::verify::io))]
    #[error("Failed to read a file while verifying.")]
    Io {
        #[source]
        error: Box<io::Error>,
    },

    #[diagnostic(code(proto::verify::invalid_material))]
    #[error("Invalid {kind} {material}: {}.", sanitize(.reason))]
    InvalidMaterial {
        /// Type of verifier.
        kind: &'static str,
        /// What is invalid, either a public key or signature.
        material: &'static str,
        /// Must not include the public key.
        reason: String,
    },

    #[diagnostic(
        code(proto::verify::invalid_verifier),
        help = "This setting must be fixed in the plugin."
    )]
    #[error("Invalid verifier configuration.")]
    InvalidVerifier {
        #[source]
        error: Box<VerifierError>,
    },

    #[diagnostic(
        code(proto::verify::mismatched_file_name),
        help = "Is this download legitimate? If so, the plugin can set `file_name` or `ignore_file_name` for the verifier."
    )]
    #[error(
        "File name mismatch! The trusted comment of the signature is for {} but expected {}.",
        sanitize(.actual).style(Style::File),
        sanitize(.expected).style(Style::File),
    )]
    MismatchedFileName { actual: String, expected: String },

    #[diagnostic(
        code(proto::verify::mismatched_hash),
        help = "Is this download legitimate?"
    )]
    #[error(
        "Checksum mismatch for {}! Received {} but expected {}.",
        .file.style(Style::File),
        .actual.style(Style::Hash),
        .expected.style(Style::Hash),
    )]
    MismatchedHash {
        actual: String,
        expected: String,
        file: String,
    },

    #[diagnostic(
        code(proto::verify::missing_entry),
        help = "The plugin can set `file_name` for the verifier if the file is listed with another name."
    )]
    #[error(
        "Checksum file {} does not list a{} hash for {}.",
        .checksum_file.style(Style::File),
        .algorithm.map(|algo| format!(" {}", get_algorithm_name(algo))).unwrap_or_default(),
        .file.style(Style::File),
    )]
    MissingEntry {
        /// Only set when a specific algorithm was looked for.
        algorithm: Option<ChecksumAlgorithm>,
        checksum_file: String,
        file: String,
    },

    #[diagnostic(
        code(proto::verify::no_matching_key),
        help = "Is this download legitimate? Either the file has changed since it was signed, or it was signed with a key that the plugin does not list."
    )]
    #[error(
        "The {kind} signature of {} does not match any of the public keys.",
        .file.style(Style::File),
    )]
    NoMatchingKey { file: String, kind: &'static str },

    #[diagnostic(code(proto::verify::rejected_by_policy))]
    #[error(
        "The {kind} signature of {} was rejected, as {}.{}",
        .file.style(Style::File),
        sanitize(.policy),
        .option.map(|option| format!(
            " This can be relaxed with the {} option.",
            option.style(Style::Property)
        )).unwrap_or_default(),
    )]
    RejectedByPolicy {
        file: String,
        kind: &'static str,
        /// The verifier option that relaxes the policy, if there is one.
        option: Option<&'static str>,
        /// Why it was rejected, like "the key has been revoked".
        policy: String,
    },

    #[diagnostic(
        code(proto::verify::unknown_algorithm),
        help = "The plugin must set `algorithm` to md5, sha1, sha256, or sha512."
    )]
    #[error(
        "Unknown checksum algorithm. Unable to derive from {}.",
        .value.style(Style::Symbol),
    )]
    UnknownAlgorithm { value: String },

    #[diagnostic(code(proto::verify::unresolved))]
    #[error("Unable to verify {}, as {reason}.", .file.style(Style::File))]
    Unresolved {
        file: String,
        /// What is missing, like "there are no verifiers".
        reason: &'static str,
    },
}

impl ProtoVerifyError {
    /// For an algorithm that is not a hash.
    pub(super) fn unknown_algorithm(algorithm: ChecksumAlgorithm) -> Self {
        Self::UnknownAlgorithm {
            value: get_algorithm_name(algorithm),
        }
    }
}

impl From<FsError> for ProtoVerifyError {
    fn from(error: FsError) -> ProtoVerifyError {
        ProtoVerifyError::Fs(Box::new(error))
    }
}

impl From<io::Error> for ProtoVerifyError {
    fn from(error: io::Error) -> ProtoVerifyError {
        ProtoVerifyError::Io {
            error: Box::new(error),
        }
    }
}

impl From<VerifierError> for ProtoVerifyError {
    fn from(error: VerifierError) -> ProtoVerifyError {
        ProtoVerifyError::InvalidVerifier {
            error: Box::new(error),
        }
    }
}

// The variants are named after the algorithms
fn get_algorithm_name(algorithm: ChecksumAlgorithm) -> String {
    format!("{algorithm:?}").to_lowercase()
}

/// Trusted comments and key user IDs are written by third parties, so remove
/// control characters, as they can manipulate the terminal.
fn sanitize(value: &str) -> String {
    value.chars().filter(|ch| !ch.is_control()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn strips_control_characters() {
        let value = "a\u{1b}[31mb\r\nc\u{7}\u{9b}d".to_owned();

        for error in [
            ProtoVerifyError::MismatchedFileName {
                actual: value.clone(),
                expected: "tool".into(),
            },
            ProtoVerifyError::RejectedByPolicy {
                file: "tool".into(),
                kind: "gpg",
                option: None,
                policy: value.clone(),
            },
            ProtoVerifyError::InvalidMaterial {
                kind: "gpg",
                material: "public key",
                reason: value.clone(),
            },
        ] {
            let message = error.to_string();

            assert!(message.contains("a[31mbcd"), "{message:?}");
        }
    }

    #[test]
    fn keeps_verifier_error_as_source() {
        let error = ProtoVerifyError::from(VerifierError::VerifyWhenNested);

        assert_eq!(
            error.source().unwrap().to_string(),
            VerifierError::VerifyWhenNested.to_string()
        );
    }

    #[test]
    fn names_algorithm_and_option_when_set() {
        let missing = |algorithm| {
            ProtoVerifyError::MissingEntry {
                algorithm,
                checksum_file: "sums".into(),
                file: "tool".into(),
            }
            .to_string()
        };

        assert!(missing(Some(ChecksumAlgorithm::Sha256)).contains("does not list a sha256 hash"));
        assert!(missing(None).contains("does not list a hash"));

        let rejected = |option| {
            ProtoVerifyError::RejectedByPolicy {
                file: "tool".into(),
                kind: "gpg",
                option,
                policy: "the key has been revoked".into(),
            }
            .to_string()
        };

        assert!(rejected(Some("allow_revoked")).contains("allow_revoked"));
        assert!(!rejected(None).contains("option"));
    }
}

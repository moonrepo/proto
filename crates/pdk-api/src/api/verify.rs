use super::checksum::{Checksum, ChecksumAlgorithm};
use super::{is_default, is_false};
use thiserror::Error;
use warpgate_api::{api_enum, api_struct, api_unit_enum};

/// Errors that may occur when a verifier is configured incorrectly.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum VerifierError {
    #[error("The {kind} verifier requires `{inline_field}` or `url`, but neither is set.")]
    MissingSource {
        kind: &'static str,
        inline_field: &'static str,
    },

    #[error("The {kind} verifier accepts `{inline_field}` or `url`, but both are set.")]
    ConflictingSources {
        kind: &'static str,
        inline_field: &'static str,
    },

    #[error("The {kind} verifier requires at least one key in `public_keys`.")]
    MissingPublicKeys { kind: &'static str },

    #[error(
        "The checksum verifier does not support `verify` with an inline `hash`, as there is no checksum file to verify."
    )]
    VerifyWithInlineHash,

    #[error(
        "The checksum verifier does not support `verify` when it is nested within another checksum verifier."
    )]
    VerifyWhenNested,

    #[error("The gpg verifier does not support `{field}` when `format` is cleartext.")]
    CleartextWithSource { field: &'static str },

    #[error(
        "The gpg verifier only supports the cleartext `format` when nested within the `verify` of a checksum verifier."
    )]
    CleartextNotNested,

    #[error(
        "The checksum verifier supports at most one gpg verifier with a cleartext `format` in `verify`."
    )]
    MultipleCleartext,
}

api_struct!(
    /// Verifies a file by comparing its hash.
    #[serde(default, deny_unknown_fields)]
    pub struct ChecksumVerifier {
        /// Algorithm of the hash. If not provided, will attempt to detect it.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub algorithm: Option<ChecksumAlgorithm>,

        /// File name to look up within the checksum file. Defaults to the name
        /// of the file being verified.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub file_name: Option<String>,

        /// The expected hash, as a hexadecimal string. Cannot be used with `url`.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub hash: Option<String>,

        /// File name to save the checksum file as. If not provided,
        /// will attempt to extract it from the URL.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,

        /// A secure URL to download the checksum file. Cannot be used with `hash`.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub url: Option<String>,

        /// Verifiers for the checksum file itself, all of which must pass.
        #[cfg_attr(feature = "schematic", schema(nested))]
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub verify: Vec<Verifier>,
    }
);

impl ChecksumVerifier {
    /// Create a verifier that uses a checksum file from the provided URL.
    pub fn from_url(url: impl Into<String>) -> Self {
        Self {
            url: Some(url.into()),
            ..Default::default()
        }
    }

    /// Verify the checksum file itself with the provided verifier.
    /// Can be called multiple times, and every verifier must pass.
    pub fn signed_by(mut self, verifier: Verifier) -> Self {
        self.verify.push(verifier);
        self
    }
}

api_struct!(
    /// Verifies a file with a Minisign signature.
    #[serde(default, deny_unknown_fields)]
    pub struct MinisignVerifier {
        /// Accept legacy signatures, which are not pre-hashed.
        #[serde(skip_serializing_if = "is_false")]
        pub allow_legacy: bool,

        /// File name expected in the `file:` field of the trusted comment.
        /// Defaults to the name of the file being verified.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub file_name: Option<String>,

        /// Do not check the `file:` field of the trusted comment.
        #[serde(skip_serializing_if = "is_false")]
        pub ignore_file_name: bool,

        /// File name to save the signature file as. If not provided,
        /// will attempt to extract it from the URL.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,

        /// Accepted public keys, either as a base64 string,
        /// or the contents of a `.pub` file.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub public_keys: Vec<String>,

        /// Contents of the signature file. Cannot be used with `url`.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub signature: Option<String>,

        /// A secure URL to download the signature file. Cannot be used with `signature`.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub url: Option<String>,
    }
);

api_unit_enum!(
    /// How the expiration of a GPG key is handled.
    pub enum GpgExpiry {
        /// Do not check for expiration.
        #[default]
        Ignore,

        /// The key must not have expired when the signature was created.
        WhenSigned,

        /// The key and signature must not have expired at the current time.
        Now,
    }
);

api_unit_enum!(
    /// The format of a GPG signature.
    pub enum GpgSignatureFormat {
        /// The signature is separate from the file being verified.
        #[default]
        Detached,

        /// The file being verified is a cleartext-signed message,
        /// and contains its own signature.
        Cleartext,
    }
);

api_struct!(
    /// Verifies a file with a GPG signature.
    #[serde(default, deny_unknown_fields)]
    pub struct GpgVerifier {
        /// Accept keys that have been revoked.
        #[serde(skip_serializing_if = "is_false")]
        pub allow_revoked: bool,

        /// Accept signatures that use a weak digest: MD5, SHA-1, or RIPEMD-160.
        #[serde(skip_serializing_if = "is_false")]
        pub allow_weak_digests: bool,

        /// How to handle expired keys and signatures.
        #[serde(skip_serializing_if = "is_default")]
        pub expiry: GpgExpiry,

        /// Fingerprints of accepted signers. If empty, accepts any key in `public_keys`.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub fingerprints: Vec<String>,

        /// Format of the signature.
        #[serde(skip_serializing_if = "is_default")]
        pub format: GpgSignatureFormat,

        /// File name to save the signature file as. If not provided,
        /// will attempt to extract it from the URL.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,

        /// Accepted public keys, as armored strings. Each may contain many certificates.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub public_keys: Vec<String>,

        /// Contents of the armored signature. Cannot be used with `url`,
        /// or the cleartext format.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub signature: Option<String>,

        /// A secure URL to download the signature file. Cannot be used with `signature`,
        /// or the cleartext format.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub url: Option<String>,
    }
);

api_enum!(
    /// A method for verifying a downloaded file.
    #[serde(tag = "type", rename_all = "kebab-case")]
    pub enum Verifier {
        /// Compare against a hash.
        #[cfg_attr(feature = "schematic", schema(nested))]
        Checksum(ChecksumVerifier),

        /// Verify a GPG signature.
        #[cfg_attr(feature = "schematic", schema(nested))]
        Gpg(GpgVerifier),

        /// Verify a Minisign signature.
        #[cfg_attr(feature = "schematic", schema(nested))]
        Minisign(MinisignVerifier),
    }
);

/// A file, or inline value, that a verifier requires.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VerifierSource<'a> {
    /// Stable identifier for what the file is used for.
    pub role: &'static str,

    /// The URL to download the file from.
    pub url: Option<&'a str>,

    /// File name to save the file as.
    pub name: Option<&'a str>,

    /// Contents of the file, when provided inline instead of a URL.
    pub inline: Option<&'a str>,
}

impl Verifier {
    /// Compare against an inline checksum.
    pub fn checksum(checksum: Checksum) -> Self {
        Self::Checksum(ChecksumVerifier {
            algorithm: Some(checksum.algo),
            hash: Some(checksum.hash),
            ..Default::default()
        })
    }

    /// Compare against a checksum file from the provided URL.
    pub fn checksum_url(url: impl Into<String>) -> Self {
        Self::Checksum(ChecksumVerifier::from_url(url))
    }

    /// Verify a detached GPG signature from the provided URL,
    /// with an armored public key.
    pub fn gpg(url: impl Into<String>, public_key: impl Into<String>) -> Self {
        Self::Gpg(GpgVerifier {
            public_keys: vec![public_key.into()],
            url: Some(url.into()),
            ..Default::default()
        })
    }

    /// Verify a Minisign signature from the provided URL, with a public key.
    pub fn minisign(url: impl Into<String>, public_key: impl Into<String>) -> Self {
        Self::Minisign(MinisignVerifier {
            public_keys: vec![public_key.into()],
            url: Some(url.into()),
            ..Default::default()
        })
    }

    /// Return the verifiers for the file that this verifier requires.
    pub fn nested(&self) -> &[Verifier] {
        match self {
            Self::Checksum(options) => &options.verify,
            Self::Gpg(_) | Self::Minisign(_) => &[],
        }
    }

    /// Return the files and inline values that this verifier requires.
    /// Does not include those of nested verifiers.
    pub fn sources(&self) -> Vec<VerifierSource<'_>> {
        match self {
            Self::Checksum(options) => match &options.url {
                Some(url) => vec![VerifierSource {
                    role: "checksum",
                    url: Some(url),
                    name: options.name.as_deref(),
                    inline: None,
                }],
                None => vec![],
            },
            Self::Gpg(options) => match options.format {
                GpgSignatureFormat::Detached => vec![VerifierSource {
                    role: "signature",
                    url: options.url.as_deref(),
                    name: options.name.as_deref(),
                    inline: options.signature.as_deref(),
                }],
                // The file being verified contains its own signature
                GpgSignatureFormat::Cleartext => vec![],
            },
            Self::Minisign(options) => vec![VerifierSource {
                role: "signature",
                url: options.url.as_deref(),
                name: options.name.as_deref(),
                inline: options.signature.as_deref(),
            }],
        }
    }

    /// Validate the options of this verifier. Nested verifiers are not validated,
    /// so call this on each of them with `nested` set to true.
    pub fn validate(&self, nested: bool) -> Result<(), VerifierError> {
        match self {
            Self::Checksum(options) => {
                validate_source("checksum", "hash", &options.hash, &options.url)?;

                if !options.verify.is_empty() {
                    if options.hash.is_some() {
                        return Err(VerifierError::VerifyWithInlineHash);
                    }

                    if nested {
                        return Err(VerifierError::VerifyWhenNested);
                    }
                }

                // Cleartext verifiers are only valid in this list, so this is
                // the only place that needs to count them
                if options
                    .verify
                    .iter()
                    .filter(|verifier| verifier.is_cleartext())
                    .count()
                    > 1
                {
                    return Err(VerifierError::MultipleCleartext);
                }

                Ok(())
            }
            Self::Gpg(options) => {
                match options.format {
                    GpgSignatureFormat::Detached => {
                        validate_source("gpg", "signature", &options.signature, &options.url)?;
                    }
                    GpgSignatureFormat::Cleartext => {
                        if !nested {
                            return Err(VerifierError::CleartextNotNested);
                        }

                        for (field, value) in [
                            ("url", &options.url),
                            ("name", &options.name),
                            ("signature", &options.signature),
                        ] {
                            if value.is_some() {
                                return Err(VerifierError::CleartextWithSource { field });
                            }
                        }
                    }
                }

                validate_public_keys("gpg", &options.public_keys)
            }
            Self::Minisign(options) => {
                validate_source("minisign", "signature", &options.signature, &options.url)?;
                validate_public_keys("minisign", &options.public_keys)
            }
        }
    }

    fn is_cleartext(&self) -> bool {
        matches!(self, Self::Gpg(options) if options.format == GpgSignatureFormat::Cleartext)
    }
}

fn validate_source(
    kind: &'static str,
    inline_field: &'static str,
    inline: &Option<String>,
    url: &Option<String>,
) -> Result<(), VerifierError> {
    match (inline, url) {
        (None, None) => Err(VerifierError::MissingSource { kind, inline_field }),
        (Some(_), Some(_)) => Err(VerifierError::ConflictingSources { kind, inline_field }),
        _ => Ok(()),
    }
}

fn validate_public_keys(kind: &'static str, keys: &[String]) -> Result<(), VerifierError> {
    if keys.is_empty() {
        return Err(VerifierError::MissingPublicKeys { kind });
    }

    Ok(())
}

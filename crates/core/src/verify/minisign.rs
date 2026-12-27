use super::verify_error::ProtoVerifyError;
use super::{Material, Subject, VerifierOutcome, get_material};
use minisign_verify::{Error, PublicKey, Signature};
use proto_pdk_api::MinisignVerifier;
use starbase_utils::hash::{
    base64::native::{Engine, prelude::BASE64_STANDARD},
    hex,
};
use std::io::{ErrorKind, Read};

const KIND: &str = "minisign";

struct Key {
    id: String,
    public_key: PublicKey,
}

/// Parse a base64 string, or the contents of a `.pub` file,
/// which has a comment before the base64 string.
fn parse_public_key(contents: &str) -> Result<Key, ProtoVerifyError> {
    let handle_error = |reason: String| ProtoVerifyError::InvalidMaterial {
        kind: KIND,
        material: "public key",
        reason,
    };

    let value = contents
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .ok_or_else(|| handle_error("the key is empty".into()))?;

    let public_key =
        PublicKey::from_base64(value).map_err(|error| handle_error(error.to_string()))?;

    // The ID isn't exposed by the crate. It comes after the 2 byte algorithm,
    // and is displayed as a little-endian number.
    let mut id = BASE64_STANDARD
        .decode(value)
        .ok()
        .and_then(|bytes| bytes.get(2..10).map(|id| id.to_vec()))
        .ok_or_else(|| handle_error("the key does not have an ID".into()))?;

    id.reverse();

    Ok(Key {
        id: hex::encode_upper(id),
        public_key,
    })
}

fn parse_signature(contents: &[u8]) -> Result<Signature, ProtoVerifyError> {
    let handle_error = |reason: String| ProtoVerifyError::InvalidMaterial {
        kind: KIND,
        material: "signature",
        reason,
    };

    Signature::decode(
        std::str::from_utf8(contents).map_err(|error| handle_error(error.to_string()))?,
    )
    .map_err(|error| handle_error(error.to_string()))
}

/// Returns false if the signature was not created by the key.
fn verify_signature(
    subject: &Subject,
    options: &MinisignVerifier,
    public_key: &PublicKey,
    signature: &Signature,
) -> Result<bool, ProtoVerifyError> {
    let result = match public_key.verify_stream(signature) {
        Ok(mut verifier) => {
            let mut reader = subject.reader()?;
            let mut buffer = vec![0u8; 64 * 1024];

            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(size) => verifier.update(&buffer[..size]),
                    Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                    Err(error) => return Err(error.into()),
                };
            }

            verifier.finalize()
        }
        // Legacy signatures are over the contents and not a hash, so can't be streamed
        Err(Error::UnsupportedLegacyMode) => {
            if !options.allow_legacy {
                return Err(ProtoVerifyError::RejectedByPolicy {
                    file: subject.name.clone(),
                    kind: KIND,
                    option: Some("allow_legacy"),
                    policy: "it is a legacy signature that is not pre-hashed".into(),
                });
            }

            public_key.verify(&subject.bytes()?, signature, true)
        }
        Err(error) => Err(error),
    };

    match result {
        Ok(()) => Ok(true),
        // Created by another key
        Err(Error::UnexpectedKeyId | Error::UnexpectedAlgorithm) => Ok(false),
        // Created by this key, but for other contents
        Err(Error::InvalidSignature) => Err(ProtoVerifyError::NoMatchingKey {
            file: subject.name.clone(),
            kind: KIND,
        }),
        Err(error) => Err(ProtoVerifyError::InvalidMaterial {
            kind: KIND,
            material: "signature",
            reason: error.to_string(),
        }),
    }
}

/// The trusted comment has tab separated fields, one of which is the file that was signed.
/// This stops a signature of another file, like an older version, from being used.
fn verify_file_name(trusted_comment: &str, expected: &str) -> Result<(), ProtoVerifyError> {
    for actual in trusted_comment
        .split('\t')
        .filter_map(|field| field.strip_prefix("file:"))
    {
        if actual != expected {
            return Err(ProtoVerifyError::MismatchedFileName {
                actual: actual.to_owned(),
                expected: expected.to_owned(),
            });
        }
    }

    Ok(())
}

/// Verify that the signature was created for the subject by one of the public keys.
pub(super) fn verify_minisign(
    subject: &Subject,
    options: &MinisignVerifier,
    materials: &[Material],
) -> Result<VerifierOutcome, ProtoVerifyError> {
    let keys = options
        .public_keys
        .iter()
        .map(|key| parse_public_key(key))
        .collect::<Result<Vec<_>, _>>()?;
    let signature = parse_signature(&get_material(subject, materials)?.bytes)?;

    for key in keys {
        if !verify_signature(subject, options, &key.public_key, &signature)? {
            continue;
        }

        // The comment can only be trusted now that the signature has been verified
        if !options.ignore_file_name {
            verify_file_name(
                signature.trusted_comment(),
                options.file_name.as_deref().unwrap_or(&subject.name),
            )?;
        }

        return Ok(VerifierOutcome {
            signers: vec![key.id],
            ..Default::default()
        });
    }

    Err(ProtoVerifyError::NoMatchingKey {
        file: subject.name.clone(),
        kind: KIND,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{ResolvedVerifier, SubjectData, Verified, verify_subject};
    use super::*;
    use proto_pdk_api::Verifier;
    use starbase_sandbox::create_empty_sandbox;
    use std::fs;

    // From the tests of the `minisign-verify` crate, signed for a file
    // named "test", which contains "test"
    pub const MINISIGN_KEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    pub const MINISIGN_SIGNATURE: &str = "untrusted comment: signature from minisign secret key
RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=
trusted comment: timestamp:1556193335\tfile:test
y/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==";
    const LEGACY_SIGNATURE: &str = "untrusted comment: signature from minisign secret key
RWQf6LRCGA9i59SLOFxz6NxvASXDJeRtuZykwQepbDEGt87ig1BNpWaVWuNrm73YiIiJbq71Wi+dP9eKL8OC351vwIasSSbXxwA=
trusted comment: timestamp:1555779966\tfile:test
QtKMXWyYcwdpZAlPF7tE2ENJkRd1ujvKjlj1m9RtHTBnZPa5WKU5uWRs5GoP5M/VqE81QFuMKI5k/SfNQUaOAA==";
    const KEY_ID: &str = "E7620F1842B4E81F";

    const V2_KEY: &str = "U0wBI0VniavN7yAhIiMkJSYnKCkqKywtLi+ZDOYph5KxKIRqjko6aJVM";
    const V2_SIGNATURE: &str = include_str!("../../tests/__fixtures__/minisign/test.minisig2");
    const V2_KEY_ID: &str = "EFCDAB8967452301";

    fn encode_key(algorithm: &[u8; 2], id: [u8; 8], key: [u8; 32]) -> String {
        BASE64_STANDARD.encode([algorithm.as_slice(), &id, &key].concat())
    }

    /// A valid key with another ID.
    fn other_key() -> String {
        encode_key(b"Ed", [1; 8], [2; 32])
    }

    fn with_keys<T: Into<String>>(keys: impl IntoIterator<Item = T>) -> MinisignVerifier {
        MinisignVerifier {
            public_keys: keys.into_iter().map(Into::into).collect(),
            ..Default::default()
        }
    }

    fn verify_file(
        subject: Subject,
        signature: &str,
        mut options: MinisignVerifier,
    ) -> Result<Verified, ProtoVerifyError> {
        options.signature = Some(signature.into());

        verify_subject(
            subject,
            &[ResolvedVerifier {
                verifier: Verifier::Minisign(options),
                materials: vec![Material {
                    role: "signature",
                    name: "test.minisig".into(),
                    bytes: signature.into(),
                }],
                nested: vec![],
            }],
        )
    }

    fn verify(
        contents: &str,
        signature: &str,
        options: MinisignVerifier,
    ) -> Result<Vec<String>, ProtoVerifyError> {
        verify_file(
            Subject::new("test", SubjectData::Bytes(contents.into())),
            signature,
            options,
        )
        .map(|result| result.signers)
    }

    #[test]
    fn verifies_signature() {
        assert_eq!(
            verify("test", MINISIGN_SIGNATURE, with_keys([MINISIGN_KEY])).unwrap(),
            [KEY_ID]
        );
    }

    #[test]
    fn verifies_minisign_2_signature() {
        assert_eq!(
            verify("test", V2_SIGNATURE, with_keys([V2_KEY])).unwrap(),
            [V2_KEY_ID]
        );
        assert!(matches!(
            verify("Test", V2_SIGNATURE, with_keys([V2_KEY])),
            Err(ProtoVerifyError::NoMatchingKey { .. })
        ));
    }

    #[test]
    fn verifies_file() {
        let sandbox = create_empty_sandbox();
        let path = sandbox.path().join("saved");

        for (contents, verified) in [("test", true), ("tampered", false)] {
            fs::write(&path, contents).unwrap();

            for (signature, allow_legacy) in [(MINISIGN_SIGNATURE, false), (LEGACY_SIGNATURE, true)]
            {
                assert_eq!(
                    verify_file(
                        Subject::new("test", SubjectData::File(path.clone())),
                        signature,
                        MinisignVerifier {
                            allow_legacy,
                            ..with_keys([MINISIGN_KEY])
                        },
                    )
                    .is_ok(),
                    verified
                );
            }
        }
    }

    #[test]
    fn supports_contents_of_public_key_file() {
        for key in [
            format!("untrusted comment: minisign public key {KEY_ID}\n{MINISIGN_KEY}\n"),
            format!("untrusted comment: minisign public key {KEY_ID}\r\n{MINISIGN_KEY}\r\n\r\n"),
            format!("\n  {MINISIGN_KEY}  \n"),
        ] {
            assert_eq!(
                verify("test", MINISIGN_SIGNATURE, with_keys([key])).unwrap(),
                [KEY_ID]
            );
        }
    }

    #[test]
    fn rejects_tampered_contents() {
        for contents in ["", "Test", "test\n"] {
            assert!(matches!(
                verify(contents, MINISIGN_SIGNATURE, with_keys([MINISIGN_KEY])),
                Err(ProtoVerifyError::NoMatchingKey { .. })
            ));
        }
    }

    #[test]
    fn rejects_tampered_trusted_comment() {
        for (signature, key) in [(MINISIGN_SIGNATURE, MINISIGN_KEY), (V2_SIGNATURE, V2_KEY)] {
            for options in [
                with_keys([key]),
                MinisignVerifier {
                    file_name: Some("other".into()),
                    ..with_keys([key])
                },
                MinisignVerifier {
                    ignore_file_name: true,
                    ..with_keys([key])
                },
            ] {
                assert!(matches!(
                    verify(
                        "test",
                        &signature.replace("file:test", "file:other"),
                        options
                    ),
                    Err(ProtoVerifyError::NoMatchingKey { .. })
                ));
            }
        }
    }

    #[test]
    fn rejects_other_keys() {
        // Another ID, and the same ID with other key material
        let same_id = encode_key(
            b"Ed",
            [0x1f, 0xe8, 0xb4, 0x42, 0x18, 0x0f, 0x62, 0xe7],
            [2; 32],
        );

        for key in [other_key(), same_id, V2_KEY.into()] {
            assert!(matches!(
                verify("test", MINISIGN_SIGNATURE, with_keys([key])),
                Err(ProtoVerifyError::NoMatchingKey { .. })
            ));
        }
    }

    #[test]
    fn verifies_with_any_of_many_keys() {
        assert_eq!(
            verify(
                "test",
                MINISIGN_SIGNATURE,
                with_keys([&other_key(), MINISIGN_KEY])
            )
            .unwrap(),
            [KEY_ID]
        );

        // With a key of the other algorithm listed first
        assert_eq!(
            verify(
                "test",
                MINISIGN_SIGNATURE,
                with_keys([V2_KEY, MINISIGN_KEY])
            )
            .unwrap(),
            [KEY_ID]
        );
        assert_eq!(
            verify("test", V2_SIGNATURE, with_keys([MINISIGN_KEY, V2_KEY])).unwrap(),
            [V2_KEY_ID]
        );
    }

    #[test]
    fn only_verifies_legacy_signature_when_allowed() {
        assert!(matches!(
            verify("test", LEGACY_SIGNATURE, with_keys([MINISIGN_KEY])),
            Err(ProtoVerifyError::RejectedByPolicy {
                option: Some("allow_legacy"),
                ..
            })
        ));

        let options = MinisignVerifier {
            allow_legacy: true,
            ..with_keys([other_key().as_str(), MINISIGN_KEY])
        };

        assert_eq!(
            verify("test", LEGACY_SIGNATURE, options.clone()).unwrap(),
            [KEY_ID]
        );
        assert!(matches!(
            verify("Test", LEGACY_SIGNATURE, options.clone()),
            Err(ProtoVerifyError::NoMatchingKey { .. })
        ));

        // Other signatures are still supported
        verify("test", MINISIGN_SIGNATURE, options).unwrap();
    }

    #[test]
    fn verifies_file_name_in_trusted_comment() {
        let verify_name = |name: &str, options: MinisignVerifier| {
            verify_file(
                Subject::new(name, SubjectData::Bytes("test".into())),
                MINISIGN_SIGNATURE,
                options,
            )
        };

        match verify_name("saved", with_keys([MINISIGN_KEY])).unwrap_err() {
            ProtoVerifyError::MismatchedFileName { actual, expected } => {
                assert_eq!(actual, "test");
                assert_eq!(expected, "saved");
            }
            error => panic!("{error:?}"),
        };

        verify_name(
            "saved",
            MinisignVerifier {
                ignore_file_name: true,
                ..with_keys([MINISIGN_KEY])
            },
        )
        .unwrap();

        verify_name(
            "saved",
            MinisignVerifier {
                file_name: Some("test".into()),
                ..with_keys([MINISIGN_KEY])
            },
        )
        .unwrap();

        // The configured name is used instead of the subject's
        assert!(matches!(
            verify_name(
                "test",
                MinisignVerifier {
                    file_name: Some("other".into()),
                    ..with_keys([MINISIGN_KEY])
                },
            ),
            Err(ProtoVerifyError::MismatchedFileName { .. })
        ));
    }

    #[test]
    fn only_compares_file_field_of_trusted_comment() {
        for comment in [
            "",
            "timestamp:1",
            "timestamp:1\tprehashed",
            "timestamp:1\tfile:my tool\tprehashed",
            "file:my tool",
        ] {
            verify_file_name(comment, "my tool").unwrap();
        }

        for comment in [
            "file:",
            "file:my",
            "file:my tool ",
            "file:dir/my tool",
            "file:my tool\tfile:other",
            "file:other\tfile:my tool",
        ] {
            assert!(verify_file_name(comment, "my tool").is_err(), "{comment}");
        }
    }

    #[test]
    fn errors_for_invalid_key_without_including_it() {
        for key in [
            "",
            " \n ",
            "secretvalue",
            "c2VjcmV0dmFsdWU=",
            &encode_key(b"XX", [1; 8], [2; 32]),
        ] {
            // Even if another key matches
            let error =
                verify("test", MINISIGN_SIGNATURE, with_keys([MINISIGN_KEY, key])).unwrap_err();

            assert!(matches!(
                error,
                ProtoVerifyError::InvalidMaterial {
                    material: "public key",
                    ..
                }
            ));
            assert!(key.trim().is_empty() || !error.to_string().contains(key));
        }
    }

    #[test]
    fn errors_for_invalid_signature_file() {
        for signature in ["", "<html>Not found</html>", MINISIGN_KEY] {
            assert!(matches!(
                verify("test", signature, with_keys([MINISIGN_KEY])),
                Err(ProtoVerifyError::InvalidMaterial {
                    material: "signature",
                    ..
                })
            ));
        }
    }
}

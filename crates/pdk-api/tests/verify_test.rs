use proto_pdk_api::*;
use serde_json::{Value, json};

const URL: &str = "https://example.com/file";
const KEY: &str = "public-key";

fn assert_round_trip(verifier: Verifier, expected: Value) {
    assert_eq!(serde_json::to_value(&verifier).unwrap(), expected);
    assert_eq!(
        serde_json::from_value::<Verifier>(expected).unwrap(),
        verifier
    );
}

fn parse_error(value: Value) -> String {
    serde_json::from_value::<Verifier>(value)
        .unwrap_err()
        .to_string()
}

fn cleartext() -> GpgVerifier {
    GpgVerifier {
        format: GpgSignatureFormat::Cleartext,
        public_keys: vec![KEY.into()],
        ..Default::default()
    }
}

mod serialization {
    use super::*;

    #[test]
    fn checksum() {
        assert_round_trip(
            Verifier::Checksum(ChecksumVerifier {
                algorithm: Some(ChecksumAlgorithm::Sha512),
                file_name: Some("tool.tar.gz".into()),
                hash: Some("abc".into()),
                name: Some("SHASUMS".into()),
                url: Some(URL.into()),
                verify: vec![],
            }),
            json!({
                "type": "checksum",
                "algorithm": "sha512",
                "file_name": "tool.tar.gz",
                "hash": "abc",
                "name": "SHASUMS",
                "url": URL,
            }),
        );
    }

    #[test]
    fn gpg() {
        assert_round_trip(
            Verifier::Gpg(GpgVerifier {
                allow_revoked: true,
                allow_weak_digests: true,
                expiry: GpgExpiry::WhenSigned,
                fingerprints: vec!["ABC".into()],
                format: GpgSignatureFormat::Cleartext,
                name: Some("tool.asc".into()),
                public_keys: vec![KEY.into()],
                signature: Some("signature".into()),
                url: Some(URL.into()),
            }),
            json!({
                "type": "gpg",
                "allow_revoked": true,
                "allow_weak_digests": true,
                "expiry": "when-signed",
                "fingerprints": ["ABC"],
                "format": "cleartext",
                "name": "tool.asc",
                "public_keys": [KEY],
                "signature": "signature",
                "url": URL,
            }),
        );
    }

    #[test]
    fn minisign() {
        assert_round_trip(
            Verifier::Minisign(MinisignVerifier {
                allow_legacy: true,
                file_name: Some("tool.tar.gz".into()),
                ignore_file_name: true,
                name: Some("tool.minisig".into()),
                public_keys: vec![KEY.into()],
                signature: Some("signature".into()),
                url: Some(URL.into()),
            }),
            json!({
                "type": "minisign",
                "allow_legacy": true,
                "file_name": "tool.tar.gz",
                "ignore_file_name": true,
                "name": "tool.minisig",
                "public_keys": [KEY],
                "signature": "signature",
                "url": URL,
            }),
        );
    }

    #[test]
    fn nested() {
        assert_round_trip(
            Verifier::Checksum(
                ChecksumVerifier::from_url(URL)
                    .signed_by(Verifier::gpg("https://example.com/file.sig", KEY))
                    .signed_by(Verifier::minisign("https://example.com/file.minisig", KEY)),
            ),
            json!({
                "type": "checksum",
                "url": URL,
                "verify": [
                    {
                        "type": "gpg",
                        "public_keys": [KEY],
                        "url": "https://example.com/file.sig",
                    },
                    {
                        "type": "minisign",
                        "public_keys": [KEY],
                        "url": "https://example.com/file.minisig",
                    },
                ],
            }),
        );
    }

    #[test]
    fn omits_defaults() {
        assert_round_trip(
            Verifier::Checksum(ChecksumVerifier::default()),
            json!({ "type": "checksum" }),
        );
        assert_round_trip(
            Verifier::Gpg(GpgVerifier::default()),
            json!({ "type": "gpg" }),
        );
        assert_round_trip(
            Verifier::Minisign(MinisignVerifier::default()),
            json!({ "type": "minisign" }),
        );
    }

    #[test]
    fn errors_for_unknown_type() {
        let error = parse_error(json!({ "type": "sigstore", "url": URL }));

        assert!(error.contains("unknown variant `sigstore`"), "{error}");
    }

    #[test]
    fn errors_for_unknown_option() {
        for kind in ["checksum", "gpg", "minisign"] {
            let error = parse_error(json!({ "type": kind, "url": URL, "unknown": true }));

            assert!(error.contains("unknown field `unknown`"), "{error}");
        }
    }

    #[test]
    fn errors_for_unknown_nested_option() {
        let error = parse_error(json!({
            "type": "checksum",
            "url": URL,
            "verify": [{ "type": "gpg", "unknown": true }],
        }));

        assert!(error.contains("unknown field `unknown`"), "{error}");
    }
}

mod prebuilt_output {
    use super::*;

    #[test]
    fn omits_verifiers_when_empty() {
        assert_eq!(
            serde_json::to_value(DownloadPrebuiltOutput::default()).unwrap(),
            json!({ "download_url": "" })
        );
    }

    // From plugins that don't know about verifiers
    #[test]
    fn doesnt_require_verifiers() {
        let output: DownloadPrebuiltOutput =
            serde_json::from_value(json!({ "download_url": URL })).unwrap();

        assert!(output.verify.is_empty());
    }

    // Otherwise an older proto would ignore what it can't verify
    #[test]
    fn errors_for_unknown_verifiers() {
        for verifier in [
            json!({ "type": "unknown" }),
            json!({ "type": "checksum", "url": URL, "unknown": true }),
            json!({ "type": "checksum", "url": URL, "verify": [{ "type": "unknown" }] }),
        ] {
            assert!(
                serde_json::from_value::<DownloadPrebuiltOutput>(
                    json!({ "download_url": URL, "verify": [verifier] })
                )
                .unwrap_err()
                .to_string()
                .contains("unknown")
            );
        }
    }
}

mod nested {
    use super::*;

    #[test]
    fn returns_verifiers_for_the_checksum_file() {
        let signature = Verifier::gpg(URL, KEY);
        let signed =
            Verifier::Checksum(ChecksumVerifier::from_url(URL).signed_by(signature.clone()));

        assert_eq!(signed.nested(), std::slice::from_ref(&signature));
        assert!(signature.nested().is_empty());
        assert!(Verifier::minisign(URL, KEY).nested().is_empty());
    }
}

mod sources {
    use super::*;

    #[test]
    fn checksum_file() {
        let verifier = Verifier::Checksum(ChecksumVerifier {
            name: Some("SHASUMS".into()),
            ..ChecksumVerifier::from_url(URL).signed_by(Verifier::gpg(URL, KEY))
        });

        assert_eq!(
            verifier.sources(),
            vec![VerifierSource {
                role: "checksum",
                url: Some(URL),
                name: Some("SHASUMS"),
                inline: None,
            }]
        );
    }

    #[test]
    fn nothing_for_inline_hash() {
        assert_eq!(
            Verifier::checksum(Checksum::sha256("abc".into())).sources(),
            vec![]
        );
    }

    #[test]
    fn signature_file() {
        for verifier in [Verifier::gpg(URL, KEY), Verifier::minisign(URL, KEY)] {
            assert_eq!(
                verifier.sources(),
                vec![VerifierSource {
                    role: "signature",
                    url: Some(URL),
                    name: None,
                    inline: None,
                }]
            );
        }
    }

    #[test]
    fn inline_signature() {
        for verifier in [
            Verifier::Gpg(GpgVerifier {
                signature: Some("signature".into()),
                ..Default::default()
            }),
            Verifier::Minisign(MinisignVerifier {
                signature: Some("signature".into()),
                ..Default::default()
            }),
        ] {
            assert_eq!(
                verifier.sources(),
                vec![VerifierSource {
                    role: "signature",
                    url: None,
                    name: None,
                    inline: Some("signature"),
                }]
            );
        }
    }

    #[test]
    fn nothing_for_cleartext() {
        assert_eq!(Verifier::Gpg(cleartext()).sources(), vec![]);
    }
}

mod validate {
    use super::*;

    #[test]
    fn passes_when_valid() {
        for verifier in [
            Verifier::checksum(Checksum::sha256("abc".into())),
            Verifier::checksum_url(URL),
            Verifier::gpg(URL, KEY),
            Verifier::minisign(URL, KEY),
        ] {
            assert_eq!(verifier.validate(false), Ok(()));
            assert_eq!(verifier.validate(true), Ok(()));
        }

        let signed =
            Verifier::Checksum(ChecksumVerifier::from_url(URL).signed_by(Verifier::gpg(URL, KEY)));

        assert_eq!(signed.validate(false), Ok(()));
        assert_eq!(Verifier::Gpg(cleartext()).validate(true), Ok(()));
    }

    #[test]
    fn errors_without_a_source() {
        for (verifier, kind, inline_field) in [
            (
                Verifier::Checksum(ChecksumVerifier::default()),
                "checksum",
                "hash",
            ),
            (Verifier::Gpg(GpgVerifier::default()), "gpg", "signature"),
            (
                Verifier::Minisign(MinisignVerifier::default()),
                "minisign",
                "signature",
            ),
        ] {
            assert_eq!(
                verifier.validate(false),
                Err(VerifierError::MissingSource { kind, inline_field })
            );
        }
    }

    #[test]
    fn errors_with_two_sources() {
        for (verifier, kind, inline_field) in [
            (
                Verifier::Checksum(ChecksumVerifier {
                    hash: Some("abc".into()),
                    ..ChecksumVerifier::from_url(URL)
                }),
                "checksum",
                "hash",
            ),
            (
                Verifier::Gpg(GpgVerifier {
                    public_keys: vec![KEY.into()],
                    signature: Some("signature".into()),
                    url: Some(URL.into()),
                    ..Default::default()
                }),
                "gpg",
                "signature",
            ),
            (
                Verifier::Minisign(MinisignVerifier {
                    public_keys: vec![KEY.into()],
                    signature: Some("signature".into()),
                    url: Some(URL.into()),
                    ..Default::default()
                }),
                "minisign",
                "signature",
            ),
        ] {
            assert_eq!(
                verifier.validate(false),
                Err(VerifierError::ConflictingSources { kind, inline_field })
            );
        }
    }

    #[test]
    fn errors_without_public_keys() {
        assert_eq!(
            Verifier::Gpg(GpgVerifier {
                url: Some(URL.into()),
                ..Default::default()
            })
            .validate(false),
            Err(VerifierError::MissingPublicKeys { kind: "gpg" })
        );
        assert_eq!(
            Verifier::Gpg(GpgVerifier {
                public_keys: vec![],
                ..cleartext()
            })
            .validate(true),
            Err(VerifierError::MissingPublicKeys { kind: "gpg" })
        );
        assert_eq!(
            Verifier::Minisign(MinisignVerifier {
                url: Some(URL.into()),
                ..Default::default()
            })
            .validate(false),
            Err(VerifierError::MissingPublicKeys { kind: "minisign" })
        );
    }

    #[test]
    fn errors_for_inline_hash_with_verify() {
        assert_eq!(
            Verifier::Checksum(
                ChecksumVerifier {
                    hash: Some("abc".into()),
                    ..Default::default()
                }
                .signed_by(Verifier::gpg(URL, KEY))
            )
            .validate(false),
            Err(VerifierError::VerifyWithInlineHash)
        );
    }

    #[test]
    fn errors_for_nested_checksum_with_verify() {
        assert_eq!(
            Verifier::Checksum(ChecksumVerifier::from_url(URL).signed_by(Verifier::gpg(URL, KEY)))
                .validate(true),
            Err(VerifierError::VerifyWhenNested)
        );
    }

    #[test]
    fn errors_for_cleartext_with_a_source() {
        for (field, verifier) in [
            (
                "url",
                GpgVerifier {
                    url: Some(URL.into()),
                    ..cleartext()
                },
            ),
            (
                "name",
                GpgVerifier {
                    name: Some("tool.asc".into()),
                    ..cleartext()
                },
            ),
            (
                "signature",
                GpgVerifier {
                    signature: Some("signature".into()),
                    ..cleartext()
                },
            ),
        ] {
            assert_eq!(
                Verifier::Gpg(verifier).validate(true),
                Err(VerifierError::CleartextWithSource { field })
            );
        }
    }

    #[test]
    fn errors_for_cleartext_when_not_nested() {
        assert_eq!(
            Verifier::Gpg(cleartext()).validate(false),
            Err(VerifierError::CleartextNotNested)
        );
    }

    #[test]
    fn errors_for_many_cleartext_in_a_list() {
        let one = ChecksumVerifier::from_url(URL)
            .signed_by(Verifier::Gpg(cleartext()))
            .signed_by(Verifier::gpg(URL, KEY));

        assert_eq!(Verifier::Checksum(one.clone()).validate(false), Ok(()));
        assert_eq!(
            Verifier::Checksum(one.signed_by(Verifier::Gpg(cleartext()))).validate(false),
            Err(VerifierError::MultipleCleartext)
        );
    }
}

mod schema {
    use super::*;
    use schematic::SchemaBuilder;

    // `Verifier` contains itself through `ChecksumVerifier`,
    // so building its schema must not recurse forever
    #[test]
    fn supports_recursion() {
        let schema = SchemaBuilder::build_root::<Verifier>();

        let json = serde_json::to_string(&schema).unwrap();

        assert_eq!(schema.name.as_deref(), Some("Verifier"));
        assert!(
            json.contains(r#""type":"Reference","name":"Verifier""#),
            "{json}"
        );
    }
}

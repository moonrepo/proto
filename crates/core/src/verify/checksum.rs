use super::detect::detect_algorithm_from_hash;
use super::digest::verify_digest;
use super::manifest::ChecksumManifest;
use super::verify_error::ProtoVerifyError;
use super::{
    Material, ResolvedVerifier, Subject, SubjectData, VerifierOutcome, get_material, run_verifiers,
};
use proto_pdk_api::ChecksumVerifier;

/// Verify that the digest of the subject is the inline hash,
/// or is listed in the checksum file.
pub(super) fn verify_checksum(
    subject: &mut Subject,
    options: &ChecksumVerifier,
    materials: &[Material],
    nested: &[ResolvedVerifier],
) -> Result<VerifierOutcome, ProtoVerifyError> {
    let mut signers = vec![];

    let (algorithm, hashes) = if let Some(hash) = &options.hash {
        let hash = hash.trim();
        let algorithm = options
            .algorithm
            .or_else(|| detect_algorithm_from_hash(hash))
            .ok_or_else(|| ProtoVerifyError::UnknownAlgorithm { value: hash.into() })?;

        (algorithm, vec![hash.to_owned()])
    } else {
        let material = get_material(subject, materials)?;
        let mut file = Subject::new(&material.name, SubjectData::Bytes(material.bytes.clone()));
        let mut trusted = None;

        for outcome in run_verifiers(&mut file, nested, true)? {
            signers.extend(outcome.signers);
            trusted = trusted.or(outcome.trusted);
        }

        // Only parse what was verified. Without a trusted part, that's everything the nested
        // verifiers have read. There's at most one, as only one may be a cleartext message.
        let manifest = match trusted {
            Some(contents) => ChecksumManifest::parse(&file.name, &contents),
            None => ChecksumManifest::parse(&file.name, &file.bytes()?),
        };
        let lookup = manifest.lookup(
            options.file_name.as_deref().unwrap_or(&subject.name),
            options.algorithm,
        )?;

        (lookup.algorithm, lookup.hashes)
    };

    let digest = subject.digest(algorithm)?;

    verify_digest(&subject.name, &digest, &hashes)?;

    Ok(VerifierOutcome {
        signers,
        algorithm: Some(algorithm),
        ..Default::default()
    })
}

#[cfg(test)]
mod tests {
    use super::super::gpg::tests::{TestKey, create_key};
    use super::super::minisign::tests::{MINISIGN_KEY, MINISIGN_SIGNATURE};
    use super::super::{Verified, verify_subject};
    use super::*;
    use proto_pdk_api::{
        Checksum, ChecksumAlgorithm, GpgSignatureFormat, GpgVerifier, Verifier, VerifierError,
    };

    const CONTENTS: &[u8] = b"proto checksum verification test";

    fn create_subject() -> Subject {
        Subject::new("tool.tar.gz", SubjectData::Bytes(CONTENTS.to_vec()))
    }

    fn hash(algorithm: ChecksumAlgorithm) -> String {
        create_subject().digest(algorithm).unwrap().hash.unwrap()
    }

    fn sha256() -> String {
        hash(ChecksumAlgorithm::Sha256)
    }

    fn inline(options: ChecksumVerifier) -> ResolvedVerifier {
        ResolvedVerifier {
            verifier: Verifier::Checksum(options),
            materials: vec![],
            nested: vec![],
        }
    }

    /// A checksum file with the provided contents, and verifiers for the file itself.
    fn checksum_file(
        mut options: ChecksumVerifier,
        contents: impl AsRef<[u8]>,
        nested: Vec<ResolvedVerifier>,
    ) -> ResolvedVerifier {
        options.url = Some("https://localhost/checksums.txt".into());
        options.verify = nested.iter().map(|item| item.verifier.clone()).collect();

        ResolvedVerifier {
            verifier: Verifier::Checksum(options),
            materials: vec![Material {
                role: "checksum",
                name: "checksums.txt".into(),
                bytes: contents.as_ref().to_vec(),
            }],
            nested,
        }
    }

    fn gpg(key: &TestKey, signature: Vec<u8>) -> ResolvedVerifier {
        ResolvedVerifier {
            verifier: Verifier::gpg("https://localhost/checksums.txt.sig", key.armored_public()),
            materials: vec![Material {
                role: "signature",
                name: "checksums.txt.sig".into(),
                bytes: signature,
            }],
            nested: vec![],
        }
    }

    fn gpg_cleartext(key: &TestKey) -> ResolvedVerifier {
        ResolvedVerifier {
            verifier: Verifier::Gpg(GpgVerifier {
                format: GpgSignatureFormat::Cleartext,
                public_keys: vec![key.armored_public()],
                ..Default::default()
            }),
            materials: vec![],
            nested: vec![],
        }
    }

    fn verify(verifier: ResolvedVerifier) -> Result<Verified, ProtoVerifyError> {
        verify_subject(create_subject(), &[verifier])
    }

    #[test]
    fn verifies_inline_hash() {
        for algorithm in [
            ChecksumAlgorithm::Md5,
            ChecksumAlgorithm::Sha1,
            ChecksumAlgorithm::Sha256,
            ChecksumAlgorithm::Sha512,
        ] {
            for algorithm_option in [Some(algorithm), None] {
                verify(inline(ChecksumVerifier {
                    algorithm: algorithm_option,
                    hash: Some(format!(" {}\n", hash(algorithm).to_uppercase())),
                    ..Default::default()
                }))
                .unwrap();
            }
        }
    }

    #[test]
    fn rejects_other_inline_hash() {
        for (algorithm, hash) in [
            (None, "a".repeat(64)),
            (Some(ChecksumAlgorithm::Sha256), "a".repeat(64)),
            // Correct hash, but of another algorithm
            (Some(ChecksumAlgorithm::Sha512), sha256()),
            (Some(ChecksumAlgorithm::Sha256), String::new()),
        ] {
            assert!(matches!(
                verify(inline(ChecksumVerifier {
                    algorithm,
                    hash: Some(hash),
                    ..Default::default()
                })),
                Err(ProtoVerifyError::MismatchedHash { .. })
            ));
        }
    }

    #[test]
    fn errors_for_inline_hash_of_unknown_algorithm() {
        for (algorithm, hash) in [
            (None, String::new()),
            (None, "unknown".into()),
            (None, format!("sha256:{}", sha256())),
            (Some(ChecksumAlgorithm::Gpg), sha256()),
            (Some(ChecksumAlgorithm::Minisign), sha256()),
        ] {
            assert!(matches!(
                verify(inline(ChecksumVerifier {
                    algorithm,
                    hash: Some(hash),
                    ..Default::default()
                })),
                Err(ProtoVerifyError::UnknownAlgorithm { .. })
            ));
        }

        // The hash is missing for these
        assert!(matches!(
            verify(ResolvedVerifier {
                verifier: Verifier::checksum(Checksum::gpg("key".into())),
                materials: vec![],
                nested: vec![],
            }),
            Err(ProtoVerifyError::InvalidVerifier { .. })
        ));
    }

    #[test]
    fn verifies_checksum_file() {
        let result = verify(checksum_file(
            ChecksumVerifier::default(),
            format!(
                "{}  other.tar.gz\n{}  tool.tar.gz\n",
                "a".repeat(64),
                sha256()
            ),
            vec![],
        ))
        .unwrap();

        assert_eq!(result.lock_algorithm, ChecksumAlgorithm::Sha256);
        assert!(result.signers.is_empty());
    }

    #[test]
    fn rejects_checksum_file_with_other_hash() {
        assert!(matches!(
            verify(checksum_file(
                ChecksumVerifier::default(),
                format!("{}  tool.tar.gz", "a".repeat(64)),
                vec![],
            )),
            Err(ProtoVerifyError::MismatchedHash { .. })
        ));
    }

    #[test]
    fn looks_up_configured_file_name() {
        let contents = format!("{}  upstream.tar.gz", sha256());

        assert!(matches!(
            verify(checksum_file(
                ChecksumVerifier::default(),
                &contents,
                vec![]
            )),
            Err(ProtoVerifyError::MissingEntry { .. })
        ));

        verify(checksum_file(
            ChecksumVerifier {
                file_name: Some("upstream.tar.gz".into()),
                ..Default::default()
            },
            &contents,
            vec![],
        ))
        .unwrap();
    }

    #[test]
    fn only_compares_configured_algorithm() {
        let contents = format!(
            "{}  tool.tar.gz\n{}  tool.tar.gz",
            "a".repeat(64),
            hash(ChecksumAlgorithm::Sha1)
        );

        assert!(matches!(
            verify(checksum_file(
                ChecksumVerifier::default(),
                &contents,
                vec![]
            )),
            Err(ProtoVerifyError::MismatchedHash { .. })
        ));

        verify(checksum_file(
            ChecksumVerifier {
                algorithm: Some(ChecksumAlgorithm::Sha1),
                ..Default::default()
            },
            &contents,
            vec![],
        ))
        .unwrap();
    }

    #[test]
    fn verifies_signed_checksum_file() {
        let key = create_key(1);
        let contents = format!("{}  tool.tar.gz", sha256());
        let result = verify(checksum_file(
            ChecksumVerifier::default(),
            &contents,
            vec![gpg(&key, key.sign(contents.as_bytes()))],
        ))
        .unwrap();

        assert_eq!(result.signers, vec![key.subkey_fingerprint()]);
    }

    #[test]
    fn rejects_checksum_file_with_invalid_signature() {
        let key = create_key(1);
        let contents = format!("{}  tool.tar.gz", sha256());

        // Signature is for other contents, even when the added line has no effect
        for signed in [
            format!("{}  tool.tar.gz", "a".repeat(64)),
            format!("{contents}\n"),
        ] {
            assert!(matches!(
                verify(checksum_file(
                    ChecksumVerifier::default(),
                    &contents,
                    vec![gpg(&key, key.sign(signed.as_bytes()))],
                )),
                Err(ProtoVerifyError::NoMatchingKey { file, .. }) if file == "checksums.txt"
            ));
        }

        // Signature is for the download, and not the checksum file
        assert!(matches!(
            verify(checksum_file(
                ChecksumVerifier::default(),
                &contents,
                vec![gpg(&key, key.sign(CONTENTS))],
            )),
            Err(ProtoVerifyError::NoMatchingKey { .. })
        ));

        // Signed by another key
        assert!(matches!(
            verify(checksum_file(
                ChecksumVerifier::default(),
                &contents,
                vec![gpg(&key, create_key(10).sign(contents.as_bytes()))],
            )),
            Err(ProtoVerifyError::NoMatchingKey { .. })
        ));
    }

    #[test]
    fn rejects_signed_checksum_file_with_other_hash() {
        let key = create_key(1);
        let contents = format!("{}  tool.tar.gz", "a".repeat(64));

        assert!(matches!(
            verify(checksum_file(
                ChecksumVerifier::default(),
                &contents,
                vec![gpg(&key, key.sign(contents.as_bytes()))],
            )),
            Err(ProtoVerifyError::MismatchedHash { .. })
        ));
    }

    #[test]
    fn requires_every_nested_verifier() {
        let key = create_key(1);
        let contents = format!("{}  tool.tar.gz", sha256());
        let good = || gpg(&key, key.sign(contents.as_bytes()));
        let bad = || gpg(&key, key.sign(b"other"));

        verify(checksum_file(
            ChecksumVerifier::default(),
            &contents,
            vec![good(), good()],
        ))
        .unwrap();

        for nested in [vec![good(), bad()], vec![bad(), good()]] {
            assert!(
                verify(checksum_file(
                    ChecksumVerifier::default(),
                    &contents,
                    nested
                ))
                .is_err()
            );
        }
    }

    #[test]
    fn verifies_cleartext_signed_checksum_file() {
        let key = create_key(1);
        let contents = key.sign_cleartext(&format!(
            "{}  other.tar.gz\n{}  tool.tar.gz\n",
            "a".repeat(64),
            sha256()
        ));

        for contents in [contents.clone(), contents.replace('\n', "\r\n")] {
            let result = verify(checksum_file(
                ChecksumVerifier::default(),
                &contents,
                vec![gpg_cleartext(&key)],
            ))
            .unwrap();

            assert_eq!(result.signers, vec![key.subkey_fingerprint()]);
            assert_eq!(result.lock_algorithm, ChecksumAlgorithm::Sha256);
        }

        let contents = key.sign_cleartext(&format!("{}  tool.tar.gz\n", "a".repeat(64)));

        assert!(matches!(
            verify(checksum_file(
                ChecksumVerifier::default(),
                contents,
                vec![gpg_cleartext(&key)],
            )),
            Err(ProtoVerifyError::MismatchedHash { .. })
        ));
    }

    #[test]
    fn rejects_hash_outside_of_cleartext_message() {
        let key = create_key(1);
        let contents = key.sign_cleartext(&format!("{}  other.tar.gz\n", "a".repeat(64)));
        let entry = format!("{}  tool.tar.gz\n", sha256());

        for contents in [format!("{entry}{contents}"), format!("{contents}{entry}")] {
            assert!(matches!(
                verify(checksum_file(
                    ChecksumVerifier::default(),
                    contents,
                    vec![gpg_cleartext(&key)],
                )),
                Err(ProtoVerifyError::InvalidMaterial { .. })
            ));
        }
    }

    #[test]
    fn only_parses_signed_text_of_cleartext_message() {
        const SIGNATURE_BEGIN: &str = "-----BEGIN PGP SIGNATURE-----\n";

        let key = create_key(1);
        let contents = key.sign_cleartext(&format!("{}  other.tar.gz\n", "a".repeat(64)));

        // Neither is signed, but our dependency accepts both
        for unsigned in [
            // An armor header that looks like `Get-FileHash` output
            format!("{SIGNATURE_BEGIN}Hash: {}\n", sha256()),
            // Text between the message and signature
            format!(
                "-----END-----\n{}  tool.tar.gz\n{SIGNATURE_BEGIN}",
                sha256()
            ),
        ] {
            let contents = contents.replace(SIGNATURE_BEGIN, &unsigned);
            let verify_nested = |nested| {
                verify(checksum_file(
                    ChecksumVerifier::default(),
                    &contents,
                    nested,
                ))
            };
            let detached = || gpg(&key, key.sign(contents.as_bytes()));
            let cleartext = || gpg_cleartext(&key);

            // Everything is parsed for these
            verify_nested(vec![]).unwrap();
            verify_nested(vec![detached()]).unwrap();

            // But not for these, even when another verifier passes for the entire file
            for nested in [
                vec![cleartext()],
                vec![cleartext(), detached()],
                vec![detached(), cleartext()],
            ] {
                assert!(matches!(
                    verify_nested(nested),
                    Err(ProtoVerifyError::MissingEntry { .. })
                ));
            }
        }
    }

    #[test]
    fn requires_every_verifier_of_cleartext_message() {
        let key = create_key(1);
        let contents = key.sign_cleartext(&format!("{}  tool.tar.gz\n", sha256()));
        let good = || gpg(&key, key.sign(contents.as_bytes()));
        let bad = || gpg(&key, key.sign(b"other"));
        let verify_nested = |nested| {
            verify(checksum_file(
                ChecksumVerifier::default(),
                &contents,
                nested,
            ))
        };

        for nested in [
            vec![good(), gpg_cleartext(&key)],
            vec![gpg_cleartext(&key), good()],
        ] {
            assert_eq!(verify_nested(nested).unwrap().signers.len(), 2);
        }

        for nested in [
            vec![bad(), gpg_cleartext(&key)],
            vec![gpg_cleartext(&key), bad()],
            vec![good(), gpg_cleartext(&create_key(10))],
        ] {
            assert!(matches!(
                verify_nested(nested),
                Err(ProtoVerifyError::NoMatchingKey { .. })
            ));
        }

        // Only one can decide what is parsed
        assert!(matches!(
            verify_nested(vec![gpg_cleartext(&key), gpg_cleartext(&key)]),
            Err(ProtoVerifyError::InvalidVerifier { .. })
        ));
    }

    #[test]
    fn verifies_nested_minisign_with_name_of_checksum_file() {
        // The signature is over a file with the contents and name of "test"
        let nested = ResolvedVerifier {
            verifier: Verifier::minisign("https://localhost/test.minisig", MINISIGN_KEY),
            materials: vec![Material {
                role: "signature",
                name: "test.minisig".into(),
                bytes: MINISIGN_SIGNATURE.into(),
            }],
            nested: vec![],
        };
        let mut verifier = checksum_file(ChecksumVerifier::default(), "test", vec![nested]);

        assert!(matches!(
            verify(verifier.clone()),
            Err(ProtoVerifyError::MismatchedFileName { expected, .. }) if expected == "checksums.txt"
        ));

        // Passes the signature, but doesn't list our file
        verifier.materials[0].name = "test".into();

        assert!(matches!(
            verify(verifier),
            Err(ProtoVerifyError::MissingEntry { .. })
        ));
    }

    #[test]
    fn verifies_nested_checksum_without_affecting_lock_algorithm() {
        let contents = format!("{}  tool.tar.gz", hash(ChecksumAlgorithm::Md5));
        let file_hash = Subject::new("", SubjectData::Bytes(contents.clone().into()))
            .digest(ChecksumAlgorithm::Sha512)
            .unwrap();
        let nested = |checksum| ResolvedVerifier {
            verifier: Verifier::checksum(checksum),
            materials: vec![],
            nested: vec![],
        };

        assert_eq!(
            verify(checksum_file(
                ChecksumVerifier::default(),
                &contents,
                vec![nested(file_hash)],
            ))
            .unwrap()
            .lock_algorithm,
            ChecksumAlgorithm::Sha256
        );
        assert!(matches!(
            verify(checksum_file(
                ChecksumVerifier::default(),
                &contents,
                vec![nested(Checksum::sha512("a".repeat(128)))],
            )),
            Err(ProtoVerifyError::MismatchedHash { .. })
        ));
    }

    #[test]
    fn errors_when_nested_verifiers_are_not_resolved() {
        let key = create_key(1);
        let contents = format!("{}  tool.tar.gz", sha256());
        let signed = checksum_file(
            ChecksumVerifier::default(),
            &contents,
            vec![gpg(&key, key.sign(contents.as_bytes()))],
        );

        // Declared, but absent
        let mut verifier = signed.clone();
        verifier.nested.clear();

        assert!(matches!(
            verify(verifier),
            Err(ProtoVerifyError::Unresolved { .. })
        ));

        // Declared, but without its signature
        let mut verifier = signed.clone();
        verifier.nested[0].materials.clear();

        assert!(matches!(
            verify(verifier),
            Err(ProtoVerifyError::Unresolved { .. })
        ));

        // Another one than what was declared
        let mut verifier = signed;
        let other_key = create_key(10);
        verifier.nested = vec![gpg(&other_key, other_key.sign(contents.as_bytes()))];

        assert!(matches!(
            verify(verifier),
            Err(ProtoVerifyError::Unresolved { .. })
        ));
    }

    #[test]
    fn errors_when_nested_too_deep() {
        let key = create_key(1);
        let contents = format!("{}  checksums.txt", sha256());
        let nested = checksum_file(
            ChecksumVerifier::default(),
            &contents,
            vec![gpg(&key, key.sign(contents.as_bytes()))],
        );

        match verify(checksum_file(
            ChecksumVerifier::default(),
            &contents,
            vec![nested],
        ))
        .unwrap_err()
        {
            ProtoVerifyError::InvalidVerifier { error } => {
                assert_eq!(*error, VerifierError::VerifyWhenNested);
            }
            error => panic!("{error:?}"),
        };
    }
}

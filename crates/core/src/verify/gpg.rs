use super::verify_error::ProtoVerifyError;
use super::{Material, Subject, VerifierOutcome, get_material};
use pgp::composed::{Deserializable, DetachedSignature, SignedPublicKey, SignedPublicSubKey};
use pgp::errors::Error;
use pgp::packet::{Signature, SignatureType};
use pgp::types::{Fingerprint, KeyDetails};
use proto_pdk_api::{GpgSignatureFormat, GpgVerifier};
use std::io::Read;
use tracing::debug;

const KIND: &str = "gpg";

const PUBLIC_KEY_ARMOR_BEGIN: &str = "-----BEGIN PGP PUBLIC KEY BLOCK-----";
const PUBLIC_KEY_ARMOR_END: &str = "-----END PGP PUBLIC KEY BLOCK-----";
const SIGNATURE_ARMOR_BEGIN: &str = "-----BEGIN PGP SIGNATURE-----";
const SIGNATURE_ARMOR_END: &str = "-----END PGP SIGNATURE-----";

fn invalid_public_key(reason: impl Into<String>) -> ProtoVerifyError {
    ProtoVerifyError::InvalidMaterial {
        kind: KIND,
        material: "public key",
        reason: reason.into(),
    }
}

fn invalid_signature(reason: impl Into<String>) -> ProtoVerifyError {
    ProtoVerifyError::InvalidMaterial {
        kind: KIND,
        material: "signature",
        reason: reason.into(),
    }
}

/// Split the contents into each armored block, as our parser only supports one.
fn split_armor_blocks<'a>(
    contents: &'a str,
    begin_marker: &str,
    end_marker: &str,
) -> Result<Vec<&'a str>, &'static str> {
    let mut blocks = vec![];
    let mut remaining = contents.trim();

    while !remaining.is_empty() {
        if !remaining.starts_with(begin_marker) {
            return Err("unexpected content outside of an armored block");
        }

        let end = remaining
            .find(end_marker)
            .ok_or("an armored block is missing its footer")?
            + end_marker.len();

        blocks.push(&remaining[..end]);
        remaining = remaining[end..].trim_start();
    }

    Ok(blocks)
}

fn parse_public_keys(keyring: &str) -> Result<Vec<SignedPublicKey>, ProtoVerifyError> {
    // Parser errors may contain parts of the key, so don't include them
    let handle_error = |_: Error| invalid_public_key("an armored block could not be parsed");
    let mut public_keys = vec![];

    for block in split_armor_blocks(keyring, PUBLIC_KEY_ARMOR_BEGIN, PUBLIC_KEY_ARMOR_END)
        .map_err(invalid_public_key)?
    {
        let (keys, _) = SignedPublicKey::from_armor_many(block.as_bytes()).map_err(handle_error)?;

        for key in keys {
            public_keys.push(key.map_err(handle_error)?);
        }
    }

    if public_keys.is_empty() {
        return Err(invalid_public_key("no keys were found"));
    }

    Ok(public_keys)
}

fn parse_signatures(contents: &[u8]) -> Result<Vec<Signature>, ProtoVerifyError> {
    let handle_error = |error: Error| invalid_signature(error.to_string());
    let mut signatures = vec![];

    if let Ok(armored) = std::str::from_utf8(contents)
        && armored.contains(SIGNATURE_ARMOR_BEGIN)
    {
        for block in split_armor_blocks(armored, SIGNATURE_ARMOR_BEGIN, SIGNATURE_ARMOR_END)
            .map_err(invalid_signature)?
        {
            let (parsed, _) =
                DetachedSignature::from_armor_many(block.as_bytes()).map_err(handle_error)?;

            for detached in parsed {
                signatures.push(detached.map_err(handle_error)?.signature);
            }
        }
    } else {
        let (parsed, _) = DetachedSignature::from_reader_many(contents).map_err(handle_error)?;

        for detached in parsed {
            signatures.push(detached.map_err(handle_error)?.signature);
        }
    }

    if signatures.is_empty() {
        return Err(invalid_signature("no detached signatures were found"));
    }

    Ok(signatures)
}

/// A primary key, or one of its subkeys, that may have created a signature.
struct Candidate<'a> {
    primary: &'a SignedPublicKey,
    subkey: Option<&'a SignedPublicSubKey>,
}

impl Candidate<'_> {
    fn fingerprint(&self) -> Fingerprint {
        match self.subkey {
            Some(subkey) => subkey.fingerprint(),
            None => self.primary.fingerprint(),
        }
    }

    /// The issuer isn't protected by the signature, so it's only used to avoid reading
    /// the file for every key. Without an issuer, it could be any key.
    fn may_have_issued(&self, signature: &Signature) -> bool {
        let fingerprints = signature.issuer_fingerprint();
        let key_ids = signature.issuer_key_id();

        if fingerprints.is_empty() && key_ids.is_empty() {
            return true;
        }

        let key_id = match self.subkey {
            Some(subkey) => subkey.legacy_key_id(),
            None => self.primary.legacy_key_id(),
        };

        fingerprints.contains(&&self.fingerprint()) || key_ids.contains(&&key_id)
    }

    /// Only passes for signatures over a document. Others, like those that bind
    /// a subkey to its primary key, are rejected.
    fn verify(&self, signature: &Signature, reader: impl Read) -> Result<(), Error> {
        match self.subkey {
            Some(subkey) => signature.verify(subkey, reader),
            None => signature.verify(self.primary, reader),
        }
    }
}

/// Return every key that is proven to belong to its certificate.
fn get_candidates(public_keys: &[SignedPublicKey]) -> Vec<Candidate<'_>> {
    let mut candidates = vec![];

    for primary in public_keys {
        // Checks the self-signatures of the primary key, and the bindings of every subkey
        if let Err(error) = primary.verify_bindings() {
            debug!(
                fingerprint = format!("{:X}", primary.fingerprint()),
                reason = error.to_string(),
                "Skipping GPG certificate with an invalid self-signature"
            );

            continue;
        }

        candidates.push(Candidate {
            primary,
            subkey: None,
        });

        for subkey in &primary.public_subkeys {
            // The check above also passes when a subkey only has a revocation
            if subkey
                .signatures
                .iter()
                .any(|signature| signature.typ() == Some(SignatureType::SubkeyBinding))
            {
                candidates.push(Candidate {
                    primary,
                    subkey: Some(subkey),
                });
            }
        }
    }

    candidates
}

/// Verify that a signature was created for the subject by one of the public keys.
pub(super) fn verify_gpg(
    subject: &Subject,
    options: &GpgVerifier,
    materials: &[Material],
) -> Result<VerifierOutcome, ProtoVerifyError> {
    if options.format == GpgSignatureFormat::Cleartext {
        return Err(invalid_signature("the cleartext format is not supported"));
    }

    let mut public_keys = vec![];

    for keyring in &options.public_keys {
        public_keys.extend(parse_public_keys(keyring)?);
    }

    let candidates = get_candidates(&public_keys);

    if candidates.is_empty() {
        return Err(invalid_public_key(
            "every certificate has an invalid self-signature",
        ));
    }

    for signature in parse_signatures(&get_material(subject, materials)?.bytes)? {
        for candidate in candidates
            .iter()
            .filter(|candidate| candidate.may_have_issued(&signature))
        {
            let fingerprint = format!("{:X}", candidate.fingerprint());

            match candidate.verify(&signature, subject.reader()?) {
                Ok(()) => {
                    return Ok(VerifierOutcome {
                        signers: vec![fingerprint],
                        ..Default::default()
                    });
                }
                // Failing to read the file says nothing about the signature
                Err(Error::IO { source, .. }) => return Err(source.into()),
                Err(error) => {
                    debug!(
                        fingerprint,
                        reason = error.to_string(),
                        "GPG key does not verify the signature"
                    );
                }
            };
        }
    }

    Err(ProtoVerifyError::NoMatchingKey {
        file: subject.name.clone(),
        kind: KIND,
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::super::{ResolvedVerifier, SubjectData, verify_subject};
    use super::*;
    use pgp::armor::{self, BlockType};
    use pgp::composed::{
        ArmorOptions, EncryptionCaps, KeyType, SecretKeyParamsBuilder, SignedSecretKey,
        SubkeyParamsBuilder, SubpacketConfig,
    };
    use pgp::crypto::hash::HashAlgorithm;
    use pgp::packet::{SignatureConfig, Subpacket, SubpacketData};
    use pgp::ser::Serialize;
    use pgp::types::{Password, SigningKey, Timestamp};
    use proto_pdk_api::Verifier;
    use rand::{SeedableRng, rngs::StdRng};
    use starbase_sandbox::create_empty_sandbox;
    use std::fs;

    const CONTENTS: &[u8] = b"proto gpg verification test";

    /// A certificate with a single signing subkey.
    pub struct TestKey {
        secret: SignedSecretKey,
        public: SignedPublicKey,
    }

    impl TestKey {
        pub fn armored_public(&self) -> String {
            armor_public_key(&self.public)
        }

        pub fn subkey_fingerprint(&self) -> String {
            format!("{:X}", self.public.public_subkeys[0].fingerprint())
        }

        /// Create a binary signature with the subkey.
        pub fn sign(&self, contents: &[u8]) -> Vec<u8> {
            to_binary(&self.sign_detached(contents))
        }

        fn sign_detached(&self, contents: &[u8]) -> DetachedSignature {
            self.sign_with_subpackets(contents, SubpacketConfig::Default)
        }

        fn sign_with_subpackets(
            &self,
            contents: &[u8],
            subpackets: SubpacketConfig,
        ) -> DetachedSignature {
            DetachedSignature::sign_binary_data_with_subpackets(
                &mut StdRng::seed_from_u64(100),
                &self.secret.secret_subkeys[0].key,
                &Password::empty(),
                HashAlgorithm::Sha256,
                contents,
                subpackets,
            )
            .unwrap()
        }
    }

    pub fn create_key(seed: u64) -> TestKey {
        let mut signing_subkey = SubkeyParamsBuilder::default();
        signing_subkey
            .key_type(KeyType::Ed25519Legacy)
            .can_sign(true)
            .can_encrypt(EncryptionCaps::None)
            .can_authenticate(false);

        let mut params = SecretKeyParamsBuilder::default();
        params
            .key_type(KeyType::Ed25519Legacy)
            .can_certify(true)
            .can_sign(false)
            .can_encrypt(EncryptionCaps::None)
            .primary_user_id("Proto Test <test@moonrepo.dev>".into())
            .subkeys(vec![signing_subkey.build().unwrap()]);

        let secret = params
            .build()
            .unwrap()
            .generate(&mut StdRng::seed_from_u64(seed))
            .unwrap();

        TestKey {
            public: SignedPublicKey::from(secret.clone()),
            secret,
        }
    }

    fn armor_public_key(public_key: &SignedPublicKey) -> String {
        public_key
            .to_armored_string(ArmorOptions::default())
            .unwrap()
    }

    fn to_binary(signature: &DetachedSignature) -> Vec<u8> {
        let mut bytes = vec![];
        signature.to_writer(&mut bytes).unwrap();
        bytes
    }

    fn to_armored(signature: &DetachedSignature) -> String {
        signature
            .to_armored_string(ArmorOptions::default())
            .unwrap()
    }

    fn verify_data(
        data: SubjectData,
        signature: impl AsRef<[u8]>,
        public_keys: Vec<String>,
    ) -> Result<Vec<String>, ProtoVerifyError> {
        verify_subject(
            Subject::new("tool.tar.gz", data),
            &[ResolvedVerifier {
                verifier: Verifier::Gpg(GpgVerifier {
                    public_keys,
                    url: Some("https://localhost/tool.tar.gz.sig".into()),
                    ..Default::default()
                }),
                materials: vec![Material {
                    role: "signature",
                    name: "tool.tar.gz.sig".into(),
                    bytes: signature.as_ref().to_vec(),
                }],
                nested: vec![],
            }],
        )
        .map(|result| result.signers)
    }

    fn verify(
        signature: impl AsRef<[u8]>,
        public_key: impl Into<String>,
    ) -> Result<Vec<String>, ProtoVerifyError> {
        verify_data(
            SubjectData::Bytes(CONTENTS.into()),
            signature,
            vec![public_key.into()],
        )
    }

    fn assert_no_match(result: Result<Vec<String>, ProtoVerifyError>) {
        assert!(
            matches!(result, Err(ProtoVerifyError::NoMatchingKey { .. })),
            "{result:?}"
        );
    }

    #[test]
    fn verifies_binary_detached_signature() {
        let key = create_key(1);

        assert_eq!(
            verify(key.sign(CONTENTS), key.armored_public()).unwrap(),
            [key.subkey_fingerprint()]
        );
    }

    #[test]
    fn verifies_armored_detached_signature() {
        let key = create_key(1);
        let signature = to_armored(&key.sign_detached(CONTENTS));

        assert_eq!(
            verify(signature, key.armored_public()).unwrap(),
            [key.subkey_fingerprint()]
        );
    }

    #[test]
    fn verifies_file() {
        let sandbox = create_empty_sandbox();
        let path = sandbox.path().join("saved");
        let key = create_key(1);
        let verify_path = || {
            verify_data(
                SubjectData::File(path.clone()),
                key.sign(CONTENTS),
                vec![key.armored_public()],
            )
        };

        fs::write(&path, CONTENTS).unwrap();
        assert_eq!(verify_path().unwrap(), [key.subkey_fingerprint()]);

        fs::write(&path, b"tampered").unwrap();
        assert_no_match(verify_path());
    }

    #[test]
    fn verifies_signature_of_primary_key() {
        let key = create_key(1);
        let signature = DetachedSignature::sign_binary_data(
            &mut StdRng::seed_from_u64(100),
            &key.secret.primary_key,
            &Password::empty(),
            HashAlgorithm::Sha256,
            CONTENTS,
        )
        .unwrap();

        assert_eq!(
            verify(to_binary(&signature), key.armored_public()).unwrap(),
            [format!("{:X}", key.public.fingerprint())]
        );
    }

    #[test]
    fn verifies_with_multiple_keys_in_one_armored_block() {
        let other_key = create_key(10);
        let key = create_key(20);
        let mut keyring = vec![];

        armor::write(
            &vec![other_key.public, key.public.clone()],
            BlockType::PublicKey,
            &mut keyring,
            None,
            false,
        )
        .unwrap();

        assert_eq!(
            verify(key.sign(CONTENTS), String::from_utf8(keyring).unwrap()).unwrap(),
            [key.subkey_fingerprint()]
        );
    }

    #[test]
    fn verifies_with_multiple_concatenated_armored_blocks() {
        let other_key = create_key(10);
        let key = create_key(20);
        let keyring = format!("{}\n{}", other_key.armored_public(), key.armored_public());

        assert_eq!(
            verify(key.sign(CONTENTS), keyring).unwrap(),
            [key.subkey_fingerprint()]
        );
    }

    #[test]
    fn verifies_with_multiple_public_keys() {
        let other_key = create_key(10);
        let key = create_key(20);

        assert_eq!(
            verify_data(
                SubjectData::Bytes(CONTENTS.into()),
                key.sign(CONTENTS),
                vec![other_key.armored_public(), key.armored_public()],
            )
            .unwrap(),
            [key.subkey_fingerprint()]
        );
    }

    #[test]
    fn rejects_keyring_with_a_malformed_block() {
        let key = create_key(1);

        for malformed in [
            format!("{PUBLIC_KEY_ARMOR_BEGIN}\ninvalid\n{PUBLIC_KEY_ARMOR_END}"),
            format!("{PUBLIC_KEY_ARMOR_BEGIN}\n\nc2VjcmV0dmFsdWU=\n{PUBLIC_KEY_ARMOR_END}"),
            PUBLIC_KEY_ARMOR_BEGIN.to_owned(),
            "invalid".to_owned(),
        ] {
            assert!(matches!(
                verify(
                    key.sign(CONTENTS),
                    format!("{}\n{malformed}", key.armored_public())
                ),
                Err(ProtoVerifyError::InvalidMaterial {
                    material: "public key",
                    ..
                })
            ));
        }
    }

    #[test]
    fn errors_for_keyring_without_keys() {
        let key = create_key(1);

        for keyring in ["", "\n", "invalid"] {
            assert!(matches!(
                verify(key.sign(CONTENTS), keyring),
                Err(ProtoVerifyError::InvalidMaterial {
                    material: "public key",
                    ..
                })
            ));
        }
    }

    #[test]
    fn errors_for_invalid_signature_file() {
        let key = create_key(1);

        for signature in [
            "".to_owned(),
            "<html>Not found</html>".to_owned(),
            SIGNATURE_ARMOR_BEGIN.to_owned(),
            format!("{SIGNATURE_ARMOR_BEGIN}\ninvalid\n{SIGNATURE_ARMOR_END}"),
            format!(
                "{}\ninvalid",
                to_armored(&key.sign_detached(CONTENTS)).trim()
            ),
            // Not a signature
            key.armored_public(),
        ] {
            assert!(
                matches!(
                    verify(&signature, key.armored_public()),
                    Err(ProtoVerifyError::InvalidMaterial {
                        material: "signature",
                        ..
                    })
                ),
                "{signature}"
            );
        }
    }

    #[test]
    fn rejects_invalid_detached_signature() {
        let key = create_key(1);

        assert_no_match(verify(key.sign(b"tampered"), key.armored_public()));
    }

    #[test]
    fn verifies_any_signature_in_a_binary_file() {
        let other_key = create_key(10);
        let key = create_key(20);
        let signatures = [other_key.sign(CONTENTS), key.sign(CONTENTS)].concat();

        assert_eq!(
            verify(signatures, key.armored_public()).unwrap(),
            [key.subkey_fingerprint()]
        );
    }

    #[test]
    fn verifies_any_signature_in_one_armored_block() {
        let other_key = create_key(10);
        let key = create_key(20);
        let mut signatures = vec![];

        armor::write(
            &vec![
                other_key.sign_detached(CONTENTS),
                key.sign_detached(CONTENTS),
            ],
            BlockType::Signature,
            &mut signatures,
            None,
            false,
        )
        .unwrap();

        assert_eq!(
            verify(signatures, key.armored_public()).unwrap(),
            [key.subkey_fingerprint()]
        );
    }

    #[test]
    fn verifies_any_signature_in_concatenated_armored_blocks() {
        let other_key = create_key(10);
        let key = create_key(20);
        let signatures = format!(
            "{}\n{}",
            to_armored(&other_key.sign_detached(CONTENTS)),
            to_armored(&key.sign_detached(CONTENTS))
        );

        assert_eq!(
            verify(signatures, key.armored_public()).unwrap(),
            [key.subkey_fingerprint()]
        );
    }

    #[test]
    fn rejects_signature_of_unlisted_key() {
        let key = create_key(1);
        let other_key = create_key(10);

        assert_no_match(verify(other_key.sign(CONTENTS), key.armored_public()));

        // Even if it claims to be issued by a listed key
        let issuer = &key.public.public_subkeys[0];
        let signature = other_key.sign_with_subpackets(
            CONTENTS,
            SubpacketConfig::UserDefined {
                hashed: vec![
                    Subpacket::regular(SubpacketData::IssuerFingerprint(issuer.fingerprint()))
                        .unwrap(),
                    Subpacket::regular(SubpacketData::SignatureCreationTime(Timestamp::now()))
                        .unwrap(),
                ],
                unhashed: vec![
                    Subpacket::regular(SubpacketData::IssuerKeyId(issuer.legacy_key_id())).unwrap(),
                ],
            },
        );

        assert_no_match(verify(to_binary(&signature), key.armored_public()));
    }

    #[test]
    fn tries_every_key_for_signature_without_issuer() {
        let other_key = create_key(10);
        let key = create_key(20);
        let signature = to_binary(&key.sign_with_subpackets(
            CONTENTS,
            SubpacketConfig::UserDefined {
                hashed: vec![
                    Subpacket::regular(SubpacketData::SignatureCreationTime(Timestamp::now()))
                        .unwrap(),
                ],
                unhashed: vec![],
            },
        ));

        assert_eq!(
            verify(
                &signature,
                format!("{}\n{}", other_key.armored_public(), key.armored_public())
            )
            .unwrap(),
            [key.subkey_fingerprint()]
        );
        assert_no_match(verify(&signature, other_key.armored_public()));
    }

    #[test]
    fn rejects_signatures_that_are_not_over_a_document() {
        let key = create_key(1);
        let subkey = &key.secret.secret_subkeys[0].key;

        for (typ, verified) in [
            (SignatureType::Binary, true),
            (SignatureType::Text, true),
            (SignatureType::Standalone, false),
            (SignatureType::Timestamp, false),
            (SignatureType::CertGeneric, false),
            (SignatureType::CertPositive, false),
            (SignatureType::KeyBinding, false),
            (SignatureType::Key, false),
            (SignatureType::ThirdParty, false),
        ] {
            let mut config = SignatureConfig::v4(typ, subkey.algorithm(), HashAlgorithm::Sha256);
            config.hashed_subpackets = vec![
                Subpacket::regular(SubpacketData::IssuerFingerprint(subkey.fingerprint())).unwrap(),
            ];

            // Our dependency refuses to create these, so hash the contents like
            // it does for a document, so that only the type differs
            let mut hasher = config.hash_alg.new_hasher().unwrap();
            hasher.update(CONTENTS);

            let length = config.hash_signature_data(&mut hasher).unwrap();
            hasher.update(&config.trailer(length).unwrap());

            let hash = hasher.finalize();
            let bytes =
                SigningKey::sign(subkey, &Password::empty(), config.hash_alg, &hash).unwrap();
            let signature = Signature::from_config(config, [hash[0], hash[1]], bytes).unwrap();
            let result = verify(
                to_binary(&DetachedSignature::new(signature)),
                key.armored_public(),
            );

            if verified {
                result.unwrap();
            } else {
                assert_no_match(result);
            }
        }
    }

    #[test]
    fn text_signature_only_ignores_line_endings() {
        let key = create_key(1);
        let signature = to_binary(
            &DetachedSignature::sign_text_data(
                &mut StdRng::seed_from_u64(100),
                &key.secret.secret_subkeys[0].key,
                &Password::empty(),
                HashAlgorithm::Sha256,
                b"one\ntwo\n".as_slice(),
            )
            .unwrap(),
        );

        for (contents, verified) in [
            ("one\ntwo\n", true),
            ("one\r\ntwo\r\n", true),
            ("one\rtwo\r", false),
            ("one\ntwo", false),
            ("one\n\ntwo\n", false),
            ("one \ntwo\n", false),
        ] {
            let result = verify_data(
                SubjectData::Bytes(contents.into()),
                &signature,
                vec![key.armored_public()],
            );

            if verified {
                result.unwrap();
            } else {
                assert_no_match(result);
            }
        }
    }

    #[test]
    fn skips_certificate_with_an_invalid_self_signature() {
        let key = create_key(1);
        let other_key = create_key(10);

        // Bound to another primary key
        let mut bad_subkey = other_key.public.clone();
        bad_subkey.public_subkeys[0].signatures = key.public.public_subkeys[0].signatures.clone();

        // User ID signed by another primary key
        let mut bad_user = other_key.public.clone();
        bad_user.details.users = key.public.details.users.clone();

        // No self-signature at all
        let mut no_user = other_key.public.clone();
        no_user.details.users.clear();

        for bad in [bad_subkey, bad_user, no_user] {
            let keyring = format!("{}\n{}", armor_public_key(&bad), key.armored_public());

            assert_eq!(
                verify(key.sign(CONTENTS), &keyring).unwrap(),
                [key.subkey_fingerprint()]
            );

            // But isn't used itself
            assert_no_match(verify(other_key.sign(CONTENTS), &keyring));
            assert!(matches!(
                verify(other_key.sign(CONTENTS), armor_public_key(&bad)),
                Err(ProtoVerifyError::InvalidMaterial {
                    material: "public key",
                    ..
                })
            ));
        }
    }

    #[test]
    fn rejects_subkey_that_is_not_bound_to_its_primary_key() {
        let key = create_key(1);
        let other_key = create_key(10);

        // Moved from another certificate, along with its own binding
        let mut public_key = key.public.clone();
        public_key
            .public_subkeys
            .extend(other_key.public.public_subkeys.clone());

        assert!(verify(other_key.sign(CONTENTS), armor_public_key(&public_key)).is_err());

        // Without any signature
        let mut public_key = key.public.clone();
        public_key.public_subkeys[0].signatures.clear();

        assert_no_match(verify(key.sign(CONTENTS), armor_public_key(&public_key)));

        // Only has a revocation, which our dependency considers to be a valid binding
        let mut config = SignatureConfig::v4(
            SignatureType::SubkeyRevocation,
            key.secret.primary_key.algorithm(),
            HashAlgorithm::Sha256,
        );
        config.hashed_subpackets = vec![
            Subpacket::regular(SubpacketData::SignatureCreationTime(Timestamp::now())).unwrap(),
        ];

        let mut public_key = key.public.clone();
        public_key.public_subkeys[0].signatures = vec![
            config
                .sign_subkey_binding(
                    &key.secret.primary_key,
                    &key.public.primary_key,
                    &Password::empty(),
                    &key.public.public_subkeys[0].key,
                )
                .unwrap(),
        ];

        public_key.verify_bindings().unwrap();
        assert_no_match(verify(key.sign(CONTENTS), armor_public_key(&public_key)));
    }

    #[test]
    fn errors_for_cleartext_format() {
        let key = create_key(1);
        let options = GpgVerifier {
            format: GpgSignatureFormat::Cleartext,
            public_keys: vec![key.armored_public()],
            ..Default::default()
        };

        assert!(matches!(
            verify_gpg(
                &Subject::new("checksums.txt", SubjectData::Bytes(CONTENTS.into())),
                &options,
                &[]
            ),
            Err(ProtoVerifyError::InvalidMaterial { .. })
        ));
    }
}

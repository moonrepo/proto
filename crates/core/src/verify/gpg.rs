use super::verify_error::ProtoVerifyError;
use super::{Material, Subject, SubjectData, VerifierOutcome, get_material};
use pgp::armor::Dearmor;
use pgp::composed::{
    CleartextSignedMessage, Deserializable, DetachedSignature, PacketBodyReader, SignedPublicKey,
    SignedPublicSubKey,
};
use pgp::crypto::hash::HashAlgorithm;
use pgp::errors::Error;
use pgp::packet::{Packet, PacketHeader, PublicKey, Signature, SignatureType, SubpacketData};
use pgp::types::{ExpirationDuration, Fingerprint, KeyDetails, KeyVersion, Tag, Timestamp};
use proto_pdk_api::{GpgExpiry, GpgSignatureFormat, GpgVerifier};
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};
use tracing::debug;

const KIND: &str = "gpg";

const PUBLIC_KEY_ARMOR_BEGIN: &str = "-----BEGIN PGP PUBLIC KEY BLOCK-----";
const PUBLIC_KEY_ARMOR_END: &str = "-----END PGP PUBLIC KEY BLOCK-----";
const SIGNATURE_ARMOR_BEGIN: &str = "-----BEGIN PGP SIGNATURE-----";
const SIGNATURE_ARMOR_END: &str = "-----END PGP SIGNATURE-----";

/// Time of expiration for something that does not expire.
const NEVER: u64 = u64::MAX;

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

/// A packet that may not be valid, or supported by our parser.
struct RawPacket {
    header: PacketHeader,
    body: Vec<u8>,
}

impl RawPacket {
    fn is_public_key(&self) -> bool {
        self.header.tag() == Tag::PublicKey
    }

    /// Whether our parser doesn't support the version, when it's a key.
    fn has_unsupported_key_version(&self) -> bool {
        self.body.first().is_some_and(|version| {
            matches!(
                KeyVersion::from(*version),
                KeyVersion::V5 | KeyVersion::Other(_)
            )
        })
    }
}

/// Split an armored block into its packets, without parsing their contents.
fn split_packets(block: &str) -> Result<Vec<RawPacket>, Error> {
    let mut contents = vec![];
    Dearmor::new(block.as_bytes()).read_to_end(&mut contents)?;

    let mut remaining = contents.as_slice();
    let mut packets = vec![];

    while !remaining.is_empty() {
        let header = PacketHeader::try_from_reader(&mut remaining)?;
        let mut reader = PacketBodyReader::new(header, remaining)?;
        let mut body = vec![];

        // Errors when the packet is cut short
        reader.read_to_end(&mut body)?;
        remaining = reader.into_inner()?;

        // These must be ignored, wherever they are
        if !matches!(header.tag(), Tag::Marker | Tag::Padding) {
            packets.push(RawPacket { header, body });
        }
    }

    Ok(packets)
}

/// Return true if a subkey is damaged, instead of only not being supported by our parser.
fn is_damaged_subkey(error: &Error) -> bool {
    match error {
        Error::InvalidPacketContent { source } => is_damaged_subkey(source),
        // Incomplete, has trailing data, or its point isn't on the curve (the last is Ed25519)
        Error::PacketIncomplete { .. }
        | Error::PacketTooLarge { .. }
        | Error::EllipticCurve { .. }
        | Error::SignatureError { .. } => true,
        _ => false,
    }
}

/// Parse a primary key, and everything that follows it.
fn parse_certificate(raw_packets: &[RawPacket]) -> Result<SignedPublicKey, Error> {
    let mut packets = vec![];

    for raw_packet in raw_packets {
        match Packet::from_reader(raw_packet.header, raw_packet.body.as_slice()) {
            // The other keys can still be used. With this error, our parser also skips
            // the signatures of the subkey.
            Err(Error::InvalidPublicSubkey { source }) if !is_damaged_subkey(&source) => {
                debug!("Skipping GPG subkey that is not supported");

                packets.push(Err(Error::InvalidPublicSubkey { source }));
            }
            // Ignored, as anyone can add packets, like signatures, to a key on a keyserver.
            // When it's the primary key instead, there's no key left below, which is an error.
            Err(Error::PacketIncomplete { .. }) => {}
            Err(Error::InvalidPacketContent { source })
                if matches!(*source, Error::Unsupported { .. }) => {}
            packet => packets.push(Ok(packet?)),
        }
    }

    // There's never more than one key
    SignedPublicKey::from_packets(packets.into_iter().peekable())
        .next()
        .unwrap_or(Err(Error::NoMatchingPacket { backtrace: None }))
}

/// Parse every key that has a supported version. Our parser silently drops what it can't read,
/// including damaged keys, so split the blocks into keys and check their versions ourselves.
fn parse_public_keys(keyring: &str) -> Result<Vec<SignedPublicKey>, ProtoVerifyError> {
    // Parser errors may contain parts of the key, so don't include them
    let handle_error = |_: Error| invalid_public_key("an armored block could not be parsed");
    let mut public_keys = vec![];

    for block in split_armor_blocks(keyring, PUBLIC_KEY_ARMOR_BEGIN, PUBLIC_KEY_ARMOR_END)
        .map_err(invalid_public_key)?
    {
        let packets = split_packets(block).map_err(handle_error)?;

        // Other packets may be the revocation certificate of a key, which has no effect there
        match packets.iter().position(|packet| packet.is_public_key()) {
            Some(0) => {}
            Some(_) => {
                return Err(invalid_public_key(
                    "an armored block does not start with a key",
                ));
            }
            None => {
                return Err(invalid_public_key(
                    "an armored block does not contain a key",
                ));
            }
        };

        for certificate in packets.chunk_by(|_, next| !next.is_public_key()) {
            if certificate[0].has_unsupported_key_version() {
                debug!(
                    version = certificate[0].body[0],
                    "Skipping GPG key with an unsupported version"
                );
            } else {
                public_keys.push(parse_certificate(certificate).map_err(handle_error)?);
            }
        }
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

fn parse_cleartext(contents: &[u8]) -> Result<CleartextSignedMessage, ProtoVerifyError> {
    // Errors if there's text before or after the message, but not when it's between the
    // message and signature, so only its signed text can be trusted
    let message = std::str::from_utf8(contents)
        .ok()
        .and_then(|contents| CleartextSignedMessage::from_string(contents).ok())
        .map(|(message, _)| message)
        .ok_or_else(|| invalid_signature("the file is not a valid cleartext-signed message"))?;

    if message.signatures().is_empty() {
        return Err(invalid_signature("no signatures were found"));
    }

    Ok(message)
}

/// Return the time of expiration in seconds. Both values are 32-bit, so this can't overflow.
fn get_expiration(created_at: Timestamp, duration: ExpirationDuration) -> u64 {
    duration.as_secs().map_or(NEVER, |secs| {
        u64::from(created_at.as_secs()) + u64::from(secs)
    })
}

/// What the owner of a key has declared about it. These must only be read from the hashed
/// area of signatures that verify under the primary key, as anyone can change the rest.
#[derive(Default)]
struct KeyProperties {
    /// Whether the key is for signing documents.
    can_sign: Option<bool>,

    /// When the key expires, in seconds.
    expires_at: Option<u64>,
}

impl KeyProperties {
    /// When signatures disagree, the most restrictive one applies.
    fn from_signatures(key: &impl KeyDetails, signatures: &[&Signature]) -> Self {
        Self {
            can_sign: signatures
                .iter()
                .filter_map(|signature| {
                    // `key_flags()` doesn't tell apart no flags, and an absent subpacket
                    signature
                        .config()?
                        .hashed_subpackets()
                        .find_map(|subpacket| match &subpacket.data {
                            SubpacketData::KeyFlags(flags) => Some(flags.sign()),
                            _ => None,
                        })
                })
                .min(),
            expires_at: signatures
                .iter()
                .filter_map(|signature| signature.key_expiration_time())
                .map(|duration| get_expiration(key.created_at(), duration))
                .min(),
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            can_sign: self.can_sign.or(other.can_sign),
            expires_at: self.expires_at.or(other.expires_at),
        }
    }
}

/// Return the signatures with the latest creation time. There may be multiple, and as
/// anyone can change their order within the certificate, one can't be preferred.
fn filter_newest(mut signatures: Vec<&Signature>) -> Vec<&Signature> {
    let newest = signatures.iter().map(|signature| signature.created()).max();

    signatures.retain(|signature| Some(signature.created()) == newest);
    signatures
}

/// Return the properties of a primary key, or nothing if it has no valid self-signature.
/// Signatures by other keys are common, and are ignored.
fn get_primary_key_properties(certificate: &SignedPublicKey) -> Option<KeyProperties> {
    let key = &certificate.primary_key;

    let direct_signatures = filter_newest(
        certificate
            .details
            .direct_signatures
            .iter()
            .filter(|signature| {
                signature.typ() == Some(SignatureType::Key) && signature.verify_key(key).is_ok()
            })
            .collect(),
    );

    let mut users = vec![];

    for user in &certificate.details.users {
        let (revocations, certifications) = user
            .signatures
            .iter()
            .filter(|signature| {
                signature
                    .verify_certification(key, Tag::UserId, &user.id)
                    .is_ok()
            })
            .partition::<Vec<_>, _>(|signature| {
                signature.typ() == Some(SignatureType::CertRevocation)
            });

        let signatures = filter_newest(certifications);

        let Some(created_at) = signatures.first().map(|signature| signature.created()) else {
            continue;
        };

        // The primary user ID is the most recent that is marked as such,
        // or the most recent of all when none are
        let rank = (
            !revocations
                .iter()
                .any(|revocation| revocation.created() >= created_at),
            signatures.iter().any(|signature| signature.is_primary()),
            created_at,
        );

        users.push((rank, signatures));
    }

    // Properties of version 6 keys are only in direct signatures, so without one,
    // they have been removed
    if direct_signatures.is_empty() && (users.is_empty() || key.version() == KeyVersion::V6) {
        return None;
    }

    let primary_rank = users.iter().map(|(rank, _)| *rank).max();
    let user_signatures = users
        .into_iter()
        .filter(|(rank, _)| Some(*rank) == primary_rank)
        .flat_map(|(_, signatures)| signatures)
        .collect::<Vec<_>>();

    // Direct signatures don't always have every property, for example,
    // when it was only created to name a revoker
    Some(
        KeyProperties::from_signatures(key, &direct_signatures)
            .or(KeyProperties::from_signatures(key, &user_signatures)),
    )
}

/// Return the properties of a subkey, or nothing if it's not bound to the primary key.
fn get_subkey_properties(
    primary_key: &PublicKey,
    subkey: &SignedPublicSubKey,
) -> Option<KeyProperties> {
    let bindings = filter_newest(
        subkey
            .signatures
            .iter()
            .filter(|signature| {
                signature.typ() == Some(SignatureType::SubkeyBinding)
                    && signature
                        .verify_subkey_binding(primary_key, &subkey.key)
                        .is_ok()
            })
            .collect(),
    );

    if bindings.is_empty() {
        return None;
    }

    let properties = KeyProperties::from_signatures(&subkey.key, &bindings);

    // A certificate can bind the subkey of somebody else, and claim its signatures,
    // so the subkey must also have signed the primary key
    if properties.can_sign != Some(false)
        && !bindings.iter().any(|binding| {
            binding.embedded_signature().is_some_and(|signature| {
                signature
                    .verify_primary_key_binding(&subkey.key, primary_key)
                    .is_ok()
            })
        })
    {
        return None;
    }

    Some(properties)
}

/// A primary key, or one of its subkeys, that may have created a signature.
struct Candidate<'a> {
    primary: &'a SignedPublicKey,
    subkey: Option<&'a SignedPublicSubKey>,

    /// Whether the key is for signing documents.
    can_sign: bool,

    /// Whether the key, or its primary key, has been revoked.
    is_revoked: bool,

    /// When the key, or its primary key, expires, in seconds.
    expires_at: u64,
}

/// Why a signature that verifies is still not accepted.
struct Rejection {
    option: Option<&'static str>,
    policy: String,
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

    /// Check a signature that was verified with this key against every policy.
    /// The current time is in seconds.
    fn check_policies(
        &self,
        signature: &Signature,
        options: &GpgVerifier,
        now: u64,
    ) -> Result<(), Rejection> {
        let fingerprint = format!("{:X}", self.fingerprint());
        let reject = |option, policy| Err(Rejection { option, policy });

        if !self.can_sign {
            return reject(None, format!("key {fingerprint} is not for signing"));
        }

        if !options.allow_weak_digests
            && let Some(
                algorithm @ (HashAlgorithm::Md5 | HashAlgorithm::Sha1 | HashAlgorithm::Ripemd160),
            ) = signature.hash_alg()
        {
            return reject(
                Some("allow_weak_digests"),
                format!("it uses the weak digest {algorithm}"),
            );
        }

        if !options.fingerprints.is_empty() {
            let primary_fingerprint = format!("{:X}", self.primary.fingerprint());

            if !options.fingerprints.iter().any(|accepted| {
                let accepted = accepted.replace(char::is_whitespace, "");

                accepted.eq_ignore_ascii_case(&fingerprint)
                    || accepted.eq_ignore_ascii_case(&primary_fingerprint)
            }) {
                return reject(
                    Some("fingerprints"),
                    format!("key {fingerprint} is not an accepted signer"),
                );
            }
        }

        if !options.allow_revoked && self.is_revoked {
            return reject(
                Some("allow_revoked"),
                format!("key {fingerprint} has been revoked"),
            );
        }

        if options.expiry == GpgExpiry::Ignore {
            return Ok(());
        }

        // Something that expires is no longer valid at that exact second
        let option = Some("expiry");
        let Some(created_at) = signature.created() else {
            return reject(option, "it does not have a creation time".into());
        };

        if u64::from(created_at.as_secs()) >= self.expires_at {
            return reject(
                option,
                format!("key {fingerprint} had expired when it was created"),
            );
        }

        if options.expiry == GpgExpiry::Now {
            if now >= self.expires_at {
                return reject(option, format!("key {fingerprint} has expired"));
            }

            if signature
                .signature_expiration_time()
                .is_some_and(|duration| now >= get_expiration(created_at, duration))
            {
                return reject(option, "it has expired".into());
            }
        }

        Ok(())
    }
}

/// Return every key that is proven to belong to its certificate, even if a policy rejects
/// it, so that it can be reported. Our dependency only checks that signatures are valid.
fn get_candidates(public_keys: &[SignedPublicKey]) -> Vec<Candidate<'_>> {
    let mut candidates = vec![];

    for primary in public_keys {
        let primary_key = &primary.primary_key;

        let Some(properties) = get_primary_key_properties(primary) else {
            debug!(
                fingerprint = format!("{:X}", primary.fingerprint()),
                "Skipping GPG certificate without a valid self-signature"
            );

            continue;
        };

        // Applies to the subkeys as well
        let is_revoked = primary
            .details
            .revocation_signatures
            .iter()
            .any(|signature| signature.verify_key(primary_key).is_ok());
        let expires_at = properties.expires_at.unwrap_or(NEVER);

        candidates.push(Candidate {
            primary,
            subkey: None,
            can_sign: properties.can_sign.unwrap_or(true),
            is_revoked,
            expires_at,
        });

        for subkey in &primary.public_subkeys {
            let Some(properties) = get_subkey_properties(primary_key, subkey) else {
                debug!(
                    fingerprint = format!("{:X}", subkey.fingerprint()),
                    "Skipping GPG subkey that is not bound to its primary key"
                );

                continue;
            };

            candidates.push(Candidate {
                primary,
                subkey: Some(subkey),
                can_sign: properties.can_sign.unwrap_or(true),
                is_revoked: is_revoked
                    || subkey.signatures.iter().any(|signature| {
                        signature.typ() == Some(SignatureType::SubkeyRevocation)
                            && signature
                                .verify_subkey_binding(primary_key, &subkey.key)
                                .is_ok()
                    }),
                expires_at: properties.expires_at.unwrap_or(NEVER).min(expires_at),
            });
        }
    }

    candidates
}

/// Return the fingerprint of the first key that verifies one of the signatures,
/// and is accepted by every policy.
fn verify_signatures(
    subject: &Subject,
    signatures: &[Signature],
    candidates: &[Candidate],
    options: &GpgVerifier,
    now: u64,
) -> Result<String, ProtoVerifyError> {
    let mut rejection = None;

    for signature in signatures {
        for candidate in candidates
            .iter()
            .filter(|candidate| candidate.may_have_issued(signature))
        {
            let fingerprint = format!("{:X}", candidate.fingerprint());

            match candidate.verify(signature, subject.reader()?) {
                Ok(()) => match candidate.check_policies(signature, options, now) {
                    Ok(()) => return Ok(fingerprint),
                    // Another signature or key may still pass
                    Err(error) => {
                        debug!(
                            fingerprint,
                            reason = error.policy,
                            "GPG signature was rejected"
                        );

                        rejection.get_or_insert(error);
                    }
                },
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

    let file = subject.name.clone();

    Err(match rejection {
        Some(Rejection { option, policy }) => ProtoVerifyError::RejectedByPolicy {
            file,
            kind: KIND,
            option,
            policy,
        },
        None => ProtoVerifyError::NoMatchingKey { file, kind: KIND },
    })
}

/// Verify that a signature was created for the subject by one of the public keys.
pub(super) fn verify_gpg(
    subject: &Subject,
    options: &GpgVerifier,
    materials: &[Material],
) -> Result<VerifierOutcome, ProtoVerifyError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();

    verify_gpg_at(subject, options, materials, now.as_secs())
}

fn verify_gpg_at(
    subject: &Subject,
    options: &GpgVerifier,
    materials: &[Material],
    now: u64,
) -> Result<VerifierOutcome, ProtoVerifyError> {
    let mut public_keys = vec![];

    for keyring in &options.public_keys {
        public_keys.extend(parse_public_keys(keyring)?);
    }

    if public_keys.is_empty() {
        return Err(invalid_public_key("no supported keys were found"));
    }

    let candidates = get_candidates(&public_keys);

    if candidates.is_empty() {
        return Err(invalid_public_key(
            "no certificate has a valid self-signature",
        ));
    }

    match options.format {
        GpgSignatureFormat::Detached => {
            let signatures = parse_signatures(&get_material(subject, materials)?.bytes)?;
            let signer = verify_signatures(subject, &signatures, &candidates, options, now)?;

            Ok(VerifierOutcome {
                signers: vec![signer],
                ..Default::default()
            })
        }
        GpgSignatureFormat::Cleartext => {
            let message = parse_cleartext(&subject.bytes()?)?;

            // Verify and return the same bytes, as this is not what's in the file. Lines are
            // unescaped, end in CRLF, and don't have trailing whitespace.
            let text = message.signed_text().into_bytes();
            let signed = Subject::new(&subject.name, SubjectData::Bytes(text.clone()));
            let signer =
                verify_signatures(&signed, message.signatures(), &candidates, options, now)?;

            Ok(VerifierOutcome {
                trusted: Some(text),
                signers: vec![signer],
                ..Default::default()
            })
        }
    }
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
    use pgp::crypto::ecc_curve::ECCCurve;
    use pgp::crypto::public_key::PublicKeyAlgorithm;
    use pgp::packet::{KeyFlags, PacketTrait, RevocationCode, SignatureConfig, Subpacket};
    use pgp::ser::Serialize;
    use pgp::types::{Mpi, Password, SigningKey};
    use proto_pdk_api::Verifier;
    use rand::{SeedableRng, rngs::StdRng};
    use starbase_sandbox::create_empty_sandbox;
    use std::fs;
    use std::num::NonZero;

    const CONTENTS: &[u8] = b"proto gpg verification test";

    /// When keys are created in tests that depend on time.
    const KEY_CREATED: u32 = 1_000;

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

        fn fingerprint(&self) -> String {
            format!("{:X}", self.public.fingerprint())
        }

        /// Create a cleartext-signed message with the subkey.
        pub fn sign_cleartext(&self, contents: &str) -> String {
            CleartextSignedMessage::sign(
                &mut StdRng::seed_from_u64(100),
                contents,
                &self.secret.secret_subkeys[0].key,
                &Password::empty(),
            )
            .unwrap()
            .to_armored_string(ArmorOptions::default())
            .unwrap()
        }

        /// Create a signature with the subkey at a specific time.
        fn sign_at(&self, created_at: u32, subpackets: Vec<SubpacketData>) -> Vec<u8> {
            to_binary(&DetachedSignature::new(
                create_config(SignatureType::Binary, created_at, subpackets)
                    .sign(
                        &self.secret.secret_subkeys[0].key,
                        &Password::empty(),
                        CONTENTS,
                    )
                    .unwrap(),
            ))
        }

        /// Create a direct signature, or a revocation, of the primary key.
        fn sign_primary_key(&self, config: SignatureConfig) -> Signature {
            self.sign_primary_key_of(self, config)
        }

        fn sign_primary_key_of(&self, other: &TestKey, config: SignatureConfig) -> Signature {
            config
                .sign_key(
                    &self.secret.primary_key,
                    &Password::empty(),
                    &other.public.primary_key,
                )
                .unwrap()
        }

        /// Create a certification of the first user ID, or a revocation of it.
        fn sign_user(&self, config: SignatureConfig) -> Signature {
            self.sign_user_of(self, config)
        }

        fn sign_user_of(&self, other: &TestKey, config: SignatureConfig) -> Signature {
            config
                .sign_certification_third_party(
                    &self.secret.primary_key,
                    &Password::empty(),
                    &other.public.primary_key,
                    Tag::UserId,
                    &other.public.details.users[0].id,
                )
                .unwrap()
        }

        /// Create a binding of the subkey to the primary key, or a revocation of it.
        fn sign_subkey(&self, config: SignatureConfig) -> Signature {
            self.sign_subkey_of(self, config)
        }

        fn sign_subkey_of(&self, other: &TestKey, config: SignatureConfig) -> Signature {
            config
                .sign_subkey_binding(
                    &self.secret.primary_key,
                    &self.public.primary_key,
                    &Password::empty(),
                    &other.public.public_subkeys[0].key,
                )
                .unwrap()
        }

        /// Create the signature that a binding requires from the subkey.
        fn back_signature(&self) -> SubpacketData {
            SubpacketData::EmbeddedSignature(Box::new(
                self.secret.secret_subkeys[0]
                    .key
                    .sign_primary_key_binding(
                        &mut StdRng::seed_from_u64(100),
                        &self.public.primary_key,
                        &Password::empty(),
                    )
                    .unwrap(),
            ))
        }

        /// Replace the bindings of the subkey.
        fn with_bindings(&self, signatures: Vec<Signature>) -> SignedPublicKey {
            let mut public_key = self.public.clone();
            public_key.public_subkeys[0].signatures = signatures;
            public_key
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
        create_key_with(seed, |_, _| {})
    }

    fn create_key_with(
        seed: u64,
        configure: impl FnOnce(&mut SecretKeyParamsBuilder, &mut SubkeyParamsBuilder),
    ) -> TestKey {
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
            .primary_user_id("Proto Test <test@moonrepo.dev>".into());

        configure(&mut params, &mut signing_subkey);

        let secret = params
            .subkeys(vec![signing_subkey.build().unwrap()])
            .build()
            .unwrap()
            .generate(&mut StdRng::seed_from_u64(seed))
            .unwrap();

        TestKey {
            public: SignedPublicKey::from(secret.clone()),
            secret,
        }
    }

    /// The subkey is created at the same time as the primary key.
    fn create_key_at(seed: u64, created_at: u32) -> TestKey {
        create_key_with(seed, |key, subkey| {
            key.created_at(Timestamp::from_secs(created_at));
            subkey.created_at(Timestamp::from_secs(created_at));
        })
    }

    fn create_config(
        typ: SignatureType,
        created_at: u32,
        subpackets: Vec<SubpacketData>,
    ) -> SignatureConfig {
        let mut config =
            SignatureConfig::v4(typ, PublicKeyAlgorithm::EdDSALegacy, HashAlgorithm::Sha256);

        config.hashed_subpackets = [SubpacketData::SignatureCreationTime(Timestamp::from_secs(
            created_at,
        ))]
        .into_iter()
        .chain(subpackets)
        .map(|data| Subpacket::regular(data).unwrap())
        .collect();
        config
    }

    fn create_flags(can_sign: bool) -> SubpacketData {
        let mut flags = KeyFlags::default();
        flags.set_sign(can_sign);
        flags.set_authentication(!can_sign);

        SubpacketData::KeyFlags(flags)
    }

    fn create_duration(secs: u32) -> ExpirationDuration {
        NonZero::new(secs).map_or(
            ExpirationDuration::NoExpiration,
            ExpirationDuration::from_secs,
        )
    }

    fn create_expiry(secs: u32) -> SubpacketData {
        SubpacketData::KeyExpirationTime(create_duration(secs))
    }

    fn armor_public_key(public_key: &SignedPublicKey) -> String {
        public_key
            .to_armored_string(ArmorOptions::default())
            .unwrap()
    }

    /// Packets that may not be valid.
    struct RawPackets(Vec<u8>);

    impl Serialize for RawPackets {
        fn to_writer<W: std::io::Write>(&self, writer: &mut W) -> Result<(), Error> {
            writer.write_all(&self.0)?;

            Ok(())
        }

        fn write_len(&self) -> usize {
            self.0.len()
        }
    }

    fn armor_public_key_block(packets: &impl Serialize) -> String {
        let mut block = vec![];

        armor::write(packets, BlockType::PublicKey, &mut block, None, true).unwrap();

        String::from_utf8(block).unwrap()
    }

    /// Return the packets of a certificate, but with a primary key of version 5.
    fn create_v5_packets(key: &TestKey) -> Vec<u8> {
        let mut packets = key.public.to_bytes().unwrap();
        let header_len = key.public.primary_key.packet_header().write_len();

        assert_eq!(packets[header_len], u8::from(KeyVersion::V4));

        packets[header_len] = KeyVersion::V5.into();
        packets
    }

    fn create_packet(tag: Tag, body: &[u8]) -> Vec<u8> {
        let mut packet = PacketHeader::new_fixed(tag, body.len() as u32)
            .to_bytes()
            .unwrap();

        packet.extend(body);
        packet
    }

    /// Return the packets of the primary key, its details, and the subkey.
    fn split_certificate(key: &TestKey) -> [Vec<u8>; 3] {
        [
            create_packet(Tag::PublicKey, &key.public.primary_key.to_bytes().unwrap()),
            key.public.details.to_bytes().unwrap(),
            key.public.public_subkeys[0].to_bytes().unwrap(),
        ]
    }

    /// Return the packets of a certificate, after changing the contents of its
    /// primary key and subkey. Lengths in the packet headers are always correct.
    fn create_changed_packets(
        key: &TestKey,
        change_primary_key: impl Fn(&mut Vec<u8>),
        change_subkey: impl Fn(&mut Vec<u8>),
    ) -> Vec<u8> {
        let subkey = &key.public.public_subkeys[0];
        let mut primary_body = key.public.primary_key.to_bytes().unwrap();
        let mut subkey_body = subkey.key.to_bytes().unwrap();

        change_primary_key(&mut primary_body);
        change_subkey(&mut subkey_body);

        [
            create_packet(Tag::PublicKey, &primary_body),
            key.public.details.to_bytes().unwrap(),
            create_packet(Tag::PublicSubkey, &subkey_body),
            create_packet(Tag::Signature, &subkey.signatures[0].to_bytes().unwrap()),
        ]
        .concat()
    }

    /// Return keyrings with both certificates, in the same block, and in their own.
    fn create_keyrings(first: &[u8], second: &[u8]) -> Vec<Vec<String>> {
        let [first_block, second_block] =
            [first, second].map(|packets| armor_public_key_block(&RawPackets(packets.into())));

        vec![
            vec![armor_public_key_block(&RawPackets(
                [first, second].concat(),
            ))],
            vec![format!("{first_block}\n{second_block}")],
            vec![first_block, second_block],
        ]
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

    fn verify_with(
        options: &GpgVerifier,
        public_key: &SignedPublicKey,
        signature: impl AsRef<[u8]>,
        now: u32,
    ) -> Result<Vec<String>, ProtoVerifyError> {
        verify_gpg_at(
            &Subject::new("tool.tar.gz", SubjectData::Bytes(CONTENTS.into())),
            &GpgVerifier {
                public_keys: vec![armor_public_key(public_key)],
                ..options.clone()
            },
            &[Material {
                role: "signature",
                name: "tool.tar.gz.sig".into(),
                bytes: signature.as_ref().to_vec(),
            }],
            now.into(),
        )
        .map(|outcome| {
            assert!(outcome.trusted.is_none());
            outcome.signers
        })
    }

    fn verify_default(
        public_key: &SignedPublicKey,
        signature: impl AsRef<[u8]>,
    ) -> Result<Vec<String>, ProtoVerifyError> {
        verify_with(&GpgVerifier::default(), public_key, signature, 0)
    }

    #[track_caller]
    fn assert_rejected<T: std::fmt::Debug>(
        result: Result<T, ProtoVerifyError>,
        expected_option: Option<&str>,
        expected_policy: &str,
    ) {
        match result {
            Err(ProtoVerifyError::RejectedByPolicy { option, policy, .. }) => {
                assert_eq!(option, expected_option);
                assert!(policy.contains(expected_policy), "{policy}");
            }
            result => panic!("{result:?}"),
        }
    }

    #[track_caller]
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
        let key = create_key_with(1, |key, _| {
            key.can_sign(true);
        });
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
    fn rejects_keyring_with_a_block_without_keys() {
        let key = create_key(1);
        let revocation = key.sign_primary_key(create_config(
            SignatureType::KeyRevocation,
            KEY_CREATED,
            vec![],
        ));

        // Like `gpg --gen-revoke`, which exports it as a public key
        let block = armor_public_key_block(&DetachedSignature::new(revocation));

        for keyring in [
            block.clone(),
            format!("{}\n{block}", key.armored_public()),
            format!("{block}\n{}", key.armored_public()),
        ] {
            let error = verify(key.sign(CONTENTS), keyring).unwrap_err();

            assert_eq!(
                error.to_string(),
                "Invalid gpg public key: an armored block does not contain a key."
            );
        }

        assert!(matches!(
            verify_data(
                SubjectData::Bytes(CONTENTS.into()),
                key.sign(CONTENTS),
                vec![key.armored_public(), block],
            ),
            Err(ProtoVerifyError::InvalidMaterial { .. })
        ));
    }

    fn set_v5(body: &mut [u8]) {
        body[0] = KeyVersion::V5.into();
    }

    #[track_caller]
    fn assert_invalid_public_key(public_keys: Vec<String>, expected_reason: &str) {
        let key = create_key(1);
        let error = verify_data(
            SubjectData::Bytes(CONTENTS.into()),
            key.sign(CONTENTS),
            public_keys,
        )
        .unwrap_err();

        assert_eq!(
            error.to_string(),
            format!("Invalid gpg public key: {expected_reason}.")
        );
    }

    #[test]
    fn skips_unsupported_key_in_any_position() {
        let key = create_key(1);
        let primary_only_key = create_key_with(1, |key, _| {
            key.can_sign(true);
        });
        let mut primary_only = primary_only_key.public.clone();
        primary_only.public_subkeys.clear();

        let supported = [
            (
                key.public.to_bytes().unwrap(),
                key.sign(CONTENTS),
                key.subkey_fingerprint(),
            ),
            (
                primary_only.to_bytes().unwrap(),
                to_binary(&DetachedSignature::new(
                    create_config(SignatureType::Binary, KEY_CREATED, vec![])
                        .sign(
                            &primary_only_key.secret.primary_key,
                            &Password::empty(),
                            CONTENTS,
                        )
                        .unwrap(),
                )),
                primary_only_key.fingerprint(),
            ),
        ];

        let other_key = create_key(10);
        let mut without_subkeys = create_key(10);
        without_subkeys.public.public_subkeys.clear();

        for unsupported in [
            create_v5_packets(&other_key),
            create_v5_packets(&without_subkeys),
            create_changed_packets(&other_key, |body| set_v5(body), |body| set_v5(body)),
        ] {
            for (packets, signature, fingerprint) in &supported {
                for public_keys in create_keyrings(packets, &unsupported)
                    .into_iter()
                    .chain(create_keyrings(&unsupported, packets))
                {
                    assert_eq!(
                        verify_data(SubjectData::Bytes(CONTENTS.into()), signature, public_keys)
                            .unwrap(),
                        [fingerprint.as_str()]
                    );
                }
            }

            for public_keys in create_keyrings(&unsupported, &unsupported)
                .into_iter()
                .chain([vec![armor_public_key_block(&RawPackets(unsupported))]])
            {
                assert_invalid_public_key(public_keys, "no supported keys were found");
            }
        }
    }

    #[test]
    fn skips_unsupported_subkey() {
        let key = create_key(1);
        let other_key = create_key(10);
        let [primary_key, details, subkey] = split_certificate(&key);
        let [other_primary_key, other_details, _] = split_certificate(&other_key);
        let unsupported_packets = create_changed_packets(&other_key, |_| {}, |body| set_v5(body));
        let unsupported = &unsupported_packets[other_primary_key.len() + other_details.len()..];
        let user = key.public.details.users[0].to_bytes().unwrap();

        for packets in [
            [&primary_key[..], &details, &subkey, unsupported].concat(),
            [&primary_key[..], &details, unsupported, &subkey].concat(),
            // Our parser stops at a user ID that's after a subkey
            [&primary_key[..], &details, &subkey, &user, unsupported].concat(),
        ] {
            // Its signatures are not attached to what comes before it
            let public_keys =
                parse_public_keys(&armor_public_key_block(&RawPackets(packets.clone()))).unwrap();

            assert_eq!(public_keys[0].details, key.public.details);
            assert_eq!(public_keys[0].public_subkeys, key.public.public_subkeys);

            assert_eq!(
                verify(
                    key.sign(CONTENTS),
                    armor_public_key_block(&RawPackets(packets))
                )
                .unwrap(),
                [key.subkey_fingerprint()]
            );
        }
    }

    #[test]
    fn skips_subkey_that_cannot_be_parsed() {
        let key = create_key_with(1, |key, _| {
            key.key_type(KeyType::ECDSA(ECCCurve::Secp256k1))
                .can_sign(true);
        });
        let signature = DetachedSignature::sign_binary_data(
            &mut StdRng::seed_from_u64(100),
            &key.secret.primary_key,
            &Password::empty(),
            HashAlgorithm::Sha256,
            CONTENTS,
        )
        .unwrap();

        let create_body = |version: KeyVersion, algorithm: PublicKeyAlgorithm, params: &[&[u8]]| {
            let mut body = vec![version.into(), 0, 0, 0, 1];

            // Days until it expires
            if version == KeyVersion::V3 {
                body.extend([0, 0]);
            }

            body.push(algorithm.into());
            body.extend(params.concat());
            body
        };
        let create_ec_body = |algorithm, curve: ECCCurve, point: &[u8], kdf: &[u8]| {
            let oid = curve.oid();

            create_body(
                KeyVersion::V4,
                algorithm,
                &[
                    &[oid.len() as u8],
                    &oid,
                    &Mpi::from_slice(point).to_bytes().unwrap(),
                    kdf,
                ],
            )
        };
        let [large, small] = [vec![0xFF; 2048], vec![1, 0, 1]]
            .map(|value| Mpi::from_slice(&value).to_bytes().unwrap());
        let point = [vec![4], vec![1; 64]].concat();
        let compressed_point = [vec![2], vec![1; 32]].concat();
        let kdf = [3, 1, 8, 7];

        for body in [
            // For encryption, next to a primary key with the same curve
            create_ec_body(PublicKeyAlgorithm::ECDH, ECCCurve::Secp256k1, &point, &kdf),
            // For forwarding emails
            create_ec_body(
                PublicKeyAlgorithm::ECDH,
                ECCCurve::Curve25519Legacy,
                &[vec![0x40], vec![1; 32]].concat(),
                &[&[23, 0xFF, 8, 7][..], &[1; 20]].concat(),
            ),
            create_ec_body(
                PublicKeyAlgorithm::ECDH,
                ECCCurve::P256,
                &compressed_point,
                &kdf,
            ),
            create_ec_body(
                PublicKeyAlgorithm::ECDSA,
                ECCCurve::P256,
                &compressed_point,
                &[],
            ),
            // Larger than what is supported
            create_body(KeyVersion::V4, PublicKeyAlgorithm::RSA, &[&large, &small]),
            // Only RSA is supported for this version
            create_body(
                KeyVersion::V3,
                PublicKeyAlgorithm::ElgamalEncrypt,
                &[&large, &small, &small],
            ),
            create_body(KeyVersion::V5, PublicKeyAlgorithm::RSA, &[&large, &small]),
        ] {
            let change_subkey = |subkey: &mut Vec<u8>| *subkey = body.clone();

            let block = armor_public_key_block(&RawPackets(create_changed_packets(
                &key,
                |_| {},
                change_subkey,
            )));

            assert!(
                parse_public_keys(&block).unwrap()[0]
                    .public_subkeys
                    .is_empty()
            );
            assert_eq!(
                verify(to_binary(&signature), block).unwrap(),
                [key.fingerprint()]
            );
        }
    }

    #[test]
    fn errors_for_damaged_key() {
        let good = create_key(1).public.to_bytes().unwrap();
        let key = create_key_with(10, |key, subkey| {
            key.key_type(KeyType::ECDSA(ECCCurve::P256));
            subkey.key_type(KeyType::ECDSA(ECCCurve::P256));
        });
        let ed25519_key = create_key(20);
        let keep = |_: &mut Vec<u8>| {};
        let truncate = |body: &mut Vec<u8>| {
            body.pop();
        };
        let clear = |body: &mut Vec<u8>| body.clear();
        let extend = |body: &mut Vec<u8>| body.push(0);
        let move_off_curve = |body: &mut Vec<u8>| *body.last_mut().unwrap() ^= 1;
        // Our parser reports this as unsupported, but the version is supported
        let compress_point = |body: &mut Vec<u8>| {
            let index = body.len() - 65;

            assert_eq!(body[index], 4);
            body[index] = 2;
        };
        let replace_ed25519_point = |body: &mut Vec<u8>| {
            let index = body.len() - 32;

            body[index..].fill(0);
            body[index] = 2;
        };

        for damaged in [
            create_changed_packets(&key, truncate, keep),
            create_changed_packets(&key, clear, keep),
            create_changed_packets(&key, extend, keep),
            create_changed_packets(&key, move_off_curve, keep),
            create_changed_packets(&key, compress_point, keep),
            create_changed_packets(&key, keep, truncate),
            create_changed_packets(&key, keep, clear),
            create_changed_packets(&key, keep, extend),
            create_changed_packets(&key, keep, move_off_curve),
            create_changed_packets(&ed25519_key, replace_ed25519_point, keep),
            create_changed_packets(&ed25519_key, keep, replace_ed25519_point),
        ] {
            for public_keys in create_keyrings(&good, &damaged)
                .into_iter()
                .chain(create_keyrings(&damaged, &good))
                .chain([vec![armor_public_key_block(&RawPackets(damaged))]])
            {
                assert_invalid_public_key(public_keys, "an armored block could not be parsed");
            }
        }
    }

    #[test]
    fn errors_for_packets_before_a_key() {
        let key = create_key(1);
        let packets = key.public.to_bytes().unwrap();
        let revocation = key.sign_primary_key(create_config(
            SignatureType::KeyRevocation,
            KEY_CREATED,
            vec![],
        ));

        for other in [
            DetachedSignature::new(revocation).to_bytes().unwrap(),
            key.public.details.users[0].to_bytes().unwrap(),
            create_packet(Tag::Trust, b"test"),
        ] {
            assert_invalid_public_key(
                vec![armor_public_key_block(&RawPackets(
                    [&other[..], &packets].concat(),
                ))],
                "an armored block does not start with a key",
            );
        }
    }

    #[test]
    fn ignores_other_packets_of_a_key() {
        let key = create_key(1);
        let marker = create_packet(Tag::Marker, b"PGP");
        let padding = create_packet(Tag::Padding, b"test");
        let [primary_key, details, subkey] = split_certificate(&key);

        let mut signature = key.public.details.users[0].signatures[0]
            .to_bytes()
            .unwrap();
        signature.truncate(10);

        let with_packet = |tag, body: &[u8]| {
            [
                &primary_key[..],
                &details,
                &create_packet(tag, body),
                &subkey,
            ]
            .concat()
        };

        for packets in [
            // Anywhere, even before the key
            [&marker[..], &padding, &primary_key, &details, &subkey].concat(),
            [
                &primary_key[..],
                &marker,
                &details,
                &padding,
                &subkey,
                &marker,
            ]
            .concat(),
            // Unknown version or type
            with_packet(Tag::Signature, &[100, 1, 2, 3]),
            with_packet(Tag::UserAttribute, &[2, 100, 1]),
            // Incomplete
            with_packet(Tag::Signature, &signature),
            with_packet(Tag::UserAttribute, &[100, 1, 16, 0, 1, 1]),
            // Not critical
            with_packet(Tag::from(40), b"test"),
            with_packet(Tag::from(60), b"test"),
        ] {
            assert_eq!(
                verify(
                    key.sign(CONTENTS),
                    armor_public_key_block(&RawPackets(packets))
                )
                .unwrap(),
                [key.subkey_fingerprint()]
            );
        }

        assert_invalid_public_key(
            vec![armor_public_key_block(&RawPackets(
                [&marker[..], &padding].concat(),
            ))],
            "an armored block does not contain a key",
        );

        // Must be an error when it's unknown
        assert_invalid_public_key(
            vec![armor_public_key_block(&RawPackets(with_packet(
                Tag::from(22),
                b"test",
            )))],
            "an armored block could not be parsed",
        );
    }

    #[test]
    fn errors_for_truncated_key() {
        let key = create_key(1);
        let good = create_key(10).public.to_bytes().unwrap();
        let packets = key.public.to_bytes().unwrap();

        // It's not possible to tell that whole packets are missing
        let mut packet_ends = vec![];

        for len in [
            key.public.primary_key.write_len_with_header(),
            key.public.details.users[0].id.write_len_with_header(),
            key.public.details.users[0].signatures[0].write_len_with_header(),
            key.public.public_subkeys[0].key.write_len_with_header(),
        ] {
            packet_ends.push(packet_ends.last().unwrap_or(&0) + len);
        }

        for len in 0..packets.len() {
            for start in [&[][..], &good] {
                let block = armor_public_key_block(&RawPackets([start, &packets[..len]].concat()));

                assert_eq!(
                    parse_public_keys(&block).is_ok(),
                    packet_ends.contains(&len) || (len == 0 && !start.is_empty()),
                    "{len}"
                );
            }
        }

        // And of the armor, with or without its footer
        let block = key.armored_public();
        let block = block.trim_end();

        for len in 0..block.len() {
            assert!(
                len == 0 || parse_public_keys(&block[..len]).is_err(),
                "{len}"
            );

            let _ = parse_public_keys(&format!("{}\n{PUBLIC_KEY_ARMOR_END}", &block[..len]));
        }
    }

    #[test]
    fn errors_for_truncated_unsupported_key() {
        let key = create_key(1);
        let signature = key.sign(CONTENTS);
        let other_key = create_key(10);
        let packets = create_v5_packets(&other_key);
        let key_packet_len = other_key.public.primary_key.write_len_with_header();

        for len in 0..packets.len() {
            let block = armor_public_key_block(&RawPackets(packets[..len].to_vec()));

            assert!(verify(&signature, &block).is_err(), "{len}");

            // The key itself is incomplete
            if len < key_packet_len {
                assert!(
                    verify(&signature, format!("{}\n{block}", key.armored_public())).is_err(),
                    "{len}"
                );
            }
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

            let result = verify(other_key.sign(CONTENTS), armor_public_key(&bad));

            // The primary key is still valid when only the subkey is not
            if bad.details == other_key.public.details {
                assert_no_match(result);
            } else {
                assert!(matches!(
                    result,
                    Err(ProtoVerifyError::InvalidMaterial {
                        material: "public key",
                        ..
                    })
                ));
            }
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
    fn rejects_key_that_is_not_for_signing() {
        // Primary key is only for certification
        let key = create_key(1);
        let signature = DetachedSignature::sign_binary_data(
            &mut StdRng::seed_from_u64(100),
            &key.secret.primary_key,
            &Password::empty(),
            HashAlgorithm::Sha256,
            CONTENTS,
        )
        .unwrap();

        assert_rejected(
            verify(to_binary(&signature), key.armored_public()),
            None,
            &key.fingerprint(),
        );

        // Subkey is only for authentication
        let key = create_key_with(1, |_, subkey| {
            subkey.can_sign(false).can_authenticate(true);
        });

        assert_rejected(
            verify(key.sign(CONTENTS), key.armored_public()),
            None,
            "is not for signing",
        );

        // Even when every option is relaxed
        assert_rejected(
            verify_with(
                &GpgVerifier {
                    allow_revoked: true,
                    allow_weak_digests: true,
                    ..Default::default()
                },
                &key.public,
                key.sign(CONTENTS),
                0,
            ),
            None,
            "is not for signing",
        );
    }

    #[test]
    fn accepts_key_without_flags() {
        let key = create_key(1);
        let binding = |subpackets| {
            vec![key.sign_subkey(create_config(
                SignatureType::SubkeyBinding,
                KEY_CREATED,
                subpackets,
            ))]
        };

        verify_default(
            &key.with_bindings(binding(vec![key.back_signature()])),
            key.sign(CONTENTS),
        )
        .unwrap();

        // An empty subpacket is not the same as an absent one
        assert_rejected(
            verify_default(
                &key.with_bindings(binding(vec![
                    key.back_signature(),
                    SubpacketData::KeyFlags(KeyFlags::default()),
                ])),
                key.sign(CONTENTS),
            ),
            None,
            "is not for signing",
        );

        // And for a primary key
        let signature = to_binary(&DetachedSignature::new(
            create_config(SignatureType::Binary, KEY_CREATED, vec![])
                .sign(&key.secret.primary_key, &Password::empty(), CONTENTS)
                .unwrap(),
        ));
        let mut public_key = key.public.clone();
        public_key.details.users[0].signatures = vec![key.sign_user(create_config(
            SignatureType::CertPositive,
            KEY_CREATED,
            vec![],
        ))];

        verify_default(&public_key, signature).unwrap();
    }

    #[test]
    fn requires_subkey_to_sign_its_primary_key() {
        let key = create_key(1);
        let other_key = create_key(10);

        // Our key claims the subkey of another, which `other_key` never agreed to
        for flags in [vec![create_flags(true)], vec![]] {
            for back_signature in [
                None,
                // Agrees to another primary key
                Some(other_key.back_signature()),
                // Created by another subkey
                Some(key.back_signature()),
            ] {
                let mut public_key = key.public.clone();
                public_key.public_subkeys = other_key.public.public_subkeys.clone();
                public_key.public_subkeys[0].signatures = vec![key.sign_subkey_of(
                    &other_key,
                    create_config(
                        SignatureType::SubkeyBinding,
                        KEY_CREATED,
                        flags.iter().cloned().chain(back_signature).collect(),
                    ),
                )];

                assert_no_match(verify_default(&public_key, other_key.sign(CONTENTS)));
            }
        }
    }

    #[test]
    fn does_not_use_older_binding_when_back_signature_is_removed() {
        let key = create_key(1);
        let binding = |created_at, subpackets| {
            create_config(SignatureType::SubkeyBinding, created_at, subpackets)
        };

        let older = key.sign_subkey(binding(1, vec![create_flags(true), key.back_signature()]));
        let mut config = binding(2, vec![create_flags(true), create_expiry(1)]);
        let without = key.sign_subkey(config.clone());

        // It's commonly not in the hashed area, so can be removed by anyone
        config.unhashed_subpackets = vec![Subpacket::regular(key.back_signature()).unwrap()];

        let with = key.sign_subkey(config);

        verify_default(
            &key.with_bindings(vec![older.clone(), with]),
            key.sign(CONTENTS),
        )
        .unwrap();
        assert_no_match(verify_default(
            &key.with_bindings(vec![older, without]),
            key.sign(CONTENTS),
        ));
    }

    #[test]
    fn ignores_signatures_of_other_keys() {
        let key = create_key(1);
        let other_key = create_key(10);
        let mut public_key = key.public.clone();

        // With an issuer, and without, so that it's compared to our key
        for issuer in [
            vec![SubpacketData::IssuerFingerprint(
                other_key.public.fingerprint(),
            )],
            vec![SubpacketData::IssuerFingerprint(key.public.fingerprint())],
            vec![],
        ] {
            // Newer than our signatures, and would reject the key
            let config = |typ| {
                create_config(
                    typ,
                    u32::MAX,
                    [create_flags(false), create_expiry(1)]
                        .into_iter()
                        .chain(issuer.clone())
                        .collect(),
                )
            };

            let user = &mut public_key.details.users[0];
            user.signatures.insert(
                0,
                other_key.sign_user_of(&key, config(SignatureType::CertGeneric)),
            );
            user.signatures
                .push(other_key.sign_user_of(&key, config(SignatureType::CertRevocation)));

            public_key
                .details
                .direct_signatures
                .push(other_key.sign_primary_key_of(&key, config(SignatureType::Key)));
            public_key
                .details
                .revocation_signatures
                .push(other_key.sign_primary_key_of(&key, config(SignatureType::KeyRevocation)));

            let signatures = &mut public_key.public_subkeys[0].signatures;
            signatures.insert(
                0,
                other_key.sign_subkey_of(&key, config(SignatureType::SubkeyBinding)),
            );
            signatures
                .push(other_key.sign_subkey_of(&key, config(SignatureType::SubkeyRevocation)));
        }

        assert!(public_key.verify_bindings().is_err());
        assert_eq!(
            verify_with(
                &GpgVerifier {
                    expiry: GpgExpiry::Now,
                    ..Default::default()
                },
                &public_key,
                key.sign(CONTENTS),
                u32::MAX,
            )
            .unwrap(),
            [key.subkey_fingerprint()]
        );

        // But they can't replace our own
        let mut only_others = public_key.clone();
        only_others.public_subkeys[0]
            .signatures
            .retain(|signature| !key.public.public_subkeys[0].signatures.contains(signature));

        assert_no_match(verify_default(&only_others, key.sign(CONTENTS)));

        let mut only_others = public_key;
        only_others.details.users[0]
            .signatures
            .retain(|signature| !key.public.details.users[0].signatures.contains(signature));

        assert!(matches!(
            verify_default(&only_others, key.sign(CONTENTS)),
            Err(ProtoVerifyError::InvalidMaterial { .. })
        ));
    }

    #[test]
    fn uses_newest_binding_in_any_order() {
        let key = create_key(1);
        let binding = |created_at, can_sign| {
            key.sign_subkey(create_config(
                SignatureType::SubkeyBinding,
                created_at,
                vec![create_flags(can_sign), key.back_signature()],
            ))
        };

        for (first, second, accepted) in [
            (binding(1, false), binding(2, true), true),
            (binding(1, true), binding(2, false), false),
            // Created in the same second, so the most restrictive applies
            (binding(1, true), binding(1, false), false),
        ] {
            for signatures in [
                vec![first.clone(), second.clone()],
                vec![second.clone(), first.clone()],
            ] {
                let result = verify_default(&key.with_bindings(signatures), key.sign(CONTENTS));

                if accepted {
                    result.unwrap();
                } else {
                    assert_rejected(result, None, "is not for signing");
                }
            }
        }
    }

    #[test]
    fn uses_primary_user_id_in_any_order() {
        let key = create_key(1);
        let signature = to_binary(&DetachedSignature::new(
            create_config(SignatureType::Binary, KEY_CREATED, vec![])
                .sign(&key.secret.primary_key, &Password::empty(), CONTENTS)
                .unwrap(),
        ));
        let user = |created_at, is_primary, can_sign, revoked_at: Option<u32>| {
            let mut user = key.public.details.users[0].clone();
            user.signatures = vec![key.sign_user(create_config(
                SignatureType::CertPositive,
                created_at,
                vec![create_flags(can_sign), SubpacketData::IsPrimary(is_primary)],
            ))];
            user.signatures.extend(revoked_at.map(|revoked_at| {
                key.sign_user(create_config(
                    SignatureType::CertRevocation,
                    revoked_at,
                    vec![],
                ))
            }));
            user
        };

        for (first, second, accepted) in [
            // Marked as primary, even when older
            (user(1, true, true, None), user(2, false, false, None), true),
            (
                user(1, true, false, None),
                user(2, false, true, None),
                false,
            ),
            // Most recent of multiple, or no primary
            (user(1, true, false, None), user(2, true, true, None), true),
            (
                user(1, false, true, None),
                user(2, false, false, None),
                false,
            ),
            // Created in the same second
            (user(1, true, true, None), user(1, true, false, None), false),
            // No longer used after it's revoked, unless it was signed again
            (
                user(1, false, true, None),
                user(2, true, false, Some(2)),
                true,
            ),
            (
                user(1, false, true, None),
                user(3, true, false, Some(2)),
                false,
            ),
        ] {
            for users in [
                vec![first.clone(), second.clone()],
                vec![second.clone(), first.clone()],
            ] {
                let mut public_key = key.public.clone();
                public_key.details.users = users;

                let result = verify_default(&public_key, &signature);

                if accepted {
                    result.unwrap();
                } else {
                    assert_rejected(result, None, "is not for signing");
                }
            }
        }
    }

    #[test]
    fn prefers_direct_signature_for_each_property() {
        let key = create_key_at(1, KEY_CREATED);
        let signature = to_binary(&DetachedSignature::new(
            create_config(SignatureType::Binary, KEY_CREATED, vec![])
                .sign(&key.secret.primary_key, &Password::empty(), CONTENTS)
                .unwrap(),
        ));
        let options = GpgVerifier {
            expiry: GpgExpiry::Now,
            ..Default::default()
        };
        let verify = |direct, user| {
            let mut public_key = key.public.clone();
            public_key.details.direct_signatures =
                vec![key.sign_primary_key(create_config(SignatureType::Key, 1, direct))];
            // Newer, but it's not compared to the direct signature
            public_key.details.users[0].signatures =
                vec![key.sign_user(create_config(SignatureType::CertPositive, 2, user))];

            verify_with(&options, &public_key, &signature, KEY_CREATED + 100)
        };

        verify(
            vec![create_flags(true), create_expiry(0)],
            vec![create_flags(false), create_expiry(10)],
        )
        .unwrap();
        assert_rejected(
            verify(vec![create_flags(false)], vec![create_flags(true)]),
            None,
            "is not for signing",
        );

        // Falls back when the direct signature is for something else
        verify(vec![], vec![create_flags(true)]).unwrap();
        assert_rejected(
            verify(vec![], vec![create_flags(false)]),
            None,
            "is not for signing",
        );
        assert_rejected(
            verify(
                vec![create_flags(true)],
                vec![create_flags(true), create_expiry(10)],
            ),
            Some("expiry"),
            "has expired",
        );
    }

    #[test]
    fn requires_direct_signature_for_version_6_key() {
        let key = create_key_with(1, |key, subkey| {
            key.version(KeyVersion::V6).key_type(KeyType::Ed25519);
            subkey.version(KeyVersion::V6).key_type(KeyType::Ed25519);
        });

        verify(key.sign(CONTENTS), key.armored_public()).unwrap();

        // Otherwise the flags of the primary key could be removed
        let mut public_key = key.public.clone();
        public_key.details.direct_signatures.clear();

        assert_eq!(public_key.details.users.len(), 1);
        assert!(matches!(
            verify(key.sign(CONTENTS), armor_public_key(&public_key)),
            Err(ProtoVerifyError::InvalidMaterial { .. })
        ));
    }

    #[test]
    fn ignores_unhashed_subpackets() {
        let key = create_key_at(1, KEY_CREATED);
        let options = GpgVerifier {
            expiry: GpgExpiry::Now,
            ..Default::default()
        };
        let verify = |hashed, unhashed: Vec<SubpacketData>| {
            let mut config = create_config(SignatureType::SubkeyBinding, KEY_CREATED, hashed);
            config.unhashed_subpackets = unhashed
                .into_iter()
                .map(|data| Subpacket::regular(data).unwrap())
                .collect();

            verify_with(
                &options,
                &key.with_bindings(vec![key.sign_subkey(config)]),
                key.sign_at(KEY_CREATED, vec![]),
                KEY_CREATED + 100,
            )
        };

        // Can't relax
        assert_rejected(
            verify(
                vec![create_flags(false)],
                vec![create_flags(true), key.back_signature()],
            ),
            None,
            "is not for signing",
        );
        assert_rejected(
            verify(
                vec![create_flags(true), key.back_signature(), create_expiry(10)],
                vec![create_expiry(0)],
            ),
            Some("expiry"),
            "has expired",
        );

        // Or restrict
        verify(
            vec![create_flags(true), key.back_signature()],
            vec![create_flags(false), create_expiry(10)],
        )
        .unwrap();

        // Or change which signature is the newest
        let mut older = create_config(
            SignatureType::SubkeyBinding,
            1,
            vec![create_flags(true), key.back_signature()],
        );
        older.unhashed_subpackets = vec![
            Subpacket::regular(SubpacketData::SignatureCreationTime(Timestamp::from_secs(
                100,
            )))
            .unwrap(),
        ];
        let newer = create_config(SignatureType::SubkeyBinding, 2, vec![create_flags(false)]);

        assert_rejected(
            verify_default(
                &key.with_bindings(vec![key.sign_subkey(older), key.sign_subkey(newer)]),
                key.sign(CONTENTS),
            ),
            None,
            "is not for signing",
        );
    }

    #[test]
    fn rejects_weak_digests() {
        let key = create_key_with(1, |_, subkey| {
            subkey.key_type(KeyType::Rsa(2048));
        });
        let sign = |algorithm| {
            to_binary(
                &DetachedSignature::sign_binary_data(
                    &mut StdRng::seed_from_u64(100),
                    &key.secret.secret_subkeys[0].key,
                    &Password::empty(),
                    algorithm,
                    CONTENTS,
                )
                .unwrap(),
            )
        };
        let options = GpgVerifier {
            allow_weak_digests: true,
            ..Default::default()
        };

        for (algorithm, name) in [
            (HashAlgorithm::Md5, "MD5"),
            (HashAlgorithm::Sha1, "SHA1"),
            (HashAlgorithm::Ripemd160, "RIPEMD160"),
        ] {
            assert_rejected(
                verify_default(&key.public, sign(algorithm)),
                Some("allow_weak_digests"),
                name,
            );
            verify_with(&options, &key.public, sign(algorithm), 0).unwrap();
        }

        for algorithm in [
            HashAlgorithm::Sha256,
            HashAlgorithm::Sha384,
            HashAlgorithm::Sha512,
        ] {
            verify_default(&key.public, sign(algorithm)).unwrap();
        }

        // The digest is in the signature, while anyone can change the header
        let mut config = SignatureConfig::v4(
            SignatureType::Text,
            PublicKeyAlgorithm::RSA,
            HashAlgorithm::Sha1,
        );
        config.hashed_subpackets = vec![
            Subpacket::regular(SubpacketData::SignatureCreationTime(Timestamp::now())).unwrap(),
        ];

        let message = CleartextSignedMessage::new(
            "text",
            config,
            &key.secret.secret_subkeys[0].key,
            &Password::empty(),
        )
        .unwrap()
        .to_armored_string(ArmorOptions::default())
        .unwrap();

        assert!(message.contains("Hash: SHA1\n"));

        for message in [
            message.replace("Hash: SHA1\n", "Hash: SHA512\n"),
            message.replace("Hash: SHA1\n", ""),
        ] {
            assert_rejected(
                verify_cleartext(&key, &message),
                Some("allow_weak_digests"),
                "SHA1",
            );
        }
    }

    #[test]
    fn rejects_unlisted_fingerprints() {
        let key = create_key(1);
        let other_key = create_key(10);
        let verify = |fingerprints: Vec<String>| {
            verify_with(
                &GpgVerifier {
                    fingerprints,
                    ..Default::default()
                },
                &key.public,
                key.sign(CONTENTS),
                0,
            )
        };

        for fingerprint in [key.fingerprint(), key.subkey_fingerprint()] {
            let spaced = fingerprint
                .as_bytes()
                .chunks(4)
                .map(|chunk| std::str::from_utf8(chunk).unwrap())
                .collect::<Vec<_>>()
                .join(" ");

            for fingerprint in [fingerprint.to_lowercase(), spaced, fingerprint] {
                verify(vec![other_key.fingerprint(), fingerprint]).unwrap();
            }
        }

        for fingerprint in [
            other_key.fingerprint(),
            other_key.subkey_fingerprint(),
            String::new(),
            // Must be in full
            key.fingerprint()[24..].to_owned(),
        ] {
            assert_rejected(
                verify(vec![fingerprint]),
                Some("fingerprints"),
                &key.subkey_fingerprint(),
            );
        }
    }

    #[test]
    fn rejects_revoked_keys() {
        let key = create_key(1);
        let options = GpgVerifier {
            allow_revoked: true,
            ..Default::default()
        };

        for reason in [
            None,
            Some(RevocationCode::NoReason),
            Some(RevocationCode::KeyCompromised),
            Some(RevocationCode::KeySuperseded),
            Some(RevocationCode::KeyRetired),
        ] {
            // Self-signatures that are newer than the revocation don't undo it
            for created_at in [KEY_CREATED, u32::MAX] {
                let config = |typ| {
                    create_config(
                        typ,
                        created_at,
                        reason
                            .map(|code| SubpacketData::RevocationReason(code, "reason".into()))
                            .into_iter()
                            .collect(),
                    )
                };

                let mut revoked_primary = key.public.clone();
                revoked_primary.details.revocation_signatures =
                    vec![key.sign_primary_key(config(SignatureType::KeyRevocation))];

                let mut revoked_subkey = key.public.clone();
                revoked_subkey.public_subkeys[0]
                    .signatures
                    .push(key.sign_subkey(config(SignatureType::SubkeyRevocation)));

                for public_key in [revoked_primary, revoked_subkey] {
                    assert_rejected(
                        verify_default(&public_key, key.sign(CONTENTS)),
                        Some("allow_revoked"),
                        "has been revoked",
                    );
                    verify_with(&options, &public_key, key.sign(CONTENTS), 0).unwrap();
                }
            }
        }
    }

    #[test]
    fn checks_expiry_of_keys() {
        const ACCEPTED: Option<&str> = None;
        const BEFORE: Option<&str> = Some("had expired when it was created");
        const EXPIRED: Option<&str> = Some("has expired");

        let key = create_key_at(1, KEY_CREATED);
        let binding = |subpackets| {
            create_config(
                SignatureType::SubkeyBinding,
                KEY_CREATED,
                [create_flags(true), key.back_signature()]
                    .into_iter()
                    .chain(subpackets)
                    .collect(),
            )
        };

        // Either of them applies to the subkey
        let expiring = |primary_secs, subkey_secs| {
            let mut public_key = key.with_bindings(vec![
                key.sign_subkey(binding(vec![create_expiry(subkey_secs)])),
            ]);
            public_key.details.users[0].signatures = vec![key.sign_user(create_config(
                SignatureType::CertPositive,
                KEY_CREATED,
                vec![create_expiry(primary_secs)],
            ))];
            public_key
        };

        for public_key in [
            expiring(10, 0),
            expiring(0, 10),
            expiring(10, 20),
            expiring(20, 10),
        ] {
            // The key expires at 1010
            for (created_at, now, when_signed, at_now) in [
                (1000, 1009, ACCEPTED, ACCEPTED),
                (1009, 1009, ACCEPTED, ACCEPTED),
                (1009, 1010, ACCEPTED, EXPIRED),
                (1010, 1010, BEFORE, BEFORE),
                (1010, 1000, BEFORE, BEFORE),
                (u32::MAX, u32::MAX, BEFORE, BEFORE),
            ] {
                for (expiry, expected) in [
                    (GpgExpiry::Ignore, ACCEPTED),
                    (GpgExpiry::WhenSigned, when_signed),
                    (GpgExpiry::Now, at_now),
                ] {
                    let result = verify_with(
                        &GpgVerifier {
                            expiry,
                            ..Default::default()
                        },
                        &public_key,
                        key.sign_at(created_at, vec![]),
                        now,
                    );

                    match expected {
                        Some(policy) => assert_rejected(result, Some("expiry"), policy),
                        None => {
                            result.unwrap();
                        }
                    };
                }
            }
        }

        // Never expires
        verify_with(
            &GpgVerifier {
                expiry: GpgExpiry::Now,
                ..Default::default()
            },
            &expiring(0, 0),
            key.sign_at(u32::MAX, vec![]),
            u32::MAX,
        )
        .unwrap();
    }

    #[test]
    fn checks_expiry_of_signatures() {
        let key = create_key_at(1, KEY_CREATED);
        let verify = |expiry, secs, now| {
            verify_with(
                &GpgVerifier {
                    expiry,
                    ..Default::default()
                },
                &key.public,
                key.sign_at(
                    2000,
                    vec![SubpacketData::SignatureExpirationTime(create_duration(
                        secs,
                    ))],
                ),
                now,
            )
        };

        verify(GpgExpiry::Now, 10, 2009).unwrap();
        verify(GpgExpiry::Now, 0, u32::MAX).unwrap();
        verify(GpgExpiry::WhenSigned, 10, 2010).unwrap();
        verify(GpgExpiry::Ignore, 10, 2010).unwrap();
        assert_rejected(
            verify(GpgExpiry::Now, 10, 2010),
            Some("expiry"),
            "it has expired",
        );
    }

    #[test]
    fn uses_current_time_for_expiry() {
        let key = create_key_at(1, KEY_CREATED);
        let now = Timestamp::now().as_secs();
        let verify = |secs| {
            verify_gpg(
                &Subject::new("tool.tar.gz", SubjectData::Bytes(CONTENTS.into())),
                &GpgVerifier {
                    expiry: GpgExpiry::Now,
                    public_keys: vec![key.armored_public()],
                    ..Default::default()
                },
                &[Material {
                    role: "signature",
                    name: "tool.tar.gz.sig".into(),
                    bytes: key.sign_at(
                        now - 1000,
                        vec![SubpacketData::SignatureExpirationTime(create_duration(
                            secs,
                        ))],
                    ),
                }],
            )
        };

        verify(100_000).unwrap();
        assert_rejected(verify(10), Some("expiry"), "it has expired");
    }

    #[test]
    fn expiration_does_not_overflow() {
        let max = u64::from(u32::MAX);

        assert_eq!(
            get_expiration(Timestamp::from_secs(u32::MAX), create_duration(u32::MAX)),
            max + max
        );
        assert_eq!(
            get_expiration(Timestamp::from_secs(10), create_duration(0)),
            NEVER
        );
    }

    #[test]
    fn requires_creation_time_to_check_expiry() {
        let key = create_key(1);
        let signature = to_binary(&key.sign_with_subpackets(
            CONTENTS,
            SubpacketConfig::UserDefined {
                hashed: vec![],
                unhashed: vec![
                    Subpacket::regular(SubpacketData::SignatureCreationTime(Timestamp::now()))
                        .unwrap(),
                ],
            },
        ));

        verify_default(&key.public, &signature).unwrap();

        for expiry in [GpgExpiry::WhenSigned, GpgExpiry::Now] {
            assert_rejected(
                verify_with(
                    &GpgVerifier {
                        expiry,
                        ..Default::default()
                    },
                    &key.public,
                    &signature,
                    0,
                ),
                Some("expiry"),
                "creation time",
            );
        }
    }

    #[test]
    fn rejected_signature_does_not_prevent_another_from_passing() {
        let revoked_key = create_key(1);
        let auth_key = create_key_with(10, |_, subkey| {
            subkey.can_sign(false).can_authenticate(true);
        });
        let key = create_key(20);

        let mut revoked = revoked_key.public.clone();
        revoked.details.revocation_signatures = vec![revoked_key.sign_primary_key(create_config(
            SignatureType::KeyRevocation,
            KEY_CREATED,
            vec![],
        ))];

        let revoked_pair = (armor_public_key(&revoked), revoked_key.sign(CONTENTS));
        let auth_pair = (auth_key.armored_public(), auth_key.sign(CONTENTS));
        let good_pair = (key.armored_public(), key.sign(CONTENTS));
        // Verified by none of the keys
        let bad_pair = (create_key(30).armored_public(), key.sign(b"tampered"));

        let verify = |pairs: [&(String, Vec<u8>); 3]| {
            verify_data(
                SubjectData::Bytes(CONTENTS.into()),
                pairs.map(|(_, signature)| signature.to_owned()).concat(),
                pairs.map(|(public_key, _)| public_key.to_owned()).into(),
            )
        };

        for pairs in [
            [&revoked_pair, &auth_pair, &good_pair],
            [&good_pair, &revoked_pair, &auth_pair],
        ] {
            assert_eq!(verify(pairs).unwrap(), [key.subkey_fingerprint()]);
        }

        // Reports the first that was verified
        assert_rejected(
            verify([&bad_pair, &revoked_pair, &auth_pair]),
            Some("allow_revoked"),
            &revoked_key.subkey_fingerprint(),
        );
        assert_rejected(
            verify([&auth_pair, &bad_pair, &revoked_pair]),
            None,
            &auth_key.subkey_fingerprint(),
        );
    }

    #[test]
    fn tries_every_copy_of_a_key() {
        let key = create_key_at(1, KEY_CREATED);
        let expired = key.with_bindings(vec![key.sign_subkey(create_config(
            SignatureType::SubkeyBinding,
            KEY_CREATED,
            vec![create_flags(true), key.back_signature(), create_expiry(10)],
        ))]);
        let verify = |public_keys| {
            verify_gpg_at(
                &Subject::new("tool.tar.gz", SubjectData::Bytes(CONTENTS.into())),
                &GpgVerifier {
                    expiry: GpgExpiry::Now,
                    public_keys,
                    ..Default::default()
                },
                &[Material {
                    role: "signature",
                    name: "tool.tar.gz.sig".into(),
                    bytes: key.sign_at(KEY_CREATED, vec![]),
                }],
                u64::from(KEY_CREATED) + 100,
            )
        };

        assert_rejected(
            verify(vec![armor_public_key(&expired)]),
            Some("expiry"),
            "has expired",
        );
        verify(vec![armor_public_key(&expired), key.armored_public()]).unwrap();
    }

    #[test]
    fn does_not_reject_by_policy_when_signature_is_not_verified() {
        let key = create_key(1);
        let mut revoked = key.public.clone();
        revoked.details.revocation_signatures = vec![key.sign_primary_key(create_config(
            SignatureType::KeyRevocation,
            KEY_CREATED,
            vec![],
        ))];

        assert_no_match(verify_default(&revoked, key.sign(b"tampered")));
    }

    fn verify_cleartext(
        key: &TestKey,
        contents: impl AsRef<[u8]>,
    ) -> Result<VerifierOutcome, ProtoVerifyError> {
        verify_gpg(
            &Subject::new(
                "checksums.txt",
                SubjectData::Bytes(contents.as_ref().to_vec()),
            ),
            &GpgVerifier {
                format: GpgSignatureFormat::Cleartext,
                public_keys: vec![key.armored_public()],
                ..Default::default()
            },
            &[],
        )
    }

    #[test]
    fn returns_signed_text_of_cleartext_message() {
        let key = create_key(1);
        let message = key.sign_cleartext("one\n- two\n-----three\n\n  four");
        let expected = "one\r\n- two\r\n-----three\r\n\r\n  four";

        assert!(message.contains("\n- - two\n- -----three\n"));

        for message in [
            message.clone(),
            // The line endings, and trailing whitespace, are not signed
            message.replace('\n', "\r\n"),
            message.replace("one\n", "one \t\n"),
        ] {
            let outcome = verify_cleartext(&key, message).unwrap();

            assert_eq!(outcome.signers, [key.subkey_fingerprint()]);
            assert_eq!(
                String::from_utf8(outcome.trusted.unwrap()).unwrap(),
                expected
            );
        }
    }

    #[test]
    fn rejects_tampered_cleartext_message() {
        let key = create_key(1);
        let message = key.sign_cleartext("one\n- two");

        for tampered in [
            message.replace("one", "ONE"),
            message.replace("one", " one"),
            message.replace("one", "one\n"),
            message.replace("- - two", "- two"),
            message.replace("- - two", "- - two\n"),
        ] {
            assert_ne!(tampered, message);
            assert!(matches!(
                verify_cleartext(&key, tampered),
                Err(ProtoVerifyError::NoMatchingKey { .. })
            ));
        }

        assert!(matches!(
            verify_cleartext(&create_key(10), message),
            Err(ProtoVerifyError::NoMatchingKey { .. })
        ));
    }

    #[test]
    fn verifies_any_signature_of_cleartext_message() {
        let key = create_key(1);
        let other_key = create_key(10);
        let message = CleartextSignedMessage::new_many("one\n", |text| {
            Ok([&other_key, &key]
                .map(|key| {
                    create_config(SignatureType::Text, KEY_CREATED, vec![])
                        .sign(
                            &key.secret.secret_subkeys[0].key,
                            &Password::empty(),
                            text.as_bytes(),
                        )
                        .unwrap()
                })
                .into())
        })
        .unwrap()
        .to_armored_string(ArmorOptions::default())
        .unwrap();

        for key in [key, other_key] {
            assert_eq!(
                verify_cleartext(&key, &message).unwrap().signers,
                [key.subkey_fingerprint()]
            );
        }
    }

    #[test]
    fn errors_for_invalid_cleartext_message() {
        let key = create_key(1);
        let message = key.sign_cleartext("one\n");
        let signature = &message[message.find(SIGNATURE_ARMOR_BEGIN).unwrap()..];

        for contents in [
            vec![],
            b"one\n".to_vec(),
            vec![0xFF, 0xFE],
            signature.into(),
            key.armored_public().into(),
            // Without any signature
            message.replace(signature, "").into(),
            message
                .replace(
                    signature,
                    &format!("{SIGNATURE_ARMOR_BEGIN}\n\n{SIGNATURE_ARMOR_END}"),
                )
                .into(),
            // Text outside of the message
            format!("two\n{message}").into(),
            format!("{message}two\n").into(),
            format!("{message}{message}").into(),
            message.replace("Hash: ", "NotDashEscaped: ").into(),
            message.replace("Hash: ", "Comment: two\nHash: ").into(),
        ] {
            let result = verify_cleartext(&key, &contents);

            assert!(
                matches!(
                    result,
                    Err(ProtoVerifyError::InvalidMaterial {
                        material: "signature",
                        ..
                    })
                ),
                "{result:?} {}",
                String::from_utf8_lossy(&contents)
            );
        }
    }
}

mod checksum;
mod detect;
mod digest;
mod gpg;
mod legacy;
mod manifest;
mod minisign;
mod verify_error;

pub use detect::*;
pub use digest::*;
pub use legacy::*;
pub use manifest::*;
pub use verify_error::*;

use proto_pdk_api::{Checksum, ChecksumAlgorithm, Verifier, VerifierSource};
use starbase_utils::fs;
use std::borrow::Cow;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use tracing::instrument;

/// Contents of a file being verified.
#[derive(Clone, Debug)]
pub enum SubjectData {
    File(PathBuf),
    Bytes(Vec<u8>),
}

/// A file being verified, either the download itself, or a checksum file.
#[derive(Clone, Debug)]
pub struct Subject {
    /// The name that the file is saved as.
    pub name: String,

    /// Contents of the file.
    pub data: SubjectData,

    /// Digests that have already been computed.
    digests: Vec<Checksum>,
}

impl Subject {
    pub fn new(name: impl Into<String>, data: SubjectData) -> Self {
        Self {
            name: name.into(),
            data,
            digests: vec![],
        }
    }

    /// Return the digest of the file. It's only computed once for each algorithm.
    pub fn digest(&mut self, algorithm: ChecksumAlgorithm) -> Result<Checksum, ProtoVerifyError> {
        if let Some(digest) = self.digests.iter().find(|digest| digest.algo == algorithm) {
            return Ok(digest.clone());
        }

        let digests = hash_reader(self.reader()?, &[algorithm])?;
        self.digests.extend(digests.iter().cloned());

        digests
            .into_iter()
            .next()
            .ok_or_else(|| ProtoVerifyError::unknown_algorithm(algorithm))
    }

    /// Read the file from the start.
    fn reader(&self) -> Result<Box<dyn Read + '_>, ProtoVerifyError> {
        Ok(match &self.data {
            SubjectData::File(path) => {
                Box::new(BufReader::with_capacity(64 * 1024, fs::open_file(path)?))
            }
            SubjectData::Bytes(bytes) => Box::new(bytes.as_slice()),
        })
    }

    /// Return the entire contents of the file.
    fn bytes(&self) -> Result<Cow<'_, [u8]>, ProtoVerifyError> {
        Ok(match &self.data {
            SubjectData::File(path) => Cow::Owned(fs::read_file_bytes(path)?),
            SubjectData::Bytes(bytes) => Cow::Borrowed(bytes),
        })
    }
}

/// Contents of a file, or inline value, that a verifier requires.
#[derive(Clone, Debug)]
pub struct Material {
    /// Role of the source that this was resolved from.
    pub role: &'static str,

    /// The name that the file is saved as.
    pub name: String,

    pub bytes: Vec<u8>,
}

/// A verifier with everything it requires, so that it can run without network access.
#[derive(Clone, Debug)]
pub struct ResolvedVerifier {
    pub verifier: Verifier,

    /// One for each entry in [`Verifier::sources`], in the same order.
    pub materials: Vec<Material>,

    /// One for each verifier in `verify` of a checksum verifier, in the same order.
    pub nested: Vec<ResolvedVerifier>,
}

impl ResolvedVerifier {
    /// A verifier that is invalid, or is missing something that it declares,
    /// must never pass, so check this again right before running it.
    fn ensure_complete(&self, file_name: &str, nested: bool) -> Result<(), ProtoVerifyError> {
        self.verifier.validate(nested)?;

        let unresolved = |reason| ProtoVerifyError::Unresolved {
            file: file_name.to_owned(),
            reason,
        };

        if !self
            .verifier
            .sources()
            .iter()
            .map(|source| source.role)
            .eq(self.materials.iter().map(|material| material.role))
        {
            return Err(unresolved("a file that the verifier requires is missing"));
        }

        if !self
            .verifier
            .nested()
            .iter()
            .eq(self.nested.iter().map(|nested| &nested.verifier))
        {
            return Err(unresolved("a verifier for the checksum file is missing"));
        }

        Ok(())
    }
}

/// Validate every verifier, including nested ones, and return the sources that
/// they require. The sources of a verifier are followed by those nested within it.
pub fn collect_sources(
    verifiers: &[Verifier],
) -> Result<Vec<VerifierSource<'_>>, ProtoVerifyError> {
    fn collect<'a>(
        verifiers: &'a [Verifier],
        nested: bool,
        sources: &mut Vec<VerifierSource<'a>>,
    ) -> Result<(), ProtoVerifyError> {
        for verifier in verifiers {
            verifier.validate(nested)?;
            sources.extend(verifier.sources());
            collect(verifier.nested(), true, sources)?;
        }

        Ok(())
    }

    let mut sources = vec![];
    collect(verifiers, false, &mut sources)?;

    Ok(sources)
}

/// Combine verifiers with their materials, which must have the same order as the
/// sources returned from [`collect_sources`]. If there are too few, the verifiers
/// without them will fail.
pub fn resolve_verifiers(
    verifiers: &[Verifier],
    materials: &mut impl Iterator<Item = Material>,
) -> Vec<ResolvedVerifier> {
    verifiers
        .iter()
        .map(|verifier| ResolvedVerifier {
            verifier: verifier.clone(),
            materials: materials.by_ref().take(verifier.sources().len()).collect(),
            nested: resolve_verifiers(verifier.nested(), materials),
        })
        .collect()
}

/// Return the path to save the file of a verifier as. Names are provided by plugins
/// and URLs, so files may share one, in which case the file is saved in a directory
/// of its own, so that it doesn't replace the download or another file.
pub(crate) fn resolve_material_path(dir: &Path, name: &str, index: usize) -> PathBuf {
    let path = dir.join(name);

    if path.exists() {
        return dir.join(format!("verify-{index}")).join(name);
    }

    path
}

/// Result of a verifier that has passed.
#[derive(Debug, Default)]
struct VerifierOutcome {
    /// The part of the subject that was verified, when it's not all of it.
    trusted: Option<Vec<u8>>,

    /// Fingerprints or key IDs that verified, including those of nested verifiers.
    signers: Vec<String>,

    /// Algorithm of the hash that was compared.
    algorithm: Option<ChecksumAlgorithm>,
}

/// Result of a file that has passed every verifier.
#[derive(Debug)]
pub struct Verified {
    /// The verified file, so that its digests can be reused.
    pub subject: Subject,

    /// Algorithm of the digest to store in the lockfile.
    pub lock_algorithm: ChecksumAlgorithm,

    /// Fingerprints or key IDs that verified, for logging.
    pub signers: Vec<String>,
}

/// Verify a file with every provided verifier, all of which must pass. This is
/// synchronous and reads the file multiple times, so avoid calling it on an async task.
#[instrument(skip_all, fields(name = subject.name))]
pub fn verify_subject(
    mut subject: Subject,
    verifiers: &[ResolvedVerifier],
) -> Result<Verified, ProtoVerifyError> {
    if verifiers.is_empty() {
        return Err(ProtoVerifyError::Unresolved {
            file: subject.name,
            reason: "there are no verifiers",
        });
    }

    let outcomes = run_verifiers(&mut subject, verifiers, false)?;

    // Older versions of proto don't support weak algorithms in a lockfile
    let lock_algorithm = outcomes
        .iter()
        .filter_map(|outcome| outcome.algorithm)
        .find(|algorithm| !algorithm.is_key() && !algorithm.is_weak())
        .unwrap_or(ChecksumAlgorithm::Sha256);

    Ok(Verified {
        subject,
        lock_algorithm,
        signers: outcomes
            .into_iter()
            .flat_map(|outcome| outcome.signers)
            .collect(),
    })
}

/// Run every verifier in order, and stop at the first that fails.
fn run_verifiers(
    subject: &mut Subject,
    verifiers: &[ResolvedVerifier],
    nested: bool,
) -> Result<Vec<VerifierOutcome>, ProtoVerifyError> {
    verifiers
        .iter()
        .map(|resolved| {
            resolved.ensure_complete(&subject.name, nested)?;

            match &resolved.verifier {
                Verifier::Checksum(options) => checksum::verify_checksum(
                    subject,
                    options,
                    &resolved.materials,
                    &resolved.nested,
                ),
                Verifier::Gpg(options) => gpg::verify_gpg(subject, options, &resolved.materials),
                Verifier::Minisign(options) => {
                    minisign::verify_minisign(subject, options, &resolved.materials)
                }
            }
        })
        .collect()
}

/// Return the only file that a verifier requires.
fn get_material<'a>(
    subject: &Subject,
    materials: &'a [Material],
) -> Result<&'a Material, ProtoVerifyError> {
    match materials {
        [material] => Ok(material),
        _ => Err(ProtoVerifyError::Unresolved {
            file: subject.name.clone(),
            reason: "a file that the verifier requires is missing",
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpg::tests::create_key;
    use minisign::tests::{MINISIGN_KEY, MINISIGN_SIGNATURE};
    use proto_pdk_api::{
        ChecksumVerifier, DownloadPrebuiltOutput, GpgSignatureFormat, GpgVerifier, MinisignVerifier,
    };
    use starbase_sandbox::create_empty_sandbox;

    // The minisign signature is for a file with these contents and name
    const CONTENTS: &[u8] = b"test";

    fn create_subject() -> Subject {
        Subject::new("test", SubjectData::Bytes(CONTENTS.into()))
    }

    fn checksum(algorithm: ChecksumAlgorithm) -> ResolvedVerifier {
        ResolvedVerifier {
            verifier: Verifier::checksum(create_subject().digest(algorithm).unwrap()),
            materials: vec![],
            nested: vec![],
        }
    }

    fn signature(verifier: Verifier, bytes: Vec<u8>) -> ResolvedVerifier {
        ResolvedVerifier {
            verifier,
            materials: vec![Material {
                role: "signature",
                name: "test.sig".into(),
                bytes,
            }],
            nested: vec![],
        }
    }

    fn gpg() -> ResolvedVerifier {
        let key = create_key(1);

        signature(
            Verifier::gpg("https://localhost/test.sig", key.armored_public()),
            key.sign(CONTENTS),
        )
    }

    fn minisign() -> ResolvedVerifier {
        signature(
            Verifier::minisign("https://localhost/test.minisig", MINISIGN_KEY),
            MINISIGN_SIGNATURE.into(),
        )
    }

    #[test]
    fn locks_first_supported_algorithm() {
        use ChecksumAlgorithm::*;

        for (verifiers, algorithm) in [
            (vec![checksum(Sha512)], Sha512),
            (vec![checksum(Sha256), checksum(Sha512)], Sha256),
            (vec![checksum(Sha512), checksum(Sha256)], Sha512),
            (vec![gpg()], Sha256),
            (vec![minisign()], Sha256),
            (vec![gpg(), checksum(Sha512)], Sha512),
            (vec![checksum(Md5)], Sha256),
            (vec![checksum(Sha1), checksum(Sha512)], Sha512),
        ] {
            assert_eq!(
                verify_subject(create_subject(), &verifiers)
                    .unwrap()
                    .lock_algorithm,
                algorithm
            );
        }
    }

    #[test]
    fn requires_every_verifier() {
        let mut bad = checksum(ChecksumAlgorithm::Sha256);
        bad.verifier = Verifier::checksum(Checksum::sha256("a".repeat(64)));

        assert_eq!(
            verify_subject(create_subject(), &[gpg(), minisign()])
                .unwrap()
                .signers
                .len(),
            2
        );

        for verifiers in [
            vec![bad.clone(), gpg(), minisign()],
            vec![gpg(), bad.clone(), minisign()],
            vec![gpg(), minisign(), bad],
        ] {
            assert!(matches!(
                verify_subject(create_subject(), &verifiers),
                Err(ProtoVerifyError::MismatchedHash { .. })
            ));
        }
    }

    #[test]
    fn errors_without_verifiers() {
        assert!(matches!(
            verify_subject(create_subject(), &[]),
            Err(ProtoVerifyError::Unresolved { .. })
        ));
    }

    #[test]
    fn errors_for_incomplete_verifiers() {
        for verifier in [gpg(), minisign()] {
            let mut missing = verifier.clone();
            missing.materials.clear();

            let mut extra = verifier.clone();
            extra.materials.extend(verifier.materials.clone());

            let mut other_role = verifier.clone();
            other_role.materials[0].role = "checksum";

            let mut extra_nested = verifier.clone();
            extra_nested.nested.push(verifier.clone());

            for incomplete in [missing, extra, other_role, extra_nested] {
                assert!(matches!(
                    verify_subject(create_subject(), &[verifier.clone(), incomplete]),
                    Err(ProtoVerifyError::Unresolved { .. })
                ));
            }
        }
    }

    #[test]
    fn errors_for_invalid_verifiers() {
        for mut resolved in [gpg(), minisign(), checksum(ChecksumAlgorithm::Sha256)] {
            resolved.verifier = match resolved.verifier {
                Verifier::Checksum(options) => Verifier::Checksum(ChecksumVerifier {
                    hash: None,
                    ..options
                }),
                Verifier::Gpg(options) => Verifier::Gpg(GpgVerifier {
                    public_keys: vec![],
                    ..options
                }),
                Verifier::Minisign(options) => Verifier::Minisign(MinisignVerifier {
                    public_keys: vec![],
                    ..options
                }),
            };

            assert!(matches!(
                verify_subject(create_subject(), &[resolved]),
                Err(ProtoVerifyError::InvalidVerifier { .. })
            ));
        }

        // Only a checksum file can be a cleartext-signed message
        let cleartext = ResolvedVerifier {
            verifier: Verifier::Gpg(GpgVerifier {
                format: GpgSignatureFormat::Cleartext,
                public_keys: vec![create_key(1).armored_public()],
                ..Default::default()
            }),
            materials: vec![],
            nested: vec![],
        };

        assert!(matches!(
            verify_subject(create_subject(), &[cleartext]),
            Err(ProtoVerifyError::InvalidVerifier { .. })
        ));
    }

    fn create_material(source: &VerifierSource<'_>) -> Material {
        Material {
            role: source.role,
            name: source.url.unwrap_or("inline").to_owned(),
            bytes: vec![],
        }
    }

    #[test]
    fn resolves_nested_verifiers_with_their_own_materials() {
        let cleartext = Verifier::Gpg(GpgVerifier {
            format: GpgSignatureFormat::Cleartext,
            public_keys: vec!["key".into()],
            ..Default::default()
        });
        let inline = Verifier::Minisign(MinisignVerifier {
            public_keys: vec!["key".into()],
            signature: Some("signature".into()),
            ..Default::default()
        });
        let verifiers = vec![
            Verifier::Checksum(
                ChecksumVerifier::from_url("a")
                    .signed_by(cleartext)
                    .signed_by(Verifier::gpg("a.sig", "key"))
                    .signed_by(inline),
            ),
            Verifier::checksum(Checksum::sha256("a".repeat(64))),
            Verifier::Checksum(
                ChecksumVerifier::from_url("b").signed_by(Verifier::checksum_url("b.sha256")),
            ),
            Verifier::minisign("c.minisig", "key"),
        ];
        let materials = collect_sources(&verifiers)
            .unwrap()
            .iter()
            .map(create_material)
            .collect::<Vec<_>>();

        let get_names = |resolved: &ResolvedVerifier| {
            resolved
                .materials
                .iter()
                .map(|material| material.name.clone())
                .collect::<Vec<_>>()
        };
        let resolved = resolve_verifiers(&verifiers, &mut materials.clone().into_iter());

        assert_eq!(
            resolved.iter().map(get_names).collect::<Vec<_>>(),
            [vec!["a"], vec![], vec!["b"], vec!["c.minisig"]]
        );
        assert_eq!(
            resolved[0].nested.iter().map(get_names).collect::<Vec<_>>(),
            [vec![], vec!["a.sig"], vec!["inline"]]
        );
        assert_eq!(get_names(&resolved[2].nested[0]), ["b.sha256"]);

        for verifier in &resolved {
            verifier.ensure_complete("tool", false).unwrap();
        }

        // Without the last material
        let resolved = resolve_verifiers(
            &verifiers,
            &mut materials.iter().take(materials.len() - 1).cloned(),
        );

        assert!(resolved[3].ensure_complete("tool", false).is_err());
    }

    #[test]
    fn validates_nested_verifiers_when_collecting_sources() {
        let nest =
            |verifier| Verifier::Checksum(ChecksumVerifier::from_url("a").signed_by(verifier));
        let cleartext = Verifier::Gpg(GpgVerifier {
            format: GpgSignatureFormat::Cleartext,
            public_keys: vec!["key".into()],
            ..Default::default()
        });

        assert!(collect_sources(&[nest(cleartext.clone())]).is_ok());

        for verifier in [
            cleartext,
            nest(Verifier::Gpg(GpgVerifier::default())),
            nest(nest(Verifier::gpg("b", "key"))),
        ] {
            assert!(matches!(
                collect_sources(&[Verifier::checksum_url("valid"), verifier]),
                Err(ProtoVerifyError::InvalidVerifier { .. })
            ));
        }
    }

    #[test]
    fn material_paths_dont_replace_existing_files() {
        let sandbox = create_empty_sandbox();
        let dir = sandbox.path();

        assert_eq!(resolve_material_path(dir, "tool", 0), dir.join("tool"));

        sandbox.create_file("tool", "");

        assert_eq!(
            resolve_material_path(dir, "tool", 0),
            dir.join("verify-0/tool")
        );
        assert_eq!(
            resolve_material_path(dir, "tool", 1),
            dir.join("verify-1/tool")
        );
        assert_eq!(resolve_material_path(dir, "other", 1), dir.join("other"));

        // Depends on the file system, and not on our own comparison
        let is_insensitive = dir.join("TOOL").exists();

        assert_eq!(
            resolve_material_path(dir, "TOOL", 0) == dir.join("TOOL"),
            !is_insensitive
        );
    }

    #[test]
    fn parses_verifiers_from_toml() {
        let output: DownloadPrebuiltOutput = starbase_utils::toml::parse(
            r#"
download_url = "https://localhost/tool.tar.gz"

[[verify]]
type = "checksum"
algorithm = "sha256"
url = "https://localhost/SHASUMS256.txt"

[[verify.verify]]
type = "gpg"
url = "https://localhost/SHASUMS256.txt.sig"
public_keys = ["key"]

[[verify]]
type = "minisign"
url = "https://localhost/tool.minisig"
public_keys = ["key"]
"#,
        )
        .unwrap();

        assert_eq!(
            output.verify,
            [
                Verifier::Checksum(ChecksumVerifier {
                    algorithm: Some(ChecksumAlgorithm::Sha256),
                    ..ChecksumVerifier::from_url("https://localhost/SHASUMS256.txt")
                        .signed_by(Verifier::gpg("https://localhost/SHASUMS256.txt.sig", "key"))
                }),
                Verifier::minisign("https://localhost/tool.minisig", "key"),
            ]
        );
    }

    #[test]
    fn errors_when_file_cannot_be_read() {
        let sandbox = create_empty_sandbox();

        for verifier in [gpg(), minisign(), checksum(ChecksumAlgorithm::Sha256)] {
            let subject = Subject::new("test", SubjectData::File(sandbox.path().join("missing")));

            assert!(matches!(
                verify_subject(subject, std::slice::from_ref(&verifier)),
                Err(ProtoVerifyError::Fs(_))
            ));

            // Folders can be opened, but not read
            #[cfg(unix)]
            {
                let subject = Subject::new("test", SubjectData::File(sandbox.path().into()));

                assert!(matches!(
                    verify_subject(subject, &[verifier]),
                    Err(ProtoVerifyError::Io { .. })
                ));
            }
        }
    }

    #[test]
    fn returns_subject_with_cached_digests() {
        let sandbox = create_empty_sandbox();
        let path = sandbox.path().join("test");
        std::fs::write(&path, CONTENTS).unwrap();

        let mut verified = verify_subject(
            Subject::new("test", SubjectData::File(path.clone())),
            &[checksum(ChecksumAlgorithm::Sha512)],
        )
        .unwrap();

        // Proves that it's not read again
        std::fs::remove_file(path).unwrap();

        assert_eq!(
            verified.subject.digest(verified.lock_algorithm).unwrap(),
            create_subject().digest(ChecksumAlgorithm::Sha512).unwrap()
        );
        assert!(verified.subject.digest(ChecksumAlgorithm::Sha256).is_err());
    }
}

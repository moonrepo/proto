use super::detect::{ChecksumFileKind, detect_algorithm_from_file_name, detect_checksum_file_kind};
use super::manifest::ChecksumManifest;
use super::verify_error::ProtoVerifyError;
use super::{ResolvedVerifier, Subject, get_material, resolve_material_path};
use proto_pdk_api::{
    Checksum, ChecksumAlgorithm, ChecksumVerifier, DownloadPrebuiltOutput, GpgVerifier,
    MinisignVerifier, Verifier,
};
use starbase_utils::fs;
use std::path::{Path, PathBuf};
use warpgate::extract_file_name_from_url;

/// Create a verifier from the deprecated `checksum*` fields, which are only
/// used when `verify` is empty. A checksum file takes precedence over an inline
/// checksum. Returns `None` if neither is set.
///
/// The verifier must still be validated, as a signature without a public key
/// can't be verified, and must not be skipped.
pub fn create_legacy_verifier(output: &DownloadPrebuiltOutput) -> Option<Verifier> {
    let Some(url) = &output.checksum_url else {
        return output.checksum.clone().map(Verifier::checksum);
    };

    let kind = match &output.checksum_name {
        Some(name) => detect_checksum_file_kind(name),
        None => detect_checksum_file_kind(&extract_file_name_from_url(url)),
    };
    let name = output.checksum_name.clone();
    let public_keys = output.checksum_public_key.iter().cloned().collect();
    let url = Some(url.to_owned());

    Some(match kind {
        ChecksumFileKind::Checksum => Verifier::Checksum(ChecksumVerifier {
            name,
            url,
            ..Default::default()
        }),
        ChecksumFileKind::Gpg => Verifier::Gpg(GpgVerifier {
            name,
            public_keys,
            url,
            ..Default::default()
        }),
        ChecksumFileKind::Minisign => Verifier::Minisign(MinisignVerifier {
            name,
            public_keys,
            url,
            ..Default::default()
        }),
    })
}

/// What the plugin's `verify_checksum` function requires, and what is locked
/// once it has verified the download.
#[derive(Debug)]
pub struct LegacyChecksum {
    /// The downloaded checksum or signature file,
    /// or a file that contains the inline hash.
    pub checksum_file: PathBuf,

    /// Digest of the download, to pass to the plugin.
    pub download_checksum: Checksum,

    /// Digest of the download, to store in the lockfile.
    pub lock_checksum: Checksum,
}

impl LegacyChecksum {
    /// Resolve from a verifier that was created with [`create_legacy_verifier`],
    /// and the file that was downloaded for it, if it's not an inline checksum.
    pub fn resolve(
        subject: &mut Subject,
        resolved: &ResolvedVerifier,
        downloaded_file: Option<PathBuf>,
        temp_dir: &Path,
    ) -> Result<Self, ProtoVerifyError> {
        // Only the plugin may know the format of the file,
        // so not being able to detect the algorithm is not an error
        let algorithm = match &resolved.verifier {
            Verifier::Checksum(options) if options.hash.is_some() => options.algorithm,
            Verifier::Checksum(_) => {
                let material = get_material(subject, &resolved.materials)?;

                ChecksumManifest::parse(&material.name, &material.bytes)
                    .lookup(&subject.name, None)
                    .map(|lookup| lookup.algorithm)
                    .ok()
                    .or_else(|| detect_algorithm_from_file_name(&material.name))
            }
            _ => None,
        }
        .unwrap_or(ChecksumAlgorithm::Sha256);

        let download_checksum = subject.digest(algorithm)?;
        let lock_checksum = subject.digest(if algorithm.locks_downloads() {
            algorithm
        } else {
            ChecksumAlgorithm::Sha256
        })?;

        let checksum_file = match (downloaded_file, &resolved.verifier) {
            (Some(file), _) => file,
            (
                None,
                Verifier::Checksum(ChecksumVerifier {
                    hash: Some(hash), ..
                }),
            ) => {
                let file = resolve_material_path(temp_dir, &format!("checksum.{algorithm}"), 0);
                fs::write_file(&file, hash)?;
                file
            }
            _ => {
                return Err(ProtoVerifyError::Unresolved {
                    file: subject.name.clone(),
                    reason: "a file that the verifier requires is missing",
                });
            }
        };

        Ok(Self {
            checksum_file,
            download_checksum,
            lock_checksum,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Material, SubjectData, collect_sources};
    use super::*;
    use starbase_sandbox::create_empty_sandbox;

    const URL: &str = "https://localhost/dist/";

    fn create_output(file_name: &str) -> DownloadPrebuiltOutput {
        DownloadPrebuiltOutput {
            checksum_url: Some(format!("{URL}{file_name}")),
            checksum_public_key: Some("key".into()),
            ..Default::default()
        }
    }

    fn create_subject() -> Subject {
        Subject::new("tool.tar.gz", SubjectData::Bytes(b"test".to_vec()))
    }

    fn digest(algorithm: ChecksumAlgorithm) -> Checksum {
        create_subject().digest(algorithm).unwrap()
    }

    #[test]
    fn creates_nothing_without_a_checksum() {
        assert_eq!(
            create_legacy_verifier(&DownloadPrebuiltOutput::default()),
            None
        );
    }

    #[test]
    fn creates_from_checksum_url() {
        for file_name in ["SHASUMS256.txt", "tool.sha512", "checksums"] {
            assert_eq!(
                create_legacy_verifier(&create_output(file_name)),
                Some(Verifier::checksum_url(format!("{URL}{file_name}")))
            );
        }

        for file_name in ["tool.sig", "tool.asc", "tool.sig?token=a.b"] {
            assert_eq!(
                create_legacy_verifier(&create_output(file_name)),
                Some(Verifier::gpg(format!("{URL}{file_name}"), "key"))
            );
        }

        for file_name in ["tool.minisig", "tool.minisig2"] {
            assert_eq!(
                create_legacy_verifier(&create_output(file_name)),
                Some(Verifier::minisign(format!("{URL}{file_name}"), "key"))
            );
        }
    }

    #[test]
    fn checksum_name_takes_precedence_over_url() {
        let mut output = create_output("download");
        output.checksum_name = Some("tool.sig".into());

        assert_eq!(
            create_legacy_verifier(&output),
            Some(Verifier::Gpg(GpgVerifier {
                name: Some("tool.sig".into()),
                public_keys: vec!["key".into()],
                url: Some(format!("{URL}download")),
                ..Default::default()
            }))
        );

        let mut output = create_output("tool.sig");
        output.checksum_name = Some("checksums".into());

        assert_eq!(
            create_legacy_verifier(&output),
            Some(Verifier::Checksum(ChecksumVerifier {
                name: Some("checksums".into()),
                ..ChecksumVerifier::from_url(format!("{URL}tool.sig"))
            }))
        );
    }

    #[test]
    fn creates_from_inline_checksum() {
        let mut output = DownloadPrebuiltOutput {
            checksum: Some(Checksum::sha512("abc".into())),
            ..Default::default()
        };

        assert_eq!(
            create_legacy_verifier(&output),
            Some(Verifier::Checksum(ChecksumVerifier {
                algorithm: Some(ChecksumAlgorithm::Sha512),
                hash: Some("abc".into()),
                ..Default::default()
            }))
        );

        // Java sets both
        output.checksum_url = Some(format!("{URL}tool.sha256"));

        assert_eq!(
            create_legacy_verifier(&output),
            Some(Verifier::checksum_url(format!("{URL}tool.sha256")))
        );
    }

    #[test]
    fn signatures_without_a_public_key_are_invalid() {
        for file_name in ["tool.sig", "tool.minisig"] {
            let mut output = create_output(file_name);
            output.checksum_public_key = None;

            let verifier = create_legacy_verifier(&output).unwrap();

            assert!(matches!(
                collect_sources(&[verifier]),
                Err(ProtoVerifyError::InvalidVerifier { .. })
            ));
        }
    }

    fn resolve_file(file_name: &str, contents: &str) -> LegacyChecksum {
        let verifier = create_legacy_verifier(&create_output(file_name)).unwrap();
        let role = verifier.sources()[0].role;

        LegacyChecksum::resolve(
            &mut create_subject(),
            &ResolvedVerifier {
                verifier,
                materials: vec![Material {
                    role,
                    name: file_name.into(),
                    bytes: contents.into(),
                }],
                nested: vec![],
            },
            Some("downloaded".into()),
            Path::new("unused"),
        )
        .unwrap()
    }

    #[test]
    fn plugin_receives_digest_in_algorithm_of_checksum_file() {
        use ChecksumAlgorithm::*;

        let sha512 = "a".repeat(128);
        let md5 = "a".repeat(32);

        for (file_name, contents, download, lock) in [
            (
                "tool.sha512",
                format!("{sha512}  tool.tar.gz"),
                Sha512,
                Sha512,
            ),
            ("tool.sha512", "unknown format".into(), Sha512, Sha512),
            (
                "checksums",
                format!("{sha512}  tool.tar.gz"),
                Sha512,
                Sha512,
            ),
            ("checksums", format!("{md5}  tool.tar.gz"), Md5, Sha256),
            ("tool.sha1", String::new(), Sha1, Sha256),
            // Can't be detected
            (
                "checksums",
                format!("{sha512}  other.tar.gz"),
                Sha256,
                Sha256,
            ),
            ("checksums", "unknown format".into(), Sha256, Sha256),
            // Doesn't list hashes
            ("tool.sig", sha512.clone(), Sha256, Sha256),
            ("tool.minisig", md5.clone(), Sha256, Sha256),
        ] {
            let result = resolve_file(file_name, &contents);

            assert_eq!(result.checksum_file, Path::new("downloaded"));
            assert_eq!(result.download_checksum, digest(download), "{file_name}");
            assert_eq!(result.lock_checksum, digest(lock), "{file_name}");
        }
    }

    #[test]
    fn plugin_receives_file_with_inline_hash() {
        use ChecksumAlgorithm::*;

        for (algorithm, lock) in [
            (Md5, Sha256),
            (Sha1, Sha256),
            (Sha256, Sha256),
            (Sha512, Sha512),
        ] {
            let sandbox = create_empty_sandbox();
            let verifier = ResolvedVerifier {
                verifier: Verifier::Checksum(ChecksumVerifier {
                    algorithm: Some(algorithm),
                    hash: Some("abc".into()),
                    ..Default::default()
                }),
                materials: vec![],
                nested: vec![],
            };
            let resolve = || {
                LegacyChecksum::resolve(&mut create_subject(), &verifier, None, sandbox.path())
                    .unwrap()
            };
            let result = resolve();

            assert_eq!(
                result.checksum_file,
                sandbox.path().join(format!("checksum.{algorithm}"))
            );
            assert_eq!(
                std::fs::read_to_string(&result.checksum_file).unwrap(),
                "abc"
            );
            assert_eq!(result.download_checksum, digest(algorithm));
            assert_eq!(result.lock_checksum, digest(lock));

            // The download may have the same name
            std::fs::write(&result.checksum_file, "download").unwrap();

            assert_ne!(resolve().checksum_file, result.checksum_file);
            assert_eq!(
                std::fs::read_to_string(&result.checksum_file).unwrap(),
                "download"
            );
        }
    }

    #[test]
    fn errors_without_a_downloaded_file() {
        for file_name in ["tool.sig", "tool.sha256"] {
            assert!(matches!(
                LegacyChecksum::resolve(
                    &mut create_subject(),
                    &ResolvedVerifier {
                        verifier: create_legacy_verifier(&create_output(file_name)).unwrap(),
                        materials: vec![],
                        nested: vec![],
                    },
                    None,
                    Path::new("unused"),
                ),
                Err(ProtoVerifyError::Unresolved { .. })
            ));
        }
    }
}

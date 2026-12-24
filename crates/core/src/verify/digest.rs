use super::verify_error::ProtoVerifyError;
use md5::Md5;
use proto_pdk_api::{Checksum, ChecksumAlgorithm};
use sha1::Sha1;
use starbase_utils::hash::{
    hex,
    sha256::native::{Digest, Sha256, Sha512},
};
use std::io::{ErrorKind, Read};

enum Hasher {
    Md5(Md5),
    Sha1(Sha1),
    Sha256(Sha256),
    Sha512(Sha512),
}

impl Hasher {
    fn new(algorithm: ChecksumAlgorithm) -> Result<Self, ProtoVerifyError> {
        match algorithm {
            ChecksumAlgorithm::Md5 => Ok(Self::Md5(Md5::new())),
            ChecksumAlgorithm::Sha1 => Ok(Self::Sha1(Sha1::new())),
            ChecksumAlgorithm::Sha256 => Ok(Self::Sha256(Sha256::new())),
            ChecksumAlgorithm::Sha512 => Ok(Self::Sha512(Sha512::new())),
            // These are signatures and not hashes
            ChecksumAlgorithm::Gpg | ChecksumAlgorithm::Minisign => {
                Err(ProtoVerifyError::unknown_algorithm(algorithm))
            }
        }
    }

    fn update(&mut self, data: &[u8]) {
        match self {
            Self::Md5(hasher) => hasher.update(data),
            Self::Sha1(hasher) => hasher.update(data),
            Self::Sha256(hasher) => hasher.update(data),
            Self::Sha512(hasher) => hasher.update(data),
        }
    }

    fn finish(self) -> Checksum {
        match self {
            Self::Md5(hasher) => Checksum::md5(hex::encode(hasher.finalize())),
            Self::Sha1(hasher) => Checksum::sha1(hex::encode(hasher.finalize())),
            Self::Sha256(hasher) => Checksum::sha256(hex::encode(hasher.finalize())),
            Self::Sha512(hasher) => Checksum::sha512(hex::encode(hasher.finalize())),
        }
    }
}

/// Hash the contents of the reader with every provided algorithm, while only
/// reading it once. Checksums are returned in the same order as the algorithms.
pub fn hash_reader<R: Read>(
    mut reader: R,
    algorithms: &[ChecksumAlgorithm],
) -> Result<Vec<Checksum>, ProtoVerifyError> {
    let mut hashers = algorithms
        .iter()
        .map(|algorithm| Hasher::new(*algorithm))
        .collect::<Result<Vec<_>, _>>()?;
    let mut buffer = vec![0u8; 64 * 1024];

    loop {
        let size = match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(size) => size,
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error.into()),
        };

        for hasher in &mut hashers {
            hasher.update(&buffer[..size]);
        }
    }

    Ok(hashers.into_iter().map(Hasher::finish).collect())
}

/// Verify that the digest of a file is one of the expected hashes, ignoring case.
pub fn verify_digest(
    file_name: &str,
    digest: &Checksum,
    expected_hashes: &[String],
) -> Result<(), ProtoVerifyError> {
    let actual = digest.hash.as_deref().unwrap_or_default();

    if !actual.is_empty()
        && expected_hashes
            .iter()
            .any(|expected| expected.eq_ignore_ascii_case(actual))
    {
        return Ok(());
    }

    Err(ProtoVerifyError::MismatchedHash {
        actual: actual.to_owned(),
        expected: expected_hashes.join(" or "),
        file: file_name.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io;

    struct FailingReader(Vec<io::Result<&'static [u8]>>);

    impl Read for FailingReader {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if self.0.is_empty() {
                return Ok(0);
            }

            let data = self.0.remove(0)?;
            buffer[..data.len()].copy_from_slice(data);

            Ok(data.len())
        }
    }

    #[test]
    fn hashes_with_every_algorithm_in_order() {
        assert_eq!(
            hash_reader(
                b"abc".as_slice(),
                &[
                    ChecksumAlgorithm::Sha256,
                    ChecksumAlgorithm::Md5,
                    ChecksumAlgorithm::Sha512,
                    ChecksumAlgorithm::Sha1,
                ]
            )
            .unwrap(),
            vec![
                Checksum::sha256(
                    "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into()
                ),
                Checksum::md5("900150983cd24fb0d6963f7d28e17f72".into()),
                Checksum::sha512(
                    "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f".into()
                ),
                Checksum::sha1("a9993e364706816aba3e25717850c26c9cd0d89d".into()),
            ]
        );
    }

    #[test]
    fn hashes_contents_larger_than_a_chunk() {
        let contents = (0..200_000u32).map(|n| n as u8).collect::<Vec<_>>();

        assert_eq!(
            hash_reader(
                contents.as_slice(),
                &[ChecksumAlgorithm::Md5, ChecksumAlgorithm::Sha256]
            )
            .unwrap(),
            vec![
                Checksum::md5(hex::encode(Md5::digest(&contents))),
                Checksum::sha256(hex::encode(Sha256::digest(&contents))),
            ]
        );
    }

    #[test]
    fn rejects_algorithms_that_are_not_hashes() {
        for algorithm in [ChecksumAlgorithm::Gpg, ChecksumAlgorithm::Minisign] {
            assert!(matches!(
                hash_reader(b"abc".as_slice(), &[ChecksumAlgorithm::Sha256, algorithm]),
                Err(ProtoVerifyError::UnknownAlgorithm { .. })
            ));
        }
    }

    #[test]
    fn retries_interrupted_reads() {
        let reader = FailingReader(vec![
            Ok(b"a"),
            Err(ErrorKind::Interrupted.into()),
            Ok(b"bc"),
        ]);

        assert_eq!(
            hash_reader(reader, &[ChecksumAlgorithm::Md5]).unwrap(),
            vec![Checksum::md5("900150983cd24fb0d6963f7d28e17f72".into())]
        );
    }

    #[test]
    fn errors_for_failed_reads() {
        let reader = FailingReader(vec![Ok(b"abc"), Err(ErrorKind::UnexpectedEof.into())]);

        assert!(matches!(
            hash_reader(reader, &[ChecksumAlgorithm::Md5]),
            Err(ProtoVerifyError::Io { .. })
        ));
    }

    #[test]
    fn verifies_any_expected_hash_ignoring_case() {
        let digest = Checksum::md5("ab".repeat(16));

        verify_digest("tool", &digest, &["cd".repeat(16), "aB".repeat(16)]).unwrap();
    }

    #[test]
    fn errors_for_mismatched_hash() {
        let digest = Checksum::md5("ab".repeat(16));
        let error = verify_digest("tool", &digest, &["cd".repeat(16)]).unwrap_err();

        match error {
            ProtoVerifyError::MismatchedHash {
                actual,
                expected,
                file,
            } => {
                assert_eq!(actual, "ab".repeat(16));
                assert_eq!(expected, "cd".repeat(16));
                assert_eq!(file, "tool");
            }
            error => panic!("{error:?}"),
        };
    }

    #[test]
    fn never_verifies_without_hashes() {
        assert!(verify_digest("tool", &Checksum::md5("ab".repeat(16)), &[]).is_err());
        assert!(verify_digest("tool", &Checksum::md5("".into()), &["".into()]).is_err());
        assert!(verify_digest("tool", &Checksum::gpg("key".into()), &["".into()]).is_err());
    }
}

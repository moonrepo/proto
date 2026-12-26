use proto_pdk_api::{
    Checksum, ChecksumAlgorithm, ChecksumError, DownloadPrebuiltOutput, NativeInstallOutput,
};
use serde_json::json;
use std::str::FromStr;

#[test]
#[should_panic(expected = "MissingAlgorithm")]
fn errors_missing_algo() {
    Checksum::from_str("hash").unwrap();
}

#[test]
#[should_panic(expected = "UnsupportedAlgorithm")]
fn errors_unknown_algo() {
    Checksum::from_str("algo:hash").unwrap();
}

#[test]
fn errors_for_public_keys() {
    let fingerprint = "0123456789ABCDEF0123456789ABCDEF01234567";

    for (value, kind) in [
        (
            "minisign:RWSGOq2NVecA2UPNdBUZykf1CCb147pkmdtYxgb3Ti+JO/wCYvhbAb/U".to_owned(),
            "minisign",
        ),
        (
            "gpg:-----BEGIN PGP PUBLIC KEY BLOCK-----\nkey\n-----END PGP PUBLIC KEY BLOCK-----"
                .into(),
            "gpg",
        ),
        (
            format!("gpg:{fingerprint}:sha256:{}", "a".repeat(64)),
            "gpg",
        ),
        ("gpg:".into(), "gpg"),
        ("minisign:".into(), "minisign"),
    ] {
        match Checksum::from_str(&value) {
            Err(ChecksumError::UnsupportedAlgorithm { kind: actual }) => assert_eq!(actual, kind),
            result => panic!("Expected an unsupported algorithm, received {result:?}"),
        };

        // Must never be read as an output without a checksum,
        // otherwise the install would not be verified
        let message = format!("unsupported checksum algorithm {kind}");

        for error in [
            serde_json::from_value::<Checksum>(json!(value)).unwrap_err(),
            serde_json::from_value::<DownloadPrebuiltOutput>(json!({ "checksum": value }))
                .unwrap_err(),
            serde_json::from_value::<NativeInstallOutput>(json!({ "checksum": value }))
                .unwrap_err(),
        ] {
            assert!(error.to_string().contains(&message), "{error}");
        }
    }
}

#[test]
fn errors_for_empty_hash() {
    for algorithm in [
        ChecksumAlgorithm::Md5,
        ChecksumAlgorithm::Sha1,
        ChecksumAlgorithm::Sha256,
        ChecksumAlgorithm::Sha512,
    ] {
        for value in [format!("{algorithm}:"), format!("{algorithm}: \n")] {
            match Checksum::from_str(&value) {
                Err(ChecksumError::MissingHash { kind }) => assert_eq!(kind, algorithm),
                result => panic!("Expected a missing hash, received {result:?}"),
            };

            assert!(serde_json::from_value::<Checksum>(json!(value)).is_err());
        }
    }
}

#[test]
fn parses_sha256() {
    assert_eq!(
        Checksum::from_str("1a3f59c07a93ae86c43651a497823792ec9cfd754ece50b51354de8e854fcf1e")
            .unwrap(),
        Checksum::sha256("1a3f59c07a93ae86c43651a497823792ec9cfd754ece50b51354de8e854fcf1e".into())
    );

    assert_eq!(
        Checksum::from_str(
            "sha256:1a3f59c07a93ae86c43651a497823792ec9cfd754ece50b51354de8e854fcf1e"
        )
        .unwrap(),
        Checksum::sha256("1a3f59c07a93ae86c43651a497823792ec9cfd754ece50b51354de8e854fcf1e".into())
    );
}

#[test]
fn parses_sha512() {
    assert_eq!(
        Checksum::from_str("85d7de8e96b19a450d4cea0adc09f5bd6ab8a3bff4cfc164a1533f2099b136856ecbba8d1caf33fb738b78513ea34f751a5e30ca962f0072c70e93cded503880")
            .unwrap(),
        Checksum::sha512("85d7de8e96b19a450d4cea0adc09f5bd6ab8a3bff4cfc164a1533f2099b136856ecbba8d1caf33fb738b78513ea34f751a5e30ca962f0072c70e93cded503880".into())
    );

    assert_eq!(
        Checksum::from_str(
            "sha512:85d7de8e96b19a450d4cea0adc09f5bd6ab8a3bff4cfc164a1533f2099b136856ecbba8d1caf33fb738b78513ea34f751a5e30ca962f0072c70e93cded503880"
        )
        .unwrap(),
        Checksum::sha512("85d7de8e96b19a450d4cea0adc09f5bd6ab8a3bff4cfc164a1533f2099b136856ecbba8d1caf33fb738b78513ea34f751a5e30ca962f0072c70e93cded503880".into())
    );
}

#[test]
fn parses_md5() {
    let checksum = Checksum::from_str("md5:098f6bcd4621d373cade4e832627b4f6").unwrap();

    assert_eq!(
        checksum,
        Checksum::md5("098f6bcd4621d373cade4e832627b4f6".into())
    );
    assert_eq!(checksum.to_string(), "md5:098f6bcd4621d373cade4e832627b4f6");
}

#[test]
fn parses_sha1() {
    let checksum = Checksum::from_str("sha1:a94a8fe5ccb19ba61c4c0873d391e987982fbbd3").unwrap();

    assert_eq!(
        checksum,
        Checksum::sha1("a94a8fe5ccb19ba61c4c0873d391e987982fbbd3".into())
    );
    assert_eq!(
        checksum.to_string(),
        "sha1:a94a8fe5ccb19ba61c4c0873d391e987982fbbd3"
    );
}

#[test]
#[should_panic(expected = "MissingAlgorithm")]
fn doesnt_guess_md5_when_untagged() {
    Checksum::from_str("098f6bcd4621d373cade4e832627b4f6").unwrap();
}

#[test]
#[should_panic(expected = "MissingAlgorithm")]
fn doesnt_guess_sha1_when_untagged() {
    Checksum::from_str("a94a8fe5ccb19ba61c4c0873d391e987982fbbd3").unwrap();
}

#[test]
fn classifies_algorithms() {
    for (algorithm, name, is_weak) in [
        (ChecksumAlgorithm::Md5, "md5", true),
        (ChecksumAlgorithm::Sha1, "sha1", true),
        (ChecksumAlgorithm::Sha256, "sha256", false),
        (ChecksumAlgorithm::Sha512, "sha512", false),
    ] {
        assert_eq!(algorithm.to_string(), name);
        assert_eq!(name.parse::<ChecksumAlgorithm>().unwrap(), algorithm);
        assert_eq!(json!(algorithm), json!(name));
        assert_eq!(algorithm.is_weak(), is_weak);

        // What proto v0.65 can load from a lockfile
        assert_eq!(
            algorithm.locks_downloads(),
            matches!(name, "sha256" | "sha512")
        );
    }
}

#[test]
fn orders_algorithms_by_strength() {
    assert!(ChecksumAlgorithm::Md5 < ChecksumAlgorithm::Sha1);
    assert!(ChecksumAlgorithm::Sha1 < ChecksumAlgorithm::Sha256);
    assert!(ChecksumAlgorithm::Sha256 < ChecksumAlgorithm::Sha512);
}

#[test]
fn errors_for_unknown_algorithm_name() {
    for name in ["", "SHA256", "sha3-256", " sha256", "gpg"] {
        match name.parse::<ChecksumAlgorithm>() {
            Err(ChecksumError::UnsupportedAlgorithm { kind }) => assert_eq!(kind, name),
            result => panic!("Expected an unsupported algorithm, received {result:?}"),
        };
    }
}

#[test]
fn validates_hashes() {
    for (algorithm, length) in [
        (ChecksumAlgorithm::Md5, 32),
        (ChecksumAlgorithm::Sha1, 40),
        (ChecksumAlgorithm::Sha256, 64),
        (ChecksumAlgorithm::Sha512, 128),
    ] {
        assert_eq!(algorithm.hash_len(), length);
        assert!(algorithm.is_valid_hash(&"aB".repeat(length / 2)));
        assert!(!algorithm.is_valid_hash(&"a".repeat(length - 1)));
        assert!(!algorithm.is_valid_hash(&"a".repeat(length + 1)));
        assert!(!algorithm.is_valid_hash(&"g".repeat(length)));
        // The right amount of bytes, but not of characters
        assert!(!algorithm.is_valid_hash(&"é".repeat(length / 2)));
    }
}

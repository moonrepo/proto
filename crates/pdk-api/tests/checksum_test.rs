use proto_pdk_api::{Checksum, ChecksumAlgorithm};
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
fn parses_gpg() {
    let public_key =
        "-----BEGIN PGP PUBLIC KEY BLOCK-----\nkey\n-----END PGP PUBLIC KEY BLOCK-----";

    assert_eq!(
        Checksum::from_str(&format!("gpg:{public_key}")).unwrap(),
        Checksum::gpg(public_key.into())
    );
}

#[test]
fn parses_minisign() {
    assert_eq!(
        Checksum::from_str("minisign:RWSGOq2NVecA2UPNdBUZykf1CCb147pkmdtYxgb3Ti+JO/wCYvhbAb/U")
            .unwrap(),
        Checksum::minisign("RWSGOq2NVecA2UPNdBUZykf1CCb147pkmdtYxgb3Ti+JO/wCYvhbAb/U".into())
    );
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
    for (algorithm, name, is_key, is_weak) in [
        (ChecksumAlgorithm::Gpg, "gpg", true, false),
        (ChecksumAlgorithm::Md5, "md5", false, true),
        (ChecksumAlgorithm::Minisign, "minisign", true, false),
        (ChecksumAlgorithm::Sha1, "sha1", false, true),
        (ChecksumAlgorithm::Sha256, "sha256", false, false),
        (ChecksumAlgorithm::Sha512, "sha512", false, false),
    ] {
        assert_eq!(algorithm.to_string(), name);
        assert_eq!(algorithm.is_key(), is_key);
        assert_eq!(algorithm.is_weak(), is_weak);
    }
}

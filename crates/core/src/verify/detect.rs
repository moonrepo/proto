use proto_pdk_api::ChecksumAlgorithm;
use std::path::Path;

/// The kind of file that a legacy `checksum_url` points to.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChecksumFileKind {
    Checksum,
    Gpg,
    Minisign,
}

fn get_extension(file_name: &str) -> Option<&str> {
    Path::new(file_name)
        .extension()
        .and_then(|ext| ext.to_str())
}

/// Detect the algorithm of a checksum file from its extension or file name.
pub fn detect_algorithm_from_file_name(file_name: &str) -> Option<ChecksumAlgorithm> {
    let file_name = file_name.to_lowercase();

    match get_extension(&file_name) {
        Some("md5" | "md5sum") => return Some(ChecksumAlgorithm::Md5),
        Some("sha1" | "sha1sum") => return Some(ChecksumAlgorithm::Sha1),
        Some("sha256" | "sha256sum") => return Some(ChecksumAlgorithm::Sha256),
        Some("sha512" | "sha512sum") => return Some(ChecksumAlgorithm::Sha512),
        _ => {}
    };

    match file_name.as_str() {
        "shasums256.txt" => Some(ChecksumAlgorithm::Sha256),
        "shasums512.txt" => Some(ChecksumAlgorithm::Sha512),
        _ => None,
    }
}

/// Detect the algorithm of a hexadecimal hash from its length. Returns `None`
/// if the value is not a hash.
pub fn detect_algorithm_from_hash(hash: &str) -> Option<ChecksumAlgorithm> {
    if !hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }

    match hash.len() {
        32 => Some(ChecksumAlgorithm::Md5),
        40 => Some(ChecksumAlgorithm::Sha1),
        64 => Some(ChecksumAlgorithm::Sha256),
        128 => Some(ChecksumAlgorithm::Sha512),
        _ => None,
    }
}

/// Detect the algorithm from a label within a checksum file, like `SHA256`.
pub fn detect_algorithm_from_label(label: &str) -> Option<ChecksumAlgorithm> {
    match label.to_lowercase().as_str() {
        "md5" => Some(ChecksumAlgorithm::Md5),
        "sha1" => Some(ChecksumAlgorithm::Sha1),
        "sha256" => Some(ChecksumAlgorithm::Sha256),
        "sha512" => Some(ChecksumAlgorithm::Sha512),
        _ => None,
    }
}

/// Detect whether a legacy checksum file is a signature or a list of hashes,
/// based on its extension.
pub fn detect_checksum_file_kind(file_name: &str) -> ChecksumFileKind {
    match get_extension(&file_name.to_lowercase()) {
        Some("asc" | "sig") => ChecksumFileKind::Gpg,
        Some("minisig" | "minisig2" | "minisign") => ChecksumFileKind::Minisign,
        _ => ChecksumFileKind::Checksum,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_algorithm_from_extension() {
        for (ext, algorithm) in [
            ("md5", ChecksumAlgorithm::Md5),
            ("sha1", ChecksumAlgorithm::Sha1),
            ("sha256", ChecksumAlgorithm::Sha256),
            ("sha512", ChecksumAlgorithm::Sha512),
            ("SHA256", ChecksumAlgorithm::Sha256),
        ] {
            assert_eq!(
                detect_algorithm_from_file_name(&format!("tool.tar.gz.{ext}")),
                Some(algorithm)
            );
            assert_eq!(
                detect_algorithm_from_file_name(&format!("tool.tar.gz.{ext}sum")),
                Some(algorithm)
            );
        }
    }

    #[test]
    fn detects_algorithm_from_file_name() {
        assert_eq!(
            detect_algorithm_from_file_name("SHASUMS256.txt"),
            Some(ChecksumAlgorithm::Sha256)
        );
        assert_eq!(
            detect_algorithm_from_file_name("shasums512.txt"),
            Some(ChecksumAlgorithm::Sha512)
        );
    }

    #[test]
    fn doesnt_detect_algorithm_from_other_file_names() {
        for file_name in ["", "sha256", "checksums.txt", "tool.sha256.txt", "tool.sig"] {
            assert_eq!(detect_algorithm_from_file_name(file_name), None);
        }
    }

    #[test]
    fn detects_algorithm_from_hash_length() {
        for (length, algorithm) in [
            (32, Some(ChecksumAlgorithm::Md5)),
            (40, Some(ChecksumAlgorithm::Sha1)),
            (64, Some(ChecksumAlgorithm::Sha256)),
            (128, Some(ChecksumAlgorithm::Sha512)),
            (0, None),
            (56, None),
            (63, None),
            (65, None),
            (96, None),
        ] {
            assert_eq!(
                detect_algorithm_from_hash(&"aB".repeat(64)[..length]),
                algorithm
            );
        }

        assert_eq!(detect_algorithm_from_hash(&"g".repeat(64)), None);
        // 64 bytes, but not 64 characters
        assert_eq!(detect_algorithm_from_hash(&"é".repeat(32)), None);
    }

    #[test]
    fn detects_checksum_file_kind() {
        for (file_name, kind) in [
            ("tool.tar.gz.asc", ChecksumFileKind::Gpg),
            ("tool.tar.gz.sig", ChecksumFileKind::Gpg),
            ("SHASUMS256.txt.sig", ChecksumFileKind::Gpg),
            ("tool.tar.gz.minisig", ChecksumFileKind::Minisign),
            ("tool.tar.gz.minisig2", ChecksumFileKind::Minisign),
            ("tool.tar.gz.minisign", ChecksumFileKind::Minisign),
            ("tool.tar.gz.sha256", ChecksumFileKind::Checksum),
            ("SHASUMS256.txt", ChecksumFileKind::Checksum),
            ("checksums", ChecksumFileKind::Checksum),
        ] {
            assert_eq!(detect_checksum_file_kind(file_name), kind, "{file_name}");
        }
    }
}

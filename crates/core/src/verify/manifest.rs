use super::detect::{
    detect_algorithm_from_file_name, detect_algorithm_from_hash, detect_algorithm_from_label,
};
use super::verify_error::ProtoVerifyError;
use proto_pdk_api::ChecksumAlgorithm;
use std::mem;

/// A hash listed in a checksum file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestEntry {
    /// The hash, as written in the file.
    pub hash: String,

    /// Name of the file the hash is for, as written in the file.
    pub name: Option<String>,

    /// Algorithm of the hash, if the file explicitly names it.
    pub algorithm: Option<ChecksumAlgorithm>,
}

impl ManifestEntry {
    /// Parse a line in one of the following formats:
    ///
    /// - `<hash>`
    /// - `<hash>  <name>`
    /// - `<hash> <name>`
    /// - `<hash> *<name>`
    fn from_hash_line(line: &str) -> Option<Self> {
        let (hash, name) = match line.split_once(char::is_whitespace) {
            Some((hash, name)) => (hash, Some(name.trim_start().to_owned())),
            None => (line, None),
        };

        detect_algorithm_from_hash(hash)?;

        Some(Self {
            hash: hash.to_owned(),
            name,
            algorithm: None,
        })
    }

    /// Parse a line in the BSD format: `<algorithm> (<name>) = <hash>`
    fn from_bsd_line(line: &str) -> Option<Self> {
        let (label, rest) = line.split_once(" (")?;
        let (name, hash) = rest.rsplit_once(") = ")?;

        Self::from_labeled_hash(label, hash.trim(), Some(name.to_owned()))
    }

    /// Other algorithms have hashes of the same length, like SHA3-256 and SHA-256,
    /// so ignore the entry if we don't support the one it names.
    fn from_labeled_hash(label: &str, hash: &str, name: Option<String>) -> Option<Self> {
        let algorithm = detect_algorithm_from_label(label)?;

        if !algorithm.is_valid_hash(hash) {
            return None;
        }

        Some(Self {
            hash: hash.to_owned(),
            name,
            algorithm: Some(algorithm),
        })
    }

    /// Without a label, the hash may be of any algorithm with the same length.
    fn uses_algorithm(&self, algorithm: ChecksumAlgorithm) -> bool {
        match self.algorithm {
            Some(label) => label == algorithm,
            None => algorithm.is_valid_hash(&self.hash),
        }
    }

    /// Entries without a name apply to every file.
    fn applies_to(&self, file_name: &str) -> bool {
        let Some(name) = self.name.as_deref() else {
            return true;
        };

        // The asterisk denotes binary mode
        let name = name.strip_prefix('*').unwrap_or(name);
        let name = name.strip_prefix("./").unwrap_or(name);

        // Plugins may configure the name as it's written in the file
        let file_name = file_name.strip_prefix("./").unwrap_or(file_name);

        // A name like `dir/` has an empty last component
        if file_name.is_empty() {
            return false;
        }

        // Split on both separators, as the file may have been created on
        // another operating system
        name == file_name || name.rsplit(['/', '\\']).next() == Some(file_name)
    }
}

/// A file hashed with `Get-FileHash` on Windows, which writes each property on its own line.
///
/// <https://learn.microsoft.com/en-us/powershell/module/microsoft.powershell.utility/get-filehash?view=powershell-7.5>
#[derive(Default)]
struct PowershellBlock {
    algorithm: Option<String>,
    hash: Option<String>,

    /// Has a new line wherever PowerShell has wrapped it.
    path: Option<String>,
}

impl PowershellBlock {
    fn property_mut(&mut self, name: &str) -> Option<&mut Option<String>> {
        match name {
            "Algorithm" => Some(&mut self.algorithm),
            "Hash" => Some(&mut self.hash),
            "Path" => Some(&mut self.path),
            _ => None,
        }
    }

    /// The path is empty when a stream was hashed.
    fn path(&self) -> Option<&str> {
        self.path.as_deref().filter(|path| !path.is_empty())
    }

    fn to_entry(&self, name: Option<String>) -> Option<ManifestEntry> {
        let hash = self.hash.as_deref()?;

        if let Some(label) = &self.algorithm {
            return ManifestEntry::from_labeled_hash(label, hash, name);
        }

        detect_algorithm_from_hash(hash)?;

        Some(ManifestEntry {
            hash: hash.to_owned(),
            name,
            algorithm: None,
        })
    }
}

/// The hashes that a checksum file lists for a specific file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManifestLookup {
    /// Algorithm of every hash.
    pub algorithm: ChecksumAlgorithm,

    /// Accepted hashes, any of which may match. Never empty.
    pub hashes: Vec<String>,
}

/// A parsed checksum file.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChecksumManifest {
    /// Name of the checksum file.
    pub name: String,

    /// Every hash listed in the file.
    pub entries: Vec<ManifestEntry>,
}

impl ChecksumManifest {
    /// Parse the contents of a checksum file. Lines that are not a hash are ignored.
    pub fn parse(name: impl Into<String>, contents: &[u8]) -> Self {
        let contents = String::from_utf8_lossy(contents);
        let mut entries = vec![];
        let mut blocks = vec![];
        let mut block = PowershellBlock::default();
        let mut in_path = false;

        // PowerShell may write a byte order mark
        for raw_line in contents.trim_start_matches('\u{feff}').lines() {
            let line = raw_line.trim();

            if line.is_empty() {
                blocks.push(mem::take(&mut block));
                in_path = false;
                continue;
            }

            if let Some((name, value)) = line.split_once(':') {
                let name = name.trim();

                // Without a blank line, the next block starts at a repeated property
                if block
                    .property_mut(name)
                    .is_some_and(|property| property.is_some())
                {
                    blocks.push(mem::take(&mut block));
                }

                if let Some(property) = block.property_mut(name) {
                    *property = Some(value.trim().to_owned());
                    in_path = name == "Path";
                    continue;
                }
            }

            // The other lines of a wrapped path are indented
            let is_wrapped = in_path && raw_line.starts_with(char::is_whitespace);

            if !is_wrapped
                && let Some(entry) = ManifestEntry::from_hash_line(line)
                    .or_else(|| ManifestEntry::from_bsd_line(line))
            {
                entries.push(entry);
                in_path = false;
                continue;
            }

            // Keep where it was wrapped, as a space may have been removed there. A file name
            // that was wrapped then matches nothing, while a part of it could be another file.
            if in_path && let Some(path) = &mut block.path {
                path.push('\n');
                path.push_str(line);
            }
        }

        blocks.push(block);

        // A file is often hashed under another name than it's published as,
        // so ignore the path when nothing else in the checksum file has a name
        let mut paths = blocks.iter().filter_map(PowershellBlock::path);
        let first_path = paths.next();
        let use_paths = entries.iter().any(|entry| entry.name.is_some())
            || paths.any(|path| Some(path) != first_path);

        entries.extend(blocks.iter().filter_map(|block| {
            block.to_entry(block.path().filter(|_| use_paths).map(ToOwned::to_owned))
        }));

        Self {
            name: name.into(),
            entries,
        }
    }

    /// Find the hashes listed for the provided file name. If an algorithm is not
    /// provided, it's detected from the name of the checksum file, and lastly
    /// from the strongest hash that is listed for the file.
    pub fn lookup(
        &self,
        file_name: &str,
        algorithm: Option<ChecksumAlgorithm>,
    ) -> Result<ManifestLookup, ProtoVerifyError> {
        let candidates = self
            .entries
            .iter()
            .filter(|entry| entry.applies_to(file_name))
            .collect::<Vec<_>>();

        let algorithm = algorithm.or_else(|| detect_algorithm_from_file_name(&self.name));
        let missing_error = || ProtoVerifyError::MissingEntry {
            algorithm,
            checksum_file: self.name.clone(),
            file: file_name.to_owned(),
        };

        let algorithm = algorithm
            .or_else(|| {
                candidates
                    .iter()
                    .filter_map(|entry| {
                        entry
                            .algorithm
                            .or_else(|| detect_algorithm_from_hash(&entry.hash))
                    })
                    .max()
            })
            .ok_or_else(missing_error)?;

        // Never compare weaker hashes, otherwise an MD5 collision would be
        // accepted for a file that also lists a SHA-256
        let hashes = candidates
            .into_iter()
            .filter(|entry| entry.uses_algorithm(algorithm))
            .map(|entry| entry.hash.clone())
            .collect::<Vec<_>>();

        if hashes.is_empty() {
            return Err(missing_error());
        }

        Ok(ManifestLookup { algorithm, hashes })
    }
}

#[cfg(test)]
mod tests {
    use super::super::digest::{hash_reader, verify_digest};
    use super::*;

    // Hashes of empty contents
    const MD5: &str = "d41d8cd98f00b204e9800998ecf8427e";
    const SHA1: &str = "da39a3ee5e6b4b0d3255bfef95601890afd80709";
    const SHA256: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const SHA512: &str = "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e";

    #[derive(Debug, PartialEq)]
    enum Outcome {
        Verified(ChecksumAlgorithm),
        Mismatch,
        NoEntry,
    }

    const VERIFIED: Outcome = Outcome::Verified(ChecksumAlgorithm::Sha256);

    /// Verify an empty download named `file_name`.
    fn verify_with(
        manifest_name: &str,
        contents: impl AsRef<[u8]>,
        file_name: &str,
        algorithm: Option<ChecksumAlgorithm>,
    ) -> Outcome {
        let result = ChecksumManifest::parse(manifest_name, contents.as_ref())
            .lookup(file_name, algorithm)
            .and_then(|lookup| {
                let digests = hash_reader(b"".as_slice(), &[lookup.algorithm])?;

                verify_digest(file_name, &digests[0], &lookup.hashes)?;

                Ok(lookup.algorithm)
            });

        match result {
            Ok(algorithm) => Outcome::Verified(algorithm),
            Err(ProtoVerifyError::MismatchedHash { .. }) => Outcome::Mismatch,
            Err(ProtoVerifyError::MissingEntry { .. }) => Outcome::NoEntry,
            Err(error) => panic!("{error:?}"),
        }
    }

    fn verify(contents: impl AsRef<[u8]>) -> Outcome {
        verify_with("checksums.txt", contents, "tool.tar.gz", None)
    }

    fn parse(contents: &str) -> Vec<ManifestEntry> {
        ChecksumManifest::parse("checksums.txt", contents.as_bytes()).entries
    }

    fn mixed_case(hash: &str) -> String {
        hash.char_indices()
            .map(|(index, ch)| {
                if index % 2 == 0 {
                    ch.to_ascii_uppercase()
                } else {
                    ch
                }
            })
            .collect()
    }

    #[test]
    fn matches_bare_hash() {
        assert_eq!(verify(SHA256), VERIFIED);
        assert_eq!(verify(format!("  {SHA256} \n")), VERIFIED);
    }

    #[test]
    fn matches_hash_and_file_name() {
        assert_eq!(verify(format!("{SHA256}  tool.tar.gz")), VERIFIED);
        assert_eq!(verify(format!("{SHA256}\ttool.tar.gz")), VERIFIED);
    }

    #[test]
    fn matches_hash_and_binary_file_name() {
        assert_eq!(verify(format!("{SHA256} *tool.tar.gz")), VERIFIED);
        assert_eq!(verify(format!("{SHA256} *./tool.tar.gz")), VERIFIED);
    }

    #[test]
    fn matches_hash_and_file_name_with_single_space() {
        // SapMachine
        assert_eq!(verify(format!("{SHA256} tool.tar.gz")), VERIFIED);
    }

    #[test]
    fn matches_uppercase_bare_hash() {
        // cargo-deny's Windows .sha256 files
        assert_eq!(verify(SHA256.to_uppercase()), VERIFIED);
    }

    #[test]
    fn matches_uppercase_hash_and_file_name() {
        assert_eq!(
            verify(format!("{}  tool.tar.gz", SHA256.to_uppercase())),
            VERIFIED
        );
    }

    #[test]
    fn matches_mixed_case_hash() {
        let hash = mixed_case(SHA256);

        assert_eq!(verify(&hash), VERIFIED);
        assert_eq!(verify(format!("{hash}  tool.tar.gz")), VERIFIED);
        assert_eq!(verify(format!("SHA256 (tool.tar.gz) = {hash}")), VERIFIED);
        assert_eq!(verify(format!("Hash : {hash}")), VERIFIED);
    }

    #[test]
    fn matches_windows_get_file_hash_format() {
        assert_eq!(
            verify(format!("Hash          : {}", SHA256.to_uppercase())),
            VERIFIED
        );

        let contents = format!(
            "\r\nAlgorithm : SHA256\r\nHash      : {}\r\nPath      : D:\\a\\other.tar.gz\r\n\r\n",
            SHA256.to_uppercase()
        );

        assert_eq!(verify(&contents), VERIFIED);
        assert_eq!(
            parse(&contents),
            vec![ManifestEntry {
                hash: SHA256.to_uppercase(),
                name: None,
                algorithm: Some(ChecksumAlgorithm::Sha256),
            }]
        );
    }

    #[test]
    fn uses_windows_paths_when_multiple_files_are_listed() {
        let bad_hash = "a".repeat(64);
        let listed = |hash: &str, path: &str| {
            [
                "Algorithm : SHA256".to_owned(),
                format!("Hash      : {hash}"),
                format!("Path      : {path}"),
            ]
        };

        let other = listed(SHA256, "C:\\dist\\other.tar.gz");
        let good = listed(SHA256, "C:\\dist\\tool.tar.gz");
        let bad = listed(&bad_hash, "C:\\dist\\tool.tar.gz");
        let unsupported = [
            "Algorithm : SHA384".to_owned(),
            format!("Hash : {}", "a".repeat(96)),
            "Path : C:\\dist\\tool.tar.gz".to_owned(),
        ];

        // Properties may be in any order
        for order in [[0, 1, 2], [2, 1, 0], [2, 0, 1], [0, 2, 1], [1, 2, 0]] {
            for separator in ["\n\n", "\n", "\r\n\r\n", "\r\n"] {
                let new_line = if separator.contains('\r') {
                    "\r\n"
                } else {
                    "\n"
                };
                let join = |blocks: &[&[String; 3]]| {
                    blocks
                        .iter()
                        .map(|block| order.map(|index| block[index].as_str()).join(new_line))
                        .collect::<Vec<_>>()
                        .join(separator)
                };

                for (blocks, outcome) in [
                    ([&other, &good], VERIFIED),
                    ([&good, &other], VERIFIED),
                    // The hash of the other file matches
                    ([&other, &bad], Outcome::Mismatch),
                    ([&bad, &other], Outcome::Mismatch),
                    ([&other, &unsupported], Outcome::NoEntry),
                    // The same file twice
                    ([&other, &other], VERIFIED),
                ] {
                    let contents = join(&blocks);

                    assert_eq!(verify(&contents), outcome, "{contents}");
                }
            }
        }
    }

    #[test]
    fn uses_windows_path_when_other_formats_list_a_name() {
        let bad_hash = "a".repeat(64);
        let block =
            format!("Algorithm : SHA256\nHash      : {SHA256}\nPath      : C:\\dist\\tool.zip");

        for line in [
            format!("{bad_hash}  tool.tar.gz"),
            format!("SHA256 (tool.tar.gz) = {bad_hash}"),
        ] {
            for separator in ["\n\n", "\n"] {
                for contents in [
                    format!("{line}{separator}{block}"),
                    format!("{block}{separator}{line}"),
                ] {
                    for (file_name, outcome) in [
                        ("tool.zip", VERIFIED),
                        ("tool.tar.gz", Outcome::Mismatch),
                        ("unlisted.tar.gz", Outcome::NoEntry),
                    ] {
                        assert_eq!(
                            verify_with("checksums.txt", &contents, file_name, None),
                            outcome,
                            "{file_name}\n{contents}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn ignores_windows_path_when_other_formats_have_no_name() {
        let block = format!("Hash : {SHA256}\nPath : C:\\dist\\other.tar.gz");
        let line = "a".repeat(64);

        for contents in [format!("{line}\n\n{block}"), format!("{block}\n\n{line}")] {
            assert_eq!(verify(&contents), VERIFIED, "{contents}");
        }
    }

    #[test]
    fn windows_hash_without_a_path_applies_to_every_file() {
        for path in ["", "Path :"] {
            assert_eq!(
                verify(format!(
                    "Hash : {SHA256}\n{path}\n\nHash : {}\nPath : C:\\a.zip\n\nHash : {}\nPath : C:\\b.zip",
                    "a".repeat(64),
                    "b".repeat(64),
                )),
                VERIFIED
            );
        }
    }

    #[test]
    fn never_matches_a_part_of_a_wrapped_windows_file_name() {
        let block = |hash: &str, path: &str| {
            format!("Algorithm : SHA256\nHash      : {hash}\nPath      : {path}\n\n")
        };
        let other = block(&"a".repeat(64), "C:\\dist\\other.tar.gz");

        for path in [
            // The first or last line is the name of the download, but the file is another
            "C:\\dist\\tool.tar.gz\n            .sig",
            "C:\\dist\\tool.tar.gz\n.sig",
            "C:\\dist\\debug-\n            tool.tar.gz",
            // May have been "tool .tar.gz"
            "C:\\dist\\tool\n            .tar.gz",
            "C:\\dist\\\n            tool.tar.gz",
        ] {
            assert_eq!(
                verify(format!("{other}{}", block(SHA256, path))),
                Outcome::NoEntry,
                "{path}"
            );
        }

        // Looks like a hash
        assert_eq!(
            verify(format!(
                "{other}{}",
                block(
                    SHA256,
                    &format!("C:\\dist\\tool.tar.gz\n            {SHA256}")
                )
            )),
            Outcome::NoEntry
        );

        // Different files whose first lines are the same
        assert_eq!(
            verify(format!(
                "{}{}",
                block(SHA256, "C:\\dist\\\n            a.zip"),
                block(SHA256, "C:\\dist\\\n            b.zip")
            )),
            Outcome::NoEntry
        );

        // Only wrapped within a directory
        assert_eq!(
            verify(format!(
                "{other}{}",
                block(SHA256, "C:\\di\n            st\\tool.tar.gz")
            )),
            VERIFIED
        );

        // Is still ignored for a single file
        assert_eq!(
            verify(block(SHA256, "C:\\dist\\other\n            .tar.gz")),
            VERIFIED
        );
    }

    #[test]
    fn ignores_windows_hash_of_another_algorithm() {
        // Both have the same length as an algorithm that we do support
        assert_eq!(
            verify(format!("Algorithm : RIPEMD160\nHash : {SHA1}")),
            Outcome::NoEntry
        );
        assert_eq!(
            verify(format!("Algorithm : SHA3-256\nHash : {SHA256}")),
            Outcome::NoEntry
        );
        assert_eq!(
            verify(format!("Algorithm : SHA512\nHash : {SHA256}")),
            Outcome::NoEntry
        );

        // And only applies to its own block
        assert_eq!(
            verify(format!(
                "Algorithm : RIPEMD160\nPath : a\n\nHash : {SHA256}"
            )),
            VERIFIED
        );
    }

    #[test]
    fn rejects_non_matching_hash() {
        assert_eq!(verify("a".repeat(64)), Outcome::Mismatch);
        assert_eq!(
            verify(format!("{}  tool.tar.gz", "a".repeat(64))),
            Outcome::Mismatch
        );
        assert_eq!(
            verify(format!("Hash : {}", "a".repeat(64))),
            Outcome::Mismatch
        );
    }

    #[test]
    fn rejects_matching_hash_listed_for_another_file() {
        // The hash matches our download, but it's listed for a different file
        assert_eq!(verify(format!("{SHA256}  other.tar.gz")), Outcome::NoEntry);
        assert_eq!(
            verify(format!(
                "{SHA256}  other.tar.gz\n{}  tool.tar.gz",
                "a".repeat(64)
            )),
            Outcome::Mismatch
        );
    }

    #[test]
    fn finds_the_right_line_among_many() {
        assert_eq!(
            verify(format!(
                "{}  other.tar.gz\n{SHA256}  tool.tar.gz\n",
                "b".repeat(64)
            )),
            VERIFIED
        );
    }

    #[test]
    fn matches_any_hash_listed_for_the_same_name() {
        assert_eq!(
            verify(format!(
                "{}  tool.tar.gz\n{SHA256}  tool.tar.gz\n",
                "b".repeat(64)
            )),
            VERIFIED
        );
    }

    #[test]
    fn rejects_partial_file_names() {
        for name in [
            "foo-tool.tar.gz",
            "foo tool.tar.gz",
            "tool.tar.gz.sig",
            "tool.tar",
            "TOOL.tar.gz",
            "tool.tar.gz/",
            "tool.tar.gz/other",
            "**tool.tar.gz",
            "*",
            "-",
        ] {
            assert_eq!(
                verify(format!("{SHA256}  {name}")),
                Outcome::NoEntry,
                "{name}"
            );
            assert_eq!(
                verify(format!("SHA256 ({name}) = {SHA256}")),
                Outcome::NoEntry,
                "{name}"
            );
        }
    }

    #[test]
    fn matches_last_path_component() {
        for name in [
            "./tool.tar.gz",
            "dist/tool.tar.gz",
            "/abs/dist/tool.tar.gz",
            "dist\\tool.tar.gz",
            "C:\\some dir\\tool.tar.gz",
            "mixed\\dist/tool.tar.gz",
        ] {
            assert_eq!(verify(format!("{SHA256}  {name}")), VERIFIED, "{name}");
            assert_eq!(verify(format!("{SHA256} *{name}")), VERIFIED, "{name}");
        }
    }

    #[test]
    fn matches_configured_path_exactly() {
        let verify_path =
            |contents: String| verify_with("checksums.txt", contents, "linux/tool", None);

        assert_eq!(verify_path(format!("{SHA256}  linux/tool")), VERIFIED);
        assert_eq!(verify_path(format!("{SHA256}  ./linux/tool")), VERIFIED);
        assert_eq!(
            verify_path(format!("{SHA256}  macos/tool")),
            Outcome::NoEntry
        );
        assert_eq!(verify_path(format!("{SHA256}  tool")), Outcome::NoEntry);
    }

    #[test]
    fn matches_configured_name_as_it_is_listed() {
        for name in ["./tool", "./linux/tool"] {
            for listed in [name, &name[2..]] {
                for contents in [
                    format!("{SHA256}  {listed}"),
                    format!("{SHA256} *{listed}"),
                    format!("SHA256 ({listed}) = {SHA256}"),
                ] {
                    assert_eq!(
                        verify_with("checksums.txt", &contents, name, None),
                        VERIFIED,
                        "{contents}"
                    );
                }
            }
        }

        for listed in ["./macos/tool", "tool", "./linux/tool2"] {
            assert_eq!(
                verify_with(
                    "checksums.txt",
                    format!("{SHA256}  {listed}"),
                    "./linux/tool",
                    None
                ),
                Outcome::NoEntry
            );
        }
    }

    #[test]
    fn never_matches_names_with_an_empty_file_name() {
        for file_name in ["", "./"] {
            for name in ["*", "dir/", "*./", "./", "dir/./"] {
                assert_eq!(
                    verify_with(
                        "checksums.txt",
                        format!("{SHA256}  {name}"),
                        file_name,
                        None
                    ),
                    Outcome::NoEntry
                );
            }

            assert_eq!(
                verify_with(
                    "checksums.txt",
                    format!("SHA256 () = {SHA256}"),
                    file_name,
                    None
                ),
                Outcome::NoEntry
            );
        }
    }

    #[test]
    fn supports_names_with_spaces() {
        let verify_name =
            |contents: String| verify_with("checksums.txt", contents, "my  tool (1).zip", None);

        assert_eq!(verify_name(format!("{SHA256}  my  tool (1).zip")), VERIFIED);
        assert_eq!(verify_name(format!("{SHA256} my  tool (1).zip")), VERIFIED);
        assert_eq!(verify_name(format!("{SHA256} *my  tool (1).zip")), VERIFIED);
        assert_eq!(
            verify_name(format!("SHA256 (my  tool (1).zip) = {SHA256}")),
            VERIFIED
        );
        assert_eq!(
            verify_name(format!("{SHA256}  tool (1).zip")),
            Outcome::NoEntry
        );
    }

    #[test]
    fn matches_bsd_format() {
        for (label, hash, algorithm) in [
            ("MD5", MD5, ChecksumAlgorithm::Md5),
            ("SHA1", SHA1, ChecksumAlgorithm::Sha1),
            ("SHA256", SHA256, ChecksumAlgorithm::Sha256),
            ("SHA512", SHA512, ChecksumAlgorithm::Sha512),
        ] {
            let line = format!("{label} (tool.tar.gz) = {hash}");

            assert_eq!(verify(&line), Outcome::Verified(algorithm));
            assert_eq!(
                parse(&line),
                vec![ManifestEntry {
                    hash: hash.into(),
                    name: Some("tool.tar.gz".into()),
                    algorithm: Some(algorithm),
                }]
            );
        }

        assert_eq!(
            verify(format!("SHA256 (other.tar.gz) = {SHA256}")),
            Outcome::NoEntry
        );
    }

    #[test]
    fn ignores_bsd_line_of_another_algorithm() {
        for label in ["SHA3-256", "SHA512/256", "BLAKE2s", "SHA512", "MD5", ""] {
            assert_eq!(
                verify(format!("{label} (tool.tar.gz) = {SHA256}")),
                Outcome::NoEntry,
                "{label}"
            );
        }
    }

    #[test]
    fn only_compares_the_strongest_algorithm() {
        let bad_sha256 = "a".repeat(64);

        // Same name in one file
        assert_eq!(
            verify(format!("{MD5}  tool.tar.gz\n{SHA256}  tool.tar.gz")),
            VERIFIED
        );
        assert_eq!(
            verify(format!("{MD5}  tool.tar.gz\n{bad_sha256}  tool.tar.gz")),
            Outcome::Mismatch
        );
        assert_eq!(
            verify(format!(
                "MD5 (tool.tar.gz) = {MD5}\nSHA256 (tool.tar.gz) = {bad_sha256}"
            )),
            Outcome::Mismatch
        );
        assert_eq!(
            verify(format!(
                "{SHA256}  tool.tar.gz\n{}  tool.tar.gz",
                "a".repeat(128)
            )),
            Outcome::Mismatch
        );
        assert_eq!(
            verify(format!("{MD5}  tool.tar.gz\n{SHA1}  tool.tar.gz")),
            Outcome::Verified(ChecksumAlgorithm::Sha1)
        );

        // Hashes of other files are not considered
        assert_eq!(
            verify(format!("{MD5}  tool.tar.gz\n{bad_sha256}  other.tar.gz")),
            Outcome::Verified(ChecksumAlgorithm::Md5)
        );
    }

    #[test]
    fn prefers_algorithm_from_checksum_file_name() {
        let contents = format!("{SHA256}  tool.tar.gz\n{}  tool.tar.gz", "a".repeat(128));

        assert_eq!(
            verify_with("SHASUMS256.txt", &contents, "tool.tar.gz", None),
            VERIFIED
        );
        assert_eq!(
            verify_with("tool.tar.gz.sha512", &contents, "tool.tar.gz", None),
            Outcome::Mismatch
        );

        // Doesn't fallback to a weaker hash
        assert_eq!(
            verify_with("tool.tar.gz.sha256", MD5, "tool.tar.gz", None),
            Outcome::NoEntry
        );
    }

    #[test]
    fn prefers_configured_algorithm() {
        let contents = format!("{SHA1}  tool.tar.gz\n{}  tool.tar.gz", "a".repeat(64));

        assert_eq!(
            verify_with(
                "tool.tar.gz.sha256",
                &contents,
                "tool.tar.gz",
                Some(ChecksumAlgorithm::Sha1)
            ),
            Outcome::Verified(ChecksumAlgorithm::Sha1)
        );
        assert_eq!(
            verify_with(
                "checksums.txt",
                &contents,
                "tool.tar.gz",
                Some(ChecksumAlgorithm::Md5)
            ),
            Outcome::NoEntry
        );
    }

    #[test]
    fn supports_md5_and_sha1_files() {
        for (ext, hash, algorithm) in [
            ("md5", MD5, ChecksumAlgorithm::Md5),
            ("sha1", SHA1, ChecksumAlgorithm::Sha1),
        ] {
            for contents in [hash.to_owned(), format!("{hash}  tool.tar.gz\n")] {
                for name in [format!("tool.tar.gz.{ext}"), "checksums.txt".into()] {
                    assert_eq!(
                        verify_with(&name, &contents, "tool.tar.gz", None),
                        Outcome::Verified(algorithm)
                    );
                }
            }
        }
    }

    #[test]
    fn supports_crlf_and_byte_order_mark() {
        for contents in [
            format!("{SHA256}\r\n"),
            format!("{SHA256}  tool.tar.gz\r\n"),
            format!(
                "{}  other.tar.gz\r\n{SHA256} *tool.tar.gz\r\n",
                "a".repeat(64)
            ),
            format!("SHA256 (tool.tar.gz) = {SHA256}\r\n"),
            format!("Algorithm : SHA256\r\nHash : {SHA256}\r\n"),
        ] {
            assert_eq!(verify(&contents), VERIFIED, "{contents}");
            assert_eq!(
                verify(format!("\u{feff}{contents}")),
                VERIFIED,
                "{contents}"
            );
        }
    }

    #[test]
    fn ignores_blank_and_comment_lines() {
        assert_eq!(
            verify(format!(
                "# {MD5}  tool.tar.gz\n#{SHA512}\n\n   \n; comment\n// {SHA512}\n{SHA256}  tool.tar.gz\n\n"
            )),
            VERIFIED
        );
    }

    #[test]
    fn ignores_lines_that_are_not_hashes() {
        for contents in [
            "".to_owned(),
            "\n\n".to_owned(),
            "Hash: SHA256".to_owned(),
            "-----BEGIN PGP SIGNED MESSAGE-----\nHash: SHA256\n".to_owned(),
            "<html><body>Not found</body></html>".to_owned(),
            "tool.tar.gz".to_owned(),
            // Wrong lengths and characters
            SHA256[1..].to_owned(),
            format!("{SHA256}0  tool.tar.gz"),
            format!("{}  tool.tar.gz", "z".repeat(64)),
            format!("sha256:{SHA256}"),
            format!("Hash : {SHA256} tool.tar.gz"),
            format!("Hashes : {SHA256}"),
            format!("Path : {SHA256}"),
        ] {
            assert_eq!(parse(&contents), vec![], "{contents}");
            assert_eq!(verify(&contents), Outcome::NoEntry, "{contents}");
        }
    }

    #[test]
    fn ignores_invalid_utf8_lines() {
        let mut contents = b"\xff\xfe caf\xe9\n".to_vec();
        contents.extend(format!("{SHA256}  tool.tar.gz\n").bytes());

        assert_eq!(verify(contents), VERIFIED);
    }
}

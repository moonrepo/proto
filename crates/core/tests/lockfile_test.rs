use proto_core::{Id, LockRecord, ProtoLock, get_lockable_libc};
use proto_pdk_api::{Checksum, ToolLockOptions};
use starbase_sandbox::create_empty_sandbox;
use std::error::Error;
use system_env::{SystemArch, SystemLibc, SystemOS, SystemPlatform};
use version_spec::{UnresolvedVersionSpec, VersionSpec};

mod lockfile {
    use super::*;

    mod lockable_libc {
        use super::*;

        #[test]
        fn returns_libc_for_linux() {
            for libc in [SystemLibc::Gnu, SystemLibc::Musl] {
                assert_eq!(
                    get_lockable_libc(
                        &SystemPlatform::new(SystemOS::Linux, SystemArch::X64).with_libc(libc)
                    ),
                    Some(libc)
                );
            }
        }

        #[test]
        fn returns_none_for_unknown_libc() {
            assert_eq!(
                get_lockable_libc(
                    &SystemPlatform::new(SystemOS::Linux, SystemArch::X64)
                        .with_libc(SystemLibc::Unknown)
                ),
                None
            );
        }

        #[test]
        fn returns_none_for_non_linux() {
            // Libc detection reports GNU for some non-Linux systems, like FreeBSD
            for os in [SystemOS::FreeBSD, SystemOS::MacOS, SystemOS::Windows] {
                assert_eq!(
                    get_lockable_libc(
                        &SystemPlatform::new(os, SystemArch::X64).with_libc(SystemLibc::Gnu)
                    ),
                    None
                );
            }
        }
    }

    mod lock_record_matching {
        use super::*;

        fn default_options() -> ToolLockOptions {
            ToolLockOptions::default()
        }

        fn record_with(
            spec: Option<&str>,
            backend: Option<&str>,
            os: Option<SystemOS>,
            arch: Option<SystemArch>,
        ) -> LockRecord {
            LockRecord {
                spec: spec.map(|s| UnresolvedVersionSpec::parse(s).unwrap()),
                backend: backend.map(Id::raw),
                os,
                arch,
                ..Default::default()
            }
        }

        #[test]
        fn matches_same_spec_and_backend() {
            let a = record_with(Some("1.2.3"), None, None, None);
            let b = record_with(Some("1.2.3"), None, None, None);

            assert!(a.is_match(&b, &default_options()));
        }

        #[test]
        fn no_match_different_spec() {
            let a = record_with(Some("1.2.3"), None, None, None);
            let b = record_with(Some("2.0.0"), None, None, None);

            assert!(!a.is_match(&b, &default_options()));
        }

        #[test]
        fn no_match_different_backend() {
            let a = record_with(Some("1.2.3"), Some("asdf"), None, None);
            let b = record_with(Some("1.2.3"), Some("proto"), None, None);

            assert!(!a.is_match(&b, &default_options()));
        }

        #[test]
        fn matches_when_record_os_arch_none_backwards_compat() {
            // Record in lockfile has no os/arch (old format) — should match any os/arch query
            let record = record_with(Some("1.2.3"), None, None, None);
            let query = record_with(
                Some("1.2.3"),
                None,
                Some(SystemOS::Linux),
                Some(SystemArch::X64),
            );

            assert!(record.is_match(&query, &default_options()));
        }

        #[test]
        fn no_match_different_os() {
            let record = record_with(Some("1.2.3"), None, Some(SystemOS::Linux), None);
            let query = record_with(Some("1.2.3"), None, Some(SystemOS::MacOS), None);

            assert!(!record.is_match(&query, &default_options()));
        }

        #[test]
        fn no_match_different_arch() {
            let record = record_with(Some("1.2.3"), None, None, Some(SystemArch::X64));
            let query = record_with(Some("1.2.3"), None, None, Some(SystemArch::Arm64));

            assert!(!record.is_match(&query, &default_options()));
        }

        #[test]
        fn matches_same_os_and_arch() {
            let record = record_with(
                Some("1.2.3"),
                None,
                Some(SystemOS::Linux),
                Some(SystemArch::X64),
            );
            let query = record_with(
                Some("1.2.3"),
                None,
                Some(SystemOS::Linux),
                Some(SystemArch::X64),
            );

            assert!(record.is_match(&query, &default_options()));
        }

        #[test]
        fn ignores_os_arch_when_option_set() {
            // When ignore_os_arch is true AND record has no os/arch, it should match
            let record = record_with(Some("1.2.3"), None, None, None);
            let query = record_with(
                Some("1.2.3"),
                None,
                Some(SystemOS::Linux),
                Some(SystemArch::X64),
            );
            let options = ToolLockOptions {
                ignore_os_arch: true,
                ..Default::default()
            };

            assert!(record.is_match(&query, &options));
        }

        #[test]
        fn no_match_ignore_os_arch_but_record_has_os_arch() {
            // When ignore_os_arch is true but the record HAS os/arch,
            // it should NOT match (old records with os/arch are skipped)
            let record = record_with(
                Some("1.2.3"),
                None,
                Some(SystemOS::Linux),
                Some(SystemArch::X64),
            );
            let query = record_with(
                Some("1.2.3"),
                None,
                Some(SystemOS::Linux),
                Some(SystemArch::X64),
            );
            let options = ToolLockOptions {
                ignore_os_arch: true,
                ..Default::default()
            };

            assert!(!record.is_match(&query, &options));
        }

        fn linux_record(libc: Option<SystemLibc>) -> LockRecord {
            LockRecord {
                libc,
                ..record_with(
                    Some("1.2.3"),
                    None,
                    Some(SystemOS::Linux),
                    Some(SystemArch::X64),
                )
            }
        }

        #[test]
        fn matches_when_record_libc_none_backwards_compat() {
            // Record in lockfile has no libc (old format) — should match any libc query
            let record = linux_record(None);

            assert!(record.is_match(&linux_record(Some(SystemLibc::Gnu)), &default_options()));
            assert!(record.is_match(&linux_record(Some(SystemLibc::Musl)), &default_options()));
        }

        #[test]
        fn matches_same_libc() {
            let record = linux_record(Some(SystemLibc::Musl));
            let query = linux_record(Some(SystemLibc::Musl));

            assert!(record.is_match(&query, &default_options()));
        }

        #[test]
        fn no_match_different_libc() {
            let record = linux_record(Some(SystemLibc::Gnu));
            let query = linux_record(Some(SystemLibc::Musl));

            assert!(!record.is_match(&query, &default_options()));
        }

        #[test]
        fn no_match_when_record_has_libc_but_query_doesnt() {
            let record = linux_record(Some(SystemLibc::Gnu));
            let query = linux_record(None);

            assert!(!record.is_match(&query, &default_options()));
        }

        #[test]
        fn no_match_ignore_os_arch_but_record_has_libc() {
            let record = LockRecord {
                libc: Some(SystemLibc::Gnu),
                ..record_with(Some("1.2.3"), None, None, None)
            };
            let query = record_with(Some("1.2.3"), None, None, None);
            let options = ToolLockOptions {
                ignore_os_arch: true,
                ..Default::default()
            };

            assert!(!record.is_match(&query, &options));
        }

        #[test]
        fn matches_with_platform() {
            let mut record = record_with(Some("1.2.3"), Some("asdf"), None, None);
            record.set_platform(
                &SystemPlatform::new(SystemOS::Linux, SystemArch::X64).with_libc(SystemLibc::Musl),
            );

            let backend = Id::raw("asdf");
            let spec = UnresolvedVersionSpec::parse("1.2.3").unwrap();
            let matches = |platform: &str| {
                record.is_match_with(
                    Some(&backend),
                    Some(&spec),
                    &SystemPlatform::parse(platform).unwrap(),
                    &default_options(),
                )
            };

            assert!(matches("x64-linux-musl"));
            assert!(!matches("x64-linux-gnu"));
            assert!(!matches("arm64-linux-musl"));
            assert!(!matches("x64-macos"));

            // Backend and spec must also match
            assert!(!record.is_match_with(
                None,
                Some(&spec),
                &SystemPlatform::parse("x64-linux-musl").unwrap(),
                &default_options(),
            ));
        }

        #[test]
        fn matches_with_platform_ignores_libc_on_non_linux() {
            let record = LockRecord {
                spec: Some(UnresolvedVersionSpec::parse("1.2.3").unwrap()),
                os: Some(SystemOS::FreeBSD),
                arch: Some(SystemArch::X64),
                ..Default::default()
            };

            // Libc detection reports GNU on FreeBSD, but it's never recorded
            assert!(record.is_match_with(
                None,
                record.spec.as_ref(),
                &SystemPlatform::new(SystemOS::FreeBSD, SystemArch::X64).with_libc(SystemLibc::Gnu),
                &default_options(),
            ));
        }

        #[test]
        fn matches_with_backend_and_spec_both_none() {
            let a = LockRecord::default();
            let b = LockRecord::default();

            assert!(a.is_match(&b, &default_options()));
        }

        fn variant_record(variant: Option<&str>) -> LockRecord {
            LockRecord {
                variant: variant.map(|variant| variant.into()),
                ..record_with(
                    Some("1.2.3"),
                    None,
                    Some(SystemOS::Linux),
                    Some(SystemArch::X64),
                )
            }
        }

        #[test]
        fn matches_same_variant() {
            assert!(
                variant_record(Some("baseline"))
                    .is_match(&variant_record(Some("baseline")), &default_options())
            );
        }

        #[test]
        fn no_match_different_variant() {
            assert!(
                !variant_record(Some("baseline"))
                    .is_match(&variant_record(Some("musl-baseline")), &default_options())
            );
        }

        #[test]
        fn no_match_variant_and_default_build() {
            // Unlike libc, a record without a variant is the default build,
            // not a wildcard, so neither direction matches
            assert!(
                !variant_record(None)
                    .is_match(&variant_record(Some("baseline")), &default_options())
            );
            assert!(
                !variant_record(Some("baseline"))
                    .is_match(&variant_record(None), &default_options())
            );
        }

        #[test]
        fn matches_records_without_a_variant_backwards_compat() {
            // Records created before variants were recorded are the default build
            assert!(variant_record(None).is_match(&variant_record(None), &default_options()));
        }

        #[test]
        fn matches_variant_when_ignoring_os_arch() {
            let options = ToolLockOptions {
                ignore_os_arch: true,
                ..Default::default()
            };
            let record = |variant: Option<&str>| LockRecord {
                variant: variant.map(|variant| variant.into()),
                ..record_with(Some("1.2.3"), None, None, None)
            };

            assert!(record(Some("baseline")).is_match(&record(Some("baseline")), &options));
            assert!(!record(Some("baseline")).is_match(&record(None), &options));
        }

        #[test]
        fn matches_with_platform_ignores_variant() {
            // The variant is only known once the plugin is called, so
            // matching by platform alone includes every variant
            let spec = UnresolvedVersionSpec::parse("1.2.3").unwrap();
            let platform = SystemPlatform::new(SystemOS::Linux, SystemArch::X64);

            for variant in [None, Some("baseline")] {
                assert!(variant_record(variant).is_match_with(
                    None,
                    Some(&spec),
                    &platform,
                    &default_options(),
                ));
            }
        }
    }

    mod lock_record_conversions {
        use super::*;

        #[test]
        fn for_manifest_strips_spec_and_version() {
            let record = LockRecord {
                spec: Some(UnresolvedVersionSpec::parse("1.2.3").unwrap()),
                version: Some(VersionSpec::parse("1.2.3").unwrap()),
                os: Some(SystemOS::Linux),
                arch: Some(SystemArch::X64),
                source: Some("https://example.com/file.tar.gz".into()),
                ..Default::default()
            };

            let manifest_record = record.for_manifest();

            assert!(manifest_record.spec.is_none());
            assert!(manifest_record.version.is_none());
            // Other fields preserved
            assert_eq!(manifest_record.os, Some(SystemOS::Linux));
            assert_eq!(manifest_record.arch, Some(SystemArch::X64));
            assert_eq!(
                manifest_record.source,
                Some("https://example.com/file.tar.gz".into())
            );
        }

        #[test]
        fn for_lockfile_strips_source() {
            let record = LockRecord {
                spec: Some(UnresolvedVersionSpec::parse("1.2.3").unwrap()),
                version: Some(VersionSpec::parse("1.2.3").unwrap()),
                source: Some("https://example.com/file.tar.gz".into()),
                ..Default::default()
            };

            let lockfile_record = record.for_lockfile();

            assert!(lockfile_record.source.is_none());
            // Other fields preserved
            assert!(lockfile_record.spec.is_some());
            assert!(lockfile_record.version.is_some());
        }

        #[test]
        fn set_platform_only_sets_libc_on_linux() {
            let mut record = LockRecord::default();

            record.set_platform(
                &SystemPlatform::new(SystemOS::Linux, SystemArch::Arm64)
                    .with_libc(SystemLibc::Musl),
            );

            assert_eq!(record.os, Some(SystemOS::Linux));
            assert_eq!(record.arch, Some(SystemArch::Arm64));
            assert_eq!(record.libc, Some(SystemLibc::Musl));

            record.set_platform(
                &SystemPlatform::new(SystemOS::FreeBSD, SystemArch::X64).with_libc(SystemLibc::Gnu),
            );

            assert_eq!(record.os, Some(SystemOS::FreeBSD));
            assert_eq!(record.arch, Some(SystemArch::X64));
            assert_eq!(record.libc, None);
        }

        #[test]
        fn for_other_platform_strips_libc() {
            let record = LockRecord {
                version: Some(VersionSpec::parse("1.2.3").unwrap()),
                os: Some(SystemOS::Linux),
                arch: Some(SystemArch::X64),
                libc: Some(SystemLibc::Musl),
                ..Default::default()
            };

            let other_record = record.for_other_platform();

            assert!(other_record.os.is_none());
            assert!(other_record.arch.is_none());
            assert!(other_record.libc.is_none());
            assert!(other_record.version.is_some());
        }

        #[test]
        fn for_other_platform_strips_variant() {
            let record = LockRecord {
                version: Some(VersionSpec::parse("1.2.3").unwrap()),
                variant: Some("baseline".into()),
                ..Default::default()
            };

            assert!(record.for_other_platform().variant.is_none());
            assert_eq!(record.for_manifest().variant, Some("baseline".into()));
        }

        #[test]
        fn for_manifest_preserves_libc() {
            let record = LockRecord {
                libc: Some(SystemLibc::Musl),
                ..Default::default()
            };

            assert_eq!(record.for_manifest().libc, Some(SystemLibc::Musl));
        }
    }

    mod proto_lock_io {
        use super::*;

        #[test]
        fn ignores_unknown_fields() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".protolock",
                r#"
future-setting = true

[future-table]
key = "value"

[[tools.node]]
spec = "20"
version = "20.0.0"
future-field = "value"
"#,
            );

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();

            assert_eq!(
                lock.tools.get(&Id::raw("node")).unwrap(),
                &[LockRecord {
                    spec: Some(UnresolvedVersionSpec::parse("20").unwrap()),
                    version: Some(VersionSpec::parse("20.0.0").unwrap()),
                    ..Default::default()
                }]
            );
        }

        #[test]
        fn errors_for_unreadable_checksums() {
            for (checksum, message) in [
                ("blake3:abc", "unsupported checksum algorithm blake3"),
                // A typo
                ("sha25:abc", "unsupported checksum algorithm sha25"),
                ("abc", "algorithm is not defined"),
                ("", "algorithm is not defined"),
                ("sha256:", "hash for algorithm sha256 is empty"),
                // Similar to the public keys that are ignored
                ("gpg", "algorithm is not defined"),
                ("GPG:abc", "unsupported checksum algorithm GPG"),
                ("minisig:abc", "unsupported checksum algorithm minisig"),
                (" minisign:abc", "unsupported checksum algorithm"),
            ] {
                let sandbox = create_empty_sandbox();
                let path = sandbox.path().join(".protolock");

                sandbox.create_file(".protolock", "[[tools.node]]\nspec = \"20\"\n");

                let mut lock = ProtoLock::load(&path).unwrap();
                let content = format!("[[tools.node]]\nspec = \"20\"\nchecksum = \"{checksum}\"\n");

                sandbox.create_file(".protolock", &content);

                let error = ProtoLock::load(&path).unwrap_err();
                let source = error.source().unwrap().to_string();

                assert!(error.to_string().contains(".protolock"), "{error}");
                assert!(source.contains(message), "{source}");
                assert!(source.contains("line 3"), "{source}");

                // Damaged since it was loaded, so must not be replaced
                assert!(
                    lock.update(|lockfile| {
                        lockfile.tools.clear();
                        true
                    })
                    .is_err()
                );
                assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
            }
        }

        #[test]
        fn save_and_load_roundtrip_with_weak_checksums() {
            for (checksum, expected) in [
                ("md5:abc", Checksum::md5("abc".into())),
                ("sha1:abc", Checksum::sha1("abc".into())),
            ] {
                let sandbox = create_empty_sandbox();
                sandbox.create_file(
                    ".protolock",
                    format!("[[tools.node]]\nchecksum = \"{checksum}\"\n"),
                );

                let lock = ProtoLock::load_from(sandbox.path()).unwrap();
                lock.save().unwrap();

                for lock in [lock, ProtoLock::load_from(sandbox.path()).unwrap()] {
                    assert_eq!(
                        lock.tools[&Id::raw("node")][0].checksum,
                        Some(expected.clone())
                    );
                }
            }
        }

        #[test]
        fn loads_public_keys_without_a_checksum() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".protolock",
                r#"
[[tools.node]]
checksum = "minisign:abc"

[[tools.node]]
checksum = """
gpg:-----BEGIN PGP PUBLIC KEY BLOCK-----
Comment: abc

def
-----END PGP PUBLIC KEY BLOCK-----"""

[[tools.node]]
checksum = "gpg:ABC:sha256:def"
"#,
            );

            let lock = ProtoLock::load_from(sandbox.path()).unwrap();

            let records = &lock.tools[&Id::raw("node")];

            assert_eq!(records.len(), 3);
            assert!(records.iter().all(|record| record.checksum.is_none()));

            // And are removed once written
            lock.save().unwrap();

            let content = std::fs::read_to_string(&lock.path).unwrap();

            assert!(!content.contains("checksum"), "{content}");
        }

        #[test]
        fn errors_for_a_checksum_that_isnt_a_string() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".protolock", "[[tools.node]]\nchecksum = 1\n");

            assert!(ProtoLock::load_from(sandbox.path()).is_err());
        }

        #[test]
        fn load_from_nonexistent_creates_default() {
            let sandbox = create_empty_sandbox();
            let lock = ProtoLock::load_from(sandbox.path()).unwrap();

            assert!(lock.tools.is_empty());
        }

        #[test]
        fn save_and_load_roundtrip() {
            let sandbox = create_empty_sandbox();

            let mut lock = ProtoLock::load_from(sandbox.path()).unwrap();

            let record = LockRecord {
                spec: Some(UnresolvedVersionSpec::parse("1.2.3").unwrap()),
                version: Some(VersionSpec::parse("1.2.3").unwrap()),
                os: Some(SystemOS::Linux),
                arch: Some(SystemArch::X64),
                ..Default::default()
            };

            lock.tools
                .entry(Id::raw("node"))
                .or_default()
                .push(record.clone());

            lock.save().unwrap();

            // Reload
            let loaded = ProtoLock::load_from(sandbox.path()).unwrap();

            assert_eq!(loaded.tools.len(), 1);
            assert!(loaded.tools.contains_key(&Id::raw("node")));

            let records = loaded.tools.get(&Id::raw("node")).unwrap();
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].spec, record.spec);
            assert_eq!(records[0].version, record.version);
            assert_eq!(records[0].os, record.os);
            assert_eq!(records[0].arch, record.arch);
        }

        #[test]
        fn save_and_load_roundtrip_with_libc() {
            let sandbox = create_empty_sandbox();

            let mut lock = ProtoLock::load_from(sandbox.path()).unwrap();

            lock.tools.entry(Id::raw("node")).or_default().extend([
                LockRecord {
                    spec: Some(UnresolvedVersionSpec::parse("1.2.3").unwrap()),
                    os: Some(SystemOS::Linux),
                    arch: Some(SystemArch::X64),
                    libc: Some(SystemLibc::Musl),
                    ..Default::default()
                },
                LockRecord {
                    spec: Some(UnresolvedVersionSpec::parse("1.2.3").unwrap()),
                    os: Some(SystemOS::MacOS),
                    arch: Some(SystemArch::Arm64),
                    ..Default::default()
                },
            ]);

            lock.save().unwrap();

            let contents = std::fs::read_to_string(&lock.path).unwrap();

            assert_eq!(contents.matches("libc = \"musl\"").count(), 1);
            assert!(!contents.contains("libc = \"unknown\""));

            let loaded = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = loaded.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(records[0].libc, Some(SystemLibc::Musl));
            assert_eq!(records[1].libc, None);
        }

        #[test]
        fn save_and_load_roundtrip_with_variant() {
            let sandbox = create_empty_sandbox();

            let mut lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let record = |variant: Option<&str>| LockRecord {
                spec: Some(UnresolvedVersionSpec::parse("1.2.3").unwrap()),
                os: Some(SystemOS::Linux),
                arch: Some(SystemArch::X64),
                libc: Some(SystemLibc::Gnu),
                variant: variant.map(|variant| variant.into()),
                ..Default::default()
            };

            // Saved in a stable order, after the default build
            lock.tools
                .entry(Id::raw("bun"))
                .or_default()
                .extend([record(Some("baseline")), record(None)]);
            lock.sort_records();
            lock.save().unwrap();

            let contents = std::fs::read_to_string(&lock.path).unwrap();

            assert_eq!(contents.matches("variant = \"baseline\"").count(), 1);

            let loaded = ProtoLock::load_from(sandbox.path()).unwrap();
            let records = loaded.tools.get(&Id::raw("bun")).unwrap();

            assert_eq!(records[0].variant, None);
            assert_eq!(records[1].variant, Some("baseline".into()));
        }

        #[test]
        fn save_removes_file_when_empty() {
            let sandbox = create_empty_sandbox();

            // Create a lockfile with content first
            let mut lock = ProtoLock::load_from(sandbox.path()).unwrap();
            lock.tools
                .entry(Id::raw("node"))
                .or_default()
                .push(LockRecord {
                    version: Some(VersionSpec::parse("1.0.0").unwrap()),
                    ..Default::default()
                });
            lock.save().unwrap();

            let lock_path = sandbox.path().join(".protolock");
            assert!(lock_path.exists());

            // Now save an empty lock
            let empty_lock = ProtoLock::load_from(sandbox.path()).unwrap();
            let empty = ProtoLock {
                tools: Default::default(),
                path: empty_lock.path,
            };
            empty.save().unwrap();

            // File should be removed
            assert!(!lock_path.exists());
        }

        #[test]
        fn sort_records_orders_by_spec_then_backend() {
            let mut lock = ProtoLock::default();

            let records = vec![
                LockRecord {
                    spec: Some(UnresolvedVersionSpec::parse("2.0.0").unwrap()),
                    backend: Some(Id::raw("asdf")),
                    ..Default::default()
                },
                LockRecord {
                    spec: Some(UnresolvedVersionSpec::parse("1.0.0").unwrap()),
                    backend: Some(Id::raw("proto")),
                    ..Default::default()
                },
                LockRecord {
                    spec: Some(UnresolvedVersionSpec::parse("1.0.0").unwrap()),
                    backend: Some(Id::raw("asdf")),
                    ..Default::default()
                },
            ];

            lock.tools.insert(Id::raw("node"), records);
            lock.sort_records();

            let sorted = lock.tools.get(&Id::raw("node")).unwrap();
            // Should be sorted by spec first, then backend
            assert_eq!(
                sorted[0].spec,
                Some(UnresolvedVersionSpec::parse("1.0.0").unwrap())
            );
            assert_eq!(sorted[0].backend, Some(Id::raw("asdf")));
            assert_eq!(
                sorted[1].spec,
                Some(UnresolvedVersionSpec::parse("1.0.0").unwrap())
            );
            assert_eq!(sorted[1].backend, Some(Id::raw("proto")));
            assert_eq!(
                sorted[2].spec,
                Some(UnresolvedVersionSpec::parse("2.0.0").unwrap())
            );
        }

        #[test]
        fn sort_records_orders_by_libc_after_os_and_arch() {
            let mut lock = ProtoLock::default();

            let record = |libc| LockRecord {
                spec: Some(UnresolvedVersionSpec::parse("1.0.0").unwrap()),
                os: Some(SystemOS::Linux),
                arch: Some(SystemArch::X64),
                libc,
                ..Default::default()
            };

            lock.tools.insert(
                Id::raw("node"),
                vec![
                    record(Some(SystemLibc::Musl)),
                    record(Some(SystemLibc::Gnu)),
                    record(None),
                ],
            );
            lock.sort_records();

            let sorted = lock.tools.get(&Id::raw("node")).unwrap();

            assert_eq!(sorted[0].libc, None);
            assert_eq!(sorted[1].libc, Some(SystemLibc::Gnu));
            assert_eq!(sorted[2].libc, Some(SystemLibc::Musl));
        }

        #[test]
        fn load_resolves_path_with_and_without_filename() {
            let sandbox = create_empty_sandbox();

            // Load with directory path
            let lock1 = ProtoLock::load_from(sandbox.path()).unwrap();
            assert!(lock1.path.ends_with(".protolock"));

            // Load with explicit file path
            let lock2 = ProtoLock::load(sandbox.path().join(".protolock")).unwrap();
            assert!(lock2.path.ends_with(".protolock"));
        }
    }

    mod prune_orphaned_records {
        use super::*;
        use proto_core::ToolContext;
        use std::collections::{BTreeMap, BTreeSet};

        type OwnedSpecs = BTreeMap<ToolContext, BTreeSet<UnresolvedVersionSpec>>;
        type BorrowedSpecs<'a> = BTreeMap<&'a ToolContext, BTreeSet<&'a UnresolvedVersionSpec>>;

        fn record_with(spec: Option<&str>, backend: Option<&str>) -> LockRecord {
            LockRecord {
                spec: spec.map(|spec| UnresolvedVersionSpec::parse(spec).unwrap()),
                backend: backend.map(Id::raw),
                os: Some(SystemOS::default()),
                arch: Some(SystemArch::default()),
                ..Default::default()
            }
        }

        fn config_specs(entries: &[(&str, &[&str])]) -> OwnedSpecs {
            entries
                .iter()
                .map(|(context, specs)| {
                    (
                        ToolContext::parse(context).unwrap(),
                        specs
                            .iter()
                            .map(|spec| UnresolvedVersionSpec::parse(spec).unwrap())
                            .collect(),
                    )
                })
                .collect()
        }

        fn borrow_specs(specs: &OwnedSpecs) -> BorrowedSpecs<'_> {
            specs
                .iter()
                .map(|(context, specs)| (context, specs.iter().collect()))
                .collect()
        }

        #[test]
        fn prunes_records_not_matching_configured_specs() {
            let mut lock = ProtoLock::default();
            lock.tools.insert(
                Id::raw("node"),
                vec![record_with(Some("20"), None), record_with(Some("18"), None)],
            );

            let specs = config_specs(&[("node", &["20"])]);
            let pruned = lock.prune_orphaned_records(&borrow_specs(&specs));

            assert_eq!(pruned, 1);

            let records = lock.tools.get("node").unwrap();

            assert_eq!(records.len(), 1);
            assert_eq!(
                records[0].spec.as_ref().unwrap(),
                &UnresolvedVersionSpec::parse("20").unwrap()
            );
        }

        #[test]
        fn keeps_records_for_unconfigured_tools() {
            let mut lock = ProtoLock::default();
            lock.tools.insert(
                Id::raw("bun"),
                vec![
                    record_with(Some("1.0.0"), None),
                    record_with(Some("1.1.0"), None),
                ],
            );

            let specs = config_specs(&[("node", &["20"])]);
            let pruned = lock.prune_orphaned_records(&borrow_specs(&specs));

            assert_eq!(pruned, 0);
            assert_eq!(lock.tools.get("bun").unwrap().len(), 2);
        }

        #[test]
        fn keeps_records_without_a_spec() {
            let mut lock = ProtoLock::default();
            lock.tools
                .insert(Id::raw("node"), vec![record_with(None, None)]);

            let specs = config_specs(&[("node", &["20"])]);
            let pruned = lock.prune_orphaned_records(&borrow_specs(&specs));

            assert_eq!(pruned, 0);
            assert_eq!(lock.tools.get("node").unwrap().len(), 1);
        }

        #[test]
        fn keeps_records_with_a_different_backend() {
            let mut lock = ProtoLock::default();
            lock.tools.insert(
                Id::raw("node"),
                vec![
                    // Configured with a backend, so the backendless
                    // record is an ad-hoc install
                    record_with(Some("18"), None),
                    record_with(Some("18"), Some("asdf")),
                ],
            );

            let specs = config_specs(&[("asdf:node", &["20"])]);
            let pruned = lock.prune_orphaned_records(&borrow_specs(&specs));

            assert_eq!(pruned, 1);

            let records = lock.tools.get("node").unwrap();

            assert_eq!(records.len(), 1);
            assert_eq!(records[0].backend, None);
        }

        #[test]
        fn prunes_across_os_and_arch() {
            let mut lock = ProtoLock::default();
            lock.tools.insert(
                Id::raw("node"),
                vec![
                    LockRecord {
                        spec: Some(UnresolvedVersionSpec::parse("18").unwrap()),
                        os: Some(SystemOS::Linux),
                        arch: Some(SystemArch::Arm64),
                        ..Default::default()
                    },
                    LockRecord {
                        spec: Some(UnresolvedVersionSpec::parse("18").unwrap()),
                        os: Some(SystemOS::Windows),
                        arch: Some(SystemArch::X64),
                        ..Default::default()
                    },
                    LockRecord {
                        spec: Some(UnresolvedVersionSpec::parse("20").unwrap()),
                        os: Some(SystemOS::Linux),
                        arch: Some(SystemArch::Arm64),
                        ..Default::default()
                    },
                ],
            );

            let specs = config_specs(&[("node", &["20"])]);
            let pruned = lock.prune_orphaned_records(&borrow_specs(&specs));

            assert_eq!(pruned, 2);
            assert_eq!(lock.tools.get("node").unwrap().len(), 1);
        }

        #[test]
        fn removes_tool_when_all_records_are_pruned() {
            let mut lock = ProtoLock::default();
            lock.tools
                .insert(Id::raw("node"), vec![record_with(Some("18"), None)]);
            lock.tools
                .insert(Id::raw("bun"), vec![record_with(Some("1.0.0"), None)]);

            let specs = config_specs(&[("node", &["20"])]);
            let pruned = lock.prune_orphaned_records(&borrow_specs(&specs));

            assert_eq!(pruned, 1);
            assert!(!lock.tools.contains_key("node"));
            assert!(lock.tools.contains_key("bun"));
        }

        #[test]
        fn returns_zero_when_nothing_is_orphaned() {
            let mut lock = ProtoLock::default();
            lock.tools
                .insert(Id::raw("node"), vec![record_with(Some("20"), None)]);

            let specs = config_specs(&[("node", &["20", "18"])]);
            let pruned = lock.prune_orphaned_records(&borrow_specs(&specs));

            assert_eq!(pruned, 0);
            assert_eq!(lock.tools.get("node").unwrap().len(), 1);
        }
    }

    mod update {
        use super::*;
        use std::path::Path;

        fn record(spec: &str) -> LockRecord {
            LockRecord {
                spec: Some(UnresolvedVersionSpec::parse(spec).unwrap()),
                version: Some(VersionSpec::parse(spec).unwrap()),
                ..Default::default()
            }
        }

        fn insert(lock: &mut ProtoLock, id: &str, spec: &str) -> bool {
            lock.update(|lockfile| {
                lockfile
                    .tools
                    .entry(Id::raw(id))
                    .or_default()
                    .push(record(spec));
                true
            })
            .unwrap()
        }

        fn list_files(dir: &Path) -> Vec<String> {
            let mut files = std::fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
                .collect::<Vec<_>>();
            files.sort();
            files
        }

        #[test]
        fn applies_changes_to_the_file_on_disk() {
            let sandbox = create_empty_sandbox();
            let path = sandbox.path().join(".protolock");

            // Like two processes that loaded the lockfile before either changed it
            let mut a = ProtoLock::load(&path).unwrap();
            let mut b = ProtoLock::load(&path).unwrap();

            insert(&mut a, "node", "20.0.0");
            insert(&mut b, "bun", "1.0.0");

            // The instance is replaced with what was written
            assert!(b.tools.contains_key("node"));
            assert!(b.tools.contains_key("bun"));

            let lock = ProtoLock::load(&path).unwrap();

            assert!(lock.tools.contains_key("node"));
            assert!(lock.tools.contains_key("bun"));
        }

        #[test]
        fn doesnt_write_if_unchanged() {
            let sandbox = create_empty_sandbox();
            let path = sandbox.path().join(".protolock");

            sandbox.create_file(".protolock", "# Written by hand\n");

            let mut lock = ProtoLock::load(&path).unwrap();

            assert!(!lock.update(|_| false).unwrap());
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                "# Written by hand\n"
            );
        }

        #[cfg(unix)]
        #[test]
        fn doesnt_lock_if_unchanged() {
            use std::os::unix::fs::PermissionsExt;

            let sandbox = create_empty_sandbox();
            let dir = sandbox.path().join("project");
            let path = dir.join(".protolock");

            sandbox.create_file("project/.protolock", "[[tools.node]]\nspec = \"20.0.0\"\n");

            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();

            let mut lock = ProtoLock::load(&path).unwrap();

            // Like a read-only checkout, where nothing can be locked or written
            let unchanged = lock.update(|lockfile| lockfile.tools.remove("bun").is_some());
            let changed = lock.update(|lockfile| lockfile.tools.remove("node").is_some());

            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();

            assert!(!unchanged.unwrap());
            assert!(changed.is_err());
            assert!(lock.tools.contains_key("node"));
        }

        #[test]
        fn removes_file_if_no_records_left() {
            let sandbox = create_empty_sandbox();
            let path = sandbox.path().join(".protolock");
            let mut lock = ProtoLock::load(&path).unwrap();

            insert(&mut lock, "node", "20.0.0");

            assert!(path.exists());

            lock.update(|lockfile| lockfile.tools.remove("node").is_some())
                .unwrap();

            assert!(!path.exists());
        }

        #[test]
        fn only_leaves_the_lockfile() {
            let sandbox = create_empty_sandbox();
            let path = sandbox.path().join(".protolock.production");
            let mut lock = ProtoLock::load(&path).unwrap();

            insert(&mut lock, "node", "20.0.0");
            insert(&mut lock, "bun", "1.0.0");

            assert_eq!(list_files(sandbox.path()), [".protolock.production"]);
        }

        #[test]
        fn serializes_concurrent_updates() {
            let sandbox = create_empty_sandbox();
            let path = sandbox.path().join(".protolock");

            let handles = (0..8)
                .map(|index| {
                    let path = path.clone();

                    std::thread::spawn(move || {
                        let mut lock = ProtoLock::load(&path).unwrap();

                        for version in 0..5 {
                            insert(
                                &mut lock,
                                &format!("tool-{index}"),
                                &format!("{version}.0.0"),
                            );
                        }
                    })
                })
                .collect::<Vec<_>>();

            for handle in handles {
                handle.join().unwrap();
            }

            let lock = ProtoLock::load(&path).unwrap();

            assert_eq!(lock.tools.len(), 8);
            assert!(lock.tools.values().all(|records| records.len() == 5));
            assert_eq!(list_files(sandbox.path()), [".protolock"]);
        }

        #[cfg(unix)]
        #[test]
        fn refuses_to_write_through_a_symlink() {
            let sandbox = create_empty_sandbox();
            let path = sandbox.path().join(".protolock");
            let target = sandbox.path().join("elsewhere");

            // Dangling, so a write would create the target
            std::os::unix::fs::symlink(&target, &path).unwrap();

            let mut lock = ProtoLock::load(&path).unwrap();
            let error = lock
                .update(|lockfile| {
                    lockfile
                        .tools
                        .insert(Id::raw("node"), vec![record("20.0.0")]);
                    true
                })
                .unwrap_err();

            assert!(error.to_string().contains("symbolic link"));
            assert!(!target.exists());
            assert!(path.symlink_metadata().unwrap().is_symlink());

            lock.tools.insert(Id::raw("node"), vec![record("20.0.0")]);

            assert!(lock.save().is_err());
            assert!(!target.exists());
        }
    }
}

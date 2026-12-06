use proto_core::{MANIFEST_NAME, ToolManifest, ToolManifestVersion};
use starbase_sandbox::create_empty_sandbox;
use std::collections::BTreeSet;
use std::path::Path;
use std::thread;
use version_spec::VersionSpec;

fn version(value: &str) -> VersionSpec {
    VersionSpec::parse(value).unwrap()
}

fn versions(values: &[&str]) -> BTreeSet<VersionSpec> {
    values.iter().map(|value| version(value)).collect()
}

fn create_dirs(root: &Path, names: &[&str]) {
    for name in names {
        std::fs::create_dir_all(root.join(name)).unwrap();
    }
}

mod tool_manifest {
    use super::*;

    mod load {
        use super::*;

        #[test]
        fn returns_empty_if_no_file() {
            let sandbox = create_empty_sandbox();

            create_dirs(sandbox.path(), &["1.0.0"]);

            let manifest = ToolManifest::load_from(sandbox.path()).unwrap();

            assert!(manifest.installed_versions.is_empty());
            assert_eq!(manifest.path, sandbox.path().join(MANIFEST_NAME));
        }

        #[test]
        fn loads_versions_from_file() {
            let sandbox = create_empty_sandbox();

            sandbox.create_file(
                MANIFEST_NAME,
                r#"{ "installed_versions": ["1.0.0"], "shim_version": 2, "versions": { "1.0.0": { "no_clean": true } } }"#,
            );

            let manifest = ToolManifest::load_from(sandbox.path()).unwrap();

            assert_eq!(manifest.installed_versions, versions(&["1.0.0"]));
            assert_eq!(manifest.shim_version, 2);
            assert!(manifest.versions[&version("1.0.0")].no_clean);
        }

        #[test]
        fn returns_empty_if_file_is_empty() {
            let sandbox = create_empty_sandbox();

            sandbox.create_file(MANIFEST_NAME, "");
            create_dirs(sandbox.path(), &["1.0.0"]);

            let manifest = ToolManifest::load_from(sandbox.path()).unwrap();

            assert!(manifest.installed_versions.is_empty());
        }

        #[test]
        fn errors_if_file_is_invalid() {
            let sandbox = create_empty_sandbox();

            sandbox.create_file(MANIFEST_NAME, r#"{ "installed_versions": ["1.0.0", "#);

            assert!(ToolManifest::load_from(sandbox.path()).is_err());
        }
    }

    mod update {
        use super::*;

        #[test]
        fn creates_file_if_missing() {
            let sandbox = create_empty_sandbox();
            let mut manifest = ToolManifest::load_from(sandbox.path().join("tool")).unwrap();

            manifest
                .update(|manifest| {
                    manifest.add_version(&version("1.0.0"), ToolManifestVersion::default())
                })
                .unwrap();

            assert_eq!(manifest.installed_versions, versions(&["1.0.0"]));

            let reloaded = ToolManifest::load_from(sandbox.path().join("tool")).unwrap();

            assert_eq!(reloaded.installed_versions, versions(&["1.0.0"]));
        }

        #[test]
        fn keeps_versions_added_by_another_instance() {
            let sandbox = create_empty_sandbox();

            // Simulates 2 processes loading the same manifest
            let mut ours = ToolManifest::load_from(sandbox.path()).unwrap();
            let mut theirs = ToolManifest::load_from(sandbox.path()).unwrap();

            theirs
                .update(|manifest| {
                    manifest.add_version(&version("1.0.0"), ToolManifestVersion::default())
                })
                .unwrap();

            ours.update(|manifest| {
                manifest.add_version(&version("2.0.0"), ToolManifestVersion::default())
            })
            .unwrap();

            // The in-memory instance reflects the file
            assert_eq!(ours.installed_versions, versions(&["1.0.0", "2.0.0"]));
            assert!(ours.versions.contains_key(&version("1.0.0")));

            let reloaded = ToolManifest::load_from(sandbox.path()).unwrap();

            assert_eq!(reloaded.installed_versions, versions(&["1.0.0", "2.0.0"]));
        }

        #[test]
        fn doesnt_restore_versions_removed_by_another_instance() {
            let sandbox = create_empty_sandbox();

            ToolManifest::update_at(sandbox.path().join(MANIFEST_NAME), |manifest| {
                manifest.add_version(&version("1.0.0"), ToolManifestVersion::default());
            })
            .unwrap();

            let mut ours = ToolManifest::load_from(sandbox.path()).unwrap();
            let mut theirs = ToolManifest::load_from(sandbox.path()).unwrap();

            theirs
                .update(|manifest| manifest.remove_version(&version("1.0.0")))
                .unwrap();

            ours.update(|manifest| {
                manifest.add_version(&version("2.0.0"), ToolManifestVersion::default())
            })
            .unwrap();

            let reloaded = ToolManifest::load_from(sandbox.path()).unwrap();

            assert_eq!(reloaded.installed_versions, versions(&["2.0.0"]));
            assert!(!reloaded.versions.contains_key(&version("1.0.0")));
        }

        #[test]
        fn keeps_metadata_of_other_versions() {
            let sandbox = create_empty_sandbox();

            ToolManifest::update_at(sandbox.path().join(MANIFEST_NAME), |manifest| {
                manifest.add_version(
                    &version("1.0.0"),
                    ToolManifestVersion {
                        no_clean: true,
                        suffix: Some("-suffix".into()),
                        ..Default::default()
                    },
                );
            })
            .unwrap();

            let mut manifest = ToolManifest::load_from(sandbox.path()).unwrap();

            manifest
                .update(|manifest| manifest.shim_version = 5)
                .unwrap();

            let reloaded = ToolManifest::load_from(sandbox.path()).unwrap();
            let entry = &reloaded.versions[&version("1.0.0")];

            assert_eq!(reloaded.shim_version, 5);
            assert!(entry.no_clean);
            assert_eq!(entry.suffix.as_deref(), Some("-suffix"));
        }

        #[test]
        fn doesnt_overwrite_an_invalid_file() {
            let sandbox = create_empty_sandbox();
            let content = r#"{ "installed_versions": ["1.0.0", "#;

            sandbox.create_file(MANIFEST_NAME, content);

            let result = ToolManifest::update_at(sandbox.path().join(MANIFEST_NAME), |manifest| {
                manifest.add_version(&version("2.0.0"), ToolManifestVersion::default());
            });

            assert!(result.is_err());
            assert_eq!(
                std::fs::read_to_string(sandbox.path().join(MANIFEST_NAME)).unwrap(),
                content
            );
        }

        // The manifest is written atomically (no temporary files are left), and
        // the lock file is removed when it's unlocked
        #[test]
        fn only_leaves_the_manifest() {
            let sandbox = create_empty_sandbox();

            for value in ["1.0.0", "2.0.0", "3.0.0"] {
                ToolManifest::update_at(sandbox.path().join(MANIFEST_NAME), |manifest| {
                    manifest.add_version(&version(value), ToolManifestVersion::default());
                })
                .unwrap();
            }

            let mut files = std::fs::read_dir(sandbox.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
                .collect::<Vec<_>>();

            files.sort();

            assert_eq!(files, [MANIFEST_NAME]);
        }

        #[test]
        fn serializes_concurrent_updates() {
            let sandbox = create_empty_sandbox();
            let path = sandbox.path().join(MANIFEST_NAME);

            let handles = (0..8)
                .map(|index| {
                    let path = path.clone();

                    thread::spawn(move || {
                        // Load before anyone has written, to have a stale instance
                        let mut manifest = ToolManifest::load(&path).unwrap();

                        manifest
                            .update(|manifest| {
                                manifest.add_version(
                                    &version(&format!("1.{index}.0")),
                                    ToolManifestVersion::default(),
                                );
                            })
                            .unwrap();
                    })
                })
                .collect::<Vec<_>>();

            for handle in handles {
                handle.join().unwrap();
            }

            let reloaded = ToolManifest::load(&path).unwrap();

            assert_eq!(reloaded.installed_versions.len(), 8);
            assert_eq!(reloaded.versions.len(), 8);
        }
    }

    mod reload_from_disk {
        use super::*;

        #[test]
        fn empties_if_no_file() {
            let sandbox = create_empty_sandbox();
            let mut manifest = ToolManifest::load_from(sandbox.path()).unwrap();

            manifest.add_version(&version("1.0.0"), ToolManifestVersion::default());
            manifest.reload_from_disk().unwrap();

            assert!(manifest.installed_versions.is_empty());
            assert_eq!(manifest.path, sandbox.path().join(MANIFEST_NAME));
        }

        #[test]
        fn observes_versions_added_by_another_instance() {
            let sandbox = create_empty_sandbox();

            let mut ours = ToolManifest::load_from(sandbox.path()).unwrap();
            let mut theirs = ToolManifest::load_from(sandbox.path()).unwrap();

            theirs
                .update(|manifest| {
                    manifest.add_version(&version("1.0.0"), ToolManifestVersion::default())
                })
                .unwrap();

            ours.reload_from_disk().unwrap();

            assert_eq!(ours.installed_versions, versions(&["1.0.0"]));
            assert!(ours.versions.contains_key(&version("1.0.0")));
        }

        #[test]
        fn observes_versions_removed_by_another_instance() {
            let sandbox = create_empty_sandbox();

            ToolManifest::update_at(sandbox.path().join(MANIFEST_NAME), |manifest| {
                manifest.add_version(&version("1.0.0"), ToolManifestVersion::default());
            })
            .unwrap();

            let mut ours = ToolManifest::load_from(sandbox.path()).unwrap();
            let mut theirs = ToolManifest::load_from(sandbox.path()).unwrap();

            theirs
                .update(|manifest| manifest.remove_version(&version("1.0.0")))
                .unwrap();

            ours.reload_from_disk().unwrap();

            assert!(ours.installed_versions.is_empty());
            assert!(ours.versions.is_empty());
        }
    }
}

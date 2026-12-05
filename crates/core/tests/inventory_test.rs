use proto_core::layout::{Inventory, decode_product_dir_name, encode_product_dir_name};
use proto_pdk_api::{LoadVersionsOutput, ToolInventoryOptions};
use starbase_sandbox::create_empty_sandbox;
use std::path::Path;
use version_spec::VersionSpec;

fn create_inventory(dir: &Path) -> Inventory {
    Inventory {
        dir: dir.to_path_buf(),
        ..Default::default()
    }
}

fn create_versions(version: &str) -> LoadVersionsOutput {
    LoadVersionsOutput {
        versions: vec![VersionSpec::parse(version).unwrap()],
        ..Default::default()
    }
}

// The cache is only read for 12 hours, so backdate the file
// well beyond that to mark it as expired
fn expire_cache(path: &Path) {
    let file = std::fs::File::options().write(true).open(path).unwrap();

    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60 * 60 * 24))
        .unwrap();
}

mod inventory {
    use super::*;

    mod remote_versions_cache {
        use super::*;

        #[test]
        fn saves_and_loads_without_scope() {
            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());

            inventory
                .save_remote_versions(&create_versions("1.2.3"), None)
                .unwrap();

            assert!(sandbox.path().join("remote-versions.json").exists());

            let data = inventory
                .load_remote_versions(false, None)
                .unwrap()
                .unwrap();

            assert_eq!(data.versions, vec![VersionSpec::parse("1.2.3").unwrap()]);
        }

        #[test]
        fn saves_and_loads_with_scope() {
            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());

            inventory
                .save_remote_versions(&create_versions("1.2.3"), Some("temurin"))
                .unwrap();

            assert!(sandbox.path().join("remote-versions-temurin.json").exists());
            assert!(!sandbox.path().join("remote-versions.json").exists());

            let data = inventory
                .load_remote_versions(false, Some("temurin"))
                .unwrap()
                .unwrap();

            assert_eq!(data.versions, vec![VersionSpec::parse("1.2.3").unwrap()]);
        }

        #[test]
        fn isolates_scopes_from_each_other() {
            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());

            inventory
                .save_remote_versions(&create_versions("1.0.0"), None)
                .unwrap();
            inventory
                .save_remote_versions(&create_versions("2.0.0"), Some("temurin"))
                .unwrap();
            inventory
                .save_remote_versions(&create_versions("3.0.0"), Some("zulu"))
                .unwrap();

            for (scope, version) in [
                (None, "1.0.0"),
                (Some("temurin"), "2.0.0"),
                (Some("zulu"), "3.0.0"),
            ] {
                let data = inventory
                    .load_remote_versions(false, scope)
                    .unwrap()
                    .unwrap();

                assert_eq!(
                    data.versions,
                    vec![VersionSpec::parse(version).unwrap()],
                    "scope: {scope:?}"
                );
            }

            assert!(
                inventory
                    .load_remote_versions(false, Some("corretto"))
                    .unwrap()
                    .is_none()
            );
        }

        #[test]
        fn returns_none_when_missing() {
            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());

            assert!(
                inventory
                    .load_remote_versions(false, None)
                    .unwrap()
                    .is_none()
            );
            assert!(
                inventory
                    .load_remote_versions(false, Some("temurin"))
                    .unwrap()
                    .is_none()
            );
        }

        #[test]
        fn returns_none_when_cache_disabled() {
            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());

            inventory
                .save_remote_versions(&create_versions("1.2.3"), Some("temurin"))
                .unwrap();

            assert!(
                inventory
                    .load_remote_versions(true, Some("temurin"))
                    .unwrap()
                    .is_none()
            );
        }

        #[test]
        fn encodes_scope_into_file_name() {
            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());

            inventory
                .save_remote_versions(&create_versions("1.2.3"), Some("scope/with:chars"))
                .unwrap();

            // The scope must not create nested directories
            for entry in std::fs::read_dir(sandbox.path()).unwrap() {
                assert!(entry.unwrap().file_type().unwrap().is_file());
            }

            let data = inventory
                .load_remote_versions(false, Some("scope/with:chars"))
                .unwrap()
                .unwrap();

            assert_eq!(data.versions, vec![VersionSpec::parse("1.2.3").unwrap()]);
        }

        #[test]
        fn writes_to_original_dir_when_set() {
            let sandbox = create_empty_sandbox();
            let original_dir = sandbox.path().join("original");
            let mut inventory = create_inventory(&sandbox.path().join("current"));
            inventory.dir_original = Some(original_dir.clone());

            inventory
                .save_remote_versions(&create_versions("1.2.3"), Some("temurin"))
                .unwrap();

            assert!(original_dir.join("remote-versions-temurin.json").exists());
            assert!(
                inventory
                    .load_remote_versions(false, Some("temurin"))
                    .unwrap()
                    .is_some()
            );
        }
    }

    mod remote_versions_cache_recovery {
        use super::*;

        #[test]
        fn treats_an_invalid_file_as_missing_and_removes_it() {
            // Partially written, empty, zeroed (after a crash), and of another type
            for content in ["{\"versions\": [\"1.2", "", "\0\0\0\0", "null"] {
                let sandbox = create_empty_sandbox();
                let inventory = create_inventory(sandbox.path());
                let path = sandbox.path().join("remote-versions.json");

                sandbox.create_file("remote-versions.json", content);

                assert!(
                    inventory
                        .load_remote_versions(false, None)
                        .unwrap()
                        .is_none()
                );
                assert!(!path.exists());

                sandbox.create_file("remote-versions.json", content);

                assert!(
                    inventory
                        .load_expired_remote_versions(None)
                        .unwrap()
                        .is_none()
                );
                assert!(!path.exists());
            }
        }

        #[cfg(unix)]
        #[test]
        fn treats_an_unreadable_file_as_missing_and_keeps_it() {
            use std::os::unix::fs::PermissionsExt;

            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());
            let path = sandbox.path().join("remote-versions.json");

            inventory
                .save_remote_versions(&create_versions("1.2.3"), None)
                .unwrap();

            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();

            let fresh = inventory.load_remote_versions(false, None);
            let expired = inventory.load_expired_remote_versions(None);

            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();

            assert!(fresh.unwrap().is_none());
            assert!(expired.unwrap().is_none());
            assert!(path.exists());
        }

        #[test]
        fn treats_a_modified_time_in_the_future_as_expired() {
            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());
            let path = sandbox.path().join("remote-versions.json");

            inventory
                .save_remote_versions(&create_versions("1.2.3"), None)
                .unwrap();

            std::fs::File::options()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(
                    std::time::SystemTime::now()
                        + std::time::Duration::from_secs(60 * 60 * 24 * 365),
                )
                .unwrap();

            assert!(
                inventory
                    .load_remote_versions(false, None)
                    .unwrap()
                    .is_none()
            );

            // Still used as a last resort
            assert!(
                inventory
                    .load_expired_remote_versions(None)
                    .unwrap()
                    .is_some()
            );
        }

        #[test]
        fn replaces_the_file_when_saving() {
            use std::io::Read;

            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());
            let path = sandbox.path().join("remote-versions.json");

            inventory
                .save_remote_versions(&create_versions("1.2.3"), None)
                .unwrap();

            let original = std::fs::read_to_string(&path).unwrap();

            // A reader that opened the file before it was saved again
            let mut reader = std::fs::File::open(&path).unwrap();

            inventory
                .save_remote_versions(&create_versions("4.5.6"), None)
                .unwrap();

            let mut content = String::new();
            reader.read_to_string(&mut content).unwrap();

            // Still reads the complete file it opened, as it was replaced,
            // instead of truncated and written again
            assert_eq!(content, original);

            let data = inventory
                .load_remote_versions(false, None)
                .unwrap()
                .unwrap();

            assert_eq!(data.versions, vec![VersionSpec::parse("4.5.6").unwrap()]);

            // Only the cache is left behind
            assert_eq!(
                std::fs::read_dir(sandbox.path())
                    .unwrap()
                    .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                    .collect::<Vec<_>>(),
                ["remote-versions.json"]
            );
        }
    }

    mod expired_remote_versions_cache {
        use super::*;

        #[test]
        fn loads_when_expired() {
            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());

            inventory
                .save_remote_versions(&create_versions("1.2.3"), None)
                .unwrap();

            expire_cache(&sandbox.path().join("remote-versions.json"));

            // The regular load ignores it, as it's beyond the cache duration
            assert!(
                inventory
                    .load_remote_versions(false, None)
                    .unwrap()
                    .is_none()
            );

            let data = inventory
                .load_expired_remote_versions(None)
                .unwrap()
                .unwrap();

            assert_eq!(data.versions, vec![VersionSpec::parse("1.2.3").unwrap()]);
        }

        #[test]
        fn loads_when_not_expired() {
            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());

            inventory
                .save_remote_versions(&create_versions("1.2.3"), None)
                .unwrap();

            let data = inventory
                .load_expired_remote_versions(None)
                .unwrap()
                .unwrap();

            assert_eq!(data.versions, vec![VersionSpec::parse("1.2.3").unwrap()]);
        }

        #[test]
        fn loads_with_scope() {
            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());

            inventory
                .save_remote_versions(&create_versions("1.2.3"), Some("temurin"))
                .unwrap();

            expire_cache(&sandbox.path().join("remote-versions-temurin.json"));

            assert!(
                inventory
                    .load_expired_remote_versions(None)
                    .unwrap()
                    .is_none()
            );

            let data = inventory
                .load_expired_remote_versions(Some("temurin"))
                .unwrap()
                .unwrap();

            assert_eq!(data.versions, vec![VersionSpec::parse("1.2.3").unwrap()]);
        }

        #[test]
        fn returns_none_when_missing() {
            let sandbox = create_empty_sandbox();
            let inventory = create_inventory(sandbox.path());

            assert!(
                inventory
                    .load_expired_remote_versions(None)
                    .unwrap()
                    .is_none()
            );
        }
    }

    mod product_dir {
        use super::*;
        use std::collections::HashSet;

        // Characters that `encode_component` dropped, replaced, or trimmed
        const UNUSUAL: [&str; 12] = [
            "1.0.0-", "1.0.0--", "1.0.0.", "1.0.0-a.", "-1.0.0", ".", "..", "lts/iron", "a\\b",
            "100%", "a b", "\u{e9}",
        ];

        fn get_dir_name(inventory: &Inventory, version: &str) -> String {
            fs_name(&inventory.get_product_dir(&VersionSpec::parse(version).unwrap()))
        }

        fn fs_name(path: &Path) -> String {
            path.file_name().unwrap().to_string_lossy().to_string()
        }

        #[test]
        fn keeps_the_name_of_typical_versions() {
            let inventory = create_inventory(Path::new("/store"));

            for version in [
                "1.2.3",
                "1.2.3.4",
                "20.11.0-rc.1",
                "2.0.0-RC1",
                "1.0.6--canary.9",
                "1.0.0+build.5",
                "2024-01-15",
                "nightly-2024-01-01",
                "canary",
                "latest",
            ] {
                assert_eq!(get_dir_name(&inventory, version), version);
            }
        }

        #[test]
        fn keeps_the_name_with_a_suffix() {
            let mut inventory = create_inventory(Path::new("/store"));
            inventory.config = ToolInventoryOptions {
                version_suffix: Some("-aarch64-apple-darwin".into()),
                ..Default::default()
            };

            assert_eq!(
                get_dir_name(&inventory, "1.80.0"),
                "1.80.0-aarch64-apple-darwin"
            );
        }

        #[test]
        fn doesnt_share_the_directory_of_another_version() {
            let inventory = create_inventory(Path::new("/store"));

            assert_eq!(get_dir_name(&inventory, "1.0.0"), "1.0.0");
            assert_eq!(get_dir_name(&inventory, "1.0.0--"), "1.0.0--");
            assert_eq!(get_dir_name(&inventory, "1.0.0-a"), "1.0.0-a");
            assert_eq!(get_dir_name(&inventory, "1.0.0-a-"), "1.0.0-a-");
            assert_eq!(get_dir_name(&inventory, "1.0.0-a."), "1.0.0-a%2E");
        }

        #[test]
        fn encodes_unusual_characters() {
            assert_eq!(encode_product_dir_name("1.0.0-"), "1.0.0-");
            assert_eq!(encode_product_dir_name("-1.0.0"), "-1.0.0");
            assert_eq!(encode_product_dir_name("1.0.0."), "1.0.0%2E");
            assert_eq!(encode_product_dir_name("."), "%2E");
            assert_eq!(encode_product_dir_name(".."), ".%2E");
            assert_eq!(encode_product_dir_name("lts/iron"), "lts%2Firon");
            assert_eq!(encode_product_dir_name("a\\b"), "a%5Cb");
            assert_eq!(encode_product_dir_name("a:b@c*"), "a%3Ab%40c%2A");
            assert_eq!(encode_product_dir_name("100%"), "100%25");
            assert_eq!(encode_product_dir_name("a b"), "a%20b");
            assert_eq!(encode_product_dir_name("\u{e9}"), "%C3%A9");
            assert_eq!(encode_product_dir_name(""), "%");
        }

        #[test]
        fn encodes_every_value_to_a_different_name() {
            let values = ["1.0.0", "1.0.0-%2D", "lts-iron", ""]
                .into_iter()
                .chain(UNUSUAL)
                .collect::<Vec<_>>();
            let names = values
                .iter()
                .map(|value| encode_product_dir_name(value))
                .collect::<HashSet<_>>();

            assert_eq!(names.len(), values.len());
        }

        #[test]
        fn decodes_what_it_encodes() {
            for value in ["1.2.3", "1.0.0-%2D", ""].into_iter().chain(UNUSUAL) {
                assert_eq!(
                    decode_product_dir_name(&encode_product_dir_name(value)).as_deref(),
                    Some(value)
                );
            }
        }

        #[test]
        fn doesnt_decode_names_it_doesnt_encode() {
            for name in [
                ".",
                "..",
                "1.0.0-a.",
                "a/b",
                "1.0.0-%2d",
                "%41",
                "a%",
                "a%2",
                "a%G1",
                "a%+1",
                "%FF",
            ] {
                assert_eq!(decode_product_dir_name(name), None, "{name}");
            }
        }
    }
}

use proto_core::test_utils::*;
use starbase_sandbox::predicates::prelude::*;

mod uninstall {
    use super::*;

    #[test]
    fn doesnt_uninstall_tool_if_doesnt_exist() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("uninstall")
                .arg("protostar")
                .arg("1.0.0")
                .arg("--yes");
        });

        assert.failure().stderr(predicate::str::contains(
            "protostar 1.0.0 has not been installed locally",
        ));
    }

    #[test]
    fn uninstalls_by_version() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("1.0.0");
            })
            .success();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("uninstall")
                    .arg("protostar")
                    .arg("1.0.0")
                    .arg("--yes");
            })
            .success();

        assert!(!sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
        assert!(
            sandbox
                .path()
                .join(".proto/tools/protostar/manifest.json")
                .exists()
        );
    }

    #[test]
    fn doesnt_uninstall_all_while_a_version_is_being_installed() {
        use starbase_utils::{fs, hash};

        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("1.0.0");
            })
            .success();

        // An install of 2.0.0 holds a lock on its temp directory,
        // where it stages its download
        let temp_dir = sandbox
            .path()
            .join(".proto/temp/protostar")
            .join(hash::base64::from_bytes("2.0.0"));
        let mut lock = fs::lock_directory(&temp_dir).unwrap();

        fs::write_file(temp_dir.join("in/download"), "").unwrap();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("uninstall").arg("protostar").arg("--yes");
        });

        assert.failure().stderr(predicate::str::contains(
            "Unable to uninstall all versions of protostar",
        ));

        assert!(sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
        assert!(temp_dir.join(".lock").exists());
        assert!(temp_dir.join("in/download").exists());

        // Once the install has finished
        lock.unlock().unwrap();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("uninstall").arg("protostar").arg("--yes");
            })
            .success();

        assert!(!sandbox.path().join(".proto/tools/protostar").exists());
        assert!(!sandbox.path().join(".proto/temp/protostar").exists());
    }

    #[test]
    fn doesnt_uninstall_all_if_doesnt_exist() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("uninstall").arg("protostar").arg("--yes");
        });

        assert.failure().stderr(predicate::str::contains(
            "protostar has not been installed locally",
        ));
    }

    #[test]
    fn uninstalls_everything() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("1.0.0");
            })
            .success();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("2.0.0");
            })
            .success();

        assert!(sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
        assert!(sandbox.path().join(".proto/tools/protostar/2.0.0").exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("uninstall").arg("protostar").arg("--yes");
            })
            .success();

        assert!(!sandbox.path().join(".proto/tools/protostar").exists());
    }

    #[test]
    fn unpins_from_config() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("1.0.0");
            })
            .success();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("uninstall")
                    .arg("protostar")
                    .arg("1.0.0")
                    .arg("--yes");
            })
            .success();

        assert_eq!(
            std::fs::read_to_string(sandbox.path().join(".prototools")).unwrap(),
            ""
        );
    }

    #[allow(deprecated)]
    #[cfg(not(windows))]
    #[test]
    fn removes_tool_bins() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".proto/tools/protostar/1.2.3/fake/file", "");
        sandbox.create_file(
            ".proto/tools/protostar/manifest.json",
            r#"{ "installed_versions": ["1.2.3"] }"#,
        );
        sandbox.create_file(".proto/bin/other", "");

        let bin1 = sandbox.path().join(".proto/bin/protostar");
        let bin2 = sandbox.path().join(".proto/bin/protostar-1");
        let bin3 = sandbox.path().join(".proto/bin/protostar-1.2");
        let src = sandbox
            .path()
            .join(".proto/tools/protostar/1.2.3/fake/file");

        std::fs::soft_link(&src, &bin1).unwrap();
        std::fs::soft_link(&src, &bin2).unwrap();
        std::fs::soft_link(&src, &bin3).unwrap();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("uninstall").arg("--yes").arg("protostar");
            })
            .success();

        assert!(!bin1.exists());
        assert!(bin1.symlink_metadata().is_err());
        assert!(!bin2.exists());
        assert!(bin2.symlink_metadata().is_err());
        assert!(!bin3.exists());
        assert!(bin3.symlink_metadata().is_err());
    }

    #[test]
    fn removes_tool_shims() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(
            ".proto/tools/protostar/manifest.json",
            r#"{ "installed_versions": ["1.2.3"] }"#,
        );
        sandbox.create_file(".proto/tools/protostar/1.2.3/protostar", "");
        sandbox.create_file(".proto/shims/protostar", "");
        sandbox.create_file(".proto/shims/protostar.exe", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("uninstall").arg("--yes").arg("protostar");
            })
            .success();

        if cfg!(windows) {
            assert!(!sandbox.path().join(".proto\\shims\\protostar.exe").exists());
        } else {
            assert!(!sandbox.path().join(".proto/shims/protostar").exists());
        }
    }

    mod override_dir {
        use super::*;
        use proto_core::warpgate::{PluginLocator, find_debug_locator};
        use proto_core::{ToolManifest, ToolManifestVersion, VersionSpec};

        // Versions are installed into `~/toolchains` (like Rust's `~/.rustup/toolchains`),
        // which also holds directories that proto doesn't manage
        fn create_override_sandbox() -> ProtoSandbox {
            let sandbox = create_empty_proto_sandbox();
            let plugin = match find_debug_locator("proto_api_usage")
                .expect("Test plugins not available. Run `just build-wasm` to build them!")
            {
                PluginLocator::File(file) => file.file.replace('\\', "/"),
                _ => unreachable!(),
            };

            sandbox.create_file(
                ".prototools",
                format!(
                    r#"
[plugins.tools]
api-usage = "{plugin}"

[settings]
builtin-backends = false
builtin-tools = false

[tools.api-usage]
inventory-override-dir = "toolchains"
"#
                ),
            );

            sandbox.create_file(".home/toolchains/unmanaged/file", "");

            sandbox
        }

        #[test]
        fn only_removes_tracked_versions_and_the_original_dir() {
            let sandbox = create_override_sandbox();

            ToolManifest::update_at(
                sandbox.path().join(".proto/tools/api-usage/manifest.json"),
                |manifest| {
                    manifest.add_version(
                        &VersionSpec::parse("1.0.0").unwrap(),
                        ToolManifestVersion::default(),
                    );
                },
            )
            .unwrap();

            sandbox.create_file(".home/toolchains/1.0.0/file", "");

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("uninstall").arg("api-usage").arg("--yes");
                })
                .success();

            assert!(!sandbox.path().join(".home/toolchains/1.0.0").exists());
            assert!(
                sandbox
                    .path()
                    .join(".home/toolchains/unmanaged/file")
                    .exists()
            );
            assert!(!sandbox.path().join(".proto/tools/api-usage").exists());
        }

        #[test]
        fn doesnt_uninstall_if_not_installed() {
            let sandbox = create_override_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("uninstall").arg("api-usage").arg("--yes");
            });

            assert
                .failure()
                .stderr(predicate::str::contains("has not been installed locally"));

            assert!(
                sandbox
                    .path()
                    .join(".home/toolchains/unmanaged/file")
                    .exists()
            );
        }
    }
}

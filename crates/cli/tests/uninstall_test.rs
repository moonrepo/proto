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

    #[test]
    fn unpins_from_config_when_written_differently() {
        // The same requirement, written with and without its operator
        for (pinned, arg) in [("1", "~1"), ("~1", "1"), ("1.0", "~1.0")] {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", format!(r#"protostar = "{pinned}""#));

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg(arg);
                })
                .success();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("uninstall").arg("protostar").arg(arg).arg("--yes");
                })
                .success();

            assert_eq!(
                std::fs::read_to_string(sandbox.path().join(".prototools")).unwrap(),
                "",
                "for {pinned} and {arg}"
            );
        }
    }

    #[test]
    fn doesnt_unpin_a_different_version() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".prototools", r#"protostar = "2""#);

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
            std::fs::read_to_string(sandbox.path().join(".prototools"))
                .unwrap()
                .trim(),
            r#"protostar = "2""#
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

    // The mocked tool is loaded as both the `protostar` tool and the `mock:protostar`
    // backend tool, which provide the same executables (`protostar` and `protostarx`),
    // like the `pnpm` tool and the `npm:pnpm` backend tool
    mod exes_provided_by_another_tool {
        use super::*;
        use proto_core::warpgate::{PluginLocator, find_debug_locator};
        use proto_shim::{get_exe_file_name, get_shim_file_name};

        fn create_backend_sandbox() -> ProtoSandbox {
            let sandbox = create_empty_proto_sandbox();
            let plugin = match find_debug_locator("proto_mocked_tool")
                .expect("Test plugins not available. Run `just build-wasm` to build them!")
            {
                PluginLocator::File(file) => file.file.replace('\\', "/"),
                _ => unreachable!(),
            };

            sandbox.create_file(
                ".prototools",
                format!(
                    r#"
[plugins.backends]
mock = "{plugin}"
"#
                ),
            );

            sandbox
        }

        fn run(sandbox: &ProtoSandbox, args: &[&str]) {
            sandbox
                .run_bin(|cmd| {
                    cmd.args(args);
                })
                .success();
        }

        fn has_shim(sandbox: &ProtoSandbox, name: &str) -> bool {
            sandbox
                .path()
                .join(".proto/shims")
                .join(get_shim_file_name(name))
                .exists()
        }

        // Bins are symlinks on Unix, and copies on Windows,
        // where only their existence can be checked
        fn assert_bin(sandbox: &ProtoSandbox, name: &str, target: Option<&str>) {
            let bin = sandbox
                .path()
                .join(".proto/bin")
                .join(get_exe_file_name(name));

            let Some(target) = target else {
                assert!(!bin.exists(), "bin {name} should not exist");
                return;
            };

            assert!(bin.exists(), "bin {name} should exist");

            if cfg!(unix) {
                let link = std::fs::read_link(&bin).unwrap();

                assert!(
                    link.ends_with(target),
                    "bin {name} should point to {target}, but points to {link:?}"
                );
            }
        }

        #[test]
        fn doesnt_link_bins_provided_by_another_tool() {
            let sandbox = create_backend_sandbox();

            run(&sandbox, &["install", "protostar", "1.0.0"]);

            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "mock:protostar", "2.0.0"]);
                })
                .success()
                .stderr(predicate::str::contains(
                    "Skipping linking binary protostar, already provided by protostar",
                ));

            assert_bin(&sandbox, "protostar", Some("protostar/1.0.0/protostar"));
            assert_bin(
                &sandbox,
                "protostarx",
                Some("protostar/1.0.0/lib/protostarx"),
            );
        }

        #[test]
        fn keeps_shims_and_bins_provided_by_another_tool() {
            let sandbox = create_backend_sandbox();

            run(&sandbox, &["install", "protostar", "1.0.0"]);
            run(&sandbox, &["install", "mock:protostar", "2.0.0"]);
            run(&sandbox, &["uninstall", "mock:protostar", "2.0.0", "--yes"]);

            assert!(has_shim(&sandbox, "protostar"));
            assert!(has_shim(&sandbox, "protostarx"));
            assert_bin(&sandbox, "protostar", Some("protostar/1.0.0/protostar"));
            assert_bin(
                &sandbox,
                "protostarx",
                Some("protostar/1.0.0/lib/protostarx"),
            );
        }

        #[test]
        fn keeps_shims_and_bins_provided_by_another_tool_when_installed_first() {
            let sandbox = create_backend_sandbox();

            run(&sandbox, &["install", "mock:protostar", "2.0.0"]);
            run(&sandbox, &["install", "protostar", "1.0.0"]);
            run(&sandbox, &["uninstall", "protostar", "1.0.0", "--yes"]);

            // Owned by the uninstalled tool, as it's named after it
            assert!(!has_shim(&sandbox, "protostar"));
            assert_bin(&sandbox, "protostar", None);

            // Owned by the backend tool, as it was linked first
            assert!(has_shim(&sandbox, "protostarx"));
            assert_bin(
                &sandbox,
                "protostarx",
                Some("mock__protostar/2.0.0/lib/protostarx"),
            );
        }

        #[test]
        fn doesnt_repoint_bins_provided_by_another_tool() {
            let sandbox = create_backend_sandbox();

            run(&sandbox, &["install", "protostar", "1.0.0"]);
            run(&sandbox, &["install", "mock:protostar", "1.1.0"]);
            run(&sandbox, &["install", "mock:protostar", "1.2.0"]);

            // Not the last version, so the bins are re-pointed to 1.1.0
            run(&sandbox, &["uninstall", "mock:protostar", "1.2.0", "--yes"]);

            assert!(has_shim(&sandbox, "protostar"));
            assert!(has_shim(&sandbox, "protostarx"));
            assert_bin(&sandbox, "protostar", Some("protostar/1.0.0/protostar"));
            assert_bin(
                &sandbox,
                "protostarx",
                Some("protostar/1.0.0/lib/protostarx"),
            );
        }
    }

    // Like the cargo and npm backends, the plugin scans the install
    // directory, so it must be located before the directory is removed
    mod exes_located_from_the_install_dir {
        use super::*;
        use proto_core::warpgate::{PluginLocator, find_debug_locator};
        use proto_shim::{get_exe_file_name, get_shim_file_name};

        fn create_scan_sandbox() -> ProtoSandbox {
            let sandbox = create_empty_proto_sandbox();
            let plugin = match find_debug_locator("proto_mocked_tool")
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
protoscan = "{plugin}"
"#
                ),
            );

            sandbox
        }

        fn run(sandbox: &ProtoSandbox, args: &[&str]) {
            sandbox
                .run_bin(|cmd| {
                    cmd.args(args);
                })
                .success();
        }

        fn has_shim(sandbox: &ProtoSandbox, name: &str) -> bool {
            sandbox
                .path()
                .join(".proto/shims")
                .join(get_shim_file_name(name))
                .exists()
        }

        fn get_bin(sandbox: &ProtoSandbox, name: &str) -> std::path::PathBuf {
            sandbox
                .path()
                .join(".proto/bin")
                .join(get_exe_file_name(name))
        }

        #[test]
        fn removes_shims_and_bins() {
            let sandbox = create_scan_sandbox();

            run(&sandbox, &["install", "protoscan", "1.0.0"]);

            assert!(has_shim(&sandbox, "protoscan"));
            assert!(has_shim(&sandbox, "protoscanx"));
            assert!(get_bin(&sandbox, "protoscan").exists());
            assert!(get_bin(&sandbox, "protoscanx").exists());

            run(&sandbox, &["uninstall", "protoscan", "1.0.0", "--yes"]);

            assert!(!has_shim(&sandbox, "protoscan"));
            assert!(!has_shim(&sandbox, "protoscanx"));
            assert!(!get_bin(&sandbox, "protoscan").exists());
            assert!(!get_bin(&sandbox, "protoscanx").exists());
        }

        #[test]
        fn repoints_bins_to_the_remaining_version() {
            let sandbox = create_scan_sandbox();

            run(&sandbox, &["install", "protoscan", "1.0.0"]);
            run(&sandbox, &["install", "protoscan", "2.0.0"]);
            run(&sandbox, &["uninstall", "protoscan", "2.0.0", "--yes"]);

            assert!(has_shim(&sandbox, "protoscan"));
            assert!(has_shim(&sandbox, "protoscanx"));

            for (name, target) in [
                ("protoscan", "protoscan/1.0.0/protoscan"),
                ("protoscanx", "protoscan/1.0.0/lib/protoscanx"),
            ] {
                let bin = get_bin(&sandbox, name);

                assert!(bin.exists(), "bin {name} should exist");

                // Bins are copies on Windows, where only their existence can be checked
                if cfg!(unix) {
                    let link = std::fs::read_link(&bin).unwrap();

                    assert!(
                        link.ends_with(target),
                        "bin {name} should point to {target}, but points to {link:?}"
                    );
                }
            }
        }
    }
}

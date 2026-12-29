use proto_core::test_utils::*;
use proto_core::{
    LockRecord, PinLocation, ProtoConfig, ToolContext, ToolManifest, UnresolvedVersionSpec,
    VersionSpec,
};
use proto_pdk_api::Checksum;
use starbase_sandbox::predicates::prelude::*;
use std::collections::BTreeSet;
use std::fs;
use std::time::SystemTime;
use system_env::{SystemArch, SystemOS};

mod install_one {
    use super::*;

    #[test]
    fn installs_without_patch() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("2.5");
            })
            .success();

        assert!(
            sandbox
                .path()
                .join(".proto/tools/protostar/2.5.15")
                .exists()
        );
    }

    #[test]
    fn installs_without_minor() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("2");
            })
            .success();

        assert!(
            sandbox
                .path()
                .join(".proto/tools/protostar/2.10.15")
                .exists()
        );
    }

    #[test]
    fn installs_from_alias() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("stable");
            })
            .success();

        assert!(sandbox.path().join(".proto/tools/protostar/5.0.0").exists());
    }

    #[test]
    fn installs_via_detection() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".protostarrc", "1.2.3");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar");
            })
            .success();

        assert!(sandbox.path().join(".proto/tools/protostar/1.2.3").exists());
    }

    #[test]
    fn installs_via_prototools() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".prototools", "protostar = \"1.2.3\"");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar");
            })
            .success();

        assert!(sandbox.path().join(".proto/tools/protostar/1.2.3").exists());
    }

    #[test]
    fn prefers_prototools_over_ecosystem_file() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(
            ".prototools",
            "protostar = \"1.2.3\"\n\n[settings]\ndetect-strategy = \"prefer-prototools\"\n",
        );
        sandbox.create_file(".protostarrc", "^1.2.3");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar");
            })
            .success();

        assert!(sandbox.path().join(".proto/tools/protostar/1.2.3").exists());
        assert!(
            !sandbox
                .path()
                .join(".proto/tools/protostar/1.10.15")
                .exists()
        );
    }

    #[test]
    fn only_prototools_ignores_ecosystem_file() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(
            ".prototools",
            "protostar = \"1.2.3\"\n\n[settings]\ndetect-strategy = \"only-prototools\"\n",
        );
        sandbox.create_file(".protostarrc", "^1.2.3");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar");
            })
            .success();

        assert!(sandbox.path().join(".proto/tools/protostar/1.2.3").exists());
        assert!(
            !sandbox
                .path()
                .join(".proto/tools/protostar/1.10.15")
                .exists()
        );
    }

    #[test]
    fn skips_ecosystem_file_from_parent_dir_outside_of_home() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".protostarrc", "1.2.3");
        sandbox.create_file("nested/.gitkeep", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install")
                    .arg("protostar")
                    .current_dir(sandbox.path().join("nested"));
            })
            .success();

        // Plugins can't access this parent, so the latest version is used
        assert!(!sandbox.path().join(".proto/tools/protostar/1.2.3").exists());
    }

    #[test]
    fn installs_latest_if_no_version() {
        let sandbox = create_empty_proto_sandbox();

        assert!(!sandbox.path().join(".proto/tools/protostar").exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar");
            })
            .success();

        assert!(
            sandbox
                .path()
                .join(".proto/tools/protostar/5.10.15")
                .exists()
        );
    }

    #[test]
    fn installs_and_uninstalls_proto() {
        let sandbox = create_empty_proto_sandbox();
        let tool_dir = sandbox.path().join(".proto/tools/proto/0.45.0");

        assert!(!tool_dir.exists());

        // Install
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("proto").arg("0.45.0");
            })
            .success();

        assert!(tool_dir.exists());

        assert.stdout(predicate::str::contains("proto 0.45.0 has been installed"));

        // Uninstall
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("uninstall").arg("proto").arg("0.45.0").arg("--yes");
            })
            .success();

        assert!(!tool_dir.exists());

        assert.stdout(predicate::str::contains(
            "proto 0.45.0 has been uninstalled!",
        ));
    }

    #[test]
    fn installs_and_uninstalls_tool() {
        let sandbox = create_empty_proto_sandbox();
        let tool_dir = sandbox.path().join(".proto/tools/protostar/5.0.0");

        assert!(!tool_dir.exists());

        // Install
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("5.0.0");
            })
            .success();

        assert!(tool_dir.exists());

        assert.stdout(predicate::str::contains(
            "protostar 5.0.0 has been installed",
        ));

        // Uninstall
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("uninstall")
                    .arg("protostar")
                    .arg("5.0.0")
                    .arg("--yes");
            })
            .success();

        assert!(!tool_dir.exists());

        assert.stdout(predicate::str::contains(
            "protostar 5.0.0 has been uninstalled!",
        ));
    }

    #[test]
    fn installs_and_reinstalls_canary_tool() {
        let sandbox = create_empty_proto_sandbox();
        let tool_dir = sandbox.path().join(".proto/tools/protostar/canary");
        let tool_bin = if cfg!(windows) {
            sandbox
                .path()
                .join(".proto/tools/protostar/canary/protostar.exe")
        } else {
            sandbox
                .path()
                .join(".proto/tools/protostar/canary/protostar")
        };

        assert!(!tool_dir.exists());
        assert!(!tool_bin.exists());

        // Install
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("canary");
            })
            .success();

        assert!(tool_dir.exists());
        assert!(tool_bin.exists());

        assert.stdout(predicate::str::contains(
            "protostar canary has been installed to",
        ));

        // Support for ctime in tmpfs requires recent linux kernel (>6.11)
        // touch the downloaded bin to modify the mtime instead
        let mtime_original = fs::metadata(tool_bin.clone()).unwrap().modified().unwrap();
        fs::File::options()
            .write(true)
            .open(tool_bin.clone())
            .unwrap()
            .set_modified(SystemTime::now())
            .unwrap();
        let mtime = fs::metadata(tool_bin.clone()).unwrap().modified().unwrap();
        assert_ne!(mtime, mtime_original);

        // Install without --force
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("canary");
            })
            .success();

        assert!(tool_dir.exists());
        assert!(tool_bin.exists());

        let mtime_no_reinstall = fs::metadata(tool_bin.clone()).unwrap().modified().unwrap();
        assert_eq!(mtime, mtime_no_reinstall);

        assert.stdout(predicate::str::contains(
            "protostar canary has already been installed at",
        ));

        // Install with --force
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("install")
                    .arg("protostar")
                    .arg("canary")
                    .arg("--force");
            })
            .success();

        assert!(tool_dir.exists());
        assert!(tool_bin.exists());

        let mtime_reinstall = fs::metadata(tool_bin.clone()).unwrap().modified().unwrap();
        assert_ne!(mtime, mtime_reinstall);

        assert.stdout(predicate::str::contains(
            "protostar canary has been installed to",
        ));
    }

    #[test]
    fn subsequent_req_install_doesnt_resolve_from_manifest() {
        let sandbox = create_empty_proto_sandbox();

        // Install a non-latest version
        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("2.5.10");
            })
            .success();

        assert!(
            sandbox
                .path()
                .join(".proto/tools/protostar/2.5.10")
                .exists()
        );

        // Install again with a requirement that should resolve
        // to the latest version
        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("~2.5");
            })
            .success();

        assert!(
            sandbox
                .path()
                .join(".proto/tools/protostar/2.5.15")
                .exists()
        );
    }

    #[test]
    fn resolves_config_aliases() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"[tools.protostar.aliases]
work = "~2.5"
"#,
        );

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("work");
            })
            .success();

        assert!(
            sandbox
                .path()
                .join(".proto/tools/protostar/2.5.15")
                .exists()
        );
    }

    #[test]
    fn doesnt_install_tool_if_exists() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("1.0.0");
            })
            .success();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("1.0.0");
            })
            .success();

        assert.stdout(predicate::str::contains(
            "protostar 1.0.0 has already been installed",
        ));
    }

    #[test]
    fn creates_all_shims() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("1.0.0");
            })
            .success();

        if cfg!(windows) {
            assert!(sandbox.path().join(".proto/shims/protostar.exe").exists());
        } else {
            assert!(sandbox.path().join(".proto/shims/protostar").exists());
        }

        // Check that the registry was created also
        assert!(sandbox.path().join(".proto/shims/registry.json").exists());
    }

    #[test]
    fn creates_shims_if_the_tool_already_exists() {
        let sandbox = create_empty_proto_sandbox();

        // Install once
        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("1.0.0");
            })
            .success();

        // Remove shims
        fs::remove_dir_all(sandbox.path().join(".proto/shims")).unwrap();

        // Install again
        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("protostar").arg("1.0.0");
            })
            .success();

        if cfg!(windows) {
            assert!(sandbox.path().join(".proto/shims/protostar.exe").exists());
        } else {
            assert!(sandbox.path().join(".proto/shims/protostar").exists());
        }

        // Check that the registry was created also
        assert!(sandbox.path().join(".proto/shims/registry.json").exists());
    }

    #[test]
    fn updates_the_manifest_when_installing() {
        let sandbox = create_empty_proto_sandbox();
        let manifest_file = sandbox.path().join(".proto/tools/protostar/manifest.json");

        // Install
        sandbox
            .run_bin(|cmd| {
                cmd.arg("install")
                    .arg("protostar")
                    .arg("1.0.0")
                    .arg("--pin")
                    .arg("local");
            })
            .success();

        let manifest = ToolManifest::load(&manifest_file).unwrap();
        let config = load_config(sandbox.path().join(".proto"));

        assert_eq!(
            config
                .versions
                .get(&ToolContext::parse("protostar").unwrap())
                .unwrap(),
            &UnresolvedVersionSpec::parse("1.0.0").unwrap()
        );
        assert_eq!(
            manifest.installed_versions,
            BTreeSet::from_iter([VersionSpec::parse("1.0.0").unwrap()])
        );
        assert!(
            manifest
                .versions
                .contains_key(&VersionSpec::parse("1.0.0").unwrap())
        );

        // Uninstall
        sandbox
            .run_bin(|cmd| {
                cmd.arg("uninstall")
                    .arg("protostar")
                    .arg("1.0.0")
                    .arg("--yes");
            })
            .success();

        let manifest = ToolManifest::load(&manifest_file).unwrap();
        let config = load_config(sandbox.path().join(".proto"));

        assert_eq!(
            config
                .versions
                .get(&ToolContext::parse("protostar").unwrap()),
            None
        );
        assert_eq!(manifest.installed_versions, BTreeSet::default());
        assert!(
            !manifest
                .versions
                .contains_key(&VersionSpec::parse("1.0.0").unwrap())
        );
    }

    mod pin {
        use super::*;

        #[test]
        fn can_pin_when_installing() {
            let sandbox = create_empty_proto_sandbox();
            let manifest_file = sandbox.path().join(".proto/tools/protostar/manifest.json");

            ProtoConfig::update(sandbox.path(), |config| {
                config.versions.get_or_insert_default().insert(
                    ToolContext::parse("protostar").unwrap(),
                    UnresolvedVersionSpec::parse("1.0.0").unwrap().into(),
                );
            })
            .unwrap();

            ToolManifest::update_at(&manifest_file, |manifest| {
                manifest
                    .installed_versions
                    .insert(VersionSpec::parse("1.0.0").unwrap());
            })
            .unwrap();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg("2.0.0")
                        .arg("--pin");
                })
                .success();

            let manifest = ToolManifest::load(&manifest_file).unwrap();
            let config = load_config(sandbox.path());

            assert_eq!(
                config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::parse("2.0.0").unwrap()
            );
            assert_eq!(
                manifest.installed_versions,
                BTreeSet::from_iter([
                    VersionSpec::parse("1.0.0").unwrap(),
                    VersionSpec::parse("2.0.0").unwrap(),
                ])
            );
        }

        #[test]
        fn can_pin_global_explicitly() {
            let sandbox = create_empty_proto_sandbox();
            let manifest_file = sandbox.path().join(".proto/tools/protostar/manifest.json");

            ProtoConfig::update(sandbox.path().join(".proto"), |config| {
                config.versions.get_or_insert_default().insert(
                    ToolContext::parse("protostar").unwrap(),
                    UnresolvedVersionSpec::parse("1.0.0").unwrap().into(),
                );
            })
            .unwrap();

            ToolManifest::update_at(&manifest_file, |manifest| {
                manifest
                    .installed_versions
                    .insert(VersionSpec::parse("1.0.0").unwrap());
            })
            .unwrap();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg("2.0.0")
                        .arg("--pin")
                        .arg("global");
                })
                .success();

            let manifest = ToolManifest::load(&manifest_file).unwrap();
            let config = load_config(sandbox.path().join(".proto"));

            assert_eq!(
                config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::parse("2.0.0").unwrap()
            );
            assert_eq!(
                manifest.installed_versions,
                BTreeSet::from_iter([
                    VersionSpec::parse("1.0.0").unwrap(),
                    VersionSpec::parse("2.0.0").unwrap(),
                ])
            );
        }

        #[test]
        fn can_pin_local_explicitly() {
            let sandbox = create_empty_proto_sandbox();
            let manifest_file = sandbox.path().join(".proto/tools/protostar/manifest.json");

            ProtoConfig::update(sandbox.path(), |config| {
                config.versions.get_or_insert_default().insert(
                    ToolContext::parse("protostar").unwrap(),
                    UnresolvedVersionSpec::parse("1.0.0").unwrap().into(),
                );
            })
            .unwrap();

            ToolManifest::update_at(&manifest_file, |manifest| {
                manifest
                    .installed_versions
                    .insert(VersionSpec::parse("1.0.0").unwrap());
            })
            .unwrap();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg("2.0.0")
                        .arg("--pin")
                        .arg("local");
                })
                .success();

            let manifest = ToolManifest::load(&manifest_file).unwrap();
            let config = load_config(sandbox.path());

            assert_eq!(
                config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::parse("2.0.0").unwrap()
            );
            assert_eq!(
                manifest.installed_versions,
                BTreeSet::from_iter([
                    VersionSpec::parse("1.0.0").unwrap(),
                    VersionSpec::parse("2.0.0").unwrap(),
                ])
            );
        }

        #[test]
        fn can_pin_when_already_installed() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .success();

            // Manually change it to something else
            ProtoConfig::update(sandbox.path(), |config| {
                config.versions.get_or_insert_default().insert(
                    ToolContext::parse("protostar").unwrap(),
                    UnresolvedVersionSpec::parse("5.0.0").unwrap().into(),
                );
            })
            .unwrap();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg("1.0.0")
                        .arg("--pin");
                })
                .success();

            let config = load_config(sandbox.path());

            assert_eq!(
                config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::parse("1.0.0").unwrap()
            );
        }

        #[test]
        fn preserves_alias_when_pinning() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg("stable")
                        .arg("--pin")
                        .arg("global");
                })
                .success();

            let config = load_config(sandbox.path().join(".proto"));

            assert_eq!(
                config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::Alias("stable".into())
            );
            assert!(sandbox.path().join(".proto/tools/protostar/5.0.0").exists());
        }

        #[test]
        fn preserves_alias_when_pinning_already_installed() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("stable");
                })
                .success();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg("stable")
                        .arg("--pin");
                })
                .success()
                .stdout(predicate::str::contains("has already been installed"));

            let config = load_config(sandbox.path());

            assert_eq!(
                config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::Alias("stable".into())
            );
        }

        #[test]
        fn preserves_config_alias_when_pinning() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"[tools.protostar.aliases]
work = "~2.5"
"#,
            );

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg("work")
                        .arg("--pin")
                        .arg("local");
                })
                .success();

            let config = load_config(sandbox.path());

            assert_eq!(
                config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::Alias("work".into())
            );
        }

        #[test]
        fn pins_resolved_version_for_latest() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg("latest")
                        .arg("--pin");
                })
                .success();

            let config = load_config(sandbox.path());
            let pinned = config
                .versions
                .get(&ToolContext::parse("protostar").unwrap())
                .unwrap();

            // Pinning `latest` would follow new releases,
            // instead of the version that was installed
            assert!(pinned.req.is_fully_qualified(), "pinned {pinned}");
        }

        #[test]
        fn pins_resolved_version_for_requirement() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("2.5").arg("--pin");
                })
                .success();

            let config = load_config(sandbox.path());

            assert_eq!(
                config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::parse("2.5.15").unwrap()
            );
        }

        #[test]
        fn can_pin_latest_locally_using_setting() {
            let sandbox = create_empty_proto_sandbox();

            // Local
            ProtoConfig::update(sandbox.path(), |config| {
                config.settings.get_or_insert_default().pin_latest = Some(PinLocation::Local);

                config.versions.get_or_insert_default().insert(
                    ToolContext::parse("protostar").unwrap(),
                    UnresolvedVersionSpec::parse("1.0.0").unwrap().into(),
                );
            })
            .unwrap();

            // Global
            ProtoConfig::update(sandbox.path().join(".proto"), |config| {
                config.versions.get_or_insert_default().insert(
                    ToolContext::parse("protostar").unwrap(),
                    UnresolvedVersionSpec::parse("2.0.0").unwrap().into(),
                );
            })
            .unwrap();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("latest");
                })
                .success();

            let global_config = load_config(sandbox.path().join(".proto"));

            assert_eq!(
                global_config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::parse("2.0.0").unwrap()
            );

            let local_config = load_config(sandbox.path());

            assert_ne!(
                local_config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::parse("1.0.0").unwrap()
            );
        }

        #[test]
        fn can_pin_latest_globally_using_setting() {
            let sandbox = create_empty_proto_sandbox();

            // Local
            ProtoConfig::update(sandbox.path(), |config| {
                config.settings.get_or_insert_default().pin_latest = Some(PinLocation::Global);

                config.versions.get_or_insert_default().insert(
                    ToolContext::parse("protostar").unwrap(),
                    UnresolvedVersionSpec::parse("1.0.0").unwrap().into(),
                );
            })
            .unwrap();

            // Global
            ProtoConfig::update(sandbox.path().join(".proto"), |config| {
                config.versions.get_or_insert_default().insert(
                    ToolContext::parse("protostar").unwrap(),
                    UnresolvedVersionSpec::parse("2.0.0").unwrap().into(),
                );
            })
            .unwrap();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("latest");
                })
                .success();

            let global_config = load_config(sandbox.path().join(".proto"));

            assert_ne!(
                global_config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::parse("2.0.0").unwrap()
            );

            let local_config = load_config(sandbox.path());

            assert_eq!(
                local_config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::parse("1.0.0").unwrap()
            );
        }

        #[test]
        fn pins_to_arg_over_setting() {
            let sandbox = create_empty_proto_sandbox();

            // Local
            ProtoConfig::update(sandbox.path(), |config| {
                config.settings.get_or_insert_default().pin_latest = Some(PinLocation::Global);

                config.versions.get_or_insert_default().insert(
                    ToolContext::parse("protostar").unwrap(),
                    UnresolvedVersionSpec::parse("1.0.0").unwrap().into(),
                );
            })
            .unwrap();

            // Global
            ProtoConfig::update(sandbox.path().join(".proto"), |config| {
                config.versions.get_or_insert_default().insert(
                    ToolContext::parse("protostar").unwrap(),
                    UnresolvedVersionSpec::parse("2.0.0").unwrap().into(),
                );
            })
            .unwrap();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg("latest")
                        .arg("--pin")
                        .arg("local");
                })
                .success();

            let global_config = load_config(sandbox.path().join(".proto"));

            assert_eq!(
                global_config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::parse("2.0.0").unwrap()
            );

            let local_config = load_config(sandbox.path());

            assert_ne!(
                local_config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap())
                    .unwrap(),
                &UnresolvedVersionSpec::parse("1.0.0").unwrap()
            );
        }

        #[test]
        fn doesnt_pin_using_setting_if_not_latest() {
            let sandbox = create_empty_proto_sandbox();

            // Local
            ProtoConfig::update(sandbox.path(), |config| {
                config.settings.get_or_insert_default().pin_latest = Some(PinLocation::Local);
            })
            .unwrap();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .success();

            let local_config = load_config(sandbox.path());

            assert_eq!(
                local_config
                    .versions
                    .get(&ToolContext::parse("protostar").unwrap()),
                None
            );
        }
    }

    mod bins {
        use super::*;

        #[cfg(not(windows))]
        #[test]
        fn symlinks_bins() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .success();

            let link1 = sandbox.path().join(".proto/bin/protostar");
            let link2 = sandbox.path().join(".proto/bin/protostar-1");
            let link3 = sandbox.path().join(".proto/bin/protostar-1.0");
            let src = sandbox
                .path()
                .join(".proto/tools/protostar/1.0.0/protostar");

            assert!(link1.exists());
            assert!(link2.exists());
            assert!(link3.exists());

            assert_eq!(std::fs::read_link(link1).unwrap(), src);
            assert_eq!(std::fs::read_link(link2).unwrap(), src);
            assert_eq!(std::fs::read_link(link3).unwrap(), src);
        }

        #[cfg(windows)]
        #[test]
        fn creates_bins() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .success();

            let link1 = sandbox.path().join(".proto/bin/protostar.exe");
            let link2 = sandbox.path().join(".proto/bin/protostar-1.exe");
            let link3 = sandbox.path().join(".proto/bin/protostar-1.0.exe");

            assert!(link1.exists());
            assert!(link2.exists());
            assert!(link3.exists());
        }
    }

    mod requirements {
        use super::*;

        #[test]
        fn errors_if_reqs_not_met() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("moonbase").arg("1.0.0");
                })
                .failure();

            assert.stderr(predicate::str::contains(
                "moonbase requires moonstone to function correctly",
            ));
        }

        #[test]
        fn passes_if_reqs_met() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", r#"moonstone = "2""#);

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("moonbase").arg("1.0.0");
                })
                .success();

            assert.stdout(predicate::str::contains(
                "moonbase 1.0.0 has been installed",
            ));
        }

        #[test]
        fn passes_if_reqs_set_with_env_var() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("moonbase")
                        .arg("1.0.0")
                        .env("PROTO_MOONSTONE_VERSION", "2");
                })
                .success();

            assert.stdout(predicate::str::contains(
                "moonbase 1.0.0 has been installed",
            ));
        }

        #[test]
        fn errors_if_configured_reqs_not_met() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[tools.protostar]
requires = ["protoform"]
"#,
            );

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .failure();

            assert.stderr(predicate::str::contains(
                "protostar requires protoform to function correctly",
            ));
        }

        #[test]
        fn passes_if_configured_reqs_met() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
protoform = "1.0.0"

[tools.protostar]
requires = ["protoform"]
"#,
            );

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .success();

            assert.stdout(predicate::str::contains(
                "protostar 1.0.0 has been installed",
            ));
        }

        #[test]
        fn errors_if_tool_requires_itself() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[tools.protostar]
requires = ["protostar"]
"#,
            );

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .failure();

            assert.stderr(predicate::str::contains("protostar cannot require itself"));
        }
    }

    mod manifest_lockfile {
        use super::*;

        #[test]
        fn adds_and_removes_lockfile_entries() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .success();

            let mut manifest =
                ToolManifest::load_from(sandbox.path().join(".proto/tools/protostar")).unwrap();
            let lock = manifest
                .versions
                .remove(&VersionSpec::parse("1.0.0").unwrap())
                .unwrap()
                .lock
                .unwrap();

            assert_eq!(
                lock,
                LockRecord {
                    os: Some(SystemOS::default()),
                    arch: Some(SystemArch::default()),
                    libc: host_libc(),
                    // spec: Some(UnresolvedVersionSpec::parse("1.0.0").unwrap()),
                    // version: Some(VersionSpec::parse("1.0.0").unwrap()),
                    checksum: Some(Checksum::sha256(
                        "92521fc3cbd964bdc9f584a991b89fddaa5754ed1cc96d6d42445338669c1305".into()
                    )),
                    ..Default::default()
                }
            );

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("uninstall")
                        .arg("protostar")
                        .arg("1.0.0")
                        .arg("--yes");
                })
                .success();

            let manifest =
                ToolManifest::load_from(sandbox.path().join(".proto/tools/protostar")).unwrap();

            assert!(manifest.versions.is_empty());
        }

        #[test]
        fn errors_if_checksum_mismatch() {
            let sandbox = create_empty_proto_sandbox();
            let manifest_path = sandbox.path().join(".proto/tools/protostar/manifest.json");

            fs::create_dir_all(manifest_path.parent().unwrap()).unwrap();

            fs::write(
                manifest_path,
                r#"{
    "versions": {
        "1.0.0": {
            "lock": {
                "checksum": "sha256:12345somefakehash67890"
            }
        }
    }
}"#,
            )
            .unwrap();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .failure();

            assert.stderr(predicate::str::contains("Checksum mismatch"));
        }
    }

    mod offline {
        use super::*;
        use starbase_sandbox::SandboxAssert;

        /// Install a version, and remove the cache of available versions,
        /// like it was never written, or was removed as it was invalid.
        fn install_without_versions_cache(version: &str) -> ProtoSandbox {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg(version);
                })
                .success();

            let cache_path = sandbox
                .path()
                .join(".proto/tools/protostar/remote-versions.json");

            assert!(cache_path.exists());

            std::fs::remove_file(cache_path).unwrap();

            sandbox
        }

        #[test]
        fn resolves_to_an_installed_version_without_versions_cache() {
            let sandbox = install_without_versions_cache("5.10.0");
            sandbox.create_file(".prototools", "protostar = \"~5.10\"\n");

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("bin").arg("protostar").env("PROTO_OFFLINE", "1");
                })
                .success();

            assert.stdout(predicate::str::contains("5.10.0"));
        }

        #[test]
        fn errors_without_versions_cache_when_no_installed_version_satisfies() {
            let sandbox = install_without_versions_cache("5.10.0");
            sandbox.create_file(".prototools", "protostar = \"~4\"\n");

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("bin").arg("protostar").env("PROTO_OFFLINE", "1");
                })
                .failure();

            assert.stderr(predicate::str::contains("Internet connection required"));
        }

        #[test]
        fn reports_installed_version_without_versions_cache() {
            let sandbox = install_without_versions_cache("5.10.0");

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg("~5.10")
                        .env("PROTO_OFFLINE", "1");
                })
                .success();

            assert.stdout(predicate::str::contains("has already been installed"));
        }

        fn install<'s>(sandbox: &'s ProtoSandbox, envs: &[(&str, &str)]) -> SandboxAssert<'s> {
            sandbox.run_bin(|cmd| {
                cmd.arg("install")
                    .arg("protostar")
                    .arg("1.0.0")
                    .env_remove("PROTO_OFFLINE")
                    .env_remove("PROTO_OFFLINE_HOSTS")
                    .env_remove("PROTO_OFFLINE_OVERRIDE_HOSTS")
                    .envs(envs.iter().copied());
            })
        }

        #[test]
        fn installs_when_overriding_default_hosts_without_custom_hosts() {
            let sandbox = create_empty_proto_sandbox();

            install(&sandbox, &[("PROTO_OFFLINE_OVERRIDE_HOSTS", "true")]).success();

            assert!(sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
        }

        #[test]
        fn installs_when_overriding_default_hosts_without_custom_hosts_in_config() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                "[settings.offline]\noverride-default-hosts = true\n",
            );

            install(&sandbox, &[]).success();

            assert!(sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
        }

        #[test]
        fn ignores_empty_custom_hosts() {
            let sandbox = create_empty_proto_sandbox();

            install(
                &sandbox,
                &[
                    ("PROTO_OFFLINE_OVERRIDE_HOSTS", "true"),
                    ("PROTO_OFFLINE_HOSTS", " , "),
                ],
            )
            .success();

            assert!(sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
        }

        #[test]
        fn requires_a_connection_when_custom_hosts_are_unreachable() {
            let sandbox = create_empty_proto_sandbox();

            let assert = install(
                &sandbox,
                &[
                    ("PROTO_OFFLINE_OVERRIDE_HOSTS", "true"),
                    // Nothing listens on port 1, so the connection is refused
                    ("PROTO_OFFLINE_HOSTS", "127.0.0.1:1"),
                ],
            )
            .failure();

            assert.stderr(predicate::str::contains("Internet connection required"));
        }

        // Nothing listens on port 1, so the connection is refused
        const UNREACHABLE_HOSTS: &str =
            "[settings.offline]\noverride-default-hosts = true\ncustom-hosts = [\"127.0.0.1:1\"]\n";

        #[test]
        fn ignores_global_settings_in_local_mode() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".proto/.prototools", UNREACHABLE_HOSTS);

            install(&sandbox, &[("PROTO_CONFIG_MODE", "local")]).success();

            assert!(sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
        }

        #[test]
        fn inherits_global_settings_in_upwards_mode() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".proto/.prototools", UNREACHABLE_HOSTS);

            let assert = install(&sandbox, &[("PROTO_CONFIG_MODE", "upwards")]).failure();

            assert.stderr(predicate::str::contains("Internet connection required"));
        }
    }
}

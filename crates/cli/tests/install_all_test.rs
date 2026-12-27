use proto_core::test_utils::*;
use proto_core::{LockRecord, ToolManifest, VersionSpec};
use proto_pdk_api::Checksum;
use starbase_sandbox::predicates::prelude::*;
use std::path::Path;
use system_env::{SystemArch, SystemOS};

mod install_all {
    use super::*;

    #[test]
    fn installs_all_tools() {
        let sandbox = create_empty_proto_sandbox_with_shared_plugins();
        let protostar_path = sandbox.path().join(".proto/tools/protostar/1.0.0");
        let moonstone_path = sandbox.path().join(".proto/tools/moonstone/2.0.0");
        let moonbase_path = sandbox.path().join(".proto/tools/moonbase/3.0.0");

        sandbox.create_file(
            ".prototools",
            r#"protostar = "1.0.0"
moonstone = "2.0.0"
moonbase = "3.0.0"
    "#,
        );

        assert!(!protostar_path.exists());
        assert!(!moonstone_path.exists());
        assert!(!moonbase_path.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install"); // use
            })
            .success();

        assert!(protostar_path.exists());
        assert!(moonstone_path.exists());
        assert!(moonbase_path.exists());
    }

    #[test]
    fn installs_tool_via_detection() {
        let sandbox = create_empty_proto_sandbox_with_shared_plugins();
        let protostar_path = sandbox.path().join(".proto/tools/protostar/1.0.0");

        sandbox.create_file(".protostarrc", "1.0.0");

        assert!(!protostar_path.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("use"); // install
            })
            .success();

        assert!(protostar_path.exists());
    }

    #[test]
    fn doesnt_install_global_tools() {
        let sandbox = create_empty_proto_sandbox_with_shared_plugins();
        let protostar_path = sandbox.path().join(".proto/tools/protostar/1.0.0");
        let moonstone_path = sandbox.path().join(".proto/tools/moonstone/3.0.0");

        sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);
        sandbox.create_file(".proto/.prototools", r#"moonstone = "3.0.0""#);

        assert!(!protostar_path.exists());
        assert!(!moonstone_path.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("use");
            })
            .success();

        assert!(protostar_path.exists());
        assert!(!moonstone_path.exists());
    }

    #[test]
    fn installs_global_tools_when_included() {
        let sandbox = create_empty_proto_sandbox_with_shared_plugins();
        let protostar_path = sandbox.path().join(".proto/tools/protostar/1.0.0");
        let moonstone_path = sandbox.path().join(".proto/tools/moonstone/3.0.0");

        sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);
        sandbox.create_file(".proto/.prototools", r#"moonstone = "3.0.0""#);

        assert!(!protostar_path.exists());
        assert!(!moonstone_path.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install")
                    .arg("--config-mode")
                    .arg("upwards-global");
            })
            .success();

        assert!(protostar_path.exists());
        assert!(moonstone_path.exists());
    }

    #[test]
    fn creates_log_for_each_failed_tool() {
        let sandbox = create_empty_proto_sandbox_with_shared_plugins();

        sandbox.create_file(
            ".prototools",
            r#"protostar = "invalid"
protoform = "invalid"
moonstone = "latest"
    "#,
        );

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install"); // use
            })
            .failure();

        assert!(sandbox.path().join("proto-protostar-install.log").exists());
        assert!(sandbox.path().join("proto-protoform-install.log").exists());
        assert!(!sandbox.path().join("proto-moonstone-install.log").exists());
    }

    mod requirements {
        use super::*;

        #[test]
        fn errors_if_reqs_not_met() {
            let sandbox = create_empty_proto_sandbox_with_shared_plugins();
            sandbox.create_file(".prototools", r#"moonbase = "2.0.0""#);

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install");
                })
                .failure();

            assert.stderr(predicate::str::contains(
                "moonbase requires moonstone to function correctly",
            ));
        }

        #[test]
        fn passes_if_reqs_met() {
            let sandbox = create_empty_proto_sandbox_with_shared_plugins();
            sandbox.create_file(
                ".prototools",
                r#"moonbase = "1.0.0"
moonstone = "2.0.0"
        "#,
            );

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install");
                })
                .success();

            assert.stdout(
                predicate::str::contains("moonstone 2.0.0 installed")
                    .and(predicate::str::contains("moonbase 1.0.0 installed")),
            );
        }

        #[test]
        fn errors_if_configured_reqs_not_met() {
            let sandbox = create_empty_proto_sandbox_with_shared_plugins();
            sandbox.create_file(
                ".prototools",
                r#"
protostar = "1.0.0"

[tools.protostar]
requires = ["protoform"]
"#,
            );

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install");
                })
                .failure();

            assert.stderr(predicate::str::contains(
                "protostar requires protoform to function correctly",
            ));
        }

        #[test]
        fn passes_if_configured_reqs_met() {
            let sandbox = create_empty_proto_sandbox_with_shared_plugins();
            sandbox.create_file(
                ".prototools",
                r#"
protostar = "1.0.0"
protoform = "1.0.0"

[tools.protostar]
requires = ["protoform"]
"#,
            );

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install");
                })
                .success();

            assert.stdout(
                predicate::str::contains("protoform 1.0.0 installed")
                    .and(predicate::str::contains("protostar 1.0.0 installed")),
            );
        }

        #[test]
        fn passes_if_reqs_met_globally() {
            let sandbox = create_empty_proto_sandbox_with_shared_plugins();
            let moonbase_path = sandbox.path().join(".proto/tools/moonbase/1.0.0");
            let moonstone_path = sandbox.path().join(".proto/tools/moonstone/2.0.0");

            sandbox.create_file(".prototools", r#"moonbase = "1.0.0""#);
            sandbox.create_file(".proto/.prototools", r#"moonstone = "2.0.0""#);

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install");
                })
                .success();

            assert!(moonbase_path.exists());
            assert!(!moonstone_path.exists());
        }

        #[test]
        fn passes_if_globally_configured_reqs_met_globally() {
            let sandbox = create_empty_proto_sandbox_with_shared_plugins();
            let protostar_path = sandbox.path().join(".proto/tools/protostar/1.0.0");
            let protoform_path = sandbox.path().join(".proto/tools/protoform/1.0.0");

            sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);
            sandbox.create_file(
                ".proto/.prototools",
                r#"
protoform = "1.0.0"

[tools.protostar]
requires = ["protoform"]
"#,
            );

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install");
                })
                .success();

            assert!(protostar_path.exists());
            assert!(!protoform_path.exists());
        }

        #[test]
        fn errors_if_reqs_form_a_cycle() {
            let sandbox = create_empty_proto_sandbox_with_shared_plugins();
            sandbox.create_file(
                ".prototools",
                r#"
protostar = "1.0.0"
protoform = "1.0.0"

[tools.protostar]
requires = ["protoform"]

[tools.protoform]
requires = ["protostar"]
"#,
            );

            // Previously this would wait on the requirements forever
            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("install");
                })
                .failure();

            assert.stderr(predicate::str::contains("Tool requirements form a cycle"));
        }
    }

    mod offline {
        use super::*;
        use starbase_sandbox::SandboxAssert;

        fn create_offline_sandbox() -> ProtoSandbox {
            let sandbox = create_empty_proto_sandbox_with_shared_plugins();
            sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);
            // Nothing listens on port 1, so the connection is refused
            sandbox.create_file(
                ".proto/.prototools",
                r#"
[settings.offline]
override-default-hosts = true
custom-hosts = ["127.0.0.1:1"]
"#,
            );
            sandbox
        }

        fn install<'s>(sandbox: &'s ProtoSandbox, mode: &str) -> SandboxAssert<'s> {
            sandbox.run_bin(|cmd| {
                cmd.arg("install")
                    .arg("--config-mode")
                    .arg(mode)
                    .env_remove("PROTO_OFFLINE")
                    .env_remove("PROTO_OFFLINE_HOSTS")
                    .env_remove("PROTO_OFFLINE_OVERRIDE_HOSTS");
            })
        }

        #[test]
        fn ignores_global_settings_in_local_mode() {
            let sandbox = create_offline_sandbox();

            install(&sandbox, "local").success();

            assert!(sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
        }

        #[test]
        fn inherits_global_settings_in_upwards_mode() {
            let sandbox = create_offline_sandbox();
            let assert = install(&sandbox, "upwards").failure();

            assert.stderr(predicate::str::contains("Internet connection required"));
        }
    }

    mod manifest_lockfile {
        use super::*;

        #[test]
        fn creates_all_lockfiles() {
            let sandbox = create_empty_proto_sandbox_with_shared_plugins();
            let protostar_path = sandbox.path().join(".proto/tools/protostar/1.0.0");
            let moonstone_path = sandbox.path().join(".proto/tools/moonstone/2.0.0");
            let moonbase_path = sandbox.path().join(".proto/tools/moonbase/3.0.0");

            sandbox.create_file(
                ".prototools",
                r#"protostar = "1.0.0"
moonstone = "2.0.0"
moonbase = "3.0.0"
    "#,
            );

            assert!(!protostar_path.exists());
            assert!(!moonstone_path.exists());
            assert!(!moonbase_path.exists());

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install"); // use
                })
                .success();

            assert!(protostar_path.exists());
            assert!(moonstone_path.exists());
            assert!(moonbase_path.exists());

            fn get_lock(dir: &Path, spec: VersionSpec) -> LockRecord {
                let mut manifest = ToolManifest::load_from(dir).unwrap();
                manifest.versions.remove(&spec).unwrap().lock.unwrap()
            }

            assert_eq!(
                get_lock(
                    protostar_path.parent().unwrap(),
                    VersionSpec::parse("1.0.0").unwrap()
                ),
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

            assert_eq!(
                get_lock(
                    moonstone_path.parent().unwrap(),
                    VersionSpec::parse("2.0.0").unwrap()
                ),
                LockRecord {
                    os: Some(SystemOS::default()),
                    arch: Some(SystemArch::default()),
                    libc: host_libc(),
                    // spec: Some(UnresolvedVersionSpec::parse("2.0.0").unwrap()),
                    // version: Some(VersionSpec::parse("2.0.0").unwrap()),
                    checksum: Some(Checksum::sha256(
                        "f22abd6773ab232869321ad4b1e47ac0c908febf4f3a2bd10c8066140f741261".into()
                    )),
                    ..Default::default()
                }
            );

            assert_eq!(
                get_lock(
                    moonbase_path.parent().unwrap(),
                    VersionSpec::parse("3.0.0").unwrap()
                ),
                LockRecord {
                    os: Some(SystemOS::default()),
                    arch: Some(SystemArch::default()),
                    libc: host_libc(),
                    // spec: Some(UnresolvedVersionSpec::parse("3.0.0").unwrap()),
                    // version: Some(VersionSpec::parse("3.0.0").unwrap()),
                    checksum: Some(Checksum::sha256(
                        "c9163ff21f1f2b0390dc48bdda47179718f772f507a7cebceca59ce1a7129029".into()
                    )),
                    ..Default::default()
                }
            );
        }
    }
}

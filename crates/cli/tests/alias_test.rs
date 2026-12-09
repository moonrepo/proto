use proto_core::test_utils::*;
use proto_core::{PartialProtoToolConfig, ProtoConfig, ToolContext, UnresolvedVersionSpec};
use starbase_sandbox::predicates::prelude::*;
use std::collections::BTreeMap;

mod alias_local {
    use super::*;

    #[test]
    fn errors_unknown_tool() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("alias").arg("unknown").arg("alias").arg("1.2.3");
        });

        assert
            .inner
            .stderr(predicate::str::contains("unknown is not a built-in plugin"));
    }

    #[test]
    fn updates_config_file() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".prototools");

        assert!(!config_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("alias")
                    .arg("protostar")
                    .arg("example")
                    .arg("1.0.0")
                    .current_dir(sandbox.path());
            })
            .success();

        assert!(config_file.exists());

        let config = load_config(sandbox.path());

        assert_eq!(
            config.tools.get("protostar").unwrap().aliases,
            BTreeMap::from_iter([(
                "example".into(),
                UnresolvedVersionSpec::parse("1.0.0").unwrap().into()
            )])
        );
    }

    #[test]
    fn can_overwrite_existing_alias() {
        let sandbox = create_empty_proto_sandbox();

        ProtoConfig::update(sandbox.path(), |config| {
            config.tools.get_or_insert_default().insert(
                ToolContext::parse("protostar").unwrap(),
                PartialProtoToolConfig {
                    aliases: Some(BTreeMap::from_iter([(
                        "example".into(),
                        UnresolvedVersionSpec::parse("1.0.0").unwrap().into(),
                    )])),
                    ..Default::default()
                },
            );
        })
        .unwrap();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("alias")
                    .arg("protostar")
                    .arg("example")
                    .arg("2.0.0");
            })
            .success();

        let config = load_config(sandbox.path());

        assert_eq!(
            config.tools.get("protostar").unwrap().aliases,
            BTreeMap::from_iter([(
                "example".into(),
                UnresolvedVersionSpec::parse("2.0.0").unwrap().into()
            )])
        );
    }

    #[test]
    fn errors_when_using_version() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("alias").arg("protostar").arg("1.2.3").arg("4.5.6");
        });

        assert
            .failure()
            .stderr(predicate::str::contains("Invalid alias name 1.2.3,"));
    }

    #[test]
    fn errors_when_name_is_read_as_a_version() {
        // These parse as a requirement or as canary, so would never be
        // looked up as an alias when used as a version
        for name in ["x", "v1", "1.2", "canary", "node-20.1.2"] {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("alias").arg("protostar").arg(name).arg("1.2.3");
            });

            assert.failure().stderr(predicate::str::contains(format!(
                "Invalid alias name {name},"
            )));

            assert!(!sandbox.path().join(".prototools").exists());
        }
    }

    #[test]
    fn accepts_names_that_are_looked_up_as_aliases() {
        let sandbox = create_empty_proto_sandbox();
        let names = ["work", "lts-20", "lts-20.1", "lts/iron", "latest"];

        for name in names {
            sandbox
                .run_bin(|cmd| {
                    cmd.arg("alias").arg("protostar").arg(name).arg("1.2.3");
                })
                .success();
        }

        let config = load_config(sandbox.path());
        let aliases = &config.tools.get("protostar").unwrap().aliases;

        for name in names {
            assert!(aliases.contains_key(name), "missing alias {name}");
        }
    }

    #[test]
    fn errors_when_aliasing_self() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("alias")
                .arg("protostar")
                .arg("example")
                .arg("example");
        });

        assert
            .inner
            .stderr(predicate::str::contains("Cannot map an alias to itself."));
    }

    // Windows doesn't support asdf
    #[cfg(unix)]
    mod backend {
        use super::*;
        use proto_core::ToolSpec;

        #[test]
        fn can_set() {
            let sandbox = create_empty_proto_sandbox();
            let config_file = sandbox.path().join(".prototools");

            assert!(!config_file.exists());

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("alias")
                        .arg("asdf:act")
                        .arg("example")
                        .arg("0.2")
                        .current_dir(sandbox.path());
                })
                .success();

            assert!(config_file.exists());

            let config = load_config(sandbox.path());

            assert_eq!(
                config.tools.get("asdf:act").unwrap().aliases,
                BTreeMap::from_iter([(
                    "example".into(),
                    ToolSpec {
                        req: UnresolvedVersionSpec::parse("0.2").unwrap(),
                        ..Default::default()
                    }
                )])
            );
        }
    }
}

mod alias_global {
    use super::*;

    #[test]
    fn updates_config_file() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".proto/.prototools");

        assert!(!config_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("alias")
                    .arg("protostar")
                    .arg("example")
                    .arg("1.0.0")
                    .arg("--to")
                    .arg("global");
            })
            .success();

        assert!(config_file.exists());

        let config = load_config(sandbox.path().join(".proto"));

        assert_eq!(
            config.tools.get("protostar").unwrap().aliases,
            BTreeMap::from_iter([(
                "example".into(),
                UnresolvedVersionSpec::parse("1.0.0").unwrap().into()
            )])
        );
    }
}

mod alias_user {
    use super::*;

    #[test]
    fn updates_config_file() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".home/.prototools");

        assert!(!config_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("alias")
                    .arg("protostar")
                    .arg("example")
                    .arg("1.0.0")
                    .arg("--to")
                    .arg("user");
            })
            .success();

        assert!(config_file.exists());

        let config = load_config(sandbox.path().join(".home"));

        assert_eq!(
            config.tools.get("protostar").unwrap().aliases,
            BTreeMap::from_iter([(
                "example".into(),
                UnresolvedVersionSpec::parse("1.0.0").unwrap().into()
            )])
        );
    }
}

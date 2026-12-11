use proto_core::test_utils::*;
use proto_core::{ToolContext, UnresolvedVersionSpec};
use starbase_sandbox::predicates::prelude::*;
use std::fs;

mod pin_local {
    use super::*;

    #[test]
    fn writes_local_version_file() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join(".prototools");

        assert!(!version_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin").arg("protostar").arg("1.0.0");
            })
            .success();

        assert!(version_file.exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"1.0.0\"\n"
        )
    }

    #[test]
    fn appends_multiple_tools() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join(".prototools");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin").arg("protostar").arg("1.0.0");
            })
            .success();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin").arg("moonstone").arg("2.0.0");
            })
            .success();

        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            r#"protostar = "1.0.0"
moonstone = "2.0.0"
"#
        )
    }

    #[test]
    fn will_overwrite_by_name() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join(".prototools");

        sandbox.create_file(
            ".prototools",
            r#"protostar = "1.0.0"
moonstone = "2.0.0"
"#,
        );

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin").arg("protostar").arg("2");
            })
            .success();

        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            r#"protostar = "~2"
moonstone = "2.0.0"
"#
        );
    }

    #[test]
    fn can_set_aliases() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join(".prototools");

        assert!(!version_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin").arg("protostar").arg("bundled");
            })
            .success();

        assert!(version_file.exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"bundled\"\n"
        )
    }

    #[test]
    fn can_set_partial_version() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join(".prototools");

        assert!(!version_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin").arg("protostar").arg("1.2");
            })
            .success();

        assert!(version_file.exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"~1.2\"\n"
        )
    }

    #[test]
    fn can_resolve_partial_version() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join(".prototools");

        assert!(!version_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin").arg("protostar").arg("5").arg("--resolve");
            })
            .success();

        assert!(version_file.exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"5.10.15\"\n"
        )
    }

    #[test]
    fn can_resolve_alias() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join(".prototools");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("protostar")
                    .arg("stable")
                    .arg("--resolve");
            })
            .success();

        // Unlike `proto install --pin`, which preserves the alias
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"5.0.0\"\n"
        )
    }

    #[test]
    fn can_set_proto() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join(".prototools");

        assert!(!version_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin").arg("proto").arg("0.45.0");
            })
            .success();

        assert!(version_file.exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "proto = \"0.45.0\"\n"
        )
    }

    // Windows doesn't support asdf
    #[cfg(unix)]
    mod backend {
        use super::*;

        #[test]
        fn can_set() {
            let sandbox = create_empty_proto_sandbox();
            let version_file = sandbox.path().join(".prototools");

            assert!(!version_file.exists());

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("pin").arg("asdf:act").arg("0.2.70");
                })
                .success();

            assert!(version_file.exists());
            assert_eq!(
                fs::read_to_string(version_file).unwrap(),
                "\"asdf:act\" = \"0.2.70\"\n"
            )
        }
    }

    mod tool_native {
        use super::*;

        #[test]
        fn writes_file() {
            let sandbox = create_empty_proto_sandbox();
            let version_file = sandbox.path().join(".protostar-version");

            assert!(!version_file.exists());

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("pin")
                        .arg("protostar")
                        .arg("1.0.0")
                        .arg("--tool-native");
                })
                .success();

            assert!(version_file.exists());
            assert_eq!(fs::read_to_string(version_file).unwrap(), "1.0.0")
        }

        #[test]
        fn errors_if_tool_doesnt_support_it() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("pin").arg("go").arg("1.0.0").arg("--tool-native");
            });

            assert.failure().stderr(predicate::str::contains(
                "Go does not support pinning to a native file",
            ));
        }

        #[test]
        fn bubbles_up_error_from_tool() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("protostar")
                    .arg("alias-to-error")
                    .arg("--tool-native");
            });

            assert
                .failure()
                .stderr(predicate::str::contains("Aliases are not supported"));
        }
    }
}

mod pin_global {
    use super::*;

    #[test]
    fn updates_manifest_file() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".proto/.prototools");

        assert!(!config_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("--to")
                    .arg("global")
                    .arg("protostar")
                    .arg("1.0.0");
            })
            .success();

        assert!(config_file.exists());

        let config = load_config(sandbox.path().join(".proto"));

        assert_eq!(
            config
                .versions
                .get(&ToolContext::parse("protostar").unwrap())
                .unwrap(),
            &UnresolvedVersionSpec::parse("1.0.0").unwrap()
        );
    }

    #[test]
    fn can_set_alias_as_default() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".proto/.prototools");

        assert!(!config_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("--to")
                    .arg("global")
                    .arg("protostar")
                    .arg("bundled");
            })
            .success();

        assert!(config_file.exists());

        let config = load_config(sandbox.path().join(".proto"));

        assert_eq!(
            config
                .versions
                .get(&ToolContext::parse("protostar").unwrap())
                .unwrap(),
            &UnresolvedVersionSpec::Alias("bundled".into())
        );
    }

    #[test]
    fn can_set_partial_version_as_default() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".proto/.prototools");

        assert!(!config_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("--to")
                    .arg("global")
                    .arg("protostar")
                    .arg("1.2");
            })
            .success();

        assert!(config_file.exists());

        let config = load_config(sandbox.path().join(".proto"));

        assert_eq!(
            config
                .versions
                .get(&ToolContext::parse("protostar").unwrap())
                .unwrap(),
            &UnresolvedVersionSpec::parse("1.2").unwrap()
        );
    }

    #[test]
    fn can_resolve_partial_version() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".proto/.prototools");

        assert!(!config_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("--to")
                    .arg("global")
                    .arg("protostar")
                    .arg("5")
                    .arg("--resolve");
            })
            .success();

        assert!(config_file.exists());

        let config = load_config(sandbox.path().join(".proto"));

        assert_eq!(
            config
                .versions
                .get(&ToolContext::parse("protostar").unwrap())
                .unwrap(),
            &UnresolvedVersionSpec::parse("5.10.15").unwrap()
        );
    }

    #[test]
    fn doesnt_create_bin_symlink() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("--to")
                    .arg("global")
                    .arg("protostar")
                    .arg("1");
            })
            .success();

        let link = get_bin_path(sandbox.path(), "protostar");

        assert!(!link.exists());
    }

    #[test]
    fn can_set_proto() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join(".proto/.prototools");

        assert!(!version_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("proto")
                    .arg("0.45.0")
                    .arg("--to")
                    .arg("global");
            })
            .success();

        assert!(version_file.exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "proto = \"0.45.0\"\n"
        )
    }

    mod tool_native {
        use super::*;

        #[test]
        fn writes_file() {
            let sandbox = create_empty_proto_sandbox();
            let version_file = sandbox.path().join(".proto/.protostar-version");

            assert!(!version_file.exists());

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("pin")
                        .arg("protostar")
                        .arg("1.0.0")
                        .arg("--to")
                        .arg("global")
                        .arg("--tool-native");
                })
                .success();

            assert!(version_file.exists());
            assert_eq!(fs::read_to_string(version_file).unwrap(), "1.0.0")
        }
    }
}

mod pin_user {
    use super::*;

    #[test]
    fn writes_user_version_file() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join(".home/.prototools");

        assert!(!version_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("protostar")
                    .arg("1.0.0")
                    .arg("--to")
                    .arg("home");
            })
            .success();

        assert!(version_file.exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"1.0.0\"\n"
        )
    }

    #[test]
    fn can_set_proto() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join(".home/.prototools");

        assert!(!version_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("proto")
                    .arg("0.45.0")
                    .arg("--to")
                    .arg("home");
            })
            .success();

        assert!(version_file.exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "proto = \"0.45.0\"\n"
        )
    }

    mod tool_native {
        use super::*;

        #[test]
        fn writes_file() {
            let sandbox = create_empty_proto_sandbox();
            let version_file = sandbox.path().join(".home/.protostar-version");

            assert!(!version_file.exists());

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("pin")
                        .arg("protostar")
                        .arg("1.0.0")
                        .arg("--to")
                        .arg("home")
                        .arg("--tool-native");
                })
                .success();

            assert!(version_file.exists());
            assert_eq!(fs::read_to_string(version_file).unwrap(), "1.0.0")
        }
    }
}

mod pin_closest {
    use super::*;

    #[test]
    fn writes_closest_parent_version_file() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join("a/.prototools");

        sandbox.create_file("a/.prototools", "moonstone = \"2.0.0\"\n");
        sandbox.create_file("a/b/c/file.txt", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("protostar")
                    .arg("1.0.0")
                    .arg("--to")
                    .arg("closest")
                    .current_dir(sandbox.path().join("a/b/c"));
            })
            .success();

        assert!(!sandbox.path().join("a/b/c/.prototools").exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            r#"moonstone = "2.0.0"
protostar = "1.0.0"
"#
        )
    }

    #[test]
    fn writes_nearest_of_multiple_parent_version_files() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join("a/b/.prototools");

        sandbox.create_file(".prototools", "");
        sandbox.create_file("a/b/.prototools", "");
        sandbox.create_file("a/b/c/file.txt", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("protostar")
                    .arg("1.0.0")
                    .arg("--to")
                    .arg("closest")
                    .current_dir(sandbox.path().join("a/b/c"));
            })
            .success();

        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"1.0.0\"\n"
        );
        assert_eq!(
            fs::read_to_string(sandbox.path().join(".prototools")).unwrap(),
            ""
        );
    }

    #[test]
    fn prefers_local_version_file_over_parent() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join("a/b/c/.prototools");

        sandbox.create_file("a/.prototools", "");
        sandbox.create_file("a/b/c/.prototools", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("protostar")
                    .arg("1.0.0")
                    .arg("--to")
                    .arg("closest")
                    .current_dir(sandbox.path().join("a/b/c"));
            })
            .success();

        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"1.0.0\"\n"
        );
        assert_eq!(
            fs::read_to_string(sandbox.path().join("a/.prototools")).unwrap(),
            ""
        );
    }

    #[test]
    fn writes_local_version_file_when_no_parent() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join("a/b/c/.prototools");

        sandbox.create_file("a/b/c/file.txt", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("protostar")
                    .arg("1.0.0")
                    .arg("--to")
                    .arg("closest")
                    .current_dir(sandbox.path().join("a/b/c"));
            })
            .success();

        assert!(version_file.exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"1.0.0\"\n"
        )
    }

    #[test]
    fn ignores_global_version_file() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join("a/b/c/.prototools");

        sandbox.create_file(".proto/.prototools", "");
        sandbox.create_file("a/b/c/file.txt", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("protostar")
                    .arg("1.0.0")
                    .arg("--to")
                    .arg("closest")
                    .current_dir(sandbox.path().join("a/b/c"));
            })
            .success();

        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"1.0.0\"\n"
        );
        assert_eq!(
            fs::read_to_string(sandbox.path().join(".proto/.prototools")).unwrap(),
            ""
        );
    }

    #[test]
    fn ignores_env_only_version_file() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join("a/.prototools");

        sandbox.create_file("a/.prototools", "");
        sandbox.create_file("a/b/.prototools.prod", "moonstone = \"3.0.0\"\n");
        sandbox.create_file("a/b/c/file.txt", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("protostar")
                    .arg("1.0.0")
                    .arg("--to")
                    .arg("closest")
                    .env("PROTO_ENV", "prod")
                    .current_dir(sandbox.path().join("a/b/c"));
            })
            .success();

        assert!(!sandbox.path().join("a/b/.prototools").exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"1.0.0\"\n"
        );
    }

    #[test]
    fn is_the_default_location() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join("a/.prototools");

        sandbox.create_file("a/.prototools", "");
        sandbox.create_file("a/b/c/file.txt", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("protostar")
                    .arg("1.0.0")
                    .current_dir(sandbox.path().join("a/b/c"));
            })
            .success();

        assert!(!sandbox.path().join("a/b/c/.prototools").exists());
        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "protostar = \"1.0.0\"\n"
        )
    }

    #[test]
    fn can_set_proto() {
        let sandbox = create_empty_proto_sandbox();
        let version_file = sandbox.path().join("a/.prototools");

        sandbox.create_file("a/.prototools", "");
        sandbox.create_file("a/b/c/file.txt", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("pin")
                    .arg("proto")
                    .arg("0.45.0")
                    .arg("--to")
                    .arg("closest")
                    .current_dir(sandbox.path().join("a/b/c"));
            })
            .success();

        assert_eq!(
            fs::read_to_string(version_file).unwrap(),
            "proto = \"0.45.0\"\n"
        )
    }

    mod tool_native {
        use super::*;

        #[test]
        #[ignore = "WASM plugins can't access ancestors of the working directory"]
        fn writes_file_next_to_closest_config() {
            let sandbox = create_empty_proto_sandbox();
            let version_file = sandbox.path().join("a/.protostar-version");

            sandbox.create_file("a/.prototools", "");
            sandbox.create_file("a/b/c/file.txt", "");

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("pin")
                        .arg("protostar")
                        .arg("1.0.0")
                        .arg("--to")
                        .arg("closest")
                        .arg("--tool-native")
                        .current_dir(sandbox.path().join("a/b/c"));
                })
                .success();

            assert!(!sandbox.path().join("a/b/c/.protostar-version").exists());
            assert_eq!(fs::read_to_string(version_file).unwrap(), "1.0.0")
        }
    }
}

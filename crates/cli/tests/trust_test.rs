mod trust {
    use proto_core::test_utils::*;
    use starbase_sandbox::predicates::prelude::*;
    use starbase_sandbox::{Sandbox, SandboxAssert};
    use std::path::Path;

    const CONFIG: &str = r#"
[env]
KEY = "value"

[shell.aliases]
gs = "git status"
"#;

    const WARNING: &str = "Review the config, then trust it with";

    // Configs in the sandbox are trusted by default, so reset the trusted
    // paths to test the trust model like it behaves for users
    fn run<'s>(
        sandbox: &'s Sandbox,
        dir: &Path,
        args: &[&str],
        env: &[(&str, &str)],
    ) -> SandboxAssert<'s> {
        sandbox.run_bin(|cmd| {
            cmd.args(args)
                .current_dir(sandbox.path().join(dir))
                .env("PROTO_TRUSTED_PATHS", "");

            for (key, value) in env {
                cmd.env(key, value);
            }
        })
    }

    struct Activation {
        env: serde_json::Value,
        stderr: String,
    }

    fn activate_in(sandbox: &Sandbox, dir: &Path, env: &[(&str, &str)]) -> Activation {
        let assert = run(sandbox, dir, &["activate", "nu", "--reporter", "json"], env);
        let stdout = assert.stdout();
        let stderr = assert.stderr();

        assert.success();

        let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();

        Activation {
            env: output.get("env").unwrap().to_owned(),
            stderr,
        }
    }

    fn activate(sandbox: &Sandbox) -> Activation {
        activate_in(sandbox, Path::new(""), &[])
    }

    fn trust<'s>(sandbox: &'s Sandbox, args: &[&str]) -> SandboxAssert<'s> {
        let mut full_args = vec!["trust"];
        full_args.extend(args);

        run(sandbox, Path::new(""), &full_args, &[])
    }

    fn untrust<'s>(sandbox: &'s Sandbox, args: &[&str]) -> SandboxAssert<'s> {
        let mut full_args = vec!["untrust"];
        full_args.extend(args);

        run(sandbox, Path::new(""), &full_args, &[])
    }

    fn tracked_untrusted(activation: &Activation) -> &str {
        activation
            .env
            .get("_PROTO_ACTIVATED_UNTRUSTED")
            .unwrap()
            .as_str()
            .unwrap()
    }

    fn assert_untrusted(activation: &Activation) {
        assert!(activation.env.get("KEY").is_none());

        // Tracked by a hash of the path
        assert_eq!(tracked_untrusted(activation).len(), 16);
    }

    fn assert_trusted(activation: &Activation) {
        assert_eq!(activation.env.get("KEY").unwrap(), "value");
        assert!(activation.env.get("_PROTO_ACTIVATED_UNTRUSTED").is_none());
        assert!(!activation.stderr.contains(WARNING));
    }

    mod untrusted {
        use super::*;

        #[test]
        fn ignores_sensitive_settings_and_warns() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            let activation = activate(&sandbox);

            assert_untrusted(&activation);
            assert!(activation.stderr.contains(WARNING));
            assert!(activation.stderr.contains("env, shell.aliases"));
            assert!(activation.stderr.contains("proto trust"));
        }

        #[test]
        fn only_warns_once_per_shell_session() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            let first = activate(&sandbox);
            let tracked = tracked_untrusted(&first).to_owned();

            let second = activate_in(
                &sandbox,
                Path::new(""),
                &[("_PROTO_ACTIVATED_UNTRUSTED", &tracked)],
            );

            assert_untrusted(&second);
            assert!(!second.stderr.contains(WARNING));
        }

        #[test]
        fn warns_for_other_commands() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            run(&sandbox, Path::new(""), &["debug", "config"], &[])
                .success()
                .stderr(predicate::str::contains(WARNING));
        }

        #[test]
        fn does_not_warn_for_tool_commands() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", format!("protostar = \"1.0.0\"\n{CONFIG}"));

            // Tools are executed many times by scripts and editors
            let assert = run(&sandbox, Path::new(""), &["bin", "protostar"], &[]);

            assert!(!assert.stderr().contains(WARNING));
        }

        #[test]
        fn keeps_version_pins() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
node = "20.0.0"
proto = "0.40.0"

[env]
KEY = "value"

[tools.node.aliases]
work = "18"

[settings]
auto-install = true
lockfile = true
"#,
            );

            let assert = run(&sandbox, Path::new(""), &["debug", "config", "--json"], &[]);
            let stdout = assert.stdout();

            assert.success();

            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            let config = output.get("config").unwrap();

            assert_eq!(config.get("node").unwrap(), "20.0.0");
            assert!(config.get("proto").is_none());
            assert!(config.get("env").is_none());
            assert!(config.pointer("/tools/node/aliases/work").is_some());
            assert_eq!(config.pointer("/settings/lockfile").unwrap(), true);
            assert_eq!(config.pointer("/settings/auto-install").unwrap(), false);
        }

        #[test]
        fn ignores_pins_that_load_third_party_plugins() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
node = "20.0.0"
"asdf:foo" = "1"
"cargo:ripgrep" = "14.0.0"
"npm:typescript" = "5.0.0"
sometool = "latest"
"#,
            );

            let assert = run(&sandbox, Path::new(""), &["debug", "config", "--json"], &[]);
            let stdout = assert.stdout();
            let stderr = assert.stderr();

            assert.success();

            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            let config = output.get("config").unwrap();

            assert_eq!(config.get("node").unwrap(), "20.0.0");
            assert!(config.get("asdf:foo").is_none());
            assert!(config.get("cargo:ripgrep").is_none());
            assert!(config.get("npm:typescript").is_none());
            assert!(config.get("sometool").is_none());
            assert!(stderr.contains("asdf:foo, cargo:ripgrep, npm:typescript, sometool"));
        }

        #[test]
        fn ignores_proto_pin_when_activating() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", "proto = \"0.40.0\"\n");

            let activation = activate(&sandbox);

            assert!(activation.env.get("PROTO_VERSION").unwrap().is_null());
            assert!(activation.env.get("PROTO_PROTO_VERSION").is_none());
        }

        #[test]
        fn errors_for_plugins_configured_in_untrusted_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[plugins.tools]
customtool = "file://./custom.wasm"
"#,
            );

            run(
                &sandbox,
                Path::new(""),
                &["install", "customtool", "1.0.0"],
                &[],
            )
            .failure()
            .stderr(predicate::str::contains("which has not been trusted"))
            .stderr(predicate::str::contains("proto trust"));
        }

        #[test]
        fn skips_tools_with_untrusted_plugins_when_activating() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
customtool = "1.0.0"

[plugins.tools]
customtool = "file://./custom.wasm"
"#,
            );

            let activation = activate(&sandbox);

            assert!(activation.stderr.contains(WARNING));
            assert!(activation.stderr.contains("plugins.tools"));
        }

        #[test]
        fn ignores_parent_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);
            sandbox.create_file("child/.prototools", "");

            let activation = activate_in(&sandbox, Path::new("child"), &[]);

            assert_untrusted(&activation);
        }

        #[test]
        fn trusts_everything_within_trusted_paths() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            let activation = activate_in(
                &sandbox,
                Path::new(""),
                &[("PROTO_TRUSTED_PATHS", sandbox.path().to_str().unwrap())],
            );

            assert_trusted(&activation);
        }

        #[test]
        fn ignores_relative_trusted_paths() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            // Would trust whichever directory a command runs in
            let activation = activate_in(&sandbox, Path::new(""), &[("PROTO_TRUSTED_PATHS", ".")]);

            assert_untrusted(&activation);
            assert!(
                activation
                    .stderr
                    .contains("Ignoring . in PROTO_TRUSTED_PATHS, as it's a relative path")
            );
        }

        #[test]
        fn ignores_trusted_paths_set_by_a_previous_activation() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            let activation = activate_in(
                &sandbox,
                Path::new(""),
                &[
                    ("PROTO_TRUSTED_PATHS", sandbox.path().to_str().unwrap()),
                    ("_PROTO_ACTIVATED_ENV", "OTHER,PROTO_TRUSTED_PATHS"),
                ],
            );

            assert_untrusted(&activation);
        }

        #[test]
        fn removes_tracking_when_deactivating() {
            let sandbox = create_empty_proto_sandbox();

            let assert = run(
                &sandbox,
                Path::new(""),
                &["deactivate", "nu", "--reporter", "json"],
                &[("_PROTO_ACTIVATED_UNTRUSTED", "0123456789abcdef")],
            );
            let stdout = assert.stdout();

            assert.success();

            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();

            assert!(
                output
                    .pointer("/env/_PROTO_ACTIVATED_UNTRUSTED")
                    .unwrap()
                    .is_null()
            );
        }
    }

    mod trusted {
        use super::*;

        #[test]
        fn applies_sensitive_settings() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            trust(&sandbox, &[])
                .success()
                .stdout(predicate::str::contains("Trusted directory"))
                .stdout(predicate::str::contains(".prototools"))
                .stdout(predicate::str::contains("shell.aliases"));

            assert_trusted(&activate(&sandbox));
        }

        #[test]
        fn keeps_pins_that_load_third_party_plugins() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
"cargo:ripgrep" = "14.0.0"
"npm:typescript" = "5.0.0"
"#,
            );

            trust(&sandbox, &[]).success();

            let assert = run(&sandbox, Path::new(""), &["debug", "config", "--json"], &[]);
            let stdout = assert.stdout();
            let stderr = assert.stderr();

            assert.success();

            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            let config = output.get("config").unwrap();

            assert_eq!(config.get("cargo:ripgrep").unwrap(), "14.0.0");
            assert_eq!(config.get("npm:typescript").unwrap(), "5.0.0");
            assert!(!stderr.contains(WARNING));
        }

        #[test]
        fn keeps_trust_when_sensitive_settings_change() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            trust(&sandbox, &[]).success();

            sandbox.create_file(".prototools", CONFIG.replace("value", "changed"));

            let activation = activate(&sandbox);

            assert_eq!(activation.env.get("KEY").unwrap(), "changed");
            assert!(!activation.stderr.contains(WARNING));
        }

        #[test]
        fn trusts_nested_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", "");
            sandbox.create_file("packages/child/.prototools", CONFIG);

            trust(&sandbox, &[]).success();

            assert_trusted(&activate_in(&sandbox, Path::new("packages/child"), &[]));
        }

        #[test]
        fn trusts_env_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);
            sandbox.create_file(".prototools.prod", "[env]\nOTHER = \"value\"\n");

            trust(&sandbox, &[])
                .success()
                .stdout(predicate::str::contains(".prototools.prod"));

            let activation = activate_in(&sandbox, Path::new(""), &[("PROTO_ENV", "prod")]);

            assert_trusted(&activation);
            assert_eq!(activation.env.get("OTHER").unwrap(), "value");
        }

        #[test]
        fn can_trust_a_config_file() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("child/.prototools", CONFIG);
            sandbox.create_file("child/.prototools.prod", "[env]\nOTHER = \"value\"\n");

            trust(&sandbox, &["child/.prototools"])
                .success()
                .stdout(predicate::str::contains("Trusted config"))
                .stdout(predicate::str::contains("shell.aliases"));

            // Only that file, not its siblings
            let activation = activate_in(&sandbox, Path::new("child"), &[("PROTO_ENV", "prod")]);

            assert_eq!(activation.env.get("KEY").unwrap(), "value");
            assert!(activation.env.get("OTHER").is_none());
            assert!(activation.stderr.contains(".prototools.prod"));
            assert_eq!(tracked_untrusted(&activation).len(), 16);
        }

        #[test]
        fn fails_when_config_file_does_not_exist() {
            let sandbox = create_empty_proto_sandbox();

            trust(&sandbox, &["child/.prototools"])
                .failure()
                .stderr(predicate::str::contains("does not exist"));
        }

        #[test]
        fn rejects_files_that_are_not_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("README.md", "");

            trust(&sandbox, &["README.md"])
                .failure()
                .stderr(predicate::str::contains("is not a .prototools config file"));
        }

        #[test]
        fn can_trust_a_directory_without_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("child/.gitkeep", "");

            trust(&sandbox, &["child"]).success();

            // Added later, for example by cloning a repository
            sandbox.create_file("child/.prototools", CONFIG);

            assert_trusted(&activate_in(&sandbox, Path::new("child"), &[]));
        }

        #[test]
        fn can_trust_a_directory_with_an_absolute_path() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("child/.prototools", CONFIG);
            sandbox.create_file("other/.gitkeep", "");

            let path = sandbox.path().join("child");

            run(
                &sandbox,
                Path::new("other"),
                &["trust", path.to_str().unwrap()],
                &[],
            )
            .success()
            .stdout(predicate::str::contains("Trusted directory"));

            assert_trusted(&activate_in(&sandbox, Path::new("child"), &[]));
        }

        #[test]
        fn can_trust_a_config_file_with_an_absolute_path() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("child/.prototools", CONFIG);
            sandbox.create_file("other/.gitkeep", "");

            let path = sandbox.path().join("child/.prototools");

            run(
                &sandbox,
                Path::new("other"),
                &["trust", path.to_str().unwrap()],
                &[],
            )
            .success()
            .stdout(predicate::str::contains("Trusted config"));

            assert_trusted(&activate_in(&sandbox, Path::new("child"), &[]));
        }

        #[test]
        fn fails_when_absolute_path_does_not_exist() {
            let sandbox = create_empty_proto_sandbox();
            let path = sandbox.path().join("missing");

            trust(&sandbox, &[path.to_str().unwrap()])
                .failure()
                .stderr(predicate::str::contains("does not exist"));
        }

        #[test]
        fn fails_when_directory_does_not_exist() {
            let sandbox = create_empty_proto_sandbox();

            trust(&sandbox, &["missing"])
                .failure()
                .stderr(predicate::str::contains("does not exist"));
        }

        #[test]
        fn can_untrust() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            trust(&sandbox, &[]).success();

            untrust(&sandbox, &[])
                .success()
                .stdout(predicate::str::contains("Untrusted directory"));

            assert_untrusted(&activate(&sandbox));

            untrust(&sandbox, &[])
                .success()
                .stdout(predicate::str::contains("was not trusted"));
        }

        #[test]
        fn can_untrust_with_an_absolute_path() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("child/.prototools", CONFIG);
            sandbox.create_file("other/.gitkeep", "");

            let dir = sandbox.path().join("child");
            let file = dir.join(".prototools");

            for path in [&dir, &file] {
                let path = path.to_str().unwrap();

                trust(&sandbox, &[path]).success();

                run(&sandbox, Path::new("other"), &["untrust", path], &[])
                    .success()
                    .stdout(predicate::str::contains("Untrusted"));

                assert_untrusted(&activate_in(&sandbox, Path::new("child"), &[]));
            }
        }

        #[test]
        fn untrust_reports_parent_directory_still_trusted() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("child/.prototools", CONFIG);

            trust(&sandbox, &[]).success();

            untrust(&sandbox, &["child"])
                .success()
                .stdout(predicate::str::contains("was not trusted"))
                .stderr(predicate::str::contains("is trusted. Untrust it with"));

            assert_trusted(&activate_in(&sandbox, Path::new("child"), &[]));
        }

        #[test]
        fn can_untrust_a_config_file() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            trust(&sandbox, &[".prototools"]).success();

            untrust(&sandbox, &[".prototools"])
                .success()
                .stdout(predicate::str::contains("Untrusted config"));

            assert_untrusted(&activate(&sandbox));
        }

        #[test]
        fn untrust_file_reports_directory_still_trusted() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            trust(&sandbox, &[]).success();

            untrust(&sandbox, &[".prototools"])
                .success()
                .stdout(predicate::str::contains("Config"))
                .stdout(predicate::str::contains("was not trusted"))
                .stderr(predicate::str::contains("The config is still trusted"));

            assert_trusted(&activate(&sandbox));
        }
    }

    mod updates {
        use super::*;
        use proto_core::warpgate::{PluginLocator, find_debug_locator};

        // `proto plugin add` checks that the plugin loads before adding it
        fn create_custom_plugin(sandbox: &Sandbox) {
            let Some(PluginLocator::File(file)) = find_debug_locator("proto_mocked_tool") else {
                panic!("Test plugins not available. Run `just build-wasm` to build them!");
            };

            std::fs::copy(file.path.unwrap(), sandbox.path().join("custom.wasm")).unwrap();
        }

        #[test]
        fn trusts_changes_made_by_proto_to_configs_without_sensitive_settings() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", "node = \"20\"\n");

            create_custom_plugin(&sandbox);

            run(
                &sandbox,
                Path::new(""),
                &["plugin", "add", "customtool", "file://./custom.wasm"],
                &[],
            )
            .success()
            .stderr(predicate::str::contains("Trusted config"))
            .stderr(predicate::str::contains("tools.customtool"))
            .stderr(predicate::str::contains("proto untrust"));

            let activation = activate(&sandbox);

            assert!(activation.env.get("_PROTO_ACTIVATED_UNTRUSTED").is_none());
            assert!(!activation.stderr.contains(WARNING));
        }

        #[test]
        fn does_not_record_trust_for_configs_trusted_by_settings() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".proto/.prototools",
                "[settings.trust]\ndangerously-allow-all = true\n",
            );
            sandbox.create_file(".prototools", "node = \"20\"\n");

            create_custom_plugin(&sandbox);

            let assert = run(
                &sandbox,
                Path::new(""),
                &["plugin", "add", "customtool", "file://./custom.wasm"],
                &[],
            );

            assert!(!assert.stderr().contains("Trusted config"));
            assert.success();

            assert!(!sandbox.path().join(".proto/trust").exists());
        }

        #[test]
        fn trusts_only_the_changed_config() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", "node = \"20\"\n");
            sandbox.create_file(".prototools.prod", "[env]\nOTHER = \"value\"\n");

            create_custom_plugin(&sandbox);

            run(
                &sandbox,
                Path::new(""),
                &["plugin", "add", "customtool", "file://./custom.wasm"],
                &[],
            )
            .success();

            let activation = activate_in(&sandbox, Path::new(""), &[("PROTO_ENV", "prod")]);

            assert!(activation.env.get("OTHER").is_none());
            assert!(activation.stderr.contains(".prototools.prod"));
            assert!(!activation.stderr.contains(".prototools has not"));
        }

        #[test]
        fn keeps_trusted_configs_trusted_after_changes() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            trust(&sandbox, &[]).success();

            create_custom_plugin(&sandbox);

            run(
                &sandbox,
                Path::new(""),
                &["plugin", "add", "customtool", "file://./custom.wasm"],
                &[],
            )
            .success();

            assert_trusted(&activate(&sandbox));
        }

        // A tool that isn't built in, so its pin is a security-sensitive setting.
        // Its plugin is configured by a parent config, which is trusted as
        // a file, so the `repo` directory below it isn't trusted.
        fn create_repo_sandbox(repo_config: &str) -> ProtoSandbox {
            let sandbox = create_empty_proto_sandbox();
            let locator = proto_core::warpgate::find_debug_locator("proto_mocked_tool").unwrap();

            sandbox.create_file(
                ".prototools",
                format!("[plugins.tools]\nmytool = '{locator}'\n"),
            );
            sandbox.create_file("repo/.prototools", repo_config);

            trust(&sandbox, &[".prototools"]).success();

            sandbox
        }

        // Like a later `git pull` that adds settings to the config
        fn activate_after_adding_env(sandbox: &Sandbox) -> Activation {
            let path = sandbox.path().join("repo/.prototools");
            let config = std::fs::read_to_string(&path).unwrap();

            assert!(config.contains("mytool = "), "{config}");

            std::fs::write(&path, format!("{config}\n[env]\nKEY = \"value\"\n")).unwrap();

            activate_in(sandbox, Path::new("repo"), &[])
        }

        #[test]
        fn trusts_configs_pinned_to_explicitly() {
            let sandbox = create_repo_sandbox("node = \"20\"\n");

            run(
                &sandbox,
                Path::new("repo"),
                &["install", "mytool", "--pin", "local"],
                &[],
            )
            .success()
            .stderr(predicate::str::contains("Trusted config"));

            assert_trusted(&activate_after_adding_env(&sandbox));
        }

        // An untrusted config may define the setting, and so choose the config
        #[test]
        fn does_not_trust_configs_pinned_to_by_pin_latest() {
            let sandbox = create_repo_sandbox("[settings]\npin-latest = \"local\"\n");

            run(&sandbox, Path::new("repo"), &["install", "mytool"], &[])
                .success()
                .stderr(predicate::str::contains("Trusted config").not());

            assert_untrusted(&activate_after_adding_env(&sandbox));
        }

        #[test]
        fn does_not_trust_changes_made_by_proto_to_untrusted_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            create_custom_plugin(&sandbox);

            run(
                &sandbox,
                Path::new(""),
                &["plugin", "add", "customtool", "file://./custom.wasm"],
                &[],
            )
            .success();

            assert_untrusted(&activate(&sandbox));
        }
    }

    mod review {
        use super::*;

        #[test]
        fn trust_prints_the_sensitive_settings() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                format!("node = \"20\"\n\n[settings]\nlockfile = true\n{CONFIG}"),
            );

            let assert = trust(&sandbox, &[".prototools"]);
            let stdout = assert.stdout();

            assert.success();

            assert!(stdout.contains("[env]"));
            assert!(stdout.contains("KEY = \"value\""));
            assert!(stdout.contains("[shell.aliases]"));

            // Safe settings are not part of the review
            assert!(!stdout.contains("node = "));
            assert!(!stdout.contains("lockfile"));
        }

        #[test]
        fn trust_does_not_print_settings_for_json() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            let assert = trust(&sandbox, &["--json"]);
            let stdout = assert.stdout();

            assert.success();

            serde_json::from_str::<serde_json::Value>(&stdout).unwrap();
        }
    }

    mod clean {
        use super::*;

        #[test]
        fn prunes_records_for_removed_paths() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("kept/.prototools", CONFIG);
            sandbox.create_file("removed/.prototools", CONFIG);

            trust(&sandbox, &["kept"]).success();
            trust(&sandbox, &["removed"]).success();

            std::fs::remove_dir_all(sandbox.path().join("removed")).unwrap();

            let assert = run(&sandbox, Path::new(""), &["clean", "trust", "--json"], &[]);
            let stdout = assert.stdout();

            assert.success();

            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            let pruned = output.get("trust").unwrap().as_array().unwrap();

            assert_eq!(pruned.len(), 1);
            assert!(pruned[0].as_str().unwrap().ends_with("removed"));

            // Cloned again at the same path
            sandbox.create_file("removed/.prototools", CONFIG);

            assert_untrusted(&activate_in(&sandbox, Path::new("removed"), &[]));
            assert_trusted(&activate_in(&sandbox, Path::new("kept"), &[]));
        }

        #[test]
        fn prunes_records_for_removed_paths_when_trusting() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("kept/.prototools", CONFIG);
            sandbox.create_file("removed/.prototools", CONFIG);
            sandbox.create_file("other/.prototools", CONFIG);

            trust(&sandbox, &["kept"]).success();
            trust(&sandbox, &["removed"]).success();

            std::fs::remove_dir_all(sandbox.path().join("removed")).unwrap();

            trust(&sandbox, &["other"])
                .success()
                .stdout(predicate::str::contains(
                    "Removed trust from paths that no longer exist",
                ))
                .stdout(predicate::str::contains("removed"));

            // Cloned again at the same path
            sandbox.create_file("removed/.prototools", CONFIG);

            assert_untrusted(&activate_in(&sandbox, Path::new("removed"), &[]));
            assert_trusted(&activate_in(&sandbox, Path::new("kept"), &[]));
            assert_trusted(&activate_in(&sandbox, Path::new("other"), &[]));
        }

        #[test]
        fn doesnt_report_pruning_when_nothing_is_pruned() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("kept/.prototools", CONFIG);

            trust(&sandbox, &["kept"])
                .success()
                .stdout(predicate::str::contains("Removed trust").not());
        }

        #[test]
        fn reports_pruned_records() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("removed/.prototools", CONFIG);

            trust(&sandbox, &["removed"]).success();

            std::fs::remove_dir_all(sandbox.path().join("removed")).unwrap();

            run(&sandbox, Path::new(""), &["clean", "trust"], &[])
                .success()
                .stdout(predicate::str::contains(
                    "1 trust records for paths that no longer exist",
                ));
        }
    }

    mod untrusted_plugins {
        use super::*;
        use proto_core::warpgate::{PluginLocator, find_debug_locator};

        const NOTICE: &str = "not used, as the config is not trusted";
        const OVERRIDE: &str = "file://./custom.wasm";

        // Output wraps at the width of the console, so compare without whitespace
        fn contains(output: &str, text: &str) -> bool {
            let squish = |value: &str| value.split_whitespace().collect::<String>();

            squish(output).contains(&squish(text))
        }

        fn write_override(sandbox: &Sandbox, dir: &str, locator: &str) {
            sandbox.create_file(
                format!("{dir}/.prototools"),
                format!("protostar = \"1.0.0\"\n\n[plugins.tools]\nprotostar = \"{locator}\"\n"),
            );
        }

        // `plugin info` requires the tool to be installed. This happens
        // before any config is written, so that the built-in plugin is used
        fn create_installed_sandbox() -> ProtoSandbox {
            let sandbox = create_empty_proto_sandbox();

            run(
                &sandbox,
                Path::new(""),
                &["install", "protostar", "1.0.0"],
                &[],
            )
            .success();

            sandbox
        }

        // A copy of the mocked plugin, as the built-in plugin is that same
        // file in tests, and an applied override must be told apart from it
        fn create_override_sandbox() -> ProtoSandbox {
            let sandbox = create_installed_sandbox();

            let PluginLocator::File(file) = find_debug_locator("proto_mocked_tool")
                .expect("Test plugins not available. Run `just build-wasm` to build them!")
            else {
                unreachable!()
            };

            std::fs::copy(file.get_resolved_path(), sandbox.path().join("custom.wasm")).unwrap();

            write_override(&sandbox, ".", OVERRIDE);

            sandbox
        }

        fn plugin_info_json(sandbox: &Sandbox, dir: &str) -> serde_json::Value {
            let assert = run(
                sandbox,
                Path::new(dir),
                &["plugin", "info", "protostar", "--json"],
                &[],
            );
            let stdout = assert.stdout();

            assert.success();

            serde_json::from_str(&stdout).unwrap()
        }

        fn diagnose_comments(sandbox: &Sandbox) -> Vec<String> {
            let assert = run(sandbox, Path::new(""), &["diagnose", "--json"], &[]);
            let stdout = assert.stdout();
            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();

            output["warnings"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|warning| warning["comment"].as_str())
                .filter(|comment| comment.contains("Untrusted plugin overrides"))
                .map(|comment| comment.to_owned())
                .collect()
        }

        #[test]
        fn plugin_info_shows_override() {
            let sandbox = create_override_sandbox();

            let assert = run(
                &sandbox,
                Path::new(""),
                &["plugin", "info", "protostar"],
                &[],
            );
            let stdout = assert.stdout();
            let stderr = assert.stderr();

            assert.success();

            assert!(contains(&stdout, "Override in"), "{stdout}");
            assert!(contains(&stdout, NOTICE), "{stdout}");
            assert!(contains(&stdout, OVERRIDE), "{stdout}");
            assert!(contains(&stdout, "to use it."), "{stdout}");
            assert!(contains(&stdout, "Run proto trust"), "{stdout}");

            // Rendered instead of logged
            assert!(!contains(&stderr, NOTICE), "{stderr}");

            let output = plugin_info_json(&sandbox, "");

            assert_eq!(output["untrusted_plugin"]["locator"], OVERRIDE);
            assert_eq!(output["untrusted_plugin"]["type"], "tool");
            assert!(
                output["untrusted_plugin"]["config"]
                    .as_str()
                    .unwrap()
                    .ends_with(".prototools")
            );
            assert_ne!(output["plugin"], OVERRIDE);
        }

        #[test]
        fn diagnose_lists_overrides() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[plugins.tools]
protostar = "file://./custom.wasm"
protoform = "file://./lowered.wasm"

[tools.protoform]
plugin = "file://./raised.wasm"

[plugins.backends]
npm = "file://./npm.wasm"
"#,
            );

            let comments = diagnose_comments(&sandbox);

            assert_eq!(comments.len(), 1);
            assert!(comments[0].contains("protostar (file://./custom.wasm)"));
            assert!(comments[0].contains("npm backend (file://./npm.wasm)"));

            // Lists the plugin that would have been loaded
            assert!(comments[0].contains("protoform (file://./raised.wasm)"));
            assert!(!comments[0].contains("lowered.wasm"));
        }

        #[test]
        fn uses_override_once_trusted() {
            let sandbox = create_override_sandbox();

            assert_eq!(diagnose_comments(&sandbox).len(), 1);

            trust(&sandbox, &[".prototools"]).success();

            let output = plugin_info_json(&sandbox, "");

            assert_eq!(output["plugin"], OVERRIDE);
            assert!(output["untrusted_plugin"].is_null());
            assert_eq!(output["trusted_plugin"]["locator"], OVERRIDE);

            let assert = run(
                &sandbox,
                Path::new(""),
                &["plugin", "info", "protostar"],
                &[],
            );
            let stdout = assert.stdout();

            assert.success();

            assert!(!contains(&stdout, "Override in"), "{stdout}");
            assert!(!contains(&stdout, NOTICE), "{stdout}");
            assert!(diagnose_comments(&sandbox).is_empty());
        }

        #[test]
        fn records_where_a_trusted_override_came_from() {
            let sandbox = create_override_sandbox();

            trust(&sandbox, &[".prototools"]).success();

            let output = plugin_info_json(&sandbox, "");
            let plugin = &output["trusted_plugin"];
            let overrides = plugin["overrides"].as_array().unwrap();

            assert_eq!(plugin["locator"], OVERRIDE);
            assert_eq!(plugin["type"], "tool");
            assert!(Path::new(plugin["config"].as_str().unwrap()).ends_with(".prototools"));
            assert!(plugin["debug_file"].is_null());

            // The built-in plugin
            assert_eq!(overrides.len(), 1);
            assert!(
                overrides[0]
                    .as_str()
                    .unwrap()
                    .ends_with("proto_mocked_tool.wasm")
            );
        }

        #[test]
        fn records_overrides_in_precedence_order() {
            let sandbox = create_override_sandbox();

            write_override(&sandbox, "child", "file://../custom.wasm");
            trust(&sandbox, &[".prototools"]).success();
            trust(&sandbox, &["child/.prototools"]).success();

            let output = plugin_info_json(&sandbox, "child");
            let plugin = &output["trusted_plugin"];
            let overrides = plugin["overrides"].as_array().unwrap();

            assert_eq!(plugin["locator"], "file://../custom.wasm");
            assert!(Path::new(plugin["config"].as_str().unwrap()).ends_with("child/.prototools"));

            assert_eq!(overrides.len(), 2);
            assert_eq!(overrides[0], OVERRIDE);
            assert!(
                overrides[1]
                    .as_str()
                    .unwrap()
                    .ends_with("proto_mocked_tool.wasm")
            );
        }

        // Plugins in `[tools.*]` take precedence over `[plugins.tools]`,
        // even when the latter is in a closer config
        #[test]
        fn records_the_plugin_that_was_loaded_instead_of_the_closest() {
            let sandbox = create_override_sandbox();

            sandbox.create_file(
                ".prototools",
                format!("protostar = \"1.0.0\"\n\n[tools.protostar]\nplugin = \"{OVERRIDE}\"\n"),
            );
            write_override(&sandbox, "child", "file://./closest.wasm");
            trust(&sandbox, &[".prototools"]).success();
            trust(&sandbox, &["child/.prototools"]).success();

            let output = plugin_info_json(&sandbox, "child");
            let plugin = &output["trusted_plugin"];
            let config = plugin["config"].as_str().unwrap();

            assert_eq!(output["plugin"], OVERRIDE);
            assert_eq!(plugin["locator"], OVERRIDE);
            assert!(Path::new(config).ends_with(".prototools"));
            assert!(!Path::new(config).ends_with("child/.prototools"));
            assert_eq!(plugin["overrides"][0], "file://./closest.wasm");
        }

        #[test]
        fn warns_when_a_builtin_tool_runs() {
            let sandbox = create_override_sandbox();

            for command in ["run", "bin"] {
                let stderr = run(&sandbox, Path::new(""), &[command, "protostar"], &[]).stderr();

                assert!(contains(&stderr, NOTICE), "{command}: {stderr}");
                assert!(
                    contains(&stderr, &format!("Override {OVERRIDE} for protostar in")),
                    "{command}: {stderr}"
                );
            }
        }

        #[test]
        fn doesnt_warn_when_trusted() {
            let sandbox = create_override_sandbox();

            trust(&sandbox, &[".prototools"]).success();

            let stderr = run(&sandbox, Path::new(""), &["run", "protostar"], &[]).stderr();

            assert!(!contains(&stderr, NOTICE), "{stderr}");
        }

        #[test]
        fn doesnt_warn_when_activating() {
            let sandbox = create_override_sandbox();

            // Runs on every prompt, and warns about the config once per shell
            let activation = activate(&sandbox);

            assert!(!contains(&activation.stderr, NOTICE));
            assert!(contains(&activation.stderr, WARNING));
        }

        #[test]
        fn ignores_overrides_shadowed_by_a_closer_config() {
            let sandbox = create_override_sandbox();

            // The root config is untrusted, but this trusted config takes
            // precedence, so trusting the root wouldn't change anything
            write_override(&sandbox, "child", "file://../custom.wasm");
            trust(&sandbox, &["child/.prototools"]).success();

            let output = plugin_info_json(&sandbox, "child");

            assert_eq!(output["plugin"], "file://../custom.wasm");
            assert!(output["untrusted_plugin"].is_null());
        }

        #[test]
        fn reports_closest_override() {
            let sandbox = create_override_sandbox();

            write_override(&sandbox, "child", "file://./closest.wasm");

            let output = plugin_info_json(&sandbox, "child");

            assert_eq!(
                output["untrusted_plugin"]["locator"],
                "file://./closest.wasm"
            );
        }

        #[test]
        fn doesnt_report_without_an_override() {
            let sandbox = create_installed_sandbox();
            sandbox.create_file(".prototools", format!("protostar = \"1.0.0\"\n{CONFIG}"));

            let output = plugin_info_json(&sandbox, "");

            assert!(output["untrusted_plugin"].is_null());
            assert!(diagnose_comments(&sandbox).is_empty());
        }

        #[test]
        fn sanitizes_locators_written_in_untrusted_configs() {
            let sandbox = create_installed_sandbox();

            write_override(&sandbox, ".", "file://./\\u001b[31m</id>.wasm");

            // Encoded, as style tags would otherwise be removed from the locator
            let expected = "[31m＜/id＞.wasm";

            for args in [&["diagnose"][..], &["plugin", "info", "protostar"][..]] {
                let stdout = run(&sandbox, Path::new(""), args, &[]).stdout();

                assert!(contains(&stdout, expected), "{stdout}");
                assert!(!stdout.contains('\u{1b}'), "{stdout}");
            }

            // Logs are written directly to the terminal
            let stderr = run(&sandbox, Path::new(""), &["bin", "protostar"], &[]).stderr();
            let warning = stderr
                .lines()
                .find(|line| line.contains("Override"))
                .expect("missing untrusted override warning");

            assert!(warning.contains(expected), "{warning}");
            assert!(!warning.contains('\u{1b}'), "{warning}");
        }

        mod debug_builds {
            use super::*;

            #[test]
            fn logs_and_shows_the_local_wasm_file() {
                let sandbox = create_installed_sandbox();
                sandbox.create_file(".prototools", "protostar = \"1.0.0\"\n");

                let assert = run(
                    &sandbox,
                    Path::new(""),
                    &["plugin", "info", "protostar"],
                    &[],
                );
                let stdout = assert.stdout();
                let stderr = assert.stderr();

                assert.success();

                assert!(contains(&stderr, "Using a locally built WASM file"));
                assert!(contains(&stderr, "proto_mocked_tool.wasm"));
                assert!(
                    contains(&stdout, "Local WASM file replaced the built-in plugin"),
                    "{stdout}"
                );

                let output = plugin_info_json(&sandbox, "");

                let plugin = &output["trusted_plugin"];

                assert!(
                    plugin["debug_file"]
                        .as_str()
                        .unwrap()
                        .ends_with("proto_mocked_tool.wasm")
                );
                assert!(plugin["config"].is_null());
                assert!(plugin["overrides"].as_array().unwrap().is_empty());
            }

            #[test]
            fn doesnt_report_the_same_file_when_configured() {
                let sandbox = create_installed_sandbox();
                let locator = find_debug_locator("proto_mocked_tool")
                    .expect("Test plugins not available. Run `just build-wasm` to build them!");

                sandbox.create_file(
                    ".prototools",
                    format!("protostar = \"1.0.0\"\n\n[plugins.tools]\nprotostar = '{locator}'\n"),
                );
                trust(&sandbox, &[".prototools"]).success();

                let output = plugin_info_json(&sandbox, "");
                let plugin = &output["trusted_plugin"];

                assert_eq!(plugin["locator"], locator.to_string());
                assert!(plugin["config"].is_string());
                assert!(plugin["debug_file"].is_null());
            }

            #[test]
            fn doesnt_report_for_overrides() {
                let sandbox = create_override_sandbox();

                trust(&sandbox, &[".prototools"]).success();

                let assert = run(
                    &sandbox,
                    Path::new(""),
                    &["plugin", "info", "protostar"],
                    &[],
                );
                let stderr = assert.stderr();

                assert.success();

                assert!(
                    !contains(&stderr, "Using a locally built WASM file"),
                    "{stderr}"
                );
            }
        }
    }

    // Trust settings are only applied from the user and global configs
    mod settings {
        use super::*;

        const ALLOW_ALL: &str = "[settings.trust]\ndangerously-allow-all = true\n";
        const IGNORED: &str = "which was ignored, as a config can't trust itself";

        // A literal string, as Windows paths contain backslashes
        fn paths_setting(dir: &Path) -> String {
            format!("[settings.trust]\npaths = ['{}']\n", dir.display())
        }

        fn diagnose_issues(sandbox: &Sandbox) -> Vec<String> {
            let assert = run(sandbox, Path::new(""), &["diagnose", "--json"], &[]);
            let output: serde_json::Value = serde_json::from_str(&assert.stdout()).unwrap();

            output
                .get("warnings")
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .map(|warning| warning.get("issue").unwrap().as_str().unwrap().to_owned())
                .collect()
        }

        #[test]
        fn trusts_everything_within_paths_of_the_global_config() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".proto/.prototools",
                paths_setting(&sandbox.path().join("work")),
            );
            sandbox.create_file("work/repo/.prototools", CONFIG);
            sandbox.create_file("other/repo/.prototools", CONFIG);

            assert_trusted(&activate_in(&sandbox, Path::new("work/repo"), &[]));
            assert_untrusted(&activate_in(&sandbox, Path::new("other/repo"), &[]));
        }

        // The user config only applies within the home directory
        #[test]
        fn trusts_everything_within_paths_of_the_user_config() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".home/.prototools",
                "[settings.trust]\npaths = [\"~/work\"]\n",
            );
            sandbox.create_file(".home/work/repo/.prototools", CONFIG);
            sandbox.create_file(".home/other/repo/.prototools", CONFIG);

            assert_trusted(&activate_in(&sandbox, Path::new(".home/work/repo"), &[]));
            assert_untrusted(&activate_in(&sandbox, Path::new(".home/other/repo"), &[]));
        }

        #[test]
        fn ignores_relative_paths() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".proto/.prototools", "[settings.trust]\npaths = [\".\"]\n");
            sandbox.create_file(".prototools", CONFIG);

            let activation = activate(&sandbox);

            assert_untrusted(&activation);
            assert!(
                activation
                    .stderr
                    .contains("Ignoring . in the settings.trust.paths setting of")
            );
        }

        #[test]
        fn trusts_everything_when_allowing_all() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".proto/.prototools", ALLOW_ALL);
            sandbox.create_file("a/b/.prototools", CONFIG);

            assert_trusted(&activate_in(&sandbox, Path::new("a/b"), &[]));
        }

        // A cloned repository would otherwise trust itself
        #[test]
        fn ignores_settings_in_project_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                format!(
                    "{CONFIG}\n{ALLOW_ALL}paths = ['{}']\n",
                    sandbox.path().display()
                ),
            );

            let activation = activate(&sandbox);

            assert_untrusted(&activation);
            assert!(activation.stderr.contains("env, shell.aliases"));
        }

        // A trusted repository would otherwise trust every other one
        #[test]
        fn ignores_settings_in_trusted_project_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);
            sandbox.create_file("child/.prototools", ALLOW_ALL);

            run(
                &sandbox,
                Path::new(""),
                &["trust", "child/.prototools"],
                &[],
            )
            .success();

            assert_untrusted(&activate_in(&sandbox, Path::new("child"), &[]));
        }

        #[test]
        fn warns_about_ignored_settings() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", format!("protostar = \"1.0.0\"\n{ALLOW_ALL}"));

            for args in [
                vec!["debug", "config"],
                vec!["status"],
                vec!["status", "--json"],
            ] {
                let assert = run(&sandbox, Path::new(""), &args, &[]);
                let stderr = assert.stderr();

                assert.success();

                assert!(stderr.contains(IGNORED), "{args:?}");

                // There's nothing to trust
                assert!(!stderr.contains(WARNING), "{args:?}");
                assert!(!stderr.contains("UNTRUSTED CONFIGS"), "{args:?}");
            }
        }

        #[test]
        fn does_not_warn_about_ignored_settings_for_tool_commands() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", format!("protostar = \"1.0.0\"\n{ALLOW_ALL}"));

            // Tools are executed many times by scripts and editors
            let assert = run(&sandbox, Path::new(""), &["bin", "protostar"], &[]);

            assert!(!assert.stderr().contains(IGNORED));

            // As is the activation hook, on every prompt
            assert!(!activate(&sandbox).stderr.contains(IGNORED));
        }

        #[test]
        fn does_not_warn_about_settings_in_user_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".proto/.prototools", ALLOW_ALL);
            sandbox.create_file(".home/.prototools", ALLOW_ALL);

            let assert = run(&sandbox, Path::new(".home"), &["debug", "config"], &[]);

            assert!(!assert.stderr().contains(IGNORED));
            assert.success();
        }

        #[test]
        fn untrust_reports_paths_setting() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".proto/.prototools", paths_setting(sandbox.path()));
            sandbox.create_file(".prototools", CONFIG);

            untrust(&sandbox, &[])
                .success()
                .stdout(predicate::str::contains("was not trusted"))
                .stderr(predicate::str::contains("from settings.trust.paths in"));

            assert_trusted(&activate(&sandbox));
        }

        #[test]
        fn untrust_reports_allow_all_setting() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".proto/.prototools", ALLOW_ALL);
            sandbox.create_file(".prototools", CONFIG);

            untrust(&sandbox, &[])
                .success()
                .stdout(predicate::str::contains("was not trusted"))
                .stderr(predicate::str::contains(
                    "trusted by settings.trust.dangerously-allow-all in",
                ));

            assert_trusted(&activate(&sandbox));
        }

        #[test]
        fn diagnose_reports_allow_all_setting() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".proto/.prototools", ALLOW_ALL);

            assert!(
                diagnose_issues(&sandbox)
                    .iter()
                    .any(|issue| issue.contains("All configs are trusted")
                        && issue.contains("settings.trust.dangerously-allow-all"))
            );
        }

        #[test]
        fn diagnose_does_not_report_paths_setting() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".proto/.prototools",
                paths_setting(&sandbox.path().join("work")),
            );
            sandbox.create_file(".home/work/.gitkeep", "");
            sandbox.create_file("work/.gitkeep", "");

            assert!(
                !diagnose_issues(&sandbox)
                    .iter()
                    .any(|issue| issue.contains("settings.trust"))
            );

            // Within the home directory
            sandbox.create_file(
                ".proto/.prototools",
                "[settings.trust]\npaths = ['~/work']\n",
            );

            assert!(
                !diagnose_issues(&sandbox)
                    .iter()
                    .any(|issue| issue.contains("settings.trust"))
            );
        }

        // Like `proto trust ~`, which shows a caution
        #[test]
        fn diagnose_reports_paths_setting_that_includes_home_dir() {
            let sandbox = create_empty_proto_sandbox();
            let includes_home = |issues: Vec<String>| {
                issues
                    .iter()
                    .filter(|issue| {
                        issue.contains("which includes your home directory")
                            && issue.contains("settings.trust.paths")
                    })
                    .count()
            };

            // The home directory itself
            sandbox.create_file(".proto/.prototools", "[settings.trust]\npaths = ['~']\n");

            assert_eq!(includes_home(diagnose_issues(&sandbox)), 1);

            // A directory that contains it
            sandbox.create_file(".proto/.prototools", paths_setting(sandbox.path()));

            assert_eq!(includes_home(diagnose_issues(&sandbox)), 1);

            // Not when all configs are trusted, which is reported instead
            sandbox.create_file(
                ".proto/.prototools",
                format!(
                    "{}dangerously-allow-all = true\n",
                    paths_setting(sandbox.path())
                ),
            );

            let issues = diagnose_issues(&sandbox);

            assert_eq!(includes_home(issues.clone()), 0);
            assert!(
                issues
                    .iter()
                    .any(|issue| issue.contains("settings.trust.dangerously-allow-all"))
            );
        }

        #[test]
        fn diagnose_reports_ignored_settings() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", ALLOW_ALL);

            let assert = run(&sandbox, Path::new(""), &["diagnose", "--json"], &[]);

            // Reported as a warning instead of logged
            assert!(!assert.stderr().contains(IGNORED));

            let issues = diagnose_issues(&sandbox);

            assert!(issues.iter().any(
                |issue| issue.contains("settings.trust") && issue.contains("which is ignored")
            ));
            assert!(
                !issues
                    .iter()
                    .any(|issue| issue.contains("All configs are trusted"))
            );
        }
    }

    mod reporting {
        use super::*;

        #[test]
        fn status_renders_untrusted_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", format!("protostar = \"1.0.0\"\n{CONFIG}"));

            let assert = run(&sandbox, Path::new(""), &["status"], &[]);
            let stderr = assert.stderr();

            assert.success();

            assert!(stderr.contains("UNTRUSTED CONFIGS"));
            assert!(stderr.contains("shell.aliases"));
            assert!(stderr.contains("proto trust [path]"));

            // Rendered instead of logged
            assert!(!stderr.contains(WARNING));
        }

        #[test]
        fn status_logs_untrusted_configs_for_json() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", format!("protostar = \"1.0.0\"\n{CONFIG}"));

            let assert = run(&sandbox, Path::new(""), &["status", "--json"], &[]);
            let stdout = assert.stdout();
            let stderr = assert.stderr();

            assert.success();

            // The output shape is unchanged
            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();

            assert!(output.get("protostar").is_some());
            assert!(stderr.contains(WARNING));
        }

        #[test]
        fn status_explains_missing_tools() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", "sometool = \"1.0.0\"\n");

            // The only pin requires trust, so there are no tools
            run(&sandbox, Path::new(""), &["status"], &[])
                .failure()
                .stderr(predicate::str::contains("UNTRUSTED CONFIGS"))
                .stderr(predicate::str::contains("sometool"));
        }

        #[test]
        fn diagnose_reports_untrusted_configs() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", CONFIG);

            let assert = run(&sandbox, Path::new(""), &["diagnose", "--json"], &[]);
            let stdout = assert.stdout();
            let stderr = assert.stderr();

            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            let warnings = output.get("warnings").unwrap().as_array().unwrap();

            let issue = warnings
                .iter()
                .find(|warning| {
                    warning
                        .get("issue")
                        .unwrap()
                        .as_str()
                        .unwrap()
                        .contains("has not been trusted")
                })
                .expect("missing untrusted config warning");

            assert!(
                issue
                    .get("resolution")
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .contains("proto trust")
            );

            // Reported as a warning instead of logged
            assert!(!stderr.contains(WARNING));
        }
    }
}

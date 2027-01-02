// Different snapshot output on Windows!
#[cfg(unix)]
mod activate {
    use proto_core::test_utils::*;
    use starbase_sandbox::predicates::prelude::*;
    use starbase_sandbox::{Sandbox, SandboxAssert, assert_snapshot};
    use starbase_shell::ShellType;

    fn get_activate_output(assert: &SandboxAssert, sandbox: &Sandbox) -> String {
        let root = sandbox.path().to_str().unwrap();

        assert.output().replace(root, "/sandbox")
    }

    #[test]
    fn empty_output_if_no_tools() {
        let sandbox = create_empty_proto_sandbox();

        for shell in ShellType::variants() {
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate").arg(shell.to_string());
            });

            assert_snapshot!(get_activate_output(&assert, &sandbox));
        }
    }

    #[test]
    fn warns_if_a_version_cant_be_detected() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".prototools", "protostar = \"1.0.0\"");
        sandbox.create_file("sub/.protostarrc", "@@@");

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("activate")
                .arg("bash")
                .arg("--export")
                .current_dir(sandbox.path().join("sub"));
        });

        assert.success().stderr(predicate::str::contains(
            "Failed to detect a version of protostar",
        ));
    }

    #[test]
    fn doesnt_warn_if_no_version_is_pinned() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".prototools", "[tools.protostar]\nrequires = []");

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("activate").arg("bash").arg("--export");
        });

        assert
            .success()
            .stderr(predicate::str::contains("Failed to detect").not());
    }

    #[test]
    fn passes_args_through() {
        let sandbox = create_empty_proto_sandbox();

        for shell in ShellType::variants() {
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg(shell.to_string())
                    .arg("--config-mode")
                    .arg("upwards-global")
                    .arg("--no-shim")
                    .arg("--no-bin");
            });

            assert_snapshot!(get_activate_output(&assert, &sandbox));
        }
    }

    #[test]
    fn supports_json_exports() {
        let sandbox = create_empty_proto_sandbox();

        // Only nushell supports JSON!
        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("activate")
                .arg("nu")
                .arg("--config-mode")
                .arg("upwards-global");
        });

        assert_snapshot!(get_activate_output(&assert, &sandbox));
    }

    mod nu {
        use super::*;

        #[test]
        fn hook_appends_the_init_call() {
            let sandbox = create_empty_proto_sandbox();

            // The call stages the activation, which the first prompt applies,
            // so the output must be consumed with `source` rather than `use`
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate").arg("nu");
            });
            let stdout = assert.stdout();

            assert.success();
            assert!(stdout.trim_end().ends_with("proto_activate"));

            // And `use` consumers can still opt out
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate").arg("nu").arg("--no-init");
            });
            let stdout = assert.stdout();

            assert.success();
            assert!(!stdout.trim_end().ends_with("proto_activate"));
        }
    }

    mod structured {
        use super::*;

        #[test]
        fn tracks_the_activation_so_it_can_be_reversed() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[env]
KEY1 = "value1"
"#,
            );

            // The tracking variables are part of the payload, so that a
            // consumer can reverse an activation the same way the shells do
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate").arg("nu").arg("--reporter").arg("json");
            });
            let stdout = assert.stdout();
            assert.success();
            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            let env = output.get("env").unwrap();

            assert_eq!(env.get("KEY1").unwrap(), "value1");
            assert_eq!(env.get("_PROTO_ACTIVATED_ENV").unwrap(), "KEY1");
            assert!(env.get("_PROTO_ACTIVATED_PATH").unwrap().is_string());
        }

        #[test]
        fn stops_tracking_when_nothing_is_activated() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("nu")
                    .arg("--reporter")
                    .arg("json")
                    // A previous directory set this variable
                    .env("_PROTO_ACTIVATED_ENV", "KEY1");
            });
            let stdout = assert.stdout();
            assert.success();
            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            let env = output.get("env").unwrap();

            assert!(env.get("KEY1").unwrap().is_null());
            assert!(env.get("_PROTO_ACTIVATED_ENV").unwrap().is_null());
        }
    }

    // The shell hook runs on every prompt, with the variables that the
    // previous activation applied
    mod self_extending_env {
        use super::*;
        use std::collections::BTreeMap;

        type ShellEnv = BTreeMap<String, String>;

        fn create_shell(env: &[(&str, &str)]) -> ShellEnv {
            env.iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect()
        }

        // Activate, and apply the variables to the shell
        fn prompt(sandbox: &Sandbox, dir: &str, shell: &mut ShellEnv) {
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("nu")
                    .arg("--reporter")
                    .arg("json")
                    .current_dir(sandbox.path().join(dir))
                    .envs(&*shell);
            });
            let stdout = assert.stdout();
            assert.success();

            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();

            for (key, value) in output["env"].as_object().unwrap() {
                match value.as_str() {
                    Some(value) => shell.insert(key.to_owned(), value.to_owned()),
                    None => shell.remove(key),
                };
            }
        }

        #[test]
        fn doesnt_grow() {
            for config in [".prototools", ".proto/.prototools"] {
                for (original, expected) in [(None, "--foo "), (Some("--bar"), "--foo --bar")] {
                    let sandbox = create_empty_proto_sandbox();
                    sandbox.create_file(config, "[env]\nEXTENDED = \"--foo ${EXTENDED}\"");

                    let mut shell = create_shell(&[]);

                    if let Some(original) = original {
                        shell.insert("EXTENDED".into(), original.into());
                    }

                    for _ in 0..3 {
                        prompt(&sandbox, "", &mut shell);

                        assert_eq!(shell["EXTENDED"], expected, "{config}");
                    }
                }
            }
        }

        #[test]
        fn doesnt_grow_for_tools() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
protostar = "1.0.0"

[tools.protostar.env]
EXTENDED = "--foo ${EXTENDED}"
"#,
            );

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar");
                })
                .success();

            let mut shell = create_shell(&[("EXTENDED", "--bar")]);

            for _ in 0..3 {
                prompt(&sandbox, "", &mut shell);

                assert_eq!(shell["EXTENDED"], "--foo --bar");
            }
        }

        #[test]
        fn extends_a_value_that_was_changed_after_activating() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", "[env]\nEXTENDED = \"--foo ${EXTENDED}\"");

            let mut shell = create_shell(&[("EXTENDED", "--bar")]);
            prompt(&sandbox, "", &mut shell);

            shell.insert("EXTENDED".into(), "--baz".into());

            for _ in 0..2 {
                prompt(&sandbox, "", &mut shell);

                assert_eq!(shell["EXTENDED"], "--foo --baz");
            }
        }

        #[test]
        fn extends_the_original_in_another_project() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("a/.prototools", "[env]\nEXTENDED = \"--a ${EXTENDED}\"");
            sandbox.create_file("b/.prototools", "[env]\nEXTENDED = \"--b ${EXTENDED}\"");

            let mut shell = create_shell(&[("EXTENDED", "--bar")]);

            for (dir, expected) in [("a", "--a --bar"), ("b", "--b --bar"), ("a", "--a --bar")] {
                prompt(&sandbox, dir, &mut shell);

                assert_eq!(shell["EXTENDED"], expected);
            }
        }

        #[test]
        fn can_still_reference_other_activated_variables() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                "[env]\nBASE = \"base\"\nDERIVED = \"${BASE}/derived\"",
            );

            let mut shell = create_shell(&[]);

            for _ in 0..2 {
                prompt(&sandbox, "", &mut shell);

                assert_eq!(shell["DERIVED"], "base/derived");
                assert!(!shell.contains_key("_PROTO_ACTIVATED_ORIGINALS"));
            }
        }

        #[test]
        fn stops_tracking_when_leaving() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file("a/.prototools", "[env]\nEXTENDED = \"--a ${EXTENDED}\"");
            sandbox.create_file("b/.gitkeep", "");

            let mut shell = create_shell(&[]);

            prompt(&sandbox, "a", &mut shell);
            assert!(shell.contains_key("_PROTO_ACTIVATED_ORIGINALS"));

            prompt(&sandbox, "b", &mut shell);
            assert!(!shell.contains_key("EXTENDED"));
            assert!(!shell.contains_key("_PROTO_ACTIVATED_ORIGINALS"));
        }
    }

    // The working directory is resolved by the OS, so it's within the
    // home directory's target, not the symlink
    #[test]
    fn applies_user_config_with_symlinked_home() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file("real-home/.prototools", "[env]\nUSER_VAR = \"user\"");
        sandbox.create_file("real-home/proj/.gitkeep", "");
        sandbox.create_file(".prototools", "[env]\nPARENT_VAR = \"parent\"");

        std::fs::remove_dir_all(sandbox.path().join(".home")).unwrap();
        std::os::unix::fs::symlink(
            sandbox.path().join("real-home"),
            sandbox.path().join(".home"),
        )
        .unwrap();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("activate")
                .arg("bash")
                .arg("--export")
                .current_dir(sandbox.path().join(".home/proj"))
                // Don't trust the sandbox, so the home config must be owned
                .env("PROTO_TRUSTED_PATHS", "");
        });

        let output = assert.output();

        assert!(output.contains("export USER_VAR=user;"), "{output}");
        assert!(!output.contains("PARENT_VAR"), "{output}");
        assert!(!output.contains("has not been trusted"), "{output}");
    }

    #[test]
    fn supports_one_tool() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);

        for shell in ShellType::variants() {
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate").arg(shell.to_string());
            });

            assert_snapshot!(get_activate_output(&assert, &sandbox));
        }
    }

    #[test]
    fn supports_many_tools() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
protostar = "1.0.0"
moonstone = "2.0.0"
"#,
        );

        for shell in ShellType::variants() {
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate").arg(shell.to_string());
            });

            assert_snapshot!(get_activate_output(&assert, &sandbox));
        }
    }

    #[test]
    fn can_include_global_tools() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".proto/.prototools", r#"protostar = "1.0.0""#);
        sandbox.create_file(".prototools", r#"moonstone = "2.0.0""#);

        for shell in ShellType::variants() {
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg(shell.to_string())
                    .arg("--export")
                    .arg("--config-mode")
                    .arg("all"); // upwards-global
            });

            assert_snapshot!(get_activate_output(&assert, &sandbox));
        }
    }

    #[test]
    fn can_disable_init() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);

        for shell in ShellType::variants() {
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate").arg(shell.to_string()).arg("--no-init");
            });

            assert_snapshot!(get_activate_output(&assert, &sandbox));
        }
    }

    mod ai_agent {
        use super::*;

        #[test]
        fn prints_hook_by_default() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("zsh")
                    .env("CODEX_CI", "1")
                    .env_remove("PROTO_REPORTER");
            });
            assert.success().stdout(
                predicate::str::contains("proto_activate")
                    .and(predicate::str::contains("{\"type\":").not())
                    .and(predicate::str::contains("Detected an AI agent").not()),
            );
        }

        #[test]
        fn prints_shell_syntax_for_export() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("zsh")
                    .arg("--export")
                    .env("CODEX_CI", "1")
                    .env_remove("PROTO_REPORTER");
            });
            assert.success().stdout(
                predicate::str::contains("_PROTO_ACTIVATED_PATH")
                    .and(predicate::str::contains("{\"type\":").not()),
            );
        }

        #[test]
        fn prints_plain_json_for_explicit_json() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("zsh")
                    .arg("--json")
                    .env("CODEX_CI", "1")
                    .env_remove("PROTO_REPORTER");
            });
            let stdout = assert.stdout();
            assert.success();
            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();

            assert!(output.get("env").is_some());
            // Nu models `PATH` as a list, so it must not be pre-joined
            assert!(output.get("paths").is_some_and(|paths| paths.is_array()));
        }

        #[test]
        fn prints_agent_notice_and_data_for_explicit_reporter() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("zsh")
                    .arg("--reporter")
                    .arg("ndjson")
                    .env("CODEX_CI", "1");
            });
            let stdout = assert.stdout();
            let records = stdout
                .lines()
                .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
                .collect::<Vec<_>>();

            assert.success();
            assert!(records.iter().any(|record| {
                record.get("type").and_then(|value| value.as_str()) == Some("message")
                    && record
                        .get("message")
                        .and_then(|value| value.as_str())
                        .is_some_and(|message| message.contains("Detected an AI agent"))
            }));
            assert!(records.iter().any(|record| {
                record.get("type").and_then(|value| value.as_str()) == Some("data")
            }));
        }

        #[test]
        fn nu_hook_stages_shell_syntax() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("nu")
                    .env("CODEX_CI", "1")
                    .env_remove("PROTO_REPORTER");
            });
            assert.success().stdout(
                predicate::str::contains("proto activate nu --export")
                    .and(predicate::str::contains("\"type\":").not()),
            );

            // The nested call the hook makes is staged to a file and sourced,
            // so it must be nu syntax and not a reporter payload
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("nu")
                    .arg("--export")
                    .env("CODEX_CI", "1");
            });
            assert.success().stdout(
                predicate::str::contains("$env._PROTO_ACTIVATED_PATH")
                    .and(predicate::str::contains("\"type\":").not()),
            );
        }

        #[test]
        fn keeps_stdout_empty_when_export_fails() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("zsh")
                    .arg("--export")
                    .arg("--reporter")
                    .arg("ndjson")
                    .env("CODEX_CI", "1")
                    // An unusable store location makes the command fail
                    .env("PROTO_HOME", "/dev/null/proto")
                    .env_remove("PROTO_SANDBOX")
                    .env_remove("PROTO_TEST");
            });
            let stderr = assert.stderr();
            let records = stderr
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(|line| {
                    serde_json::from_str::<serde_json::Value>(line).unwrap_or_else(|error| {
                        panic!("stderr line is not valid NDJSON: {line}: {error}")
                    })
                })
                .collect::<Vec<_>>();

            // The failure must render on stderr because stdout is evaluated.
            assert.failure().stdout(predicate::str::is_empty());
            assert!(records.iter().any(|record| {
                record.get("type").and_then(|value| value.as_str()) == Some("error")
            }));
        }

        #[test]
        fn export_wins_over_structured_reporter() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("zsh")
                    .arg("--export")
                    .arg("--reporter")
                    .arg("ndjson")
                    .env("CODEX_CI", "1");
            });
            assert.success().stdout(
                predicate::str::contains("_PROTO_ACTIVATED_PATH")
                    .and(predicate::str::contains("{\"type\":").not()),
            );
        }

        #[test]
        fn keeps_ndjson_tracing_for_shell_output() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("zsh")
                    .arg("--export")
                    .arg("--reporter")
                    .arg("ndjson")
                    .arg("--log")
                    .arg("debug");
            });
            let stderr = assert.stderr();

            assert.success();
            assert!(!stderr.trim().is_empty());

            for line in stderr.lines().filter(|line| !line.trim().is_empty()) {
                serde_json::from_str::<serde_json::Value>(line).unwrap_or_else(|error| {
                    panic!("stderr line is not valid NDJSON: {line}: {error}")
                });
            }
        }
    }

    mod export {
        use super::*;

        #[test]
        fn includes_shared_env_if_no_tools() {
            let sandbox = create_empty_proto_sandbox();

            sandbox.create_file(
                ".prototools",
                r#"
[env]
KEY = "value"
"#,
            );

            for shell in ShellType::variants() {
                let assert = sandbox.run_bin(|cmd| {
                    cmd.arg("activate").arg(shell.to_string()).arg("--export");
                });

                assert_snapshot!(get_activate_output(&assert, &sandbox));
            }
        }

        #[test]
        fn skips_env_vars_with_invalid_names() {
            let sandbox = create_empty_proto_sandbox();

            sandbox.create_file(
                ".prototools",
                r#"
[env]
KEY = "value"
"A;touch created;set B" = "1"
"KEY-1" = "1"
"#,
            );

            for shell in [
                ShellType::Bash,
                ShellType::Fish,
                ShellType::Nu,
                ShellType::Xonsh,
            ] {
                let assert = sandbox.run_bin(|cmd| {
                    cmd.arg("activate").arg(shell.to_string()).arg("--export");
                });
                let stdout = assert.stdout();
                let stderr = assert.stderr();

                assert!(stdout.contains("KEY"), "{shell}: {stdout}");
                assert!(!stdout.contains("touch"), "{shell}: {stdout}");
                assert!(!stdout.contains("KEY-1"), "{shell}: {stdout}");
                assert!(stdout.contains("_PROTO_ACTIVATED_ENV"), "{shell}: {stdout}");
                assert!(
                    stderr.contains("Skipping environment variable \"KEY-1\""),
                    "{shell}: {stderr}"
                );
            }
        }

        #[cfg(unix)]
        #[test]
        fn sets_env_values_as_a_single_word() {
            let sandbox = create_empty_proto_sandbox();

            sandbox.create_file(
                ".prototools",
                r#"
[env]
INJECT = "x;touch created;?"
URL = "https://example.com/cb?a=1&b=2"
QUOTED = "it's \"quoted\" * ~"
EXPANDED = "$E2E_BASE/x"
"#,
            );

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate").arg("bash").arg("--export");
            });

            sandbox.create_file("activate.sh", assert.stdout());

            let output = std::process::Command::new("bash")
                .arg("-c")
                .arg(r#"eval "$(cat activate.sh)"; printf '%s\n' "$INJECT" "$URL" "$QUOTED" "$EXPANDED""#)
                .env("E2E_BASE", "/base dir")
                .current_dir(sandbox.path())
                .output()
                .unwrap();

            assert_eq!(
                String::from_utf8_lossy(&output.stdout),
                "x;touch created;?\nhttps://example.com/cb?a=1&b=2\nit's \"quoted\" * ~\n/base dir/x\n"
            );
            assert!(!sandbox.path().join("created").exists());
        }

        #[test]
        fn includes_shell_aliases_if_no_tools() {
            let sandbox = create_empty_proto_sandbox();

            sandbox.create_file(
                ".prototools",
                r#"
[shell.aliases]
gs = "git status"
".." = "cd .."
"#,
            );

            for shell in ShellType::variants() {
                let assert = sandbox.run_bin(|cmd| {
                    cmd.arg("activate").arg(shell.to_string()).arg("--export");
                });

                assert_snapshot!(get_activate_output(&assert, &sandbox));
            }
        }

        #[test]
        fn includes_tool_env() {
            let sandbox = create_empty_proto_sandbox();

            sandbox.create_file(
                ".prototools",
                r#"
protostar = "1.0.0"

[env]
KEY1 = "value1"

[tools.protostar.env]
KEY2 = "value2"
"#,
            );

            for shell in ShellType::variants() {
                let assert = sandbox.run_bin(|cmd| {
                    cmd.arg("activate").arg(shell.to_string()).arg("--export");
                });

                assert_snapshot!(get_activate_output(&assert, &sandbox));
            }
        }

        #[test]
        fn can_include_global_tools() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".proto/.prototools", r#"protostar = "1.0.0""#);
            sandbox.create_file(".prototools", r#"moonstone = "2.0.0""#);

            for shell in ShellType::variants() {
                let assert = sandbox.run_bin(|cmd| {
                    cmd.arg("activate")
                        .arg(shell.to_string())
                        .arg("--export")
                        .arg("--config-mode")
                        .arg("all"); // upwards-global
                });

                assert_snapshot!(get_activate_output(&assert, &sandbox));
            }
        }

        #[test]
        fn inherits_global_settings_but_not_versions() {
            let sandbox = create_empty_proto_sandbox();

            sandbox.create_file(
                ".proto/.prototools",
                r#"
protostar = "1.0.0"

[env]
KEY1 = "value1"

[shell.aliases]
gs = "git status"

[tools.protostar.env]
KEY2 = "value2"
"#,
            );

            let export = |mode: &str| {
                sandbox
                    .run_bin(|cmd| {
                        cmd.arg("activate")
                            .arg("bash")
                            .arg("--export")
                            .arg("--config-mode")
                            .arg(mode);
                    })
                    .success()
                    .stdout(predicate::str::contains("export KEY1=value1;"))
                    .stdout(predicate::str::contains("alias gs=$'git status';"))
            };

            // The tool isn't installed, so its variable shows if its version applies
            export("upwards").stdout(predicate::str::contains("KEY2").not());
            export("upwards-global").stdout(predicate::str::contains("export KEY2=value2;"));
        }

        #[test]
        fn tracks_used_at() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .success();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("activate").arg("zsh").arg("--export");
                })
                .success();

            assert!(
                sandbox
                    .path()
                    .join(".proto/tools/protostar/1.0.0/.last-used")
                    .exists()
            );
        }
    }

    mod paths {
        use super::*;

        fn install(sandbox: &Sandbox, tool: &str, version: &str) {
            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg(tool).arg(version);
                })
                .success();
        }

        // Every path of the activated `PATH`, relative to the sandbox
        fn get_paths(sandbox: &Sandbox, env: &[(&str, &str)]) -> Vec<String> {
            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("activate")
                    .arg("zsh")
                    .arg("--json")
                    .envs(env.iter().copied());
            });
            let stdout = assert.stdout();
            assert.success();

            let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            let root = format!("{}/", sandbox.path().to_str().unwrap());

            output["paths"]
                .as_array()
                .unwrap()
                .iter()
                .map(|path| path.as_str().unwrap().replace(&root, ""))
                .collect()
        }

        // Paths between the activation markers, relative to the sandbox
        fn get_activated_paths(sandbox: &Sandbox, env: &[(&str, &str)]) -> Vec<String> {
            get_paths(sandbox, env)
                .into_iter()
                .skip_while(|path| path != ".proto/activate-start")
                .skip(1)
                .take_while(|path| path != ".proto/activate-stop")
                .collect()
        }

        fn join_paths(sandbox: &Sandbox, paths: &[&str]) -> String {
            std::env::join_paths(paths.iter().map(|path| {
                if path.starts_with('/') {
                    path.into()
                } else {
                    sandbox.path().join(path)
                }
            }))
            .unwrap()
            .into_string()
            .unwrap()
        }

        #[test]
        fn puts_globals_after_executables_of_every_tool() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
moonbase = "1.0.0"
moonstone = "2.0.0"
"#,
            );
            sandbox.create_file("globals/moonbase/.keep", "");
            sandbox.create_file("globals/moonstone/.keep", "");

            install(&sandbox, "moonstone", "2.0.0");
            install(&sandbox, "moonbase", "1.0.0");

            let moonbase_globals = sandbox.path().join("globals/moonbase");
            let moonstone_globals = sandbox.path().join("globals/moonstone");

            // moonbase requires moonstone, so takes precedence
            assert_eq!(
                get_activated_paths(
                    &sandbox,
                    &[
                        ("MOONBASE_BIN", moonbase_globals.to_str().unwrap()),
                        ("MOONSTONE_BIN", moonstone_globals.to_str().unwrap()),
                    ]
                ),
                [
                    ".proto/tools/moonbase/1.0.0",
                    ".proto/tools/moonbase/1.0.0/lib",
                    ".proto/tools/moonstone/2.0.0",
                    ".proto/tools/moonstone/2.0.0/lib",
                    "globals/moonbase",
                    "globals/moonstone",
                    ".proto/shims",
                    ".proto/bin",
                ]
            );
        }

        #[test]
        fn keeps_globals_dirs_already_on_path_in_place() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);
            sandbox.create_file("wrappers/.keep", "");
            sandbox.create_file("globals/shared/.keep", "");

            install(&sandbox, "protostar", "1.0.0");

            let globals = sandbox.path().join("globals/shared");
            let path = join_paths(&sandbox, &["wrappers", "globals/shared", "/usr/bin"]);

            // Prepending it would shadow `wrappers`, which the user put first
            assert_eq!(
                get_paths(
                    &sandbox,
                    &[
                        ("PROTOSTAR_BIN", globals.to_str().unwrap()),
                        ("PATH", path.as_str()),
                    ]
                ),
                [
                    ".proto/activate-start",
                    ".proto/tools/protostar/1.0.0",
                    ".proto/tools/protostar/1.0.0/lib",
                    ".proto/shims",
                    ".proto/bin",
                    ".proto/activate-stop",
                    "wrappers",
                    "globals/shared",
                    "/usr/bin",
                ]
            );
        }

        #[test]
        fn keeps_globals_dirs_that_a_previous_activation_added() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);
            sandbox.create_file("wrappers/.keep", "");
            sandbox.create_file("globals/shared/.keep", "");

            install(&sandbox, "protostar", "1.0.0");

            let globals = sandbox.path().join("globals/shared");
            let path = join_paths(
                &sandbox,
                &[
                    ".proto/activate-start",
                    "globals/shared",
                    ".proto/activate-stop",
                    "wrappers",
                    "/usr/bin",
                ],
            );

            // Paths within the markers are replaced, so aren't inherited
            assert_eq!(
                get_activated_paths(
                    &sandbox,
                    &[
                        ("PROTOSTAR_BIN", globals.to_str().unwrap()),
                        ("PATH", path.as_str()),
                    ]
                ),
                [
                    ".proto/tools/protostar/1.0.0",
                    ".proto/tools/protostar/1.0.0/lib",
                    "globals/shared",
                    ".proto/shims",
                    ".proto/bin",
                ]
            );
        }

        #[test]
        fn doesnt_include_primary_exe_dir_without_a_bin_or_shim() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", r#"protogen = "1.0.0""#);

            install(&sandbox, "protogen", "1.0.0");

            assert_eq!(
                get_activated_paths(&sandbox, &[]),
                [
                    ".proto/tools/protogen/1.0.0/lib",
                    ".home/.protogen/bin",
                    ".proto/shims",
                    ".proto/bin",
                ]
            );
        }

        #[test]
        fn includes_primary_exe_dir_with_a_bin_or_shim() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);

            install(&sandbox, "protostar", "1.0.0");

            assert_eq!(
                get_activated_paths(&sandbox, &[]),
                [
                    ".proto/tools/protostar/1.0.0",
                    ".proto/tools/protostar/1.0.0/lib",
                    ".home/.protostar/bin",
                    ".proto/shims",
                    ".proto/bin",
                ]
            );
        }

        #[test]
        fn expands_lowercase_globals_vars() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);
            sandbox.create_file("prefix/bin/.keep", "");

            install(&sandbox, "protostar", "1.0.0");

            let prefix = sandbox.path().join("prefix");
            let paths =
                get_activated_paths(&sandbox, &[("protostar_prefix", prefix.to_str().unwrap())]);

            assert!(paths.contains(&"prefix/bin".to_string()), "{paths:?}");
        }

        #[test]
        fn skips_unexpanded_globals_dirs_relative_to_cwd() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);
            sandbox.create_file("$protostar_prefix/bin/git", "");

            install(&sandbox, "protostar", "1.0.0");

            let paths = get_activated_paths(&sandbox, &[]);

            assert!(
                !paths.iter().any(|path| path.contains("protostar_prefix")),
                "{paths:?}"
            );
        }

        #[test]
        fn skips_empty_globals_vars() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);

            install(&sandbox, "protostar", "1.0.0");

            // `$protostar_prefix/bin` would become `/bin`
            let paths = get_activated_paths(&sandbox, &[("protostar_prefix", "")]);

            assert!(!paths.contains(&"/bin".to_string()), "{paths:?}");
        }

        #[test]
        fn skips_relative_globals_vars() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", r#"protostar = "1.0.0""#);
            sandbox.create_file("globals/rel/.keep", "");

            install(&sandbox, "protostar", "1.0.0");

            let paths = get_activated_paths(&sandbox, &[("PROTOSTAR_BIN", "globals/rel")]);

            assert!(
                !paths.iter().any(|path| path.contains("globals/rel")),
                "{paths:?}"
            );
        }
    }
}

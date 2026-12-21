use proto_core::test_utils::*;

mod general {
    use super::*;

    // Errors can contain strings from an untrusted config, which must not
    // be interpreted by the terminal, like this one changing its title
    #[test]
    fn escapes_control_chars_in_errors() {
        for (config, expected) in [
            (
                "\"\\u001b]0;PWNED\\u0007tool\" = \"1.0\"",
                "Invalid identifier format for `\\u{1b}]0;PWNED\\u{7}tool`",
            ),
            (
                "protostar = \"\\u001b]0;PWNED\\u0007\"",
                "Invalid version or requirement in tool specification \\u{1b}]0;PWNED\\u{7}",
            ),
        ] {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", config);

            for args in [vec!["status"], vec!["activate", "bash", "--export"]] {
                let assert = sandbox.run_bin(|cmd| {
                    cmd.args(&args);
                });
                let stderr = assert.stderr();

                assert!(!stderr.contains('\x1b'), "{stderr}");
                assert!(stderr.contains(expected), "{stderr}");

                assert.code(1);
            }
        }
    }

    #[test]
    fn can_write_to_a_log_file() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("debug")
                    .arg("config")
                    .arg("--log-file")
                    .arg("./proto.log")
                    .arg("--log")
                    .arg("trace");
            })
            .success();

        assert!(sandbox.path().join("proto.log").exists());
    }

    #[test]
    fn can_write_to_a_log_file_with_env_var() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("debug")
                    .arg("config")
                    .arg("--log")
                    .arg("trace")
                    .env("PROTO_LOG_FILE", "./proto.log");
            })
            .success();

        assert!(sandbox.path().join("proto.log").exists());
    }

    #[test]
    fn ndjson_reporter_overrides_json_flag() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("--json")
                .arg("mcp")
                .arg("--info")
                .env("PROTO_REPORTER", "ndjson")
                .env_remove("CODEX_CI")
                .env_remove("CODEX_SANDBOX")
                .env_remove("CODEX_THREAD_ID");
        });
        let stdout = assert.stdout();
        assert.success();
        let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();

        assert_eq!(
            output.get("type").and_then(|value| value.as_str()),
            Some("data")
        );
    }

    #[test]
    fn json_flag_overrides_text_reporter_env() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("--json")
                .arg("mcp")
                .arg("--info")
                .env("PROTO_REPORTER", "text")
                .env_remove("CODEX_CI")
                .env_remove("CODEX_SANDBOX")
                .env_remove("CODEX_THREAD_ID");
        });
        let stdout = assert.stdout();
        assert.success();
        let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();

        assert!(output.get("info").is_some());
    }

    #[test]
    fn json_env_selects_json_reporter() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("mcp")
                .arg("--info")
                .env("CODEX_CI", "1")
                .env("PROTO_JSON", "true")
                .env_remove("PROTO_REPORTER");
        });
        let stdout = assert.stdout();
        assert.success();
        let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();

        assert!(output.get("info").is_some());
    }

    mod agent_reporter {
        use super::*;

        const NDJSON_NOTICE: &str = "Detected an AI agent environment";

        // Runs proto with a terminal attached, like a person typing a command
        #[cfg(unix)]
        fn run_in_terminal(sandbox: &ProtoSandbox, envs: &[(&str, &str)]) -> String {
            use std::process::{Command, Stdio};

            let proto = env!("CARGO_BIN_EXE_proto");
            let mut cmd = Command::new("script");

            if cfg!(target_os = "macos") {
                cmd.args(["-q", "/dev/null", proto, "status"]);
            } else {
                cmd.args(["-q", "-e", "-c", &format!("'{proto}' status"), "/dev/null"]);
            }

            cmd.current_dir(sandbox.path())
                .envs(&sandbox.settings.env)
                .env_remove("PROTO_REPORTER")
                .envs(envs.iter().copied())
                .stdin(Stdio::null());

            String::from_utf8_lossy(&cmd.output().unwrap().stdout).into_owned()
        }

        #[test]
        fn defaults_to_ndjson_when_an_agent_captures_output_in_cursor() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("status")
                    .env("CURSOR_TRACE_ID", "abc")
                    .env_remove("PROTO_REPORTER");
            });

            assert!(assert.stdout().contains(NDJSON_NOTICE));
        }

        // Cursor's integrated terminal sets `CURSOR_TRACE_ID` for every command
        #[cfg(unix)]
        #[test]
        fn defaults_to_text_for_a_person_in_cursors_terminal() {
            let sandbox = create_empty_proto_sandbox();

            let output = run_in_terminal(&sandbox, &[("CURSOR_TRACE_ID", "abc")]);

            assert!(output.contains("No tools have been configured"), "{output}");
            assert!(!output.contains(NDJSON_NOTICE), "{output}");
            assert!(!output.contains(r#"{"type":"#), "{output}");
        }

        #[cfg(unix)]
        #[test]
        fn defaults_to_ndjson_for_cursors_agent_in_a_terminal() {
            let sandbox = create_empty_proto_sandbox();

            let output = run_in_terminal(
                &sandbox,
                &[("CURSOR_TRACE_ID", "abc"), ("CURSOR_AGENT", "1")],
            );

            assert!(output.contains(NDJSON_NOTICE), "{output}");
        }

        // Agents in Cursor's terminal inherit `CURSOR_TRACE_ID`
        #[cfg(unix)]
        #[test]
        fn defaults_to_ndjson_for_other_agents_in_cursors_terminal() {
            let sandbox = create_empty_proto_sandbox();

            let output =
                run_in_terminal(&sandbox, &[("CURSOR_TRACE_ID", "abc"), ("CLAUDECODE", "1")]);

            assert!(output.contains(NDJSON_NOTICE), "{output}");
        }
    }

    mod log_level {
        use super::*;

        // Logged when loading a built-in plugin in debug builds, which
        // makes it the only `info` log that all of these commands reach
        const INFO_LOG: &str = "Using a locally built WASM file";

        const TOOL_COMMANDS: &[&[&str]] = &[
            &["run", "protostar"],
            &["exec", "protostar", "--", "echo", "hello"],
            &["bin", "protostar"],
        ];

        fn get_stderr(args: &[&str], level: Option<&str>) -> String {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", "protostar = \"1.0.0\"\n");

            sandbox
                .run_bin(|cmd| {
                    cmd.args(args);

                    match level {
                        Some(level) => cmd.env("PROTO_LOG", level),
                        None => cmd.env_remove("PROTO_LOG"),
                    };
                })
                .stderr()
        }

        #[test]
        fn tool_commands_only_log_warnings_by_default() {
            for args in TOOL_COMMANDS {
                let stderr = get_stderr(args, None);

                assert!(!stderr.contains(INFO_LOG), "{args:?}: {stderr}");
            }
        }

        #[test]
        fn tool_commands_use_an_explicit_level() {
            for args in TOOL_COMMANDS {
                let stderr = get_stderr(args, Some("info"));

                assert!(stderr.contains(INFO_LOG), "{args:?}: {stderr}");
            }
        }

        #[test]
        fn log_arg_takes_precedence_over_env_var() {
            let stderr = get_stderr(&["run", "protostar", "--log", "info"], Some("warn"));

            assert!(stderr.contains(INFO_LOG), "{stderr}");
        }

        #[test]
        fn other_commands_log_info_by_default() {
            let stderr = get_stderr(&["versions", "protostar"], None);

            assert!(stderr.contains(INFO_LOG), "{stderr}");
        }

        #[test]
        fn other_commands_use_an_explicit_level() {
            let stderr = get_stderr(&["versions", "protostar"], Some("warn"));

            assert!(!stderr.contains(INFO_LOG), "{stderr}");
        }
    }
}

#[cfg(unix)]
mod version_check {
    use super::*;
    use proto_core::now;
    use starbase_sandbox::assert_cmd::Command;
    use std::fs;
    use std::net::TcpListener;
    use std::os::unix::fs::PermissionsExt;

    // The check is skipped in tests (by `PROTO_TEST`, and the testing
    // environment of `PROTO_SANDBOX`), so those are removed, and requests
    // are routed through a proxy that refuses connections
    fn enable_version_check(sandbox: &ProtoSandbox, cmd: &mut Command) {
        let home = sandbox.path().join(".home");

        fs::create_dir_all(&home).unwrap();

        cmd.args(["debug", "env"])
            .env_remove("PROTO_TEST")
            .env_remove("PROTO_SANDBOX")
            .env_remove("PROTO_VERSION_CHECK")
            .env("HOME", home)
            .env("PROTO_OFFLINE", "false")
            .env("HTTP_PROXY", "http://127.0.0.1:1")
            .env("HTTPS_PROXY", "http://127.0.0.1:1")
            .env_remove("NO_PROXY")
            .env_remove("no_proxy");
    }

    #[test]
    fn saves_the_time_of_the_check() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                enable_version_check(&sandbox, cmd);
            })
            .success();

        assert!(
            sandbox
                .path()
                .join(".proto/temp/.last-version-check")
                .exists()
        );
    }

    // Detect being offline with only the provided host, instead of the default hosts
    fn set_offline_host(cmd: &mut Command, listener: &TcpListener) {
        cmd.env_remove("PROTO_OFFLINE")
            .env("PROTO_OFFLINE_OVERRIDE_HOSTS", "true")
            .env(
                "PROTO_OFFLINE_HOSTS",
                listener.local_addr().unwrap().to_string(),
            );
    }

    fn was_connected_to(listener: &TcpListener) -> bool {
        listener.set_nonblocking(true).unwrap();
        listener.accept().is_ok()
    }

    #[test]
    fn detects_offline_when_a_check_is_due() {
        let sandbox = create_empty_proto_sandbox();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let cache_file = sandbox.path().join(".proto/temp/.last-version-check");

        // Over 12 hours ago
        sandbox.create_file(".proto/temp/.last-version-check", "1");

        sandbox
            .run_bin(|cmd| {
                enable_version_check(&sandbox, cmd);
                set_offline_host(cmd, &listener);
            })
            .success();

        assert!(was_connected_to(&listener));
        assert_ne!(fs::read_to_string(cache_file).unwrap(), "1");
    }

    #[test]
    fn doesnt_detect_offline_when_a_check_isnt_due() {
        let sandbox = create_empty_proto_sandbox();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let cache_file = sandbox.path().join(".proto/temp/.last-version-check");
        let last_check = now().to_string();

        sandbox.create_file(".proto/temp/.last-version-check", &last_check);

        sandbox
            .run_bin(|cmd| {
                enable_version_check(&sandbox, cmd);
                set_offline_host(cmd, &listener);
            })
            .success();

        assert!(!was_connected_to(&listener));
        assert_eq!(fs::read_to_string(cache_file).unwrap(), last_check);
    }

    #[test]
    fn doesnt_save_the_time_of_the_check_when_offline() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                enable_version_check(&sandbox, cmd);
                cmd.env("PROTO_OFFLINE", "true");
            })
            .success();

        assert!(
            !sandbox
                .path()
                .join(".proto/temp/.last-version-check")
                .exists()
        );
    }

    #[test]
    fn doesnt_fail_when_the_time_of_the_check_cant_be_saved() {
        let sandbox = create_empty_proto_sandbox();
        let temp_dir = sandbox.path().join(".proto/temp");

        fs::create_dir_all(&temp_dir).unwrap();
        fs::set_permissions(&temp_dir, fs::Permissions::from_mode(0o555)).unwrap();

        let assert = sandbox.run_bin(|cmd| {
            enable_version_check(&sandbox, cmd);
        });

        fs::set_permissions(&temp_dir, fs::Permissions::from_mode(0o755)).unwrap();

        assert.success();
        assert!(!temp_dir.join(".last-version-check").exists());
    }
}

mod mcp {
    use proto_core::test_utils::*;
    use proto_core::{ProtoLock, ToolManifest};
    use serde_json::{Value, json};
    use starbase_sandbox::Sandbox;
    use std::fs;
    use system_env::{SystemArch, SystemOS};

    // Initialize the server, then call the tool
    fn tool_call_input(name: &str, arguments: Value) -> String {
        [
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": {},
                    "clientInfo": { "name": "test", "version": "0.0.0" }
                }
            }),
            json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "tools/call",
                "params": { "name": name, "arguments": arguments }
            }),
        ]
        .iter()
        .map(|request| format!("{request}\n"))
        .collect()
    }

    // Stdout is the JSON-RPC channel, so anything else corrupts it
    fn assert_stdout_is_jsonrpc(stdout: &str) {
        for line in stdout.lines().filter(|line| !line.trim().is_empty()) {
            let record: Value = serde_json::from_str(line).unwrap_or_else(|error| {
                panic!("stdout line is not valid JSON-RPC: {line}: {error}")
            });

            assert_eq!(
                record.get("jsonrpc").and_then(|value| value.as_str()),
                Some("2.0"),
                "stdout line is not a JSON-RPC record: {line}",
            );
        }
    }

    // Return the result of the call, whether or not the tool errored
    fn call_tool_result(
        sandbox: &Sandbox,
        dir: &str,
        name: &str,
        arguments: Value,
        env: &[(&str, &str)],
    ) -> Value {
        let input = tool_call_input(name, arguments);

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("mcp")
                .current_dir(sandbox.path().join(dir))
                .write_stdin(input);

            for (key, value) in env {
                cmd.env(key, value);
            }
        });
        let stdout = assert.stdout();

        assert_stdout_is_jsonrpc(&stdout);

        let response = stdout
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .find(|record| record.get("id") == Some(&json!(2)))
            .unwrap_or_else(|| panic!("missing tools/call response in stdout: {stdout}"));

        assert.success();

        response
            .get("result")
            .unwrap_or_else(|| panic!("tools/call failed: {response}"))
            .to_owned()
    }

    fn call_tool(sandbox: &Sandbox, name: &str, arguments: Value) -> Value {
        let result = call_tool_result(sandbox, "", name, arguments, &[]);

        assert_ne!(
            result.get("isError"),
            Some(&json!(true)),
            "tool returned an error: {result}"
        );

        result["structuredContent"].clone()
    }

    // Return the message of the error that the tool returned
    fn call_tool_error(
        sandbox: &Sandbox,
        name: &str,
        arguments: Value,
        env: &[(&str, &str)],
    ) -> String {
        let result = call_tool_result(sandbox, "", name, arguments, env);

        assert_eq!(
            result.get("isError"),
            Some(&json!(true)),
            "tool did not return an error: {result}"
        );

        result["content"][0]["text"].as_str().unwrap().to_owned()
    }

    // A tool that isn't built in, so its pin is a security-sensitive setting
    fn mocked_plugin_config() -> String {
        let locator = proto_core::warpgate::find_debug_locator("proto_mocked_tool").unwrap();

        format!("[plugins.tools]\nmytool = '{locator}'\n")
    }

    fn load_manifest(sandbox: &Sandbox) -> ToolManifest {
        ToolManifest::load(sandbox.path().join(".proto/tools/protostar/manifest.json")).unwrap()
    }

    #[test]
    fn stdout_only_carries_jsonrpc_in_agent_environments() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("mcp")
                .env("CODEX_CI", "1")
                .env_remove("PROTO_REPORTER")
                .write_stdin(
                    r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"test","version":"0.0.0"}}}"#
                        .to_owned()
                        + "\n",
                );
        });
        let stdout = assert.stdout();

        assert!(stdout.contains("\"jsonrpc\":\"2.0\""));
        assert_stdout_is_jsonrpc(&stdout);

        assert.success();
    }

    mod install_tool {
        use super::*;

        const REFUSAL: &str = "a trusted config hasn't configured it";

        #[test]
        fn refuses_proto() {
            let sandbox = create_empty_proto_sandbox();

            let error = call_tool_error(
                &sandbox,
                "install_tool",
                json!({ "tool": "proto", "spec": "0.40.0" }),
                &[],
            );

            assert!(
                error.contains("proto can't be installed through MCP"),
                "{error}"
            );
            assert!(!sandbox.path().join(".proto/tools/proto").exists());
        }

        #[test]
        fn refuses_tools_that_arent_configured() {
            let sandbox = create_empty_proto_sandbox();

            for tool in ["npm:typescript", "asdf:act", "communitytool"] {
                let error = call_tool_error(&sandbox, "install_tool", json!({ "tool": tool }), &[]);

                assert!(error.contains(REFUSAL), "{tool}: {error}");
            }
        }

        #[test]
        fn refuses_tools_configured_by_an_untrusted_config() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                format!(
                    "\"npm:typescript\" = \"5.0.0\"\n\n{}",
                    mocked_plugin_config()
                ),
            );

            for tool in ["npm:typescript", "mytool"] {
                let error = call_tool_error(
                    &sandbox,
                    "install_tool",
                    json!({ "tool": tool }),
                    &[("PROTO_TRUSTED_PATHS", "")],
                );

                assert!(error.contains(REFUSAL), "{tool}: {error}");
            }
        }

        #[test]
        fn installs_tools_configured_by_a_trusted_config() {
            let locator = proto_core::warpgate::find_debug_locator("proto_mocked_tool").unwrap();

            for config in [
                mocked_plugin_config(),
                format!("[tools.mytool]\nplugin = '{locator}'\n"),
                format!("mytool = \"1.0.0\"\n\n{}", mocked_plugin_config()),
            ] {
                let sandbox = create_empty_proto_sandbox();
                sandbox.create_file(".prototools", &config);

                let result = call_tool(
                    &sandbox,
                    "install_tool",
                    json!({ "tool": "mytool", "spec": "1.0.0" }),
                );

                assert_eq!(
                    result,
                    json!({ "installed": true, "spec": "1.0.0" }),
                    "{config}"
                );
            }
        }

        // A client may act on untrusted input
        #[test]
        fn does_not_trust_the_config_it_pins_to() {
            let sandbox = create_empty_proto_sandbox();
            let untrusted = [("PROTO_TRUSTED_PATHS", "")];

            // The parent config is trusted as a file, which doesn't trust `repo`
            sandbox.create_file(".prototools", mocked_plugin_config());
            sandbox.create_file("repo/.prototools", "node = \"20\"\n");
            sandbox
                .run_bin(|cmd| {
                    cmd.arg("trust").arg(".prototools").envs(untrusted);
                })
                .success();

            let result = call_tool_result(
                &sandbox,
                "repo",
                "install_tool",
                json!({ "tool": "mytool", "spec": "1.0.0", "pin": true }),
                &untrusted,
            );

            assert_eq!(
                result["structuredContent"]["installed"],
                json!(true),
                "{result}"
            );

            let path = sandbox.path().join("repo/.prototools");
            let config = fs::read_to_string(&path).unwrap();

            assert!(config.contains("mytool = \"1.0.0\""), "{config}");

            // Like a later `git pull` that adds settings to the config
            fs::write(&path, format!("{config}\n[env]\nKEY = \"value\"\n")).unwrap();

            let assert = sandbox.run_bin(|cmd| {
                cmd.args(["activate", "nu", "--reporter", "json"])
                    .current_dir(sandbox.path().join("repo"))
                    .envs(untrusted);
            });
            let output: Value = serde_json::from_str(&assert.stdout()).unwrap();

            assert!(output["env"].get("KEY").is_none(), "{output}");
            assert!(
                output["env"].get("_PROTO_ACTIVATED_UNTRUSTED").is_some(),
                "{output}"
            );
        }

        #[test]
        fn keeps_streamed_command_output_out_of_stdout() {
            let locator = proto_core::warpgate::find_debug_locator("proto_mocked_tool").unwrap();
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                format!("[plugins.tools]\nprotostream = '{locator}'\n"),
            );

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("mcp").write_stdin(tool_call_input(
                    "install_tool",
                    json!({ "tool": "protostream", "spec": "1.0.0" }),
                ));
            });
            let stdout = assert.stdout();

            assert_stdout_is_jsonrpc(&stdout);
            assert!(stdout.contains(r#"\"installed\":true"#), "{stdout}");

            // The output of the streamed `git --version` is still shown
            assert!(assert.stderr().contains("git version"));

            assert.success();
        }

        #[test]
        fn errors_when_lockfile_is_immutable_and_record_is_missing() {
            let sandbox = create_proto_sandbox("lockfile");

            let error = call_tool_error(
                &sandbox,
                "install_tool",
                json!({ "tool": "protostar", "spec": "5.0.0" }),
                &[("PROTO_IMMUTABLE_LOCKFILE", "true")],
            );

            assert!(error.contains("Lockfile is immutable"), "{error}");
            assert!(!sandbox.path().join(".proto/tools/protostar/5.0.0").exists());
        }

        #[test]
        fn refuses_to_pin_when_lockfile_is_immutable() {
            let sandbox = create_proto_sandbox("lockfile");

            let error = call_tool_error(
                &sandbox,
                "install_tool",
                json!({ "tool": "protostar", "spec": "5.0.0", "pin": true }),
                &[("PROTO_IMMUTABLE_LOCKFILE", "true")],
            );

            assert!(error.contains("can't be pinned"), "{error}");
        }
    }

    mod uninstall_tool {
        use super::*;

        #[test]
        fn removes_version_from_manifest() {
            let sandbox = create_empty_proto_sandbox();

            for version in ["1.0.0", "2.0.0"] {
                sandbox
                    .run_bin(|cmd| {
                        cmd.arg("install").arg("protostar").arg(version);
                    })
                    .success();
            }

            let result = call_tool(
                &sandbox,
                "uninstall_tool",
                json!({ "tool": "protostar", "spec": "1.0.0" }),
            );

            assert_eq!(result, json!({ "uninstalled": true, "spec": "1.0.0" }));
            assert!(!sandbox.path().join(".proto/tools/protostar/1.0.0").exists());

            let manifest = load_manifest(&sandbox);

            assert_eq!(
                manifest
                    .installed_versions
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>(),
                ["2.0.0"]
            );
            assert_eq!(
                manifest
                    .versions
                    .keys()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>(),
                ["2.0.0"]
            );
        }

        #[test]
        fn removes_bins_and_shims_for_last_version() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .success();

            let bin = sandbox.path().join(".proto/bin").join(if cfg!(windows) {
                "protostar.exe"
            } else {
                "protostar"
            });
            let shim = sandbox.path().join(".proto/shims").join(if cfg!(windows) {
                "protostar.exe"
            } else {
                "protostar"
            });

            assert!(bin.symlink_metadata().is_ok());
            assert!(shim.exists());

            call_tool(
                &sandbox,
                "uninstall_tool",
                json!({ "tool": "protostar", "spec": "1.0.0" }),
            );

            assert!(bin.symlink_metadata().is_err());
            assert!(!shim.exists());
            assert!(load_manifest(&sandbox).installed_versions.is_empty());
        }

        #[test]
        fn removes_version_from_lockfile() {
            let sandbox = create_proto_sandbox("lockfile-uninstall");
            let lockfile_path = sandbox.path().join(".protolock");

            fs::write(
                &lockfile_path,
                fs::read_to_string(&lockfile_path)
                    .unwrap()
                    .replace("{os}", &SystemOS::default().to_string())
                    .replace("{arch}", &SystemArch::default().to_string()),
            )
            .unwrap();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("5.10.0");
                })
                .success();

            call_tool(
                &sandbox,
                "uninstall_tool",
                json!({ "tool": "protostar", "spec": "5.10.0" }),
            );

            let lockfile = ProtoLock::load(&lockfile_path).unwrap();
            let versions = lockfile
                .tools
                .get("protostar")
                .unwrap()
                .iter()
                .map(|record| record.version.as_ref().unwrap().to_string())
                .collect::<Vec<_>>();

            assert_eq!(versions, ["4.5.15"]);
        }

        #[test]
        fn returns_false_if_being_installed() {
            use starbase_utils::{fs as sfs, hash};

            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar").arg("1.0.0");
                })
                .success();

            // A reinstall (`--force`) holds a lock on the version's temp directory
            let _lock = sfs::lock_directory(
                sandbox
                    .path()
                    .join(".proto/temp/protostar")
                    .join(hash::base64::from_bytes("1.0.0")),
            )
            .unwrap();

            let result = call_tool(
                &sandbox,
                "uninstall_tool",
                json!({ "tool": "protostar", "spec": "1.0.0" }),
            );

            assert_eq!(result, json!({ "uninstalled": false, "spec": "1.0.0" }));
            assert!(sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
            assert_eq!(load_manifest(&sandbox).installed_versions.len(), 1);
        }

        #[test]
        fn returns_false_if_not_installed() {
            let sandbox = create_empty_proto_sandbox();

            let result = call_tool(
                &sandbox,
                "uninstall_tool",
                json!({ "tool": "protostar", "spec": "1.0.0" }),
            );

            assert_eq!(result, json!({ "uninstalled": false, "spec": "1.0.0" }));
        }
    }
}

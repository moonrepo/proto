mod mcp {
    use proto_core::test_utils::*;
    use proto_core::{ProtoLock, ToolManifest};
    use serde_json::{Value, json};
    use starbase_sandbox::Sandbox;
    use std::fs;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::process::{Child, ChildStdin, Command, Stdio};
    use std::sync::mpsc::{self, Receiver};
    use std::thread::{self, JoinHandle};
    use std::time::Duration;
    use system_env::{SystemArch, SystemOS};

    struct McpOutput {
        stderr: String,
    }

    const PROTOCOL_VERSION: &str = "2026-07-28";

    // The newest version that's negotiated with `initialize`
    const LEGACY_PROTOCOL_VERSION: &str = "2025-11-25";

    // A server that's kept running across requests, which are sent one at a
    // time. Stdin is only closed once their responses have arrived, as the
    // server only briefly waits for pending responses once stdin is closed.
    //
    // Requests use the stateless lifecycle of the current protocol version:
    // the server is discovered, and every request declares its version
    // (instead of negotiating it once with `initialize`, like legacy clients).
    struct McpServer {
        child: Child,
        // The result of `server/discover`, or of `initialize`
        handshake: Value,
        legacy: bool,
        next_id: u64,
        stderr: Option<JoinHandle<String>>,
        stdin: Option<ChildStdin>,
        stdout: Receiver<String>,
        timeout: Duration,
    }

    impl McpServer {
        fn start(sandbox: &Sandbox, dir: &str, env: &[(&str, &str)]) -> Self {
            Self::start_with(sandbox, dir, |cmd| {
                cmd.envs(env.iter().copied());
            })
        }

        fn start_with(sandbox: &Sandbox, dir: &str, handler: impl FnOnce(&mut Command)) -> Self {
            Self::spawn(sandbox, dir, handler, false)
        }

        fn start_legacy(sandbox: &Sandbox, dir: &str) -> Self {
            Self::spawn(sandbox, dir, |_| {}, true)
        }

        fn spawn(
            sandbox: &Sandbox,
            dir: &str,
            handler: impl FnOnce(&mut Command),
            legacy: bool,
        ) -> Self {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_proto"));
            cmd.arg("mcp")
                .current_dir(sandbox.path().join(dir))
                .env("STARBASE_LOG", "trace")
                .env("STARBASE_TEST", "true")
                .envs(&sandbox.settings.env)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped());

            handler(&mut cmd);

            let mut child = cmd.spawn().unwrap();
            let stdin = child.stdin.take();
            let stdout = child.stdout.take().unwrap();
            let mut stderr = child.stderr.take().unwrap();
            let (sender, receiver) = mpsc::channel();

            thread::spawn(move || {
                for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                    if sender.send(line).is_err() {
                        break;
                    }
                }
            });

            let stderr = thread::spawn(move || {
                let mut output = String::new();
                let _ = stderr.read_to_string(&mut output);
                output
            });

            let mut server = Self {
                child,
                handshake: Value::Null,
                legacy,
                next_id: 1,
                stderr: Some(stderr),
                stdin,
                stdout: receiver,
                timeout: Duration::from_secs(sandbox.settings.timeout),
            };

            if legacy {
                server.handshake = server.result(
                    "initialize",
                    json!({
                        "protocolVersion": LEGACY_PROTOCOL_VERSION,
                        "capabilities": {},
                        "clientInfo": { "name": "test", "version": "0.0.0" }
                    }),
                );
                server.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
            } else {
                server.handshake = server.result("server/discover", json!({}));
            }

            server
        }

        fn send(&mut self, message: Value) {
            let stdin = self.stdin.as_mut().unwrap();

            writeln!(stdin, "{message}").unwrap();
            stdin.flush().unwrap();
        }

        // Return the response to the request
        fn request(&mut self, method: &str, mut params: Value) -> Value {
            let id = self.next_id;
            self.next_id += 1;

            if !self.legacy {
                params.as_object_mut().unwrap().insert(
                    "_meta".into(),
                    json!({
                        "io.modelcontextprotocol/protocolVersion": PROTOCOL_VERSION,
                        "io.modelcontextprotocol/clientCapabilities": {},
                    }),
                );
            }

            self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));

            loop {
                let line = match self.stdout.recv_timeout(self.timeout) {
                    Ok(line) => line,
                    Err(error) => {
                        let _ = self.child.kill();
                        let stderr = self.stderr.take().unwrap().join().unwrap();

                        panic!("missing {method} response ({error}), stderr:\n{stderr}");
                    }
                };
                let record = parse_jsonrpc_line(&line);

                if record.get("id") == Some(&json!(id)) {
                    return record;
                }
            }
        }

        // Return the result of the request, which must succeed
        fn result(&mut self, method: &str, params: Value) -> Value {
            let response = self.request(method, params);

            response
                .get("result")
                .unwrap_or_else(|| panic!("{method} failed: {response}"))
                .to_owned()
        }

        // Return the result of the call, whether or not the tool errored
        fn call_tool(&mut self, name: &str, arguments: Value) -> Value {
            self.result(
                "tools/call",
                json!({ "name": name, "arguments": arguments }),
            )
        }

        // Return the parsed contents of the resource
        fn read_resource(&mut self, uri: &str) -> Value {
            let result = self.result("resources/read", json!({ "uri": uri }));

            serde_json::from_str(result["contents"][0]["text"].as_str().unwrap()).unwrap()
        }

        // Close stdin, and wait for the server to exit
        fn finish(mut self) -> McpOutput {
            drop(self.stdin.take());

            // Until stdout is closed
            while let Ok(line) = self.stdout.recv_timeout(self.timeout) {
                parse_jsonrpc_line(&line);
            }

            let status = self.child.wait().unwrap();
            let stderr = self.stderr.take().unwrap().join().unwrap();

            assert!(
                status.success(),
                "server failed with {status}, stderr:\n{stderr}"
            );

            McpOutput { stderr }
        }
    }

    impl Drop for McpServer {
        // When a test fails before finishing
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    // Stdout is the JSON-RPC channel, so anything else corrupts it
    fn parse_jsonrpc_line(line: &str) -> Value {
        let record: Value = serde_json::from_str(line)
            .unwrap_or_else(|error| panic!("stdout line is not valid JSON-RPC: {line}: {error}"));

        assert_eq!(
            record.get("jsonrpc").and_then(|value| value.as_str()),
            Some("2.0"),
            "stdout line is not a JSON-RPC record: {line}",
        );

        record
    }

    // Return the result of the request
    fn send_request(
        sandbox: &Sandbox,
        dir: &str,
        method: &str,
        params: Value,
        env: &[(&str, &str)],
    ) -> Value {
        let mut server = McpServer::start(sandbox, dir, env);
        let result = server.result(method, params);

        server.finish();
        result
    }

    // Return the result of the call, whether or not the tool errored
    fn call_tool_result(
        sandbox: &Sandbox,
        dir: &str,
        name: &str,
        arguments: Value,
        env: &[(&str, &str)],
    ) -> Value {
        send_request(
            sandbox,
            dir,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
            env,
        )
    }

    // Return the parsed contents of the resource
    fn read_resource(sandbox: &Sandbox, uri: &str, env: &[(&str, &str)]) -> Value {
        let result = send_request(sandbox, "", "resources/read", json!({ "uri": uri }), env);

        serde_json::from_str(result["contents"][0]["text"].as_str().unwrap()).unwrap()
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

        // Every line of stdout is checked
        let server = McpServer::start_with(&sandbox, "", |cmd| {
            cmd.env("CODEX_CI", "1").env_remove("PROTO_REPORTER");
        });

        server.finish();
    }

    // Configs and `.env` files can hold credentials, which a client
    // (that may act on untrusted input) must not receive
    mod secrets {
        use super::*;

        const PROCESS_ENV: &[(&str, &str)] = &[("FAKE_SECRET", "fake-process-secret")];

        #[test]
        fn env_resource_returns_names_only() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".env", "API_TOKEN=fake-dotenv-token\n");
            sandbox.create_file(
                ".prototools",
                "[env]\nfile = \".env\"\nFROM_PROCESS = \"${FAKE_SECRET}\"\nREMOVED = false\n",
            );

            let resource = read_resource(&sandbox, "proto://env", PROCESS_ENV);

            assert_eq!(resource["envVars"], json!(["API_TOKEN", "FROM_PROCESS"]));
            assert!(!resource.to_string().contains("fake-"), "{resource}");
        }

        #[test]
        fn config_redacts_credentials() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[env]
API_TOKEN = "fake-token"
NODE_ENV = "production"

[settings.http]
proxies = ["http://user:fake-pass@proxy.local:8080"]
"#,
            );

            let resource = read_resource(&sandbox, "proto://config", PROCESS_ENV);
            let tool = call_tool(&sandbox, "get_config", json!({}));

            for config in [&resource["config"], &tool] {
                assert_eq!(config["env"]["API_TOKEN"], json!("<redacted>"));
                assert_eq!(config["env"]["NODE_ENV"], json!("production"));
                assert_eq!(
                    config["settings"]["http"]["proxies"],
                    json!(["http://<redacted>@proxy.local:8080"])
                );
                assert!(!config.to_string().contains("fake-"), "{config}");
            }
        }
    }

    mod protocol {
        use super::*;

        fn assert_server_info(info: &Value) {
            assert_eq!(info["name"], json!("proto"), "{info}");
            assert_eq!(info["version"], json!(env!("CARGO_PKG_VERSION")), "{info}");
        }

        #[test]
        fn supports_the_current_version() {
            let sandbox = create_empty_proto_sandbox();
            let mut server = McpServer::start(&sandbox, "", &[]);
            let discovered = server.handshake.clone();

            assert!(
                discovered["supportedVersions"]
                    .as_array()
                    .unwrap()
                    .contains(&json!(PROTOCOL_VERSION)),
                "{discovered}"
            );
            assert!(discovered["capabilities"].get("tools").is_some());
            assert!(discovered["capabilities"].get("resources").is_some());
            assert_server_info(&discovered["_meta"]["io.modelcontextprotocol/serverInfo"]);

            let result = server.call_tool("get_config", json!({}));

            assert_eq!(result["resultType"], json!("complete"), "{result}");

            let response = server.request("resources/read", json!({ "uri": "proto://nope" }));

            assert_eq!(response["error"]["code"], json!(-32602), "{response}");

            server.finish();
        }

        // Clients discover the server first, and may disconnect
        // without another request, like when listing servers
        #[test]
        fn exits_successfully_after_only_discovery() {
            let sandbox = create_empty_proto_sandbox();
            let server = McpServer::start(&sandbox, "", &[]);

            server.finish();
        }

        #[test]
        fn supports_legacy_clients() {
            let sandbox = create_empty_proto_sandbox();
            let mut server = McpServer::start_legacy(&sandbox, "");
            let initialized = server.handshake.clone();

            assert_eq!(
                initialized["protocolVersion"],
                json!(LEGACY_PROTOCOL_VERSION),
                "{initialized}"
            );
            assert_server_info(&initialized["serverInfo"]);

            let result = server.call_tool("get_config", json!({}));

            assert!(result.get("resultType").is_none(), "{result}");
            assert_ne!(result.get("isError"), Some(&json!(true)), "{result}");

            let response = server.request("resources/read", json!({ "uri": "proto://nope" }));

            assert_eq!(response["error"]["code"], json!(-32002), "{response}");

            server.finish();
        }

        #[test]
        fn rejects_arguments_for_tools_without_parameters() {
            let sandbox = create_empty_proto_sandbox();
            let mut server = McpServer::start(&sandbox, "", &[]);
            let tools = server.result("tools/list", json!({}));
            let get_config = tools["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|tool| tool["name"] == json!("get_config"))
                .unwrap();

            assert_eq!(
                get_config["inputSchema"],
                json!({ "type": "object", "additionalProperties": false })
            );

            server.finish();
        }
    }

    // Returned as tool errors, not protocol errors, so that the model
    // sees the message and can correct them (SEP-1303)
    #[test]
    fn returns_invalid_arguments_as_tool_errors() {
        let sandbox = create_empty_proto_sandbox();
        let mut server = McpServer::start(&sandbox, "", &[]);

        for (name, arguments, message) in [
            (
                "install_tool",
                json!({ "tool": "" }),
                "Tool identifier/context required.",
            ),
            (
                "install_tool",
                json!({ "tool": "node@@" }),
                "Invalid identifier format for `node@@`",
            ),
            (
                "install_tool",
                json!({ "tool": "node", "spec": "not a version" }),
                "Invalid version or requirement",
            ),
            (
                "uninstall_tool",
                json!({ "tool": "node", "spec": "" }),
                "Tool version/specification required.",
            ),
            (
                "uninstall_tool",
                json!({ "tool": "node", "spec": "^^1" }),
                "Invalid version or requirement",
            ),
            (
                "list_tool_versions",
                json!({ "tool": "node", "filter": ">>1" }),
                "Failed to parse a version requirement",
            ),
        ] {
            let result = server.call_tool(name, arguments);

            assert_eq!(
                result.get("isError"),
                Some(&json!(true)),
                "{name}: {result}"
            );

            let text = result["content"][0]["text"].as_str().unwrap();

            assert!(text.contains(message), "{name}: {text}");
        }

        server.finish();
    }

    mod resources {
        use super::*;

        #[test]
        fn lists_resources_with_metadata() {
            let sandbox = create_empty_proto_sandbox();
            let result = send_request(&sandbox, "", "resources/list", json!({}), &[]);
            let resources = result["resources"].as_array().unwrap();

            assert_eq!(
                resources
                    .iter()
                    .map(|resource| (
                        resource["uri"].as_str().unwrap(),
                        resource["name"].as_str().unwrap()
                    ))
                    .collect::<Vec<_>>(),
                [
                    ("proto://config", "config"),
                    ("proto://env", "env"),
                    ("proto://tools", "tools")
                ]
            );

            for resource in resources {
                assert!(resource["title"].is_string(), "{resource}");
                assert!(resource["description"].is_string(), "{resource}");
                assert_eq!(
                    resource["mimeType"],
                    json!("application/json"),
                    "{resource}"
                );
            }
        }

        #[test]
        fn tools_lists_installed_tools() {
            let sandbox = create_empty_proto_sandbox();
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "protostar", "1.0.0"]);
                })
                .success();

            // Configured, but not installed
            sandbox.create_file(".prototools", "moonstone = \"2.0.0\"\n");

            // Plugins aren't loaded, which may require a download
            let resource = read_resource(&sandbox, "proto://tools", &[("PROTO_OFFLINE", "1")]);
            let tools = resource["tools"].as_object().unwrap();

            assert_eq!(
                tools.keys().collect::<Vec<_>>(),
                ["protostar"],
                "{resource}"
            );
            assert_eq!(tools["protostar"]["installedVersions"], json!(["1.0.0"]));
            assert!(
                tools["protostar"]["toolDir"]
                    .as_str()
                    .unwrap()
                    .ends_with("protostar"),
                "{resource}"
            );
        }
    }

    // Configs may change while the server runs, also by the server itself
    mod reloads_configs {
        use super::*;

        fn get_config(server: &mut McpServer) -> Value {
            server.call_tool("get_config", json!({}))["structuredContent"].clone()
        }

        #[test]
        fn after_they_change() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", "protostar = \"1.0.0\"\n");

            let mut server = McpServer::start(&sandbox, "", &[]);

            assert_eq!(get_config(&mut server)["protostar"], json!("1.0.0"));

            sandbox.create_file(".prototools", "protostar = \"2.0.0\"\n");

            assert_eq!(get_config(&mut server)["protostar"], json!("2.0.0"));
            assert_eq!(
                server.read_resource("proto://config")["config"]["protostar"],
                json!("2.0.0")
            );

            server.finish();
        }

        #[test]
        fn after_pinning() {
            let sandbox = create_empty_proto_sandbox();

            let mut server = McpServer::start(&sandbox, "", &[]);

            assert!(get_config(&mut server).get("protostar").is_none());

            let result = server.call_tool(
                "install_tool",
                json!({ "tool": "protostar", "spec": "1.0.0", "pin": true }),
            );

            assert_eq!(
                result["structuredContent"]["installed"],
                json!(true),
                "{result}"
            );
            assert_eq!(get_config(&mut server)["protostar"], json!("1.0.0"));

            server.finish();
        }

        #[test]
        fn after_untrusting() {
            let sandbox = create_empty_proto_sandbox();
            let untrusted = [("PROTO_TRUSTED_PATHS", "")];
            let set_trust = |command: &str| {
                sandbox
                    .run_bin(|cmd| {
                        cmd.arg(command).arg(sandbox.path()).envs(untrusted);
                    })
                    .success();
            };

            sandbox.create_file(".prototools", "[env]\nGREETING = \"hello\"\n");
            set_trust("trust");

            let mut server = McpServer::start(&sandbox, "", &untrusted);

            assert_eq!(get_config(&mut server)["env"]["GREETING"], json!("hello"));

            set_trust("untrust");

            assert!(get_config(&mut server)["env"].get("GREETING").is_none());

            set_trust("trust");

            assert_eq!(get_config(&mut server)["env"]["GREETING"], json!("hello"));

            server.finish();
        }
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

            // Every line of stdout is checked
            let mut server = McpServer::start(&sandbox, "", &[]);
            let result = server.call_tool(
                "install_tool",
                json!({ "tool": "protostream", "spec": "1.0.0" }),
            );

            assert_eq!(
                result["structuredContent"]["installed"],
                json!(true),
                "{result}"
            );

            // The output of the streamed `git --version` is still shown
            let output = server.finish();

            assert!(output.stderr.contains("git version"), "{}", output.stderr);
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

use proto_core::{
    PluginLocator, PluginType, ProtoEnvironment, ProtoLoaderError, ToolContext, load_schema_config,
    locate_plugin,
};
use starbase_sandbox::{Sandbox, create_empty_sandbox};
use starbase_utils::json::json;

mod load_schema_config {
    use super::*;

    fn get_expected() -> serde_json::Value {
        json!({
          "install": {
            "arch": {
              "x86_64": "x64",
              "aarch64": "arm64"
            },
            "exes": {
              "fooBar": {
                "exe-path": "./file",
                "primary": true,
                "shim-env-vars": {
                  "FOO_BAR": "value"
                }
              }
            }
          },
          "platform": {
            "linux": {
              "archive-prefix": "package",
              "download-file": "linux.tgz"
            }
          },
          "resolve": {
            "aliases": {
              "fooBar": "1.2.3",
              "next1": "4.5.6"
            }
          }
        })
    }

    #[test]
    fn convert_keys_for_json_files() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            "schema.json",
            r#"{
  "install": {
    "arch": {
      "x86_64": "x64",
      "aarch64": "arm64"
    },
    "exes": {
      "fooBar": {
        "exePath": "./file",
        "primary": true,
        "shimEnvVars": {
          "FOO_BAR": "value"
        }
      }
    }
  },
  "platform": {
    "linux": {
      "archivePrefix": "package",
      "downloadFile": "linux.tgz"
    }
  },
  "resolve": {
    "aliases": {
      "fooBar": "1.2.3",
      "next1": "4.5.6"
    }
  }
}"#,
        );

        let value = load_schema_config(&sandbox.path().join("schema.json")).unwrap();

        assert_eq!(value, get_expected());
    }

    #[test]
    fn convert_keys_for_yaml_files() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            "schema.yaml",
            r#"
install:
  arch:
    x86_64: x64
    aarch64: arm64
  exes:
    fooBar:
      exePath: './file'
      primary: true
      shimEnvVars:
        FOO_BAR: value
platform:
  linux:
    archivePrefix: package
    downloadFile: linux.tgz
resolve:
  aliases:
    fooBar: '1.2.3'
    next1: '4.5.6'
"#,
        );

        let value = load_schema_config(&sandbox.path().join("schema.yaml")).unwrap();

        assert_eq!(value, get_expected());
    }

    #[test]
    fn doesnt_convert_keys_for_toml_files() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            "schema.toml",
            r#"
[install]
arch = { "x86_64" = "x64", "aarch64" = "arm64" }

[install.exes.fooBar]
exe-path = "./file"
primary = true
shim-env-vars = { "FOO_BAR" = "value" }

[platform.linux]
archive-prefix = "package"
download-file = "linux.tgz"

[resolve.aliases]
fooBar = "1.2.3"
next1 = "4.5.6"
"#,
        );

        let value = load_schema_config(&sandbox.path().join("schema.toml")).unwrap();

        assert_eq!(value, get_expected());
    }

    // Format 2 keys are snake_case in every file type, so nothing is converted,
    // including maps that format 1 doesn't preserve (env vars, headers)
    fn get_expected_v2(format: serde_json::Value) -> serde_json::Value {
        json!({
          "format": format,
          "install": {
            "download_url": "https://example.com/{download_name}",
            "http_headers": {
              "X-Api-Key": "secret"
            }
          },
          "locate": {
            "exes": {
              "fooBar": {
                "exe_path": "bin/fooBar",
                "primary": true,
                "shim_env_vars": {
                  "FOO_BAR": "value"
                }
              }
            }
          },
          "platform": {
            "linux": {
              "archive_prefix": "package",
              "download_name": "linux.tgz"
            }
          },
          "overrides": [
            {
              "range": ">=2",
              "platform": {
                "linux": {
                  "download_name": "linux-v2.tgz"
                }
              }
            }
          ],
          "source": {
            "aliases": {
              "fooBar": "1.2.3"
            }
          }
        })
    }

    #[test]
    fn doesnt_convert_keys_for_v2_json_files() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            "schema.json",
            r#"{
  "format": "2",
  "install": {
    "download_url": "https://example.com/{download_name}",
    "http_headers": {
      "X-Api-Key": "secret"
    }
  },
  "locate": {
    "exes": {
      "fooBar": {
        "exe_path": "bin/fooBar",
        "primary": true,
        "shim_env_vars": {
          "FOO_BAR": "value"
        }
      }
    }
  },
  "platform": {
    "linux": {
      "archive_prefix": "package",
      "download_name": "linux.tgz"
    }
  },
  "overrides": [
    {
      "range": ">=2",
      "platform": {
        "linux": {
          "download_name": "linux-v2.tgz"
        }
      }
    }
  ],
  "source": {
    "aliases": {
      "fooBar": "1.2.3"
    }
  }
}"#,
        );

        let value = load_schema_config(&sandbox.path().join("schema.json")).unwrap();

        assert_eq!(value, get_expected_v2(json!("2")));
    }

    #[test]
    fn doesnt_convert_keys_for_v2_yaml_files() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            "schema.yaml",
            r#"
format: 2
install:
  download_url: 'https://example.com/{download_name}'
  http_headers:
    X-Api-Key: secret
locate:
  exes:
    fooBar:
      exe_path: 'bin/fooBar'
      primary: true
      shim_env_vars:
        FOO_BAR: value
platform:
  linux:
    archive_prefix: package
    download_name: linux.tgz
overrides:
  - range: '>=2'
    platform:
      linux:
        download_name: linux-v2.tgz
source:
  aliases:
    fooBar: '1.2.3'
"#,
        );

        let value = load_schema_config(&sandbox.path().join("schema.yaml")).unwrap();

        assert_eq!(value, get_expected_v2(json!(2)));
    }
}

mod locate_plugin {
    use super::*;

    // Build a sandbox with a `.prototools` and a ProtoEnvironment whose
    // working_dir is the sandbox, so config lookups read the fixture file.
    fn setup(prototools: &str) -> (Sandbox, ProtoEnvironment) {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", prototools);

        let mut proto = ProtoEnvironment::new_testing(sandbox.path()).unwrap();
        proto.working_dir = sandbox.path().to_path_buf();

        write_community_cache(&proto, "[]");

        (sandbox, proto)
    }

    fn write_community_cache(proto: &ProtoEnvironment, contents: &str) {
        let path = proto
            .store
            .cache_dir
            .join("registry/community-plugins.json");

        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }

    fn write_act_community_cache(proto: &ProtoEnvironment) {
        write_community_cache(
            proto,
            r#"[
  {
    "id": "act",
    "locator": "https://raw.githubusercontent.com/moonrepo/community-plugins/master/tools/act.toml",
    "format": "toml",
    "name": "act",
    "description": "Run your GitHub Actions locally.",
    "author": "moonrepo",
    "bins": ["act"]
  }
]"#,
        );
    }

    fn ctx(value: &str) -> ToolContext {
        ToolContext::parse(value).unwrap()
    }

    // User-defined plugins in `[plugins.tools]` must beat the new
    // registry-fallback branch even when a default registry is configured.
    #[tokio::test]
    async fn user_locator_takes_priority_over_registry() {
        let (_sandbox, proto) = setup(
            r#"
[plugins.tools]
foo = "github://moonrepo/foo"

[[settings.registries]]
registry = "ghcr.io"
namespace = "moonrepo"
default = true
"#,
        );

        let result = locate_plugin(&ctx("foo"), &proto, PluginType::Tool)
            .await
            .unwrap();

        let PluginLocator::GitHub(github) = result else {
            panic!("expected GitHub locator, got {result:?}");
        };

        assert_eq!(github.repo_slug, "moonrepo/foo");
    }

    // Built-in plugins resolve through `builtin_plugins()` before reaching
    // the registry fallback. With no debug WASM available, the synthesized
    // locator is a Registry pointing at the moonrepo namespace.
    #[tokio::test]
    async fn builtin_plugin_resolves_via_builtins() {
        let (_sandbox, proto) = setup("");

        let result = locate_plugin(&ctx("node"), &proto, PluginType::Tool)
            .await
            .unwrap();

        match result {
            // Local debug builds may resolve to a File locator pointing at a
            // pre-built WASM artifact; CI/release builds synthesize a Registry
            // locator. Both indicate the builtin branch fired.
            PluginLocator::Registry(registry) => {
                assert_eq!(registry.image, "node_tool");
            }
            PluginLocator::File(_) => {}
            other => panic!("expected Registry or File locator, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn community_plugin_resolves_via_remote_registry() {
        let (_sandbox, proto) = setup(
            r#"
[[settings.registries]]
registry = "ghcr.io"
namespace = "fallback"
default = true
"#,
        );

        write_act_community_cache(&proto);

        let result = locate_plugin(&ctx("act"), &proto, PluginType::Tool)
            .await
            .unwrap();

        assert_eq!(
            result.to_string(),
            "https://raw.githubusercontent.com/moonrepo/community-plugins/master/tools/act.toml"
        );
    }

    #[tokio::test]
    async fn community_registry_instance_is_reused_across_environment_clones() {
        let (_sandbox, proto) = setup("");
        let cloned_proto = proto.clone();
        write_act_community_cache(&proto);

        let first = locate_plugin(&ctx("act"), &proto, PluginType::Tool)
            .await
            .unwrap();

        write_community_cache(&proto, "[]");

        let second = locate_plugin(&ctx("act"), &cloned_proto, PluginType::Tool)
            .await
            .unwrap();

        assert_eq!(first, second);
    }

    #[tokio::test]
    async fn community_registry_can_be_disabled() {
        let (_sandbox, proto) = setup(
            r#"
[settings]
community-tools = false
"#,
        );
        write_act_community_cache(&proto);

        let error = locate_plugin(&ctx("act"), &proto, PluginType::Tool)
            .await
            .expect_err("disabled community tools should not resolve");

        assert!(matches!(error, ProtoLoaderError::UnknownTool { .. }));
    }

    #[tokio::test]
    async fn community_registry_failure_falls_back_to_default_registry() {
        let (_sandbox, proto) = setup(
            r#"
[[settings.registries]]
registry = "ghcr.io"
namespace = "fallback"
default = true
"#,
        );
        write_community_cache(&proto, "not valid JSON");

        let result = locate_plugin(&ctx("foo"), &proto, PluginType::Tool)
            .await
            .unwrap();

        let PluginLocator::Registry(registry) = result else {
            panic!("expected Registry locator, got {result:?}");
        };

        assert_eq!(registry.registry, Some("ghcr.io".into()));
        assert_eq!(registry.namespace, Some("fallback".into()));
        assert_eq!(registry.image, "foo");
    }

    #[tokio::test]
    async fn user_locator_takes_priority_over_community_plugin() {
        let (_sandbox, proto) = setup(
            r#"
[plugins.tools]
act = "github://example/act-plugin"
"#,
        );

        let result = locate_plugin(&ctx("act"), &proto, PluginType::Tool)
            .await
            .unwrap();

        assert_eq!(result.to_string(), "github://example/act-plugin");
    }

    #[tokio::test]
    async fn community_registry_does_not_resolve_backends() {
        let (_sandbox, proto) = setup("");

        let error = locate_plugin(&ctx("act:example"), &proto, PluginType::Backend)
            .await
            .expect_err("community plugins should only resolve tools");

        assert!(matches!(error, ProtoLoaderError::UnknownTool { .. }));
    }

    // The central new-behavior test: with a `default = true` registry,
    // an unknown id resolves to a Registry locator built from
    // `registry.get_reference(id)` (so the namespace is preserved).
    #[tokio::test]
    async fn unknown_id_with_default_registry_returns_registry_locator() {
        let (_sandbox, proto) = setup(
            r#"
[[settings.registries]]
registry = "ghcr.io"
namespace = "moonrepo"
default = true
"#,
        );

        let result = locate_plugin(&ctx("foo"), &proto, PluginType::Tool)
            .await
            .unwrap();

        let PluginLocator::Registry(registry) = result else {
            panic!("expected Registry locator, got {result:?}");
        };

        assert_eq!(registry.registry, Some("ghcr.io".into()));
        assert_eq!(registry.namespace, Some("moonrepo".into()));
        assert_eq!(registry.image, "foo");
        assert!(registry.tag.is_none());
    }

    // Regression guard for the GHCR migration: the auto-default registry
    // ships with `default: false`, so an unknown id must error rather than
    // silently resolve to ghcr.io.
    #[tokio::test]
    async fn unknown_id_without_default_registry_returns_unknown_tool_error() {
        let (_sandbox, proto) = setup("");

        let err = locate_plugin(&ctx("totally_unknown_xyz"), &proto, PluginType::Tool)
            .await
            .expect_err("expected UnknownTool error");

        match err {
            ProtoLoaderError::UnknownTool { context } => {
                assert_eq!(context, "totally_unknown_xyz");
            }
            other => panic!("expected UnknownTool, got {other:?}"),
        }
    }

    // Multiple registries: only the one marked `default = true` is selected,
    // regardless of order in the list.
    #[tokio::test]
    async fn multiple_registries_only_default_is_selected() {
        let (_sandbox, proto) = setup(
            r#"
[[settings.registries]]
registry = "registry.example.com"
namespace = "first"
default = false

[[settings.registries]]
registry = "ghcr.io"
namespace = "second"
default = true

[[settings.registries]]
registry = "third.example.com"
namespace = "third"
default = false
"#,
        );

        let result = locate_plugin(&ctx("foo"), &proto, PluginType::Tool)
            .await
            .unwrap();

        let PluginLocator::Registry(registry) = result else {
            panic!("expected Registry locator, got {result:?}");
        };

        assert_eq!(registry.registry, Some("ghcr.io".into()));
        assert_eq!(registry.namespace, Some("second".into()));
        assert_eq!(registry.image, "foo");
    }

    // PluginType::Backend resolves the context's backend id against
    // `[plugins.backends]`, not `[plugins.tools]`.
    #[tokio::test]
    async fn backend_type_uses_backends_table() {
        let (_sandbox, proto) = setup(
            r#"
[plugins.backends]
asdf = "github://moonrepo/asdf-backend"

[plugins.tools]
asdf = "github://wrong/wrong"
"#,
        );

        let result = locate_plugin(&ctx("asdf:node"), &proto, PluginType::Backend)
            .await
            .unwrap();

        let PluginLocator::GitHub(github) = result else {
            panic!("expected GitHub locator, got {result:?}");
        };

        assert_eq!(github.repo_slug, "moonrepo/asdf-backend");
    }

    // A default registry with no namespace produces a locator with
    // `namespace == None` and `image == id`.
    #[tokio::test]
    async fn unknown_id_default_registry_no_namespace() {
        let (_sandbox, proto) = setup(
            r#"
[[settings.registries]]
registry = "registry.example.com"
default = true
"#,
        );

        let result = locate_plugin(&ctx("foo"), &proto, PluginType::Tool)
            .await
            .unwrap();

        let PluginLocator::Registry(registry) = result else {
            panic!("expected Registry locator, got {result:?}");
        };

        assert_eq!(registry.registry, Some("registry.example.com".into()));
        assert!(registry.namespace.is_none());
        assert_eq!(registry.image, "foo");
    }
}

mod load_tool_from_locator {
    use super::*;
    use proto_core::{Tool, load_tool_from_locator};
    use proto_pdk_api::{
        ExecCommandInput, ExecCommandOutput, HostEnvironment, LoadToolVersionsInput,
    };
    use system_env::{SystemArch, SystemDetails, SystemLibc, SystemOS, SystemPlatform};

    fn create_proto(sandbox_path: &std::path::Path) -> ProtoEnvironment {
        let mut proto = ProtoEnvironment::new_testing(sandbox_path).unwrap();
        proto.working_dir = sandbox_path.to_path_buf();
        proto
    }

    fn foreign_platform() -> SystemPlatform {
        SystemPlatform::new(SystemOS::Linux, SystemArch::Riscv64).with_libc(SystemLibc::Musl)
    }

    async fn load_tool(proto: ProtoEnvironment) -> Tool {
        load_tool_from_locator(
            ToolContext::parse("api-usage").unwrap(),
            proto,
            warpgate::find_debug_locator("proto_api_usage")
                .expect("Test plugins not available. Run `just build-wasm` to build them!"),
        )
        .await
        .unwrap()
    }

    async fn get_host_environment(tool: &Tool) -> HostEnvironment {
        tool.plugin
            .call_func("testing_host_environment")
            .await
            .unwrap()
    }

    fn assert_platform(env: &HostEnvironment, platform: &SystemPlatform) {
        assert_eq!(env.os, platform.os);
        assert_eq!(env.arch, platform.arch);
        assert_eq!(env.libc, platform.libc);
    }

    // Starts like WASM, so it's cached, but isn't a valid module
    const BROKEN_WASM: &[u8] = b"\0asm\x01\0\0\0 truncated";

    fn list_plugins(proto: &ProtoEnvironment) -> Vec<std::path::PathBuf> {
        std::fs::read_dir(&proto.store.plugins_dir)
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn removes_a_downloaded_plugin_that_cant_be_loaded() {
        let sandbox = create_empty_sandbox();
        let proto = create_proto(sandbox.path());
        let locator = PluginLocator::Data(Box::new(warpgate::DataLocator {
            data: String::new(),
            bytes: Some(BROKEN_WASM.to_vec()),
        }));

        let loaded = proto
            .get_plugin_loader()
            .unwrap()
            .load_plugin(proto_core::Id::raw("broken"), &locator)
            .await
            .unwrap();

        assert!(loaded.exists());

        let result =
            load_tool_from_locator(ToolContext::parse("broken").unwrap(), &proto, &locator).await;

        assert!(result.is_err());
        assert!(!loaded.exists());
        assert!(
            list_plugins(&proto).is_empty(),
            "{:?}",
            list_plugins(&proto)
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn doesnt_remove_a_plugin_file_that_cant_be_loaded() {
        let sandbox = create_empty_sandbox();
        let proto = create_proto(sandbox.path());
        let plugin_path = sandbox.path().join("broken.wasm");

        std::fs::write(&plugin_path, BROKEN_WASM).unwrap();

        let result = load_tool_from_locator(
            ToolContext::parse("broken").unwrap(),
            &proto,
            PluginLocator::File(Box::new(warpgate::FileLocator {
                file: format!("file://{}", plugin_path.display()),
                path: Some(plugin_path.clone()),
            })),
        )
        .await;

        assert!(result.is_err());
        assert!(plugin_path.exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn plugin_receives_host_platform() {
        let sandbox = create_empty_sandbox();
        let proto = create_proto(sandbox.path());
        let tool = load_tool(proto).await;

        let env = get_host_environment(&tool).await;

        assert_platform(&env, &SystemPlatform::from_env());
        assert!(!env.foreign);
        assert_eq!(env.details, Some(SystemDetails::from_env()));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn plugin_receives_targeted_platform() {
        let sandbox = create_empty_sandbox();
        let proto = create_proto(sandbox.path());
        let tool = load_tool(proto.for_platform(foreign_platform())).await;

        let env = get_host_environment(&tool).await;

        assert_platform(&env, &foreign_platform());
        assert!(env.foreign);
        // Details only describe the host machine, not the targeted platform
        assert_eq!(env.details, None);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn plugin_isnt_foreign_when_targeting_host_platform() {
        let sandbox = create_empty_sandbox();
        let proto = create_proto(sandbox.path());
        let tool = load_tool(proto.for_platform(SystemPlatform::from_env())).await;

        let env = get_host_environment(&tool).await;

        assert!(!env.foreign);
        assert_eq!(env.details, Some(SystemDetails::from_env()));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn creates_lock_records_for_targeted_platform() {
        let sandbox = create_empty_sandbox();
        let proto = create_proto(sandbox.path());
        let tool = load_tool(proto.for_platform(foreign_platform())).await;
        let record = tool.create_locked_record();

        assert_eq!(record.os, Some(SystemOS::Linux));
        assert_eq!(record.arch, Some(SystemArch::Riscv64));
        assert_eq!(record.libc, Some(SystemLibc::Musl));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn plugin_can_execute_commands_for_host_platform() {
        let sandbox = create_empty_sandbox();
        let proto = create_proto(sandbox.path());
        let tool = load_tool(proto.for_platform(SystemPlatform::from_env())).await;

        let output: ExecCommandOutput = tool
            .plugin
            .call_func_with(
                "testing_exec_command",
                ExecCommandInput::pipe("git", ["--version"]),
            )
            .await
            .unwrap();

        assert_eq!(output.exit_code, 0);
    }

    // Plugins decide whether to execute commands with `HostEnvironment.foreign`
    #[tokio::test(flavor = "multi_thread")]
    async fn plugin_can_execute_commands_for_foreign_platform() {
        let sandbox = create_empty_sandbox();
        let proto = create_proto(sandbox.path());
        let tool = load_tool(proto.for_platform(foreign_platform())).await;

        let output: ExecCommandOutput = tool
            .plugin
            .call_func_with(
                "testing_exec_command",
                ExecCommandInput::pipe("git", ["--version"]),
            )
            .await
            .unwrap();

        assert_eq!(output.exit_code, 0);
    }

    mod load_tool_versions {
        use super::*;
        use proto_pdk_api::LoadToolVersionsOutput;
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::path::Path;
        use std::process::Command;
        use std::sync::{Arc, Mutex};
        use std::thread;

        fn git(dir: &Path, args: &[&str]) {
            let output = Command::new("git")
                .args([
                    "-c",
                    "user.name=proto",
                    "-c",
                    "user.email=proto@moonrepo.dev",
                ])
                .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
                .args(["-c", "core.fsmonitor=false"])
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap();

            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }

        fn spawn_http_server(body: &'static str) -> String {
            spawn_recording_http_server(body).0
        }

        fn spawn_recording_http_server(body: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            let requests = Arc::new(Mutex::new(vec![]));
            let recorded = Arc::clone(&requests);

            thread::spawn(move || {
                for mut stream in listener.incoming().flatten() {
                    let mut request = [0; 1024];
                    let size = stream.read(&mut request).unwrap_or(0);

                    recorded
                        .lock()
                        .unwrap()
                        .push(String::from_utf8_lossy(&request[..size]).to_lowercase());

                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len(),
                    );
                }
            });

            (format!("http://{addr}/versions.json"), requests)
        }

        async fn load_output(tool: &Tool, input: LoadToolVersionsInput) -> LoadToolVersionsOutput {
            tool.plugin
                .call_func_with("testing_load_tool_versions", input)
                .await
                .unwrap()
        }

        async fn load_versions(tool: &Tool, input: LoadToolVersionsInput) -> Vec<String> {
            load_output(tool, input).await.versions
        }

        fn index_input(url: &str, version_key: Option<&str>) -> LoadToolVersionsInput {
            LoadToolVersionsInput::Index {
                url: url.to_owned(),
                version_key: version_key.map(str::to_owned),
                headers: Default::default(),
                include_body: false,
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn loads_and_filters_git_tags() {
            let sandbox = create_empty_sandbox();
            let repo = sandbox.path().join("repo");

            std::fs::create_dir_all(&repo).unwrap();
            git(&repo, &["init", "--quiet"]);
            git(&repo, &["commit", "--allow-empty", "--quiet", "-m", "init"]);
            git(&repo, &["tag", "v1.0.0"]);
            git(&repo, &["tag", "--annotate", "v1.1.0", "-m", "annotated"]);

            let tool = load_tool(create_proto(sandbox.path())).await;
            let versions = load_versions(
                &tool,
                LoadToolVersionsInput::Git {
                    url: repo.to_string_lossy().into_owned(),
                    tag_pattern: Some("^v1\\.1\\.0$".to_owned()),
                },
            )
            .await;

            assert_eq!(versions, ["v1.1.0"]);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn loads_versions_from_configured_index() {
            let sandbox = create_empty_sandbox();
            let index_url = spawn_http_server(r#"[{"name":"v1.0.0"},{"name":"v1.1.0"}]"#);
            sandbox.create_file(
        ".prototools",
        format!(
          "[tools.api-usage.versions-source]\nindex-url = \"{index_url}\"\nindex-version-key = \"name\""
        ),
      );

            let tool = load_tool(create_proto(sandbox.path())).await;
            let versions = load_versions(
                &tool,
                LoadToolVersionsInput::Git {
                    url: "https://example.com/tool.git".to_owned(),
                    tag_pattern: None,
                },
            )
            .await;

            assert_eq!(versions, ["v1.0.0", "v1.1.0"]);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn loads_versions_from_configured_git() {
            let sandbox = create_empty_sandbox();
            let repo = sandbox.path().join("repo");

            std::fs::create_dir_all(&repo).unwrap();
            git(&repo, &["init", "--quiet"]);
            git(&repo, &["commit", "--allow-empty", "--quiet", "-m", "init"]);
            git(&repo, &["tag", "v3.0.0"]);
            git(&repo, &["tag", "unrelated"]);
            sandbox.create_file(
        ".prototools",
        format!(
          "[tools.api-usage.versions-source]\ngit-url = '{}'\ngit-tag-pattern = \"^v3\\\\.\"",
          repo.display()
        ),
      );

            let tool = load_tool(create_proto(sandbox.path())).await;
            let versions =
                load_versions(&tool, index_input("https://example.com/unused.json", None)).await;

            assert_eq!(versions, ["v3.0.0"]);
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn supports_explicit_and_wildcard_json_paths() {
            let sandbox = create_empty_sandbox();
            let index_url = spawn_http_server(
                r#"[{"name":"v2.4.0","version":"v1.2.3"},{"name":"v2.4.1","version":"v1.2.4"}]"#,
            );
            let tool = load_tool(create_proto(sandbox.path())).await;

            for (version_path, expected) in [
                (".[0].version", vec!["v1.2.3"]),
                ("*.name", vec!["v2.4.0", "v2.4.1"]),
                ("[*].name", vec!["v2.4.0", "v2.4.1"]),
            ] {
                let versions =
                    load_versions(&tool, index_input(&index_url, Some(version_path))).await;

                assert_eq!(versions, expected);
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn selects_object_keys_as_versions() {
            let sandbox = create_empty_sandbox();
            let index_url = spawn_http_server(r#"{"1.0.0":{"date":"2026"},"1.1.0":{}}"#);
            let tool = load_tool(create_proto(sandbox.path())).await;

            for version_path in ["*~", "[*]~", "$.*~"] {
                let versions =
                    load_versions(&tool, index_input(&index_url, Some(version_path))).await;

                assert_eq!(versions, ["1.0.0", "1.1.0"], "{version_path}");
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn sends_headers_and_returns_body_for_the_plugin_url() {
            let sandbox = create_empty_sandbox();
            let body = r#"[{"version":"v1.0.0"}]"#;
            let (index_url, requests) = spawn_recording_http_server(body);
            let tool = load_tool(create_proto(sandbox.path())).await;

            let output = load_output(
                &tool,
                LoadToolVersionsInput::Index {
                    url: index_url,
                    version_key: None,
                    headers: [("Authorization".into(), "Bearer secret".into())]
                        .into_iter()
                        .collect(),
                    include_body: true,
                },
            )
            .await;

            assert_eq!(output.versions, ["v1.0.0"]);
            assert_eq!(output.body.as_deref(), Some(body));
            assert!(requests.lock().unwrap()[0].contains("authorization: bearer secret"));
        }

        // https://github.com/moonrepo/proto/issues/1204
        #[tokio::test(flavor = "multi_thread")]
        async fn expands_env_vars_in_headers() {
            // Unique to this test, so doesn't conflict with other threads
            unsafe { std::env::set_var("PROTO_TEST_VERSIONS_TOKEN", "from-env") };

            let sandbox = create_empty_sandbox();
            let (index_url, requests) = spawn_recording_http_server(r#"[{"version":"v1.0.0"}]"#);
            let tool = load_tool(create_proto(sandbox.path())).await;

            let output = load_output(
                &tool,
                LoadToolVersionsInput::Index {
                    url: index_url,
                    version_key: None,
                    headers: [
                        (
                            "Authorization".into(),
                            "Bearer ${PROTO_TEST_VERSIONS_TOKEN}".into(),
                        ),
                        ("X-Unset".into(), "${PROTO_TEST_VERSIONS_UNSET}".into()),
                    ]
                    .into_iter()
                    .collect(),
                    include_body: false,
                },
            )
            .await;

            assert_eq!(output.versions, ["v1.0.0"]);

            // Requests are recorded in lowercase
            let requests = requests.lock().unwrap();

            assert!(requests[0].contains("authorization: bearer from-env\r\n"));
            assert!(requests[0].contains("x-unset: ${proto_test_versions_unset}\r\n"));
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn doesnt_send_headers_or_return_body_for_a_configured_index() {
            let sandbox = create_empty_sandbox();
            let (index_url, requests) = spawn_recording_http_server(r#"[{"version":"v2.0.0"}]"#);
            sandbox.create_file(
                ".prototools",
                format!("[tools.api-usage.versions-source]\nindex-url = \"{index_url}\""),
            );

            let tool = load_tool(create_proto(sandbox.path())).await;
            let output = load_output(
                &tool,
                LoadToolVersionsInput::Index {
                    url: "https://example.com/unused.json".into(),
                    version_key: None,
                    headers: [("Authorization".into(), "Bearer secret".into())]
                        .into_iter()
                        .collect(),
                    include_body: true,
                },
            )
            .await;

            assert_eq!(output.versions, ["v2.0.0"]);
            assert_eq!(output.body, None);
            assert!(!requests.lock().unwrap()[0].contains("authorization"));
        }
    }

    mod register_backend {
        use super::*;
        use proto_core::{ProtoLoaderError, ProtoToolError};

        fn write_config(sandbox: &Sandbox, source: &str, http_settings: &str) {
            sandbox.create_file(
                ".prototools",
                format!(
                    r#"
[settings.http]
retry-count = 0
{http_settings}

[tools."test:api-usage"]
backend-source = {source}
"#
                ),
            );
        }

        async fn load_backend_tool(sandbox: &Sandbox) -> Result<Tool, ProtoLoaderError> {
            load_tool_from_locator(
                ToolContext::parse("test:api-usage").unwrap(),
                create_proto(sandbox.path()),
                warpgate::find_debug_locator("proto_api_usage")
                    .expect("Test plugins not available. Run `just build-wasm` to build them!"),
            )
            .await
        }

        fn is_insecure_url_error(error: &ProtoLoaderError, expected: &str) -> bool {
            matches!(
                error,
                ProtoLoaderError::Tool(error)
                    if matches!(&**error, ProtoToolError::InsecureBackendUrl { url, .. } if url == expected)
            )
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn errors_for_an_insecure_source_url() {
            for (source, url) in [
                (
                    r#"{ type = "archive", url = "http://example.invalid/backend.tar.gz" }"#,
                    "http://example.invalid/backend.tar.gz",
                ),
                (
                    r#"{ type = "git", url = "http://example.invalid/backend.git" }"#,
                    "http://example.invalid/backend.git",
                ),
            ] {
                let sandbox = create_empty_sandbox();
                write_config(&sandbox, source, "");

                let error = load_backend_tool(&sandbox).await.err().unwrap();

                assert!(is_insecure_url_error(&error, url), "{error}");
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn errors_when_rewritten_to_an_insecure_url() {
            let sandbox = create_empty_sandbox();
            write_config(
                &sandbox,
                r#"{ type = "archive", url = "https://example.invalid/backend.tar.gz" }"#,
                r#"
[settings.url-rewrites]
"^https://example\\.invalid" = "http://mirror.invalid"
"#,
            );

            let error = load_backend_tool(&sandbox).await.err().unwrap();

            assert!(
                is_insecure_url_error(&error, "http://mirror.invalid/backend.tar.gz"),
                "{error}"
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn downloads_from_an_insecure_url_when_allowed() {
            let sandbox = create_empty_sandbox();
            write_config(
                &sandbox,
                r#"{ type = "archive", url = "http://example.invalid/backend.tar.gz" }"#,
                "allow-insecure-urls = true",
            );

            let error = load_backend_tool(&sandbox).await.err().unwrap();

            // The download is attempted, but the host doesn't exist
            assert!(
                !is_insecure_url_error(&error, "http://example.invalid/backend.tar.gz"),
                "{error}"
            );
            assert!(error.to_string().contains("example.invalid"), "{error}");
        }
    }
}

mod load_schema_plugin {
    use super::*;
    use proto_core::load_schema_plugin_with_proto;

    #[tokio::test]
    async fn uses_configured_plugin_over_builtin() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            "[plugins.tools]\ninternal-schema = \"file://./schema.wasm\"\n",
        );
        sandbox.create_file("schema.wasm", "");

        let mut proto = ProtoEnvironment::new_testing(sandbox.path()).unwrap();
        proto.working_dir = sandbox.path().to_path_buf();

        let path = load_schema_plugin_with_proto(&proto).await.unwrap();

        assert!(path.ends_with("schema.wasm"), "{path:?}");
    }
}

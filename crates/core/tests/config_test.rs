use indexmap::IndexMap;
use proto_core::{
    DetectStrategy, EnvVar, PartialEnvVar, PartialProtoSettingsConfig, PinLocation, ProtoConfig,
    ProtoConfigEnvOptions, ProtoFileManager, ToolContext, ToolSpec,
};
use rustc_hash::FxHashMap;
use schematic::RegexSetting;
use starbase_sandbox::create_empty_sandbox;
use starbase_utils::json::JsonValue;
use std::collections::BTreeMap;
use std::env;
use version_spec::UnresolvedVersionSpec;
use warpgate::{FileLocator, GitHubLocator, HttpOptions, Id, PluginLocator, UrlLocator};

mod config {
    use super::*;

    fn assert_reserved_plugin_error(error: proto_core::ProtoConfigError, key: &str) {
        let proto_core::ProtoConfigError::Schematic(error) = error else {
            panic!("{error:?}");
        };

        let schematic::ConfigError::Validator { error, .. } = *error else {
            panic!("{error:?}");
        };

        assert_eq!(error.errors.len(), 1);
        assert_eq!(
            error.errors[0].message,
            "proto is a reserved keyword, cannot configure a plugin for it"
        );
        assert_eq!(
            error.errors[0].path.to_string(),
            format!("{key}.proto.plugin")
        );
    }

    #[test]
    #[should_panic(expected = "node: invalid type: integer `123`, expected a string")]
    fn errors_for_non_version_string() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "node = 123");

        ProtoConfig::load_from(sandbox.path(), false).unwrap();
    }

    #[test]
    #[should_panic(expected = "other: invalid type: map, expected a string")]
    fn errors_for_non_plugins_table() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "[other]\nkey = 123");

        ProtoConfig::load_from(sandbox.path(), false).unwrap();
    }

    #[test]
    #[should_panic(expected = "proto is a reserved keyword, cannot use as a plugin identifier")]
    fn errors_for_reserved_plugin_words() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[plugins.tools]
proto = "file://./file.toml"
"#,
        );

        ProtoConfig::load_from(sandbox.path(), false).unwrap();
    }

    #[test]
    fn errors_for_a_proto_tool_plugin() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[tools.proto]
plugin = "file://./file.toml"
"#,
        );

        let error = ProtoConfig::load_from(sandbox.path(), false).unwrap_err();

        assert_reserved_plugin_error(error, "tools");
    }

    #[test]
    fn errors_for_a_proto_backend_plugin() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[backends.proto]
plugin = "file://./file.toml"
"#,
        );

        let error = ProtoConfig::load_from(sandbox.path(), false).unwrap_err();

        assert_reserved_plugin_error(error, "backends");
    }

    // Only the plugin is reserved, not the tool's other settings
    #[test]
    fn can_configure_the_proto_tool_without_a_plugin() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
proto = "0.60.0"

[tools.proto.aliases]
stable = "0.60.0"

[tools."asdf:proto"]
plugin = "file://./file.toml"
"#,
        );

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();
        let tools = config.tools.unwrap();

        assert!(tools.get("proto").unwrap().plugin.is_none());
        assert!(tools.get("asdf:proto").unwrap().plugin.is_some());
    }

    #[test]
    fn can_set_settings() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[settings]
auto-clean = true
auto-install = true
community-tools = false
pin-latest = "global"
"#,
        );

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(
            config.settings.unwrap(),
            PartialProtoSettingsConfig {
                auto_clean: Some(true),
                auto_install: Some(true),
                community_tools: Some(false),
                pin_latest: Some(PinLocation::Global),
                ..Default::default()
            }
        );
    }

    #[test]
    fn can_set_settings_from_env_vars() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "");

        unsafe {
            env::set_var("PROTO_AUTO_CLEAN", "1");
            env::set_var("PROTO_AUTO_INSTALL", "true");
            env::set_var("PROTO_COMMUNITY_TOOLS", "false");
            env::set_var("PROTO_DETECT_STRATEGY", "prefer-prototools");
            env::set_var("PROTO_PIN_LATEST", "local");
        };

        // Need to use the manager since it runs the finalize process
        let manager = ProtoFileManager::load(sandbox.path(), None, None).unwrap();
        let config = manager.get_merged_config().unwrap();

        assert!(config.settings.auto_clean);
        assert!(config.settings.auto_install);
        assert!(!config.settings.community_tools);
        assert_eq!(
            config.settings.detect_strategy,
            DetectStrategy::PreferPrototools
        );
        assert_eq!(config.settings.pin_latest, Some(PinLocation::Local));

        unsafe {
            env::remove_var("PROTO_AUTO_CLEAN");
            env::remove_var("PROTO_AUTO_INSTALL");
            env::remove_var("PROTO_COMMUNITY_TOOLS");
            env::remove_var("PROTO_DETECT_STRATEGY");
            env::remove_var("PROTO_PIN_LATEST");
        };
    }

    #[test]
    fn can_set_backend_with_id() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", r#""asdf:node" = "20.0.0""#);

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(
            config.versions.unwrap().get("asdf:node").unwrap(),
            &ToolSpec {
                req: UnresolvedVersionSpec::parse("20.0.0").unwrap(),
                ..Default::default()
            }
        );
    }

    #[test]
    fn can_set_env() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[env]
FOO = true
BAR = false
BAZ_QUX = "abc"
"#,
        );

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(config.env.unwrap(), {
            let mut map = IndexMap::new();
            map.insert("FOO".into(), PartialEnvVar::State(true));
            map.insert("BAR".into(), PartialEnvVar::State(false));
            map.insert("BAZ_QUX".into(), PartialEnvVar::Value("abc".into()));
            map
        });
    }

    #[test]
    fn can_set_env_file() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".env", "");
        sandbox.create_file(
            ".prototools",
            r#"
[env]
file = ".env"
KEY = "value"
"#,
        );

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(config.env.unwrap(), {
            let mut map = IndexMap::<String, PartialEnvVar>::default();
            map.insert("KEY".into(), PartialEnvVar::Value("value".into()));
            map
        });
        assert_eq!(
            config
                ._env_files
                .unwrap()
                .into_iter()
                .map(|file| file.path)
                .collect::<Vec<_>>(),
            vec![sandbox.path().join(".env")]
        );
    }

    #[test]
    fn checks_env_files_exist_when_gathered() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".env", "");
        sandbox.create_file(
            ".prototools",
            r#"
[env]
file = ".env.missing"

[tools.node.env]
file = ".env"
"#,
        );

        // Not when loaded, as the config may be untrusted
        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(
            config
                ._env_files
                .unwrap()
                .into_iter()
                .map(|file| file.path)
                .collect::<Vec<_>>(),
            vec![sandbox.path().join(".env.missing")]
        );

        let config = ProtoFileManager::load(sandbox.path(), None, None)
            .unwrap()
            .get_merged_config()
            .unwrap()
            .to_owned();

        assert_eq!(
            config
                .get_env_files(&ProtoConfigEnvOptions {
                    context: Some(&ToolContext::new(Id::raw("node"))),
                    check_process: true,
                    include_shared: true,
                })
                .into_iter()
                .cloned()
                .collect::<Vec<_>>(),
            vec![sandbox.path().join(".env")]
        );
    }

    #[test]
    fn can_set_plugins() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[plugins.tools]
foo = "github://moonrepo/foo"
bar = "https://moonrepo.dev/path/file.wasm"
"#,
        );

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(
            config.plugins.unwrap().tools.unwrap(),
            BTreeMap::from_iter([
                (
                    Id::raw("bar"),
                    PluginLocator::Url(Box::new(UrlLocator {
                        url: "https://moonrepo.dev/path/file.wasm".into()
                    }))
                ),
                (
                    Id::raw("foo"),
                    PluginLocator::GitHub(Box::new(GitHubLocator {
                        repo_slug: "moonrepo/foo".into(),
                        tag: None,
                        project_name: None
                    }))
                ),
            ])
        );
    }

    #[test]
    fn can_set_scoped_plugins() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[plugins.backends]
foo = "github://moonrepo/foo"

[plugins.tools]
bar = "https://moonrepo.dev/path/file.wasm"

[plugins]
baz = "github://moonrepo/baz"
qux = "https://moonrepo.dev/path/file.wasm"
"#,
        );

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(
            config.plugins.as_ref().unwrap().backends.as_ref().unwrap(),
            &BTreeMap::from_iter([(
                Id::raw("foo"),
                PluginLocator::GitHub(Box::new(GitHubLocator {
                    repo_slug: "moonrepo/foo".into(),
                    tag: None,
                    project_name: None
                }))
            )])
        );

        assert_eq!(
            config.plugins.as_ref().unwrap().tools.as_ref().unwrap(),
            &BTreeMap::from_iter([(
                Id::raw("bar"),
                PluginLocator::Url(Box::new(UrlLocator {
                    url: "https://moonrepo.dev/path/file.wasm".into()
                }))
            )])
        );

        assert_eq!(
            config.plugins.as_ref().unwrap().legacy.as_ref().unwrap(),
            &BTreeMap::from_iter([
                (
                    Id::raw("baz"),
                    PluginLocator::GitHub(Box::new(GitHubLocator {
                        repo_slug: "moonrepo/baz".into(),
                        tag: None,
                        project_name: None
                    }))
                ),
                (
                    Id::raw("qux"),
                    PluginLocator::Url(Box::new(UrlLocator {
                        url: "https://moonrepo.dev/path/file.wasm".into()
                    }))
                )
            ])
        );
    }

    #[test]
    fn updates_plugin_files_to_absolute() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[plugins.tools]
foo = "file://../file.wasm"
"#,
        );

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(
            config.plugins.unwrap().tools.unwrap(),
            BTreeMap::from_iter([(
                Id::raw("foo"),
                PluginLocator::File(Box::new(FileLocator {
                    file: "file://../file.wasm".into(),
                    path: Some(sandbox.path().join("../file.wasm"))
                }))
            )])
        );
    }

    #[test]
    fn updates_root_cert_to_absolute() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[settings.http]
root-cert = "../cert.pem"
"#,
        );

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(
            config.settings.unwrap().http.unwrap(),
            HttpOptions {
                root_cert: Some(sandbox.path().join("../cert.pem")),
                ..Default::default()
            }
        );
    }

    #[test]
    fn parses_http_user_agent() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[settings.http]
user-agent = "acme-corp/1.2.3"
"#,
        );

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(
            config.settings.unwrap().http.unwrap(),
            HttpOptions {
                user_agent: Some("acme-corp/1.2.3".into()),
                ..Default::default()
            }
        );
    }

    #[test]
    fn parses_http_allow_insecure_urls() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[settings.http]
allow-insecure-urls = true
"#,
        );

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(
            config.settings.unwrap().http.unwrap(),
            HttpOptions {
                allow_insecure_urls: true,
                ..Default::default()
            }
        );
    }

    #[test]
    fn parses_plugins_table() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
node = "12.0.0"
rust = "stable"

[plugins.tools]
foo = "file://./test.toml"
kebab-case = "file://./camel.toml"
"#,
        );

        let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

        assert_eq!(
            config.versions.unwrap(),
            BTreeMap::from_iter([
                (
                    ToolContext::parse("node").unwrap(),
                    UnresolvedVersionSpec::parse("12.0.0").unwrap().into()
                ),
                (
                    ToolContext::parse("rust").unwrap(),
                    UnresolvedVersionSpec::Alias("stable".into()).into()
                ),
            ])
        );

        assert_eq!(
            config.plugins.unwrap().tools.unwrap(),
            BTreeMap::from_iter([
                (
                    Id::raw("foo"),
                    PluginLocator::File(Box::new(FileLocator {
                        file: "file://./test.toml".into(),
                        path: Some(sandbox.path().join("./test.toml"))
                    }))
                ),
                (
                    Id::raw("kebab-case"),
                    PluginLocator::File(Box::new(FileLocator {
                        file: "file://./camel.toml".into(),
                        path: Some(sandbox.path().join("./camel.toml"))
                    }))
                )
            ])
        );
    }

    #[test]
    fn formats_plugins_table() {
        let sandbox = create_empty_sandbox();
        let mut config = ProtoConfig::load_from(sandbox.path(), false).unwrap();
        let versions = config.versions.get_or_insert_default();

        versions.insert(
            ToolContext::parse("node").unwrap(),
            UnresolvedVersionSpec::parse("12.0.0").unwrap().into(),
        );
        versions.insert(
            ToolContext::parse("rust").unwrap(),
            UnresolvedVersionSpec::Alias("stable".into()).into(),
        );

        let plugins = config
            .plugins
            .get_or_insert_default()
            .tools
            .get_or_insert_default();

        plugins.insert(
            Id::raw("foo"),
            PluginLocator::File(Box::new(FileLocator {
                file: "./test.toml".into(),
                path: Some(sandbox.path().join("./test.toml")),
            })),
        );

        let path = ProtoConfig::save_partial_to(sandbox.path(), config).unwrap();

        assert_eq!(
            std::fs::read_to_string(path).unwrap(),
            r#"node = "12.0.0"
rust = "stable"

[plugins.tools]
foo = "file://./test.toml"
"#,
        );
    }

    mod paths {
        use super::*;

        #[test]
        fn detects_config_files() {
            assert!(ProtoConfig::is_config_file(".prototools"));
            assert!(ProtoConfig::is_config_file("/root/.prototools"));
            assert!(ProtoConfig::is_config_file("/root/.prototools.production"));
            assert!(ProtoConfig::is_config_file(".prototools.dev"));

            assert!(!ProtoConfig::is_config_file("/root"));
            assert!(!ProtoConfig::is_config_file("/root/.prototools."));
            assert!(!ProtoConfig::is_config_file("/root/.prototoolsdev"));
            assert!(!ProtoConfig::is_config_file("/root/prototools"));
            assert!(!ProtoConfig::is_config_file("/root/.protolock"));
            assert!(!ProtoConfig::is_config_file("/root/.nvmrc"));
        }

        #[test]
        fn resolves_a_dir_to_the_config_file() {
            let sandbox = create_empty_sandbox();

            let path = ProtoConfig::update_document(sandbox.path(), |_| {}).unwrap();

            assert_eq!(path, sandbox.path().join(".prototools"));
            assert!(path.exists());
        }

        #[test]
        fn resolves_a_config_file_to_itself() {
            let sandbox = create_empty_sandbox();

            let path =
                ProtoConfig::update_document(sandbox.path().join(".prototools"), |_| {}).unwrap();

            assert_eq!(path, sandbox.path().join(".prototools"));
            assert!(path.exists());
        }

        #[test]
        fn resolves_an_env_config_file_to_itself() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools.production", r#"node = "20""#);

            let path = ProtoConfig::update_document(
                sandbox.path().join(".prototools.production"),
                |doc| {
                    doc.as_table_mut().remove("node");
                },
            )
            .unwrap();

            assert_eq!(path, sandbox.path().join(".prototools.production"));
            assert_eq!(std::fs::read_to_string(path).unwrap().trim(), "");
            assert!(!sandbox.path().join(".prototools").exists());
        }
    }

    mod envs {
        use super::*;

        fn new_env_options() -> ProtoConfigEnvOptions<'static> {
            ProtoConfigEnvOptions {
                context: None,
                check_process: true,
                include_shared: true,
            }
        }

        #[test]
        fn doesnt_error_if_file_missing() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[env]
file = ".env"
"#,
            );

            ProtoFileManager::load(sandbox.path(), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap();
        }

        #[test]
        #[should_panic(expected = "FailedParseEnvFile")]
        fn errors_if_parse_fails() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".env",
                r#"
.KEY{$invalid}
"#,
            );
            sandbox.create_file(
                ".prototools",
                r#"
[env]
file = ".env"
"#,
            );

            ProtoFileManager::load(sandbox.path(), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .get_env_vars(&new_env_options())
                .unwrap();
        }

        #[test]
        fn merges_vars_and_files() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".env",
                r#"
KEY1 = "file1"
KEY3 = "file3"
"#,
            );
            sandbox.create_file(
                ".prototools",
                r#"
[env]
file = ".env"
KEY1 = "value1"
KEY2 = "value2"
"#,
            );

            let config = ProtoFileManager::load(sandbox.path(), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(config.get_env_vars(&new_env_options()).unwrap(), {
                let mut map = IndexMap::<String, Option<String>>::default();
                map.insert("KEY1".into(), Some("value1".into()));
                map.insert("KEY2".into(), Some("value2".into()));
                map.insert("KEY3".into(), Some("file3".into()));
                map
            });
        }

        #[test]
        fn child_file_overwrites_parent() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".env",
                r#"
KEY = "parent"
"#,
            );
            sandbox.create_file(
                ".prototools",
                r#"
[env]
file = ".env"
"#,
            );
            sandbox.create_file(
                "child/.env",
                r#"
KEY = "child"
"#,
            );
            sandbox.create_file(
                "child/.prototools",
                r#"
[env]
file = ".env"
"#,
            );

            let config = ProtoFileManager::load(sandbox.path().join("child"), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(config.get_env_vars(&new_env_options()).unwrap(), {
                let mut map = IndexMap::<String, Option<String>>::default();
                map.insert("KEY".into(), Some("child".into()));
                map
            });
        }

        #[test]
        fn files_can_substitute_from_self() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".env",
                r#"
OTHER = "abc"
KEY = "other=${OTHER}"
"#,
            );
            sandbox.create_file(
                ".prototools",
                r#"
[env]
file = ".env"
"#,
            );

            let config = ProtoFileManager::load(sandbox.path(), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(config.get_env_vars(&new_env_options()).unwrap(), {
                let mut map = IndexMap::<String, Option<String>>::default();
                map.insert("OTHER".into(), Some("abc".into()));
                map.insert("KEY".into(), Some("other=abc".into()));
                map
            });
        }

        //         #[test]
        //         fn files_can_substitute_from_process() {
        //             let sandbox = create_empty_sandbox();
        //             sandbox.create_file(
        //                 ".env",
        //                 r#"
        // KEY = "process=${PROCESS_KEY}"
        // "#,
        //             );
        //             sandbox.create_file(
        //                 ".prototools",
        //                 r#"
        // [env]
        // file = ".env"
        // "#,
        //             );

        //             env::set_var("PROCESS_KEY", "abc");

        //             let config = ProtoConfigManager::load(sandbox.path(), None, None)
        //                 .unwrap()
        //                 .get_merged_config()
        //                 .unwrap()
        //                 .to_owned();

        //             env::remove_var("PROCESS_KEY");

        //             assert_eq!(config.get_env_vars(None).unwrap(), {
        //                 let mut map = IndexMap::<String, Option<String>>::default();
        //                 map.insert("KEY".into(), Some("process=abc".into()));
        //                 map
        //             });
        //         }

        #[test]
        fn vars_can_substitute_from_files() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".env",
                r#"
FILE=file
"#,
            );
            sandbox.create_file(
                ".prototools",
                r#"
[env]
file = ".env"
KEY = "from=${FILE}"
"#,
            );

            let config = ProtoFileManager::load(sandbox.path(), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(config.get_env_vars(&new_env_options()).unwrap(), {
                let mut map = IndexMap::<String, Option<String>>::default();
                map.insert("FILE".into(), Some("file".into()));
                map.insert("KEY".into(), Some("from=file".into()));
                map
            });
        }
    }

    mod builtins {
        use super::*;
        use proto_core::BuiltinPlugins;
        use std::path::Path;

        // Unlike `ProtoConfig::from_partial` directly, this applies setting
        // defaults and environment variables, like `ProtoFileManager` does
        fn load_config(dir: &Path) -> ProtoConfig {
            ProtoConfig::from_merged_partial(ProtoConfig::load_from(dir, false).unwrap()).unwrap()
        }

        #[test]
        fn can_enable() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[settings]
builtin-plugins = true
"#,
            );

            let config = load_config(sandbox.path());

            assert_eq!(config.settings.builtin_tools, BuiltinPlugins::Enabled(true));

            let plugins = config.builtin_plugins();

            assert_ne!(plugins.backends.len(), 0);
            assert_ne!(plugins.tools.len(), 0);
        }

        #[test]
        fn can_enable_with_list() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[settings]
builtin-plugins = ["node", "go"]
"#,
            );

            let config = load_config(sandbox.path());

            assert_eq!(
                config.settings.builtin_tools,
                BuiltinPlugins::Allowed(vec!["node".into(), "go".into()])
            );

            let plugins = config.builtin_plugins();

            // The `builtin-plugins` alias only applies to tools, not backends
            assert_eq!(plugins.backends.len(), 3);
            assert_eq!(plugins.tools.len(), 9);
            assert_eq!(
                plugins.tools.keys().collect::<Vec<_>>(),
                [
                    "go",
                    "internal-schema",
                    "moonbase",
                    "moonstone",
                    "node",
                    "proto",
                    "protoform",
                    "protogen",
                    "protostar",
                ]
            );
        }

        #[test]
        fn can_disable() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[settings]
builtin-plugins = false
"#,
            );

            let config = load_config(sandbox.path());

            assert_eq!(
                config.settings.builtin_tools,
                BuiltinPlugins::Enabled(false)
            );

            let plugins = config.builtin_plugins();

            // The `builtin-plugins` alias only applies to tools, not backends
            assert_eq!(plugins.backends.len(), 3);
            assert_eq!(plugins.tools.len(), 7);
        }

        #[test]
        fn can_disable_with_list() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[settings]
builtin-plugins = []
"#,
            );

            let config = load_config(sandbox.path());

            assert_eq!(
                config.settings.builtin_tools,
                BuiltinPlugins::Allowed(vec![])
            );

            let plugins = config.builtin_plugins();

            // The `builtin-plugins` alias only applies to tools, not backends
            assert_eq!(plugins.backends.len(), 3);
            assert_eq!(plugins.tools.len(), 7);
        }

        #[test]
        fn can_configure_backends_and_tools_separately() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[settings]
builtin-backends = ["cargo"]
builtin-tools = ["bun"]
"#,
            );

            let config = load_config(sandbox.path());

            assert_eq!(
                config.settings.builtin_backends,
                BuiltinPlugins::Allowed(vec!["cargo".into()])
            );
            assert_eq!(
                config.settings.builtin_tools,
                BuiltinPlugins::Allowed(vec!["bun".into()])
            );

            let plugins = config.builtin_plugins();

            assert_eq!(plugins.backends.keys().collect::<Vec<_>>(), ["cargo"]);
            assert_eq!(
                plugins.tools.keys().collect::<Vec<_>>(),
                [
                    "bun",
                    "internal-schema",
                    "moonbase",
                    "moonstone",
                    "proto",
                    "protoform",
                    "protogen",
                    "protostar",
                ]
            );
        }

        #[test]
        fn can_disable_backends() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[settings]
builtin-backends = false
"#,
            );

            let config = load_config(sandbox.path());

            assert_eq!(
                config.settings.builtin_backends,
                BuiltinPlugins::Enabled(false)
            );

            let plugins = config.builtin_plugins();

            assert_eq!(plugins.backends.len(), 0);
            assert_ne!(plugins.tools.len(), 0);
        }

        #[test]
        fn can_disable_backends_with_list() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[settings]
builtin-backends = []
"#,
            );

            let config = load_config(sandbox.path());

            assert_eq!(
                config.settings.builtin_backends,
                BuiltinPlugins::Allowed(vec![])
            );

            let plugins = config.builtin_plugins();

            assert_eq!(plugins.backends.len(), 0);
            assert_ne!(plugins.tools.len(), 0);
        }
    }

    mod backend_config {
        use super::*;

        #[test]
        fn can_set_extra_settings() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[backends.example]
foo = "abc"
bar = false
"#,
            );

            let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

            assert_eq!(
                config
                    .backends
                    .unwrap()
                    .get("example")
                    .unwrap()
                    .config
                    .as_ref()
                    .unwrap(),
                &FxHashMap::from_iter([
                    ("foo".to_owned(), JsonValue::String("abc".into())),
                    ("bar".to_owned(), JsonValue::Bool(false)),
                ])
            );
        }

        #[test]
        fn can_set_plugin() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[backends.example]
plugin = "github://moonrepo/example"
"#,
            );

            let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

            assert_eq!(
                config
                    .backends
                    .unwrap()
                    .get("example")
                    .unwrap()
                    .plugin
                    .as_ref()
                    .unwrap(),
                &PluginLocator::GitHub(Box::new(GitHubLocator {
                    repo_slug: "moonrepo/example".into(),
                    tag: None,
                    project_name: None
                }))
            );
        }

        #[test]
        fn updates_plugin_file_to_absolute() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[backends.example]
plugin = "file://../file.wasm"
"#,
            );

            let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

            assert_eq!(
                config
                    .backends
                    .unwrap()
                    .get("example")
                    .unwrap()
                    .plugin
                    .as_ref()
                    .unwrap(),
                &PluginLocator::File(Box::new(FileLocator {
                    file: "file://../file.wasm".into(),
                    path: Some(sandbox.path().join("../file.wasm"))
                }))
            );
        }

        #[test]
        fn merges_plugin_settings() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                "a/b/.prototools",
                r#"
[backends.example]
value = "b"
"#,
            );
            sandbox.create_file(
                "a/.prototools",
                r#"
[backends.example]
depth = 1
"#,
            );
            sandbox.create_file(
                ".prototools",
                r#"
[backends.example]
value = "root"
"#,
            );

            let config = ProtoFileManager::load(sandbox.path().join("a/b"), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(
                config.backends.get("example").unwrap().config,
                FxHashMap::from_iter([
                    ("value".to_owned(), JsonValue::String("b".into())),
                    ("depth".to_owned(), JsonValue::from(1)),
                ])
            );
        }

        #[test]
        fn merges_env_vars() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                "a/b/.prototools",
                r#"
[backends.example.env]
APP_ENV = "production"
"#,
            );
            sandbox.create_file(
                "a/.prototools",
                r#"
[env]
APP_NAME = "middle"

[backends.example.env]
APP_ENV = "development"
"#,
            );
            sandbox.create_file(
                ".prototools",
                r#"
[env]
APP_TYPE = "ssg"

[backends.example.env]
APP_PATH = false
"#,
            );

            let config = ProtoFileManager::load(sandbox.path().join("a/b"), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(config.env, {
                let mut map = IndexMap::new();
                map.insert("APP_NAME".into(), EnvVar::Value("middle".into()));
                map.insert("APP_TYPE".into(), EnvVar::Value("ssg".into()));
                map
            });

            assert_eq!(config.backends.get("example").unwrap().env, {
                let mut map = IndexMap::new();
                map.insert("APP_ENV".into(), EnvVar::Value("production".into()));
                map.insert("APP_PATH".into(), EnvVar::State(false));
                map
            });
        }

        #[test]
        fn gathers_env_files() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/b/.env.b", "");
            sandbox.create_file("a/b/.env.tool-b", "");
            sandbox.create_file(
                "a/b/.prototools",
                r#"
[env]
file = ".env.b"

[backends.example.env]
file = ".env.tool-b"
"#,
            );
            sandbox.create_file("a/.env.a", "");
            sandbox.create_file("a/.env.tool-a", "");
            sandbox.create_file(
                "a/.prototools",
                r#"
[env]
file = ".env.a"

[backends.example.env]
file = ".env.tool-a"
"#,
            );
            sandbox.create_file(".env", "");
            sandbox.create_file(".env.tool", "");
            sandbox.create_file(
                ".prototools",
                r#"
[env]
file = ".env"

[backends.example.env]
file = ".env.tool"
"#,
            );

            let config = ProtoFileManager::load(sandbox.path().join("a/b"), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(config.env, IndexMap::<String, EnvVar>::default());
            assert_eq!(
                config
                    .get_env_files(&ProtoConfigEnvOptions {
                        context: Some(&ToolContext::with_backend(
                            Id::raw("id"),
                            Id::raw("example"),
                        )),
                        check_process: true,
                        include_shared: true,
                    })
                    .into_iter()
                    .cloned()
                    .collect::<Vec<_>>(),
                vec![
                    sandbox.path().join(".env"),
                    sandbox.path().join(".env.tool"),
                    sandbox.path().join("a/.env.a"),
                    sandbox.path().join("a/.env.tool-a"),
                    sandbox.path().join("a/b/.env.b"),
                    sandbox.path().join("a/b/.env.tool-b"),
                ]
            );
        }

        #[test]
        fn can_use_npm_package_names_as_ids() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
"npm:typescript" = "*"
"npm:@moonrepo/cli" = "*"

[backends.npm]
baz = false

[tools."npm:typescript"]
foo = "abc"

[tools."npm:@moonrepo/cli"]
bar = false
"#,
            );

            let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

            assert_eq!(
                config.versions.as_ref().unwrap(),
                &BTreeMap::from_iter([
                    (
                        ToolContext::parse("npm:typescript").unwrap(),
                        ToolSpec::parse("*").unwrap(),
                    ),
                    (
                        ToolContext::parse("npm:@moonrepo/cli").unwrap(),
                        ToolSpec::parse("*").unwrap(),
                    ),
                ])
            );

            assert!(config.backends.as_ref().unwrap().get("npm").is_some());
            assert!(
                config
                    .tools
                    .as_ref()
                    .unwrap()
                    .get("npm:typescript")
                    .is_some()
            );
            assert!(
                config
                    .tools
                    .as_ref()
                    .unwrap()
                    .get("npm:@moonrepo/cli")
                    .is_some()
            );
        }
    }

    mod tool_config {
        use super::*;
        use schematic::Config;

        #[test]
        fn can_set_extra_settings() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[tools.node]
bundled-npm = "bundled"
intercept-globals = false
"#,
            );

            let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

            assert_eq!(
                config
                    .tools
                    .unwrap()
                    .get("node")
                    .unwrap()
                    .config
                    .as_ref()
                    .unwrap(),
                &FxHashMap::from_iter([
                    (
                        "bundled-npm".to_owned(),
                        JsonValue::String("bundled".into())
                    ),
                    ("intercept-globals".to_owned(), JsonValue::Bool(false)),
                ])
            );
        }

        #[test]
        fn can_set_plugin() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[tools.node]
plugin = "github://moonrepo/node"
"#,
            );

            let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

            assert_eq!(
                config
                    .tools
                    .unwrap()
                    .get("node")
                    .unwrap()
                    .plugin
                    .as_ref()
                    .unwrap(),
                &PluginLocator::GitHub(Box::new(GitHubLocator {
                    repo_slug: "moonrepo/node".into(),
                    tag: None,
                    project_name: None
                }))
            );
        }

        #[test]
        fn updates_plugin_file_to_absolute() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[tools.node]
plugin = "file://../file.wasm"
"#,
            );

            let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

            assert_eq!(
                config
                    .tools
                    .unwrap()
                    .get("node")
                    .unwrap()
                    .plugin
                    .as_ref()
                    .unwrap(),
                &PluginLocator::File(Box::new(FileLocator {
                    file: "file://../file.wasm".into(),
                    path: Some(sandbox.path().join("../file.wasm"))
                }))
            );
        }

        #[test]
        fn resolves_config_by_backend_prefixed_id() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[tools.node]
value = "bare"

[tools."npm:node"]
value = "prefixed"
"#,
            );

            let config =
                ProtoConfig::from_partial(ProtoConfig::load_from(sandbox.path(), false).unwrap());

            assert_eq!(
                config
                    .get_tool_config(&ToolContext::parse("node").unwrap())
                    .unwrap()
                    .config,
                FxHashMap::from_iter([("value".to_owned(), JsonValue::String("bare".into()))])
            );
            assert_eq!(
                config
                    .get_tool_config(&ToolContext::parse("npm:node").unwrap())
                    .unwrap()
                    .config,
                FxHashMap::from_iter([("value".to_owned(), JsonValue::String("prefixed".into()))])
            );
        }

        #[test]
        fn doesnt_fall_back_to_unprefixed_id() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[tools.node]
value = "bare"
"#,
            );

            let config =
                ProtoConfig::from_partial(ProtoConfig::load_from(sandbox.path(), false).unwrap());

            assert!(
                config
                    .get_tool_config(&ToolContext::parse("npm:node").unwrap())
                    .is_none()
            );
        }

        #[test]
        fn merges_plugin_settings() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                "a/b/.prototools",
                r#"
[tools.node]
value = "b"
"#,
            );
            sandbox.create_file(
                "a/.prototools",
                r#"
[tools.node]
depth = 1
"#,
            );
            sandbox.create_file(
                ".prototools",
                r#"
[tools.node]
value = "root"
"#,
            );

            let config = ProtoFileManager::load(sandbox.path().join("a/b"), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(
                config.tools.get("node").unwrap().config,
                FxHashMap::from_iter([
                    ("value".to_owned(), JsonValue::String("b".into())),
                    ("depth".to_owned(), JsonValue::from(1)),
                ])
            );
        }

        #[test]
        fn can_set_requires() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[tools."npm:typescript"]
requires = ["node", "npm:tsx"]
value = "abc"
"#,
            );

            let config =
                ProtoConfig::from_partial(ProtoConfig::load_from(sandbox.path(), false).unwrap());
            let tool_config = config
                .get_tool_config(&ToolContext::parse("npm:typescript").unwrap())
                .unwrap();

            assert_eq!(
                tool_config.requires,
                vec![
                    ToolContext::parse("node").unwrap(),
                    ToolContext::parse("npm:tsx").unwrap(),
                ]
            );

            // Must not be passed to the plugin as custom configuration
            assert_eq!(
                tool_config.config,
                FxHashMap::from_iter([("value".to_owned(), JsonValue::String("abc".into()))])
            );
        }

        #[test]
        #[should_panic]
        fn errors_for_invalid_requires() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[tools.node]
requires = ["in valid"]
"#,
            );

            ProtoConfig::load_from(sandbox.path(), false).unwrap();
        }

        #[test]
        fn merges_requires_without_duplicates() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                "a/b/.prototools",
                r#"
[tools.npm]
requires = ["bun", "node"]
"#,
            );
            sandbox.create_file(
                "a/.prototools",
                r#"
[tools.npm]
value = true
"#,
            );
            sandbox.create_file(
                ".prototools",
                r#"
[tools.npm]
requires = ["node"]
"#,
            );

            let config = ProtoFileManager::load(sandbox.path().join("a/b"), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(
                config.tools.get("npm").unwrap().requires,
                vec![
                    ToolContext::parse("node").unwrap(),
                    ToolContext::parse("bun").unwrap(),
                ]
            );
        }

        #[test]
        fn merges_aliases() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                "a/b/.prototools",
                r#"
[tools.node.aliases]
value = "1.2.3"
"#,
            );
            sandbox.create_file(
                "a/.prototools",
                r#"
[tools.node.aliases]
stable = "1.0.0"
"#,
            );
            sandbox.create_file(
                ".prototools",
                r#"
[tools.node.aliases]
value = "4.5.6"
"#,
            );

            let config = ProtoFileManager::load(sandbox.path().join("a/b"), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(
                config.tools.get("node").unwrap().aliases,
                BTreeMap::from_iter([
                    (
                        "stable".to_owned(),
                        UnresolvedVersionSpec::parse("1.0.0").unwrap().into()
                    ),
                    (
                        "value".to_owned(),
                        UnresolvedVersionSpec::parse("1.2.3").unwrap().into()
                    ),
                ])
            );
        }

        #[test]
        fn merges_env_vars() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                "a/b/.prototools",
                r#"
[tools.node.env]
NODE_ENV = "production"
"#,
            );
            sandbox.create_file(
                "a/.prototools",
                r#"
[env]
APP_NAME = "middle"

[tools.node.env]
NODE_ENV = "development"
"#,
            );
            sandbox.create_file(
                ".prototools",
                r#"
[env]
APP_TYPE = "ssg"

[tools.node.env]
NODE_PATH = false
"#,
            );

            let config = ProtoFileManager::load(sandbox.path().join("a/b"), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(config.env, {
                let mut map = IndexMap::new();
                map.insert("APP_NAME".into(), EnvVar::Value("middle".into()));
                map.insert("APP_TYPE".into(), EnvVar::Value("ssg".into()));
                map
            });

            assert_eq!(config.tools.get("node").unwrap().env, {
                let mut map = IndexMap::new();
                map.insert("NODE_ENV".into(), EnvVar::Value("production".into()));
                map.insert("NODE_PATH".into(), EnvVar::State(false));
                map
            });
        }

        #[test]
        fn gathers_env_files() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/b/.env.b", "");
            sandbox.create_file("a/b/.env.tool-b", "");
            sandbox.create_file(
                "a/b/.prototools",
                r#"
[env]
file = ".env.b"

[tools.node.env]
file = ".env.tool-b"
"#,
            );
            sandbox.create_file("a/.env.a", "");
            sandbox.create_file("a/.env.tool-a", "");
            sandbox.create_file(
                "a/.prototools",
                r#"
[env]
file = ".env.a"

[tools.node.env]
file = ".env.tool-a"
"#,
            );
            sandbox.create_file(".env", "");
            sandbox.create_file(".env.tool", "");
            sandbox.create_file(
                ".prototools",
                r#"
[env]
file = ".env"

[tools.node.env]
file = ".env.tool"
"#,
            );

            let config = ProtoFileManager::load(sandbox.path().join("a/b"), None, None)
                .unwrap()
                .get_merged_config()
                .unwrap()
                .to_owned();

            assert_eq!(config.env, IndexMap::<String, EnvVar>::default());
            assert_eq!(
                config
                    .get_env_files(&ProtoConfigEnvOptions {
                        context: Some(&ToolContext::new(Id::raw("node"))),
                        check_process: true,
                        include_shared: true,
                    })
                    .into_iter()
                    .cloned()
                    .collect::<Vec<_>>(),
                vec![
                    sandbox.path().join(".env"),
                    sandbox.path().join(".env.tool"),
                    sandbox.path().join("a/.env.a"),
                    sandbox.path().join("a/.env.tool-a"),
                    sandbox.path().join("a/b/.env.b"),
                    sandbox.path().join("a/b/.env.tool-b"),
                ]
            );
        }
    }

    mod plugin_lookup {
        use super::*;
        use proto_core::PluginType;
        use schematic::Config;

        fn ctx(value: &str) -> ToolContext {
            ToolContext::parse(value).unwrap()
        }

        fn github_locator(repo: &str) -> PluginLocator {
            PluginLocator::GitHub(Box::new(GitHubLocator {
                repo_slug: repo.into(),
                tag: None,
                project_name: None,
            }))
        }

        #[test]
        fn resolves_tool_plugins() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[tools.node]
plugin = "github://moonrepo/node-override"

[plugins.tools]
node = "github://moonrepo/node"
bun = "github://moonrepo/bun"

[plugins]
deno = "github://moonrepo/deno"
"#,
            );

            let config =
                ProtoConfig::from_partial(ProtoConfig::load_from(sandbox.path(), false).unwrap());

            // Tool config takes precedence over the plugins table
            assert_eq!(
                config.get_plugin(&ctx("node"), PluginType::Tool),
                Some(&github_locator("moonrepo/node-override"))
            );

            // Otherwise falls back to the scoped and legacy plugins tables
            assert_eq!(
                config.get_plugin(&ctx("bun"), PluginType::Tool),
                Some(&github_locator("moonrepo/bun"))
            );
            assert_eq!(
                config.get_plugin(&ctx("deno"), PluginType::Tool),
                Some(&github_locator("moonrepo/deno"))
            );

            // Backend lookups resolve the context's backend id,
            // so tool plugins are not visible to them
            assert_eq!(
                config.get_plugin(&ctx("npm:node"), PluginType::Backend),
                None
            );

            assert_eq!(config.get_plugin(&ctx("unknown"), PluginType::Tool), None);
        }

        #[test]
        fn resolves_backend_plugins() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[backends.asdf]
plugin = "github://moonrepo/asdf-override"

[plugins.backends]
asdf = "github://moonrepo/asdf"
vfox = "github://moonrepo/vfox"
"#,
            );

            let config =
                ProtoConfig::from_partial(ProtoConfig::load_from(sandbox.path(), false).unwrap());

            // Backend config takes precedence over the plugins table,
            // resolved by the context's backend id
            assert_eq!(
                config.get_plugin(&ctx("asdf:node"), PluginType::Backend),
                Some(&github_locator("moonrepo/asdf-override"))
            );

            // Otherwise falls back to the scoped plugins table
            assert_eq!(
                config.get_plugin(&ctx("vfox:node"), PluginType::Backend),
                Some(&github_locator("moonrepo/vfox"))
            );

            // Backend plugins are not visible to tool lookups
            assert_eq!(config.get_plugin(&ctx("asdf"), PluginType::Tool), None);
            assert_eq!(config.get_plugin(&ctx("vfox"), PluginType::Tool), None);

            assert_eq!(
                config.get_plugin(&ctx("unknown:node"), PluginType::Backend),
                None
            );
        }
    }

    mod url_rewrites {
        use schematic::Config;

        use super::*;

        #[test]
        fn can_set_regex_setting() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[settings.url-rewrites]
"github.com/(\\w+)/(\\w+)" = "replaced.com/$1/$2"
"#,
            );

            let config = ProtoConfig::load_from(sandbox.path(), false).unwrap();

            assert_eq!(
                config.settings.unwrap(),
                PartialProtoSettingsConfig {
                    url_rewrites: Some(IndexMap::from_iter([(
                        RegexSetting::try_from("github.com/(\\w+)/(\\w+)".to_string()).unwrap(),
                        "replaced.com/$1/$2".into()
                    )])),
                    ..Default::default()
                }
            );
        }

        #[test]
        fn rewrites_urls() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[settings.url-rewrites]
"github.com/(\\w+)/(\\w+)" = "replaced.com/$1/$2"
"mo+n" = "lunar"
"#,
            );

            let config =
                ProtoConfig::from_partial(ProtoConfig::load_from(sandbox.path(), false).unwrap());

            assert_eq!(
                config.rewrite_url("https://github.com/moonrepo/moon/releases/download/v1.37.1/moon-x86_64-apple-darwin"),
                "https://replaced.com/lunarrepo/lunar/releases/download/v1.37.1/lunar-x86_64-apple-darwin",
            );
        }

        #[test]
        fn configures_tool_versions_source() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
    [tools.node.versions-source]
    index-url = "https://versions.example.com/node.json"
    index-version-key = "name"
    version-pattern = "^v[0-9]"
"#,
            );

            let config =
                ProtoConfig::from_partial(ProtoConfig::load_from(sandbox.path(), false).unwrap());

            let source = config
                .get_tool_config(&ToolContext::parse("node").unwrap())
                .unwrap()
                .versions_source
                .as_ref()
                .unwrap();

            assert_eq!(
                source.index_url.as_deref(),
                Some("https://versions.example.com/node.json")
            );
            assert_eq!(source.index_version_key.as_deref(), Some("name"));
            assert_eq!(source.version_pattern.as_deref(), Some("^v[0-9]"));
        }

        #[test]
        fn configures_git_tool_versions_source() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
[tools.node.versions-source]
git-url = "https://git.example.com/node.git"
git-tag-pattern = "^v[0-9]"
"#,
            );

            let config =
                ProtoConfig::from_partial(ProtoConfig::load_from(sandbox.path(), false).unwrap());

            let source = config
                .get_tool_config(&ToolContext::parse("node").unwrap())
                .unwrap()
                .versions_source
                .as_ref()
                .unwrap();

            assert_eq!(
                source.git_url.as_deref(),
                Some("https://git.example.com/node.git")
            );
            assert_eq!(source.git_tag_pattern.as_deref(), Some("^v[0-9]"));
        }
    }
}

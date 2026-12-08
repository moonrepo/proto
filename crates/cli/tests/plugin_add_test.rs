use proto_core::test_utils::*;
use proto_core::warpgate::{PluginLocator, find_debug_locator};
use starbase_sandbox::predicates::prelude::*;
use std::fs;
use std::path::PathBuf;

fn get_plugin_path() -> PathBuf {
    match find_debug_locator("proto_mocked_tool")
        .expect("Test plugins not available. Run `just build-wasm` to build them!")
    {
        PluginLocator::File(file) => file.path.unwrap(),
        _ => unreachable!(),
    }
}

fn get_plugin_file() -> String {
    format!("file://{}", get_plugin_path().display()).replace('\\', "/")
}

mod plugin_add {
    use super::*;

    #[test]
    fn errors_invalid_locator() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("plugin")
                .arg("add")
                .arg("id")
                .arg("some-fake-value");
        });

        assert
            .inner
            .stderr(predicate::str::contains("Missing plugin protocol"));
    }

    #[test]
    fn updates_local_file() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".prototools");

        assert!(!config_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("plugin")
                    .arg("add")
                    .arg("id")
                    .arg(get_plugin_file());
            })
            .success();

        assert!(config_file.exists());

        let config = load_config(sandbox.path());

        assert_eq!(
            config
                .tools
                .get("id")
                .unwrap()
                .plugin
                .as_ref()
                .unwrap()
                .to_string(),
            get_plugin_file()
        );
    }

    #[test]
    fn updates_global_file() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".proto/.prototools");

        assert!(!config_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("plugin")
                    .arg("add")
                    .arg("id")
                    .arg(get_plugin_file())
                    .arg("--to")
                    .arg("global");
            })
            .success();

        assert!(config_file.exists());

        let config = load_config(sandbox.path().join(".proto"));

        assert_eq!(
            config
                .tools
                .get("id")
                .unwrap()
                .plugin
                .as_ref()
                .unwrap()
                .to_string(),
            get_plugin_file()
        );
    }

    #[test]
    fn updates_user_file() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".home/.prototools");

        assert!(!config_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("plugin")
                    .arg("add")
                    .arg("id")
                    .arg(get_plugin_file())
                    .arg("--to")
                    .arg("user");
            })
            .success();

        assert!(config_file.exists());

        let config = load_config(sandbox.path().join(".home"));

        assert_eq!(
            config
                .tools
                .get("id")
                .unwrap()
                .plugin
                .as_ref()
                .unwrap()
                .to_string(),
            get_plugin_file()
        );
    }

    // When a `[plugins]` table already exists, new entries are appended
    // to it instead of writing the `[tools.*.plugin]` format
    #[test]
    fn appends_to_existing_plugins_table() {
        let sandbox = create_empty_proto_sandbox();

        sandbox.create_file(
            ".prototools",
            r#"
[plugins.tools]
existing = "https://example.com/existing.wasm"
"#,
        );

        sandbox
            .run_bin(|cmd| {
                cmd.arg("plugin")
                    .arg("add")
                    .arg("id")
                    .arg(get_plugin_file());
            })
            .success();

        let config = load_config(sandbox.path());

        assert_eq!(
            config.plugins.tools.get("id").unwrap().to_string(),
            get_plugin_file()
        );
        assert!(!config.tools.contains_key("id"));
    }

    #[test]
    fn doesnt_update_file_when_the_plugin_fails_to_load() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".prototools");

        sandbox.create_file(".prototools", "");
        sandbox.create_file("plugin.txt", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("plugin")
                    .arg("add")
                    .arg("id")
                    .arg("file://./plugin.txt");
            })
            .failure()
            .stderr(predicate::str::contains(
                "must be a file with one of these extensions",
            ));

        assert_eq!(fs::read_to_string(config_file).unwrap(), "");
    }

    #[test]
    fn errors_for_the_reserved_proto_id() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".prototools");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("plugin")
                    .arg("add")
                    .arg("proto")
                    .arg(get_plugin_file());
            })
            .failure()
            .stderr(predicate::str::contains(
                "proto is reserved for proto's own plugin",
            ));

        assert!(!config_file.exists());
    }

    #[test]
    fn errors_for_the_reserved_proto_id_with_a_plugins_table() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".prototools");
        let config = r#"
[plugins.tools]
existing = "https://example.com/existing.wasm"
"#;

        sandbox.create_file(".prototools", config);

        sandbox
            .run_bin(|cmd| {
                cmd.arg("plugin")
                    .arg("add")
                    .arg("proto")
                    .arg(get_plugin_file());
            })
            .failure()
            .stderr(predicate::str::contains(
                "proto is reserved for proto's own plugin",
            ));

        assert_eq!(fs::read_to_string(config_file).unwrap(), config);
    }

    // A relative file is resolved from the directory of the config
    // it's written to, the closest one here, not the working directory
    #[test]
    fn resolves_relative_file_from_the_config_dir() {
        let sandbox = create_empty_proto_sandbox();

        sandbox.create_file(".prototools", "");
        sandbox.create_file("sub/.gitkeep", "");
        fs::copy(get_plugin_path(), sandbox.path().join("plugin.wasm")).unwrap();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("plugin")
                    .arg("add")
                    .arg("id")
                    .arg("file://./plugin.wasm")
                    .current_dir(sandbox.path().join("sub"));
            })
            .success();

        let config = load_config(sandbox.path());

        assert_eq!(
            config.tools.get("id").unwrap().plugin.as_ref().unwrap(),
            &PluginLocator::File(Box::new(proto_core::warpgate::FileLocator {
                file: "file://./plugin.wasm".into(),
                path: Some(sandbox.path().join("./plugin.wasm")),
            }))
        );
    }

    #[test]
    fn errors_for_relative_file_only_in_the_working_dir() {
        let sandbox = create_empty_proto_sandbox();
        let config_file = sandbox.path().join(".prototools");

        sandbox.create_file(".prototools", "");
        sandbox.create_file("sub/.gitkeep", "");
        fs::copy(get_plugin_path(), sandbox.path().join("sub/plugin.wasm")).unwrap();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("plugin")
                    .arg("add")
                    .arg("id")
                    .arg("file://./plugin.wasm")
                    .current_dir(sandbox.path().join("sub"));
            })
            .failure()
            .stderr(predicate::str::contains("does not exist"));

        assert_eq!(fs::read_to_string(config_file).unwrap(), "");
    }
}

use proto_core::test_utils::create_empty_proto_sandbox;
use proto_core::{
    ProtoConfig, ProtoEnvironment, Tool, ToolContext, ToolSpec,
    flow::locate::{Locator, ProtoLocateError},
    load_tool_from_locator,
};
use starbase_utils::{fs, path};
use std::path::Path;
use version_spec::VersionSpec;

async fn create_node(root: &Path) -> Tool {
    load_tool_from_locator(
        ToolContext::parse("node").unwrap(),
        ProtoEnvironment::new_testing(root).unwrap(),
        ProtoConfig::default()
            .builtin_plugins()
            .tools
            .get("node")
            .unwrap(),
    )
    .await
    .unwrap()
}

// Every executable is secondary, none are named after the tool
async fn create_no_primary_tool(root: &Path) -> Tool {
    create_mocked_tool(root, "protolith").await
}

async fn create_mocked_tool(root: &Path, id: &str) -> Tool {
    load_tool_from_locator(
        ToolContext::parse(id).unwrap(),
        ProtoEnvironment::new_testing(root).unwrap(),
        warpgate::find_debug_locator("proto_mocked_tool")
            .expect("Test plugins not available. Run `just build-wasm` to build them!"),
    )
    .await
    .unwrap()
}

fn create_fake_exes(root: &Path) {
    fs::write_file(
        root.join(".proto/tools/node/20.0.0")
            .join(if cfg!(windows) {
                "node.exe"
            } else {
                "bin/node"
            }),
        "",
    )
    .unwrap();
}

mod locator {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn product_dir_contains_version() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_node(sandbox.path()).await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        let locator = Locator::new(&tool, &spec);

        let product_dir = locator.product_dir.to_string_lossy().to_string();

        assert!(product_dir.contains("20.0.0"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn product_dir_contains_tool_id() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_node(sandbox.path()).await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        let locator = Locator::new(&tool, &spec);

        let product_dir = locator.product_dir.to_string_lossy().to_string();

        assert!(product_dir.contains("node"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locates_primary_exe() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_node(sandbox.path()).await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        let locator = Locator::new(&tool, &spec);

        let primary = locator.locate_primary_exe().await.unwrap();

        assert!(primary.is_some());

        let exe_loc = primary.unwrap();

        assert!(exe_loc.name == "node");
        assert!(exe_loc.config.primary);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locates_secondary_exes_without_error() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_node(sandbox.path()).await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        let locator = Locator::new(&tool, &spec);

        // Should not error; the result may be empty if the plugin
        // does not register secondary executables via LocateExecutables
        let secondaries = locator.locate_secondary_exes().await.unwrap();

        // All returned executables should not be primary
        for exe in &secondaries {
            assert!(!exe.config.primary);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locates_shim_paths() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_node(sandbox.path()).await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        let locator = Locator::new(&tool, &spec);

        let shims = locator.locate_shims().await.unwrap();

        assert!(!shims.is_empty());

        // Primary shim should be named "node"
        let has_node_shim = shims.iter().any(|s| s.name == "node");
        assert!(has_node_shim);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locate_exe_file_returns_path() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_node(sandbox.path()).await;

        create_fake_exes(sandbox.path());

        let spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        let mut locator = Locator::new(&tool, &spec);

        let exe_file = locator.locate_exe_file().await.unwrap();

        let file_name = exe_file.file_name().unwrap().to_string_lossy().to_string();

        assert!(file_name.contains("node"));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locate_exes_dirs_returns_dirs() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_node(sandbox.path()).await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        let mut locator = Locator::new(&tool, &spec);

        let dirs = locator.locate_exes_dirs().await.unwrap();

        assert!(!dirs.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locate_all_returns_complete_response() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_node(sandbox.path()).await;

        create_fake_exes(sandbox.path());

        let spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        let mut locator = Locator::new(&tool, &spec);

        let response = locator.locate_all().await.unwrap();

        // Should have at minimum an exe_file and exes_dirs
        let file_name = response
            .exe_file
            .expect("primary executable")
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        assert!(file_name.contains("node"));
        assert!(!response.exes_dirs.is_empty());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locate_all_succeeds_without_a_primary_exe() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_no_primary_tool(sandbox.path()).await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("1.0.0").unwrap());
        let mut locator = Locator::new(&tool, &spec);

        let secondary_exe = locator
            .product_dir
            .join("lib")
            .join(path::exe_name("protolith-fmt"));

        fs::write_file(&secondary_exe, "").unwrap();

        assert!(locator.locate_primary_exe().await.unwrap().is_none());

        let response = locator.locate_all().await.unwrap();

        assert_eq!(response.exe_file, None);
        assert_eq!(response.exes_dirs, vec![locator.product_dir.join("lib")]);
        assert!(!response.use_exe_file_dir);
        assert!(locator.get_exe_file().is_none());

        // Secondary executables are still available to run
        let secondaries = locator.locate_secondary_exes().await.unwrap();

        let fmt_exe = secondaries
            .iter()
            .find(|exe| exe.name == "protolith-fmt")
            .expect("secondary executable");

        assert_eq!(fmt_exe.path, secondary_exe);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locate_all_uses_exe_file_dir_if_primary_has_a_bin_or_shim() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_mocked_tool(sandbox.path(), "protostar").await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("1.0.0").unwrap());
        let mut locator = Locator::new(&tool, &spec);
        let exe_file = locator.product_dir.join(path::exe_name("protostar"));

        fs::write_file(&exe_file, "").unwrap();

        let response = locator.locate_all().await.unwrap();

        assert_eq!(response.exe_file, Some(exe_file));
        assert!(response.use_exe_file_dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locate_all_doesnt_use_exe_file_dir_if_primary_has_no_bin_or_shim() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_mocked_tool(sandbox.path(), "protogen").await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("1.0.0").unwrap());
        let mut locator = Locator::new(&tool, &spec);
        let exe_file = locator.product_dir.join(path::exe_name("protogen"));

        fs::write_file(&exe_file, "").unwrap();

        let response = locator.locate_all().await.unwrap();

        // Still located, so that it can be ran directly
        assert_eq!(response.exe_file, Some(exe_file));
        assert!(!response.use_exe_file_dir);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locate_exe_file_errors_without_a_primary_exe() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_no_primary_tool(sandbox.path()).await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("1.0.0").unwrap());
        let mut locator = Locator::new(&tool, &spec);

        fs::write_file(
            locator
                .product_dir
                .join("lib")
                .join(path::exe_name("protolith-fmt")),
            "",
        )
        .unwrap();

        assert!(matches!(
            locator.locate_exe_file().await.unwrap_err(),
            ProtoLocateError::MissingToolExecutable { .. }
        ));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locate_all_errors_if_primary_exe_is_missing() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_node(sandbox.path()).await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        let mut locator = Locator::new(&tool, &spec);

        // A declared primary that doesn't exist is a broken install
        assert!(matches!(
            locator.locate_all().await.unwrap_err(),
            ProtoLocateError::MissingToolExecutable { .. }
        ));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn getters_return_none_before_locate() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_node(sandbox.path()).await;

        let spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        let locator = Locator::new(&tool, &spec);

        // Before calling locate methods, getters should return None/empty
        assert!(locator.get_exe_file().is_none());
        assert!(locator.get_exes_dir().is_none());
        assert!(locator.get_exes_dirs().is_empty());
        assert!(locator.get_globals_dir().is_none());
        assert!(locator.get_globals_dirs().is_empty());
        assert!(locator.get_globals_prefix().is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn getters_populated_after_locate() {
        let sandbox = create_empty_proto_sandbox();
        let tool = create_node(sandbox.path()).await;

        create_fake_exes(sandbox.path());

        let spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());
        let mut locator = Locator::new(&tool, &spec);

        locator.locate_all().await.unwrap();

        // After locate, exe_file and exes_dir should be populated
        assert!(locator.get_exe_file().is_some());
        assert!(!locator.get_exes_dirs().is_empty());
    }
}

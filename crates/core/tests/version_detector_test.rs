use proto_core::{
    DetectStrategy, ProtoConfig, ProtoEnvironment, ProtoFileManager, Tool, ToolContext,
    UnresolvedVersionSpec,
    flow::detect::{Detector, ProtoDetectError},
    load_tool_from_locator,
};
use starbase_sandbox::create_empty_sandbox;
use std::path::{Path, PathBuf};

mod version_detector {
    use super::*;

    async fn create_node(root: &Path) -> Tool {
        let mut env = ProtoEnvironment::new().unwrap();

        // Map the sandbox so that the plugin can access version files
        env.working_dir = root.to_path_buf();

        load_tool_from_locator(
            ToolContext::parse("node").unwrap(),
            env,
            ProtoConfig::default()
                .builtin_plugins()
                .tools
                .get("node")
                .unwrap(),
        )
        .await
        .unwrap()
    }

    async fn load_mocked_tool(env: ProtoEnvironment) -> Tool {
        load_tool_from_locator(
            ToolContext::parse("protostar").unwrap(),
            env,
            ProtoConfig::default()
                .builtin_plugins()
                .tools
                .get("protostar")
                .unwrap(),
        )
        .await
        .unwrap()
    }

    async fn create_mocked_tool(root: &Path) -> Tool {
        let mut env = ProtoEnvironment::new_testing(root).unwrap();

        // Map the sandbox so that the plugin can access version files
        env.working_dir = root.to_path_buf();

        load_mocked_tool(env).await
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn uses_deepest_prototools() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file("a/.prototools", "node = \"20\"");
        sandbox.create_file("a/b/.prototools", "node = \"18\"");
        sandbox.create_file("a/b/c/.prototools", "node = \"16\"");

        let tool = create_node(sandbox.path()).await;
        let mut detector = Detector::new(&tool);
        let manager = ProtoFileManager::load(sandbox.path().join("a/b/c"), None, None).unwrap();

        assert_eq!(
            detector
                .detect_version_first_available(&manager.get_config_files())
                .await
                .unwrap(),
            Some(UnresolvedVersionSpec::parse("~16").unwrap())
        );

        let manager = ProtoFileManager::load(sandbox.path().join("a/b"), None, None).unwrap();

        assert_eq!(
            detector
                .detect_version_first_available(&manager.get_config_files())
                .await
                .unwrap(),
            Some(UnresolvedVersionSpec::parse("~18").unwrap())
        );

        let manager = ProtoFileManager::load(sandbox.path().join("a"), None, None).unwrap();

        assert_eq!(
            detector
                .detect_version_first_available(&manager.get_config_files())
                .await
                .unwrap(),
            Some(UnresolvedVersionSpec::parse("~20").unwrap())
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn finds_first_available_prototools() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file("a/.prototools", "node = \"20\"");
        sandbox.create_file("package.json", r#"{ "engines": { "node": "18" } }"#);

        let tool = create_node(sandbox.path()).await;
        let manager = ProtoFileManager::load(sandbox.path().join("a/b"), None, None).unwrap();

        assert_eq!(
            Detector::new(&tool)
                .detect_version_first_available(&manager.get_config_files())
                .await
                .unwrap(),
            Some(UnresolvedVersionSpec::parse("~20").unwrap())
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn finds_first_available_ecosystem() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", "node = \"20\"");
        sandbox.create_file("a/package.json", r#"{ "engines": { "node": "18" } }"#);

        let tool = create_node(sandbox.path()).await;
        let manager = ProtoFileManager::load(sandbox.path().join("a/b"), None, None).unwrap();

        assert_eq!(
            Detector::new(&tool)
                .detect_version_first_available(&manager.get_config_files())
                .await
                .unwrap(),
            Some(UnresolvedVersionSpec::parse("~18").unwrap())
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn prefers_prototools() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file("a/.prototools", "node = \"20\"");
        sandbox.create_file("a/b/.prototools", "node = \"18\"");
        sandbox.create_file("a/b/package.json", r#"{ "engines": { "node": "17" } }"#);
        sandbox.create_file("a/b/c/package.json", r#"{ "engines": { "node": "19" } }"#);

        let tool = create_node(sandbox.path()).await;
        let manager = ProtoFileManager::load(sandbox.path().join("a/b/c"), None, None).unwrap();

        assert_eq!(
            Detector::new(&tool)
                .detect_version_prefer_prototools(&manager.get_config_files())
                .await
                .unwrap(),
            Some(UnresolvedVersionSpec::parse("~18").unwrap())
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn only_uses_prototools() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file("a/package.json", r#"{ "engines": { "node": "16" } }"#);
        sandbox.create_file("a/b/.prototools", "node = \"18\"");
        sandbox.create_file("a/b/package.json", r#"{ "engines": { "node": "17" } }"#);

        let tool = create_node(sandbox.path()).await;
        let manager = ProtoFileManager::load(sandbox.path().join("a/b"), None, None).unwrap();

        assert_eq!(
            Detector::new(&tool)
                .detect_version_only_prototools(&manager.get_config_files())
                .await
                .unwrap(),
            Some(UnresolvedVersionSpec::parse("~18").unwrap())
        );

        let manager = ProtoFileManager::load(sandbox.path().join("a"), None, None).unwrap();

        assert_eq!(
            Detector::new(&tool)
                .detect_version_only_prototools(&manager.get_config_files())
                .await
                .unwrap(),
            None
        );
    }

    // This plugin detects version files without parsing them. Since proto reads
    // the file, it doesn't matter that the sandbox root isn't mapped for plugins.
    mod without_parser {
        use super::*;

        async fn create_tool(root: &Path) -> Tool {
            load_tool_from_locator(
                ToolContext::parse("api-usage").unwrap(),
                ProtoEnvironment::new_testing(root).unwrap(),
                warpgate::find_debug_locator("proto_api_usage")
                    .expect("Test plugins not available. Run `just build-wasm` to build them!"),
            )
            .await
            .unwrap()
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn skips_comments_and_blank_lines() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".api-usage-version", "\n# pinned\n1.2.3 # lts\n2.0.0\n");

            let tool = create_tool(sandbox.path()).await;

            assert_eq!(
                Detector::new(&tool)
                    .detect_version_from(sandbox.path())
                    .await
                    .unwrap(),
                Some((
                    UnresolvedVersionSpec::parse("1.2.3").unwrap(),
                    sandbox.path().join(".api-usage-version")
                ))
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn checks_next_file_without_a_version() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".api-usage-version", "# only a comment\n");
            sandbox.create_file(".api-usage-version.alt", "2.0.0");

            let tool = create_tool(sandbox.path()).await;

            assert_eq!(
                Detector::new(&tool)
                    .detect_version_from(sandbox.path())
                    .await
                    .unwrap(),
                Some((
                    UnresolvedVersionSpec::parse("2.0.0").unwrap(),
                    sandbox.path().join(".api-usage-version.alt")
                ))
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn errors_for_invalid_version() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".api-usage-version", ">>> # comment");

            let tool = create_tool(sandbox.path()).await;
            let error = Detector::new(&tool)
                .detect_version_from(sandbox.path())
                .await
                .unwrap_err();

            assert!(matches!(
                error,
                ProtoDetectError::InvalidDetectedVersionSpec { version, .. } if version == ">>>"
            ));
        }
    }

    mod stop {
        use super::*;

        fn spec(version: &str) -> UnresolvedVersionSpec {
            UnresolvedVersionSpec::parse(version).unwrap()
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn checks_next_file_without_stop() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".protostar.after-stop", "1.2.3");

            let tool = create_mocked_tool(sandbox.path()).await;

            assert_eq!(
                Detector::new(&tool)
                    .detect_version_from(sandbox.path())
                    .await
                    .unwrap(),
                Some((spec("1.2.3"), sandbox.path().join(".protostar.after-stop")))
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn skips_remaining_files_in_directory() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".protostar.stop", "");
            sandbox.create_file(".protostar.after-stop", "1.2.3");

            let tool = create_mocked_tool(sandbox.path()).await;

            assert_eq!(
                Detector::new(&tool)
                    .detect_version_from(sandbox.path())
                    .await
                    .unwrap(),
                None
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn returns_version_from_stop_file() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".protostar.stop", "3.0.0");
            sandbox.create_file(".protostar.after-stop", "1.2.3");

            let tool = create_mocked_tool(sandbox.path()).await;

            assert_eq!(
                Detector::new(&tool)
                    .detect_version_from(sandbox.path())
                    .await
                    .unwrap(),
                Some((spec("3.0.0"), sandbox.path().join(".protostar.stop")))
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn still_checks_parent_directories() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".protostar.after-stop", "2.0.0");
            sandbox.create_file("a/.protostar.stop", "");
            sandbox.create_file("a/.protostar.after-stop", "1.2.3");

            let tool = create_mocked_tool(sandbox.path()).await;
            let manager = ProtoFileManager::load(sandbox.path().join("a"), None, None).unwrap();
            let mut detector = Detector::new(&tool);

            assert_eq!(
                detector
                    .detect_version_first_available(&manager.get_config_files())
                    .await
                    .unwrap(),
                Some(spec("2.0.0"))
            );
            assert_eq!(
                detector.source,
                Some(sandbox.path().join(".protostar.after-stop"))
            );
        }
    }

    // With an environment, every directory has an entry for its environment
    // config, before its base config, whether the file exists or not
    mod env_mode {
        use super::*;

        fn spec(version: &str) -> UnresolvedVersionSpec {
            UnresolvedVersionSpec::parse(version).unwrap()
        }

        async fn detect_with(
            root: &Path,
            dir: &str,
            strategy: DetectStrategy,
        ) -> (Option<UnresolvedVersionSpec>, Option<PathBuf>) {
            let tool = create_mocked_tool(root).await;
            let env = "ci".to_owned();
            let manager = ProtoFileManager::load(root.join(dir), None, Some(&env)).unwrap();
            let files = manager.get_config_files();
            let mut detector = Detector::new(&tool);
            let version = match strategy {
                DetectStrategy::FirstAvailable => {
                    detector.detect_version_first_available(&files).await
                }
                DetectStrategy::PreferPrototools => {
                    detector.detect_version_prefer_prototools(&files).await
                }
                DetectStrategy::OnlyPrototools => {
                    detector.detect_version_only_prototools(&files).await
                }
            };

            (version.unwrap(), detector.source)
        }

        async fn detect(
            root: &Path,
            dir: &str,
        ) -> (Option<UnresolvedVersionSpec>, Option<PathBuf>) {
            detect_with(root, dir, DetectStrategy::FirstAvailable).await
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn prefers_base_config_over_ecosystem_without_env_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "protostar = \"1.0.0\"");
            sandbox.create_file(".protostarrc", "2.0.0");

            assert_eq!(
                detect(sandbox.path(), "").await,
                (
                    Some(spec("1.0.0")),
                    Some(sandbox.path().join(".prototools"))
                )
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn prefers_base_config_over_ecosystem_when_env_config_has_no_version() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "protostar = \"1.0.0\"");
            sandbox.create_file(".prototools.ci", "other = \"3.0.0\"");
            sandbox.create_file(".protostarrc", "2.0.0");

            assert_eq!(
                detect(sandbox.path(), "").await,
                (
                    Some(spec("1.0.0")),
                    Some(sandbox.path().join(".prototools"))
                )
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn prefers_env_config_over_base_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "protostar = \"1.0.0\"");
            sandbox.create_file(".prototools.ci", "protostar = \"3.0.0\"");
            sandbox.create_file(".protostarrc", "2.0.0");

            assert_eq!(
                detect(sandbox.path(), "").await,
                (
                    Some(spec("3.0.0")),
                    Some(sandbox.path().join(".prototools.ci"))
                )
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn uses_ecosystem_without_a_config_version() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "other = \"1.0.0\"");
            sandbox.create_file(".protostarrc", "2.0.0");

            assert_eq!(
                detect(sandbox.path(), "").await,
                (
                    Some(spec("2.0.0")),
                    Some(sandbox.path().join(".protostarrc"))
                )
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn prefers_ecosystem_of_a_closer_directory() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "protostar = \"1.0.0\"");
            sandbox.create_file("a/.protostarrc", "2.0.0");

            assert_eq!(
                detect(sandbox.path(), "a").await,
                (
                    Some(spec("2.0.0")),
                    Some(sandbox.path().join("a/.protostarrc"))
                )
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn prefers_any_config_over_ecosystem_with_prefer_strategy() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "protostar = \"1.0.0\"");
            sandbox.create_file("a/.protostarrc", "2.0.0");

            assert_eq!(
                detect_with(sandbox.path(), "a", DetectStrategy::PreferPrototools).await,
                (
                    Some(spec("1.0.0")),
                    Some(sandbox.path().join(".prototools"))
                )
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn uses_closest_ecosystem_with_prefer_strategy() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "other = \"1.0.0\"");
            sandbox.create_file(".protostarrc", "3.0.0");
            sandbox.create_file("a/.protostarrc", "2.0.0");

            assert_eq!(
                detect_with(sandbox.path(), "a", DetectStrategy::PreferPrototools).await,
                (
                    Some(spec("2.0.0")),
                    Some(sandbox.path().join("a/.protostarrc"))
                )
            );
        }
    }

    // Only the home directory, store, and working directory are mapped
    // into the plugin's filesystem, and the sandbox root is none of them
    mod unmapped_paths {
        use super::*;

        fn create_env(root: &Path, working_dir: &str) -> ProtoEnvironment {
            let mut env = ProtoEnvironment::new_testing(root).unwrap();
            env.working_dir = root.join(working_dir);
            env
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn skips_parent_of_working_dir() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".protostarrc", "1.2.3");
            sandbox.create_file("a/.gitkeep", "");

            let tool = load_mocked_tool(create_env(sandbox.path(), "a")).await;
            let manager = ProtoFileManager::load(sandbox.path().join("a"), None, None).unwrap();

            assert!(
                !tool
                    .plugin
                    .virtual_paths
                    .iter()
                    .any(|(host, _)| sandbox.path().starts_with(host))
            );

            assert_eq!(
                Detector::new(&tool)
                    .detect_version_first_available(&manager.get_config_files())
                    .await
                    .unwrap(),
                None
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn reads_working_dir() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/.protostarrc", "1.2.3");

            let tool = load_mocked_tool(create_env(sandbox.path(), "a")).await;
            let dir = sandbox.path().join("a");

            assert_eq!(
                Detector::new(&tool)
                    .detect_version_from(&dir)
                    .await
                    .unwrap(),
                Some((
                    UnresolvedVersionSpec::parse("1.2.3").unwrap(),
                    dir.join(".protostarrc")
                ))
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn reads_file_within_home_dir() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".home/project/.protostarrc", "1.2.3");

            let tool = load_mocked_tool(create_env(sandbox.path(), "a")).await;
            let dir = sandbox.path().join(".home/project");

            assert_eq!(
                Detector::new(&tool)
                    .detect_version_from(&dir)
                    .await
                    .unwrap(),
                Some((
                    UnresolvedVersionSpec::parse("1.2.3").unwrap(),
                    dir.join(".protostarrc")
                ))
            );
        }
    }
}

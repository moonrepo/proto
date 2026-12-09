use proto_core::flow::resolve::{ProtoResolveError, Resolver, is_valid_alias_name};
use proto_core::{
    ProtoConfig, ProtoEnvironment, Tool, ToolContext, ToolSpec, load_tool_from_locator,
};
use starbase_sandbox::create_empty_sandbox;
use std::path::{Path, PathBuf};
use version_spec::{UnresolvedVersionSpec, VersionSpec};

async fn create_node(_root: &Path) -> Tool {
    load_tool_from_locator(
        ToolContext::parse("node").unwrap(),
        ProtoEnvironment::new().unwrap(),
        ProtoConfig::default()
            .builtin_plugins()
            .tools
            .get("node")
            .unwrap(),
    )
    .await
    .unwrap()
}

// The mocked tool implements `resolve_version`, mapping the aliases
// "stable" -> 5.0.0, "unstable" -> 6.0.0-rc.1, and "legacy" -> 4.10.15,
// while `load_versions` returns 1.0.0 through 5.10.15 plus 6.0.0 pre-releases
async fn create_mocked_tool(root: &Path) -> Tool {
    // Load configs from the sandbox, not the current directory
    let mut proto = ProtoEnvironment::new_testing(root).unwrap();
    proto.working_dir = root.to_path_buf();

    load_tool_from_locator(
        ToolContext::parse("protostar").unwrap(),
        proto,
        ProtoConfig::default()
            .builtin_plugins()
            .tools
            .get("protostar")
            .unwrap(),
    )
    .await
    .unwrap()
}

fn remote_versions_path(tool: &Tool, scope: Option<&str>) -> PathBuf {
    tool.inventory.dir.join(match scope {
        Some(scope) => format!("remote-versions-{scope}.json"),
        None => "remote-versions.json".into(),
    })
}

// Seed the remote versions cache for a scope, so that `load_versions` reads
// from it instead of calling the plugin, which lets us control the alias map
fn seed_remote_versions(tool: &Tool, scope: Option<&str>, contents: &str) {
    std::fs::create_dir_all(&tool.inventory.dir).unwrap();
    std::fs::write(remote_versions_path(tool, scope), contents).unwrap();
}

// The cache is only read for 12 hours, so backdate the file
// well beyond that to mark it as expired
fn expire_remote_versions(tool: &Tool, scope: Option<&str>) {
    let file = std::fs::File::options()
        .write(true)
        .open(remote_versions_path(tool, scope))
        .unwrap();

    file.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60 * 60 * 24))
        .unwrap();
}

mod resolver {
    use super::*;

    mod resolve_version {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn returns_already_resolved() {
            let sandbox = create_empty_sandbox();
            let tool = create_node(sandbox.path()).await;

            let mut spec = ToolSpec::new_resolved(VersionSpec::parse("20.0.0").unwrap());

            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, false)
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("20.0.0").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_exact_semantic_version() {
            let sandbox = create_empty_sandbox();
            let tool = create_node(sandbox.path()).await;

            let mut spec = ToolSpec::parse("20.0.0").unwrap();

            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, false)
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("20.0.0").unwrap());
            assert!(spec.is_resolved());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_partial_version_to_highest() {
            let sandbox = create_empty_sandbox();
            let tool = create_node(sandbox.path()).await;

            let mut spec = ToolSpec::parse("18").unwrap();

            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, false)
                .await
                .unwrap();

            // Should resolve to the highest 18.x.x
            let resolved = result.to_string();
            assert!(
                resolved.starts_with("18."),
                "Expected 18.x.x, got {resolved}"
            );
            assert!(spec.is_resolved());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_latest_alias() {
            let sandbox = create_empty_sandbox();
            let tool = create_node(sandbox.path()).await;

            let mut spec = ToolSpec::parse("latest").unwrap();

            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, false)
                .await
                .unwrap();

            // Should resolve to some concrete version
            assert!(spec.is_resolved());
            let resolved = result.to_string();
            assert!(
                !resolved.is_empty() && resolved != "latest",
                "Expected concrete version, got {resolved}"
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn canary_short_circuits() {
            let sandbox = create_empty_sandbox();
            let tool = create_node(sandbox.path()).await;

            let mut spec = ToolSpec::new(UnresolvedVersionSpec::Canary);

            // Canary should resolve immediately even with short_circuit=false
            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, false)
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::Canary);
            assert!(spec.is_resolved());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn fully_qualified_short_circuits_when_enabled() {
            let sandbox = create_empty_sandbox();
            let tool = create_node(sandbox.path()).await;

            let mut spec = ToolSpec::parse("20.0.0").unwrap();

            // With short_circuit=true, should return without loading remote versions
            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, true)
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("20.0.0").unwrap());
            assert!(spec.is_resolved());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn does_not_short_circuit_partial_versions() {
            let sandbox = create_empty_sandbox();
            let tool = create_node(sandbox.path()).await;

            let mut spec = ToolSpec::parse("20").unwrap();

            // Even with short_circuit=true, partial versions must be resolved
            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, true)
                .await
                .unwrap();

            let resolved = result.to_string();
            assert!(
                resolved.starts_with("20."),
                "Expected 20.x.x, got {resolved}"
            );
            assert!(spec.is_resolved());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_alias_remapped_by_plugin() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let mut spec = ToolSpec::parse("stable").unwrap();

            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, false)
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.0.0").unwrap());
            assert!(spec.is_resolved());
            assert_eq!(
                spec.get_resolved_version(),
                VersionSpec::parse("5.0.0").unwrap()
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn remaps_fully_qualified_versions_when_short_circuiting() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let mut spec = ToolSpec::parse("9.9.9").unwrap();

            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, true)
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.0.0").unwrap());
            assert!(spec.is_resolved());
            assert_eq!(
                spec.get_resolved_version(),
                VersionSpec::parse("5.0.0").unwrap()
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_alias_to_an_explicit_version_from_plugin() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let mut spec = ToolSpec::parse("explicit").unwrap();

            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, true)
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("7.7.7").unwrap());
            assert!(spec.is_resolved());
            assert!(!remote_versions_path(&tool, None).exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_requirement_to_highest_from_list() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let mut spec = ToolSpec::parse("5").unwrap();

            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, false)
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.10.15").unwrap());
            assert!(spec.is_resolved());
        }
    }

    mod resolve_version_candidate {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_aliases_remapped_by_plugin() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            for (alias, expected) in [
                ("stable", "5.0.0"),
                ("unstable", "6.0.0-rc.1"),
                ("legacy", "4.10.15"),
            ] {
                let result = Resolver::new(&tool)
                    .resolve_version_candidate(
                        &UnresolvedVersionSpec::parse(alias).unwrap(),
                        false,
                        false,
                    )
                    .await
                    .unwrap();

                assert_eq!(
                    result,
                    VersionSpec::parse(expected).unwrap(),
                    "alias: {alias}"
                );
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_latest_alias_from_list() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            // The plugin resolver doesn't handle "latest",
            // so it falls through to the loaded version list
            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("latest").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.10.15").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn short_circuits_fully_qualified_without_validation() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            // This version doesn't exist in the version list,
            // but short circuiting trusts it as-is
            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("999.999.999").unwrap(),
                    true,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("999.999.999").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn validates_fully_qualified_when_not_short_circuited() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("999.999.999").unwrap(),
                    false,
                    false,
                )
                .await;

            assert!(result.is_err());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_canary_without_validation() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            // Canary short circuits even when short_circuit=false
            let result = Resolver::new(&tool)
                .resolve_version_candidate(&UnresolvedVersionSpec::Canary, false, false)
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::Canary);
            assert!(!remote_versions_path(&tool, None).exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn errors_on_unknown_alias() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("nonexistent").unwrap(),
                    false,
                    false,
                )
                .await;

            assert!(result.is_err());
        }

        // The plugin resolver runs before short circuiting, so a fully qualified
        // version can still be remapped to another candidate. The mocked tool
        // remaps 9.9.9, which doesn't exist, to 5.0.0, which does
        #[tokio::test(flavor = "multi_thread")]
        async fn calls_the_plugin_resolver_for_fully_qualified_versions() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("9.9.9").unwrap(),
                    true,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.0.0").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn calls_the_plugin_resolver_for_fully_qualified_versions_when_not_short_circuited() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("9.9.9").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.0.0").unwrap());
        }

        // A remapped candidate that is fully qualified is trusted as-is,
        // so the available versions are never loaded
        #[tokio::test(flavor = "multi_thread")]
        async fn short_circuits_a_candidate_remapped_by_the_plugin() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("stable").unwrap(),
                    true,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.0.0").unwrap());
            assert!(!remote_versions_path(&tool, None).exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn loads_versions_for_a_remapped_candidate_when_not_short_circuited() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("stable").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.0.0").unwrap());
            assert!(remote_versions_path(&tool, None).exists());
        }

        // The mocked tool maps the "explicit" alias to 7.7.7, which doesn't
        // exist in the list of available versions
        #[tokio::test(flavor = "multi_thread")]
        async fn short_circuits_an_explicit_version_from_the_plugin() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("explicit").unwrap(),
                    true,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("7.7.7").unwrap());
            assert!(!remote_versions_path(&tool, None).exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn uses_an_explicit_version_from_the_plugin_without_validation() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("explicit").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("7.7.7").unwrap());
            assert!(!remote_versions_path(&tool, None).exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn errors_on_scoped_requirement_without_scoped_versions() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            // A scoped requirement only matches versions with the same
            // scope, and the mocked version list has none
            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("temurin-5").unwrap(),
                    false,
                    false,
                )
                .await;

            assert!(result.is_err());
        }
    }

    mod resolve_version_from_list {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_from_loaded_versions() {
            let sandbox = create_empty_sandbox();
            let tool = create_node(sandbox.path()).await;

            let mut resolver = Resolver::new(&tool);
            let candidate = UnresolvedVersionSpec::parse("20").unwrap();
            resolver.load_versions(&candidate).await.unwrap();

            let result = resolver
                .resolve_version_from_list(&candidate, false)
                .await
                .unwrap();

            let resolved = result.to_string();
            assert!(
                resolved.starts_with("20."),
                "Expected 20.x.x, got {resolved}"
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn returns_none_on_unknown_version() {
            let sandbox = create_empty_sandbox();
            let tool = create_node(sandbox.path()).await;

            let mut resolver = Resolver::new(&tool);
            // Load versions for a real range first
            let candidate = UnresolvedVersionSpec::parse("20").unwrap();
            resolver.load_versions(&candidate).await.unwrap();

            // Try to resolve a version that doesn't exist
            let bad_candidate = UnresolvedVersionSpec::parse("999.999.999").unwrap();
            let result = resolver
                .resolve_version_from_list(&bad_candidate, false)
                .await;

            assert!(result.is_none());
        }
    }

    mod load_versions {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn loads_remote_versions() {
            let sandbox = create_empty_sandbox();
            let tool = create_node(sandbox.path()).await;

            let mut resolver = Resolver::new(&tool);
            let initial = UnresolvedVersionSpec::parse("20").unwrap();

            resolver.load_versions(&initial).await.unwrap();

            // After loading, the data resolver should have versions
            let result = resolver.resolve_version_from_list(&initial, false).await;

            assert!(result.is_some());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn caches_versions_without_scope() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            Resolver::new(&tool)
                .load_versions(&UnresolvedVersionSpec::parse("5").unwrap())
                .await
                .unwrap();

            assert!(tool.inventory.dir.join("remote-versions.json").exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn loads_versions_when_the_cache_cant_be_written() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            // A file in place of the tool's directory fails the write on every
            // platform, even as root
            std::fs::create_dir_all(tool.inventory.dir.parent().unwrap()).unwrap();
            std::fs::write(&tool.inventory.dir, "").unwrap();

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("5").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.10.15").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn caches_versions_by_scope() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            Resolver::new(&tool)
                .load_versions(&UnresolvedVersionSpec::parse("temurin-5").unwrap())
                .await
                .unwrap();

            assert!(
                tool.inventory
                    .dir
                    .join("remote-versions-temurin.json")
                    .exists()
            );
            assert!(!tool.inventory.dir.join("remote-versions.json").exists());
        }
    }

    mod scoped_requirement_as_alias {
        use super::*;

        #[test]
        fn scoped_alias_names_parse_as_requirements() {
            // If these ever parse as aliases, the resolver work around
            // in `is_scoped_req_an_alias` is no longer necessary
            for value in ["next-12", "next-12.3"] {
                assert!(
                    matches!(
                        UnresolvedVersionSpec::parse(value).unwrap(),
                        UnresolvedVersionSpec::Requirement(_)
                    ),
                    "expected {value} to parse as a requirement"
                );
            }
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_scope_and_major_as_an_alias() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            // The version list has no "next" scoped versions, so this can only
            // resolve by treating "next-12" as an alias
            seed_remote_versions(
                &tool,
                Some("next"),
                r#"{
                    "aliases": { "next-12": "1.2.3" },
                    "versions": ["1.0.0", "1.2.3", "2.0.0"]
                }"#,
            );

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("next-12").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("1.2.3").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_scope_major_and_minor_as_an_alias() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            seed_remote_versions(
                &tool,
                Some("next"),
                r#"{
                    "aliases": { "next-12.3": "1.2.3" },
                    "versions": ["1.0.0", "1.2.3", "2.0.0"]
                }"#,
            );

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("next-12.3").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("1.2.3").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_an_alias_that_points_to_another_alias() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            seed_remote_versions(
                &tool,
                Some("next"),
                r#"{
                    "aliases": { "next-12": "stable-ish", "stable-ish": "1.2.3" },
                    "versions": ["1.0.0", "1.2.3", "2.0.0"]
                }"#,
            );

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("next-12").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("1.2.3").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_through_the_public_spec_entry_point() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            seed_remote_versions(
                &tool,
                Some("next"),
                r#"{
                    "aliases": { "next-12": "1.2.3" },
                    "versions": ["1.0.0", "1.2.3", "2.0.0"]
                }"#,
            );

            let mut spec = ToolSpec::parse("next-12").unwrap();

            let result = Resolver::new(&tool)
                .resolve_version(&mut spec, false)
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("1.2.3").unwrap());
            assert!(spec.is_resolved());
            assert_eq!(
                spec.get_resolved_version(),
                VersionSpec::parse("1.2.3").unwrap()
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn still_resolves_scoped_requirements_when_no_alias_matches() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            seed_remote_versions(
                &tool,
                Some("temurin"),
                r#"{
                    "versions": ["temurin-5.0.0", "temurin-5.1.0", "temurin-6.0.0"]
                }"#,
            );

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("temurin-5").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("temurin-5.1.0").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn prefers_the_scoped_requirement_over_an_unrelated_alias() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            // The alias is for a different major, so it must not be applied
            seed_remote_versions(
                &tool,
                Some("temurin"),
                r#"{
                    "aliases": { "temurin-6": "temurin-6.0.0" },
                    "versions": ["temurin-5.0.0", "temurin-5.1.0", "temurin-6.0.0"]
                }"#,
            );

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("temurin-5").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("temurin-5.1.0").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn errors_when_no_alias_and_no_scoped_versions_match() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            seed_remote_versions(
                &tool,
                Some("next"),
                r#"{
                    "aliases": { "next-13": "1.2.3" },
                    "versions": ["1.0.0", "1.2.3", "2.0.0"]
                }"#,
            );

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("next-12").unwrap(),
                    false,
                    false,
                )
                .await;

            assert!(result.is_err());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn does_not_apply_to_excluding_operators() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            seed_remote_versions(
                &tool,
                Some("next"),
                r#"{
                    "aliases": { "next-12": "1.2.3" },
                    "versions": ["1.0.0", "1.2.3", "2.0.0"]
                }"#,
            );

            // Resolving these to the alias would pick the excluded version
            for value in ["!=next-12", "<next-12", ">next-12"] {
                let result = Resolver::new(&tool)
                    .resolve_version_candidate(
                        &UnresolvedVersionSpec::parse(value).unwrap(),
                        false,
                        false,
                    )
                    .await;

                assert!(result.is_err(), "expected {value} to not resolve");
            }

            // While an explicit exact match still does
            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("=next-12").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("1.2.3").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn does_not_apply_to_unscoped_requirements() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            // An unscoped requirement has no scope to build an alias from,
            // so it resolves against the version list as usual
            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("5").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.10.15").unwrap());
        }

        async fn resolve_with_config_aliases(
            aliases: &str,
            seed: Option<(&str, &str)>,
            value: &str,
        ) -> Result<VersionSpec, ProtoResolveError> {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(
                ".prototools",
                format!("[tools.protostar.aliases]\n{aliases}"),
            );

            let tool = create_mocked_tool(sandbox.path()).await;

            if let Some((scope, contents)) = seed {
                seed_remote_versions(&tool, Some(scope), contents);
            }

            Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse(value).unwrap(),
                    false,
                    false,
                )
                .await
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_scope_and_major_as_a_config_alias() {
            let result = resolve_with_config_aliases(r#""lts-20" = "1.2.3""#, None, "lts-20").await;

            assert_eq!(result.unwrap(), VersionSpec::parse("1.2.3").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_scope_major_and_minor_as_a_config_alias() {
            let result =
                resolve_with_config_aliases(r#""lts-20.1" = "2.3.4""#, None, "lts-20.1").await;

            assert_eq!(result.unwrap(), VersionSpec::parse("2.3.4").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn resolves_a_config_alias_that_points_to_another_alias() {
            let result = resolve_with_config_aliases(
                "\"lts-20\" = \"work\"\nwork = \"3.4.5\"",
                None,
                "lts-20",
            )
            .await;

            assert_eq!(result.unwrap(), VersionSpec::parse("3.4.5").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn prefers_a_config_alias_over_the_plugins() {
            let result = resolve_with_config_aliases(
                r#""next-12" = "2.0.0""#,
                Some((
                    "next",
                    r#"{
                        "aliases": { "next-12": "1.2.3" },
                        "versions": ["1.0.0", "1.2.3", "2.0.0"]
                    }"#,
                )),
                "next-12",
            )
            .await;

            assert_eq!(result.unwrap(), VersionSpec::parse("2.0.0").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn still_resolves_scoped_requirements_when_no_config_alias_matches() {
            let result = resolve_with_config_aliases(
                r#""temurin-6" = "temurin-6.0.0""#,
                Some((
                    "temurin",
                    r#"{
                        "versions": ["temurin-5.0.0", "temurin-5.1.0", "temurin-6.0.0"]
                    }"#,
                )),
                "temurin-5",
            )
            .await;

            assert_eq!(
                result.unwrap(),
                VersionSpec::parse("temurin-5.1.0").unwrap()
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn does_not_apply_config_aliases_to_excluding_operators() {
            for value in ["!=lts-20", "<lts-20"] {
                let result =
                    resolve_with_config_aliases(r#""lts-20" = "1.2.3""#, None, value).await;

                assert!(result.is_err(), "expected {value} to not resolve");
            }
        }
    }

    mod alias_names {
        use super::*;

        #[test]
        fn accepts_names_looked_up_as_aliases() {
            for name in [
                "work", "my-alias", "a1", "lts/iron", "latest", "stable", "lts-20", "lts-20.1",
                "next-12",
            ] {
                assert!(is_valid_alias_name(name), "expected {name} to be valid");
            }
        }

        #[test]
        fn rejects_names_read_as_versions() {
            for name in [
                "",
                "x",
                "X",
                "*",
                "v1",
                "v1.2",
                "1",
                "1.2",
                "1.2.3",
                "^1",
                "~1",
                ">=1",
                "canary",
                "lts-20.1.2",
                "lts-x",
                "1 || 2",
                "-work",
            ] {
                assert!(!is_valid_alias_name(name), "expected {name} to be invalid");
            }
        }
    }

    // The mocked tool fails `load_versions` for the "unreachable"
    // scope, simulating a remote that can't be reached
    mod unreachable_remote {
        use super::*;

        #[tokio::test(flavor = "multi_thread")]
        async fn falls_back_to_the_expired_cache() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            seed_remote_versions(
                &tool,
                Some("unreachable"),
                r#"{
                    "versions": ["unreachable-1.0.0", "unreachable-1.5.0", "unreachable-2.0.0"]
                }"#,
            );
            expire_remote_versions(&tool, Some("unreachable"));

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("unreachable-1").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("unreachable-1.5.0").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn falls_back_to_expired_aliases() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            seed_remote_versions(
                &tool,
                Some("unreachable"),
                r#"{
                    "aliases": { "unreachable-1": "unreachable-1.5.0" },
                    "versions": ["unreachable-1.0.0", "unreachable-1.5.0"]
                }"#,
            );
            expire_remote_versions(&tool, Some("unreachable"));

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("unreachable-1").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("unreachable-1.5.0").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn does_not_write_the_expired_cache_back() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            seed_remote_versions(
                &tool,
                Some("unreachable"),
                r#"{
                    "versions": ["unreachable-1.0.0", "unreachable-1.5.0"]
                }"#,
            );
            expire_remote_versions(&tool, Some("unreachable"));

            Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("unreachable-1").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            // The cache must stay expired, otherwise it would be
            // continually refreshed while the remote is down
            assert!(
                tool.inventory
                    .load_remote_versions(false, Some("unreachable"))
                    .unwrap()
                    .is_none()
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn errors_when_there_is_no_cache() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("unreachable-1").unwrap(),
                    false,
                    false,
                )
                .await;

            // The original failure must be surfaced, and not
            // be masked as an unresolved version
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("Failed to call protostar plugin function load_versions"),
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn replaces_an_invalid_cache_with_the_loaded_versions() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            seed_remote_versions(&tool, None, "");

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("5").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.10.15").unwrap());
            assert!(
                tool.inventory
                    .load_remote_versions(false, None)
                    .unwrap()
                    .is_some_and(|data| !data.versions.is_empty())
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn falls_back_to_installed_versions_when_there_is_no_cache() {
            let sandbox = create_empty_sandbox();
            let mut tool = create_mocked_tool(sandbox.path()).await;

            tool.inventory.manifest.installed_versions.extend([
                VersionSpec::parse("unreachable-1.2.0").unwrap(),
                VersionSpec::parse("unreachable-1.4.0").unwrap(),
                VersionSpec::parse("unreachable-2.0.0").unwrap(),
            ]);

            // Also when the manifest isn't preferred (like installs)
            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("unreachable-1").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("unreachable-1.4.0").unwrap());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn errors_when_no_installed_version_satisfies() {
            let sandbox = create_empty_sandbox();
            let mut tool = create_mocked_tool(sandbox.path()).await;

            tool.inventory
                .manifest
                .installed_versions
                .insert(VersionSpec::parse("unreachable-2.0.0").unwrap());

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("unreachable-1").unwrap(),
                    false,
                    false,
                )
                .await;

            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("Failed to call protostar plugin function load_versions"),
            );
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn ignores_an_invalid_expired_cache() {
            let sandbox = create_empty_sandbox();
            let mut tool = create_mocked_tool(sandbox.path()).await;

            tool.inventory
                .manifest
                .installed_versions
                .insert(VersionSpec::parse("unreachable-1.2.0").unwrap());

            seed_remote_versions(&tool, Some("unreachable"), r#"{"versions": ["unre"#);
            expire_remote_versions(&tool, Some("unreachable"));

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("unreachable-1").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("unreachable-1.2.0").unwrap());
            assert!(!remote_versions_path(&tool, Some("unreachable")).exists());
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn does_not_use_the_expired_cache_when_loading_succeeds() {
            let sandbox = create_empty_sandbox();
            let tool = create_mocked_tool(sandbox.path()).await;

            // The plugin loads 1.0.0 - 5.10.15 for this scopeless
            // candidate, which must win over the expired cache
            seed_remote_versions(
                &tool,
                None,
                r#"{
                    "versions": ["9.9.9"]
                }"#,
            );
            expire_remote_versions(&tool, None);

            let result = Resolver::new(&tool)
                .resolve_version_candidate(
                    &UnresolvedVersionSpec::parse("5").unwrap(),
                    false,
                    false,
                )
                .await
                .unwrap();

            assert_eq!(result, VersionSpec::parse("5.10.15").unwrap());
        }
    }
}

// Builders and build commands are shell scripts
#![cfg(unix)]

use proto_core::flow::install::{InstallOptions, Installer, ProtoBuildError, ProtoInstallError};
use proto_core::utils::log::LogWriter;
use proto_core::{ProtoEnvironment, Tool, ToolContext, ToolSpec, load_tool_from_locator};
use proto_pdk_api::InstallStrategy;
use starbase_sandbox::{Sandbox, create_empty_sandbox};
use std::path::{Path, PathBuf};
use std::process::Command;
use version_spec::VersionSpec;

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "tag.gpgsign=false",
        ])
        .args(args)
        .current_dir(dir)
        .env("GIT_AUTHOR_NAME", "proto")
        .env("GIT_AUTHOR_EMAIL", "proto@example.com")
        .env("GIT_COMMITTER_NAME", "proto")
        .env("GIT_COMMITTER_EMAIL", "proto@example.com")
        .output()
        .unwrap();

    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// Create a repository with a commit and tag for each tag name, whose
// `build.sh` writes the repository and tag names to `built.txt` in the
// working directory (the install directory)
fn create_builder_repo(sandbox: &Sandbox, name: &str, tags: &[&str]) -> String {
    let dir = sandbox.path().join("repos").join(name);

    std::fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);

    for tag in tags {
        std::fs::write(
            dir.join("build.sh"),
            format!("#!/bin/sh\necho \"{name} {tag}\" > built.txt\n"),
        )
        .unwrap();

        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", tag]);
        git(&dir, &["tag", tag]);
    }

    // A shallow clone (`--depth`) requires a URL, not a path
    format!("file://{}", dir.display())
}

fn builder_instructions(url: &str, reference: Option<&str>) -> String {
    let reference = reference
        .map(|reference| format!(r#", reference = "{reference}""#))
        .unwrap_or_default();

    format!(
        r#"
  {{ type = "install-builder", instruction = {{ id = "test-builder", exe = "build.sh", git = {{ url = "{url}"{reference} }} }} }},
  {{ type = "run-command", instruction = {{ exe = "test-builder", builder = true }} }},
"#
    )
}

fn write_config(sandbox: &Sandbox, instructions: &str) {
    sandbox.create_file(
        ".prototools",
        format!(
            r#"
[tools.api-usage]
build-instructions = [{instructions}]
"#
        ),
    );
}

fn create_proto(sandbox: &Sandbox) -> ProtoEnvironment {
    let mut proto = ProtoEnvironment::new_testing(sandbox.path()).unwrap();
    proto.working_dir = sandbox.path().to_path_buf();
    proto
}

async fn load_tool(proto: &ProtoEnvironment) -> Tool {
    load_tool_from_locator(
        ToolContext::parse("api-usage").unwrap(),
        proto,
        warpgate::find_debug_locator("proto_api_usage")
            .expect("Test plugins not available. Run `just build-wasm` to build them!"),
    )
    .await
    .unwrap()
}

fn resolved_spec(version: &str) -> ToolSpec {
    let mut spec = ToolSpec::parse(version).unwrap();
    spec.resolve(VersionSpec::parse(version).unwrap());
    spec
}

fn build_options() -> InstallOptions {
    InstallOptions {
        force: true,
        log_writer: Some(LogWriter::default()),
        skip_prompts: true,
        skip_ui: true,
        strategy: InstallStrategy::BuildFromSource,
        ..Default::default()
    }
}

// Build with the current config, which is loaded fresh every time
async fn build(sandbox: &Sandbox, version: &str) -> (PathBuf, Result<(), ProtoInstallError>) {
    let proto = create_proto(sandbox);
    let tool = load_tool(&proto).await;
    let spec = resolved_spec(version);
    let installer = Installer::new(&tool, &spec);
    let result = installer.install(build_options()).await.map(|_| ());

    (installer.product_dir, result)
}

fn read_built(product_dir: &Path) -> String {
    std::fs::read_to_string(product_dir.join("built.txt"))
        .unwrap()
        .trim()
        .to_owned()
}

mod builders {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn clones_the_requested_reference() {
        let sandbox = create_empty_sandbox();
        let url = create_builder_repo(&sandbox, "a", &["v1", "v2"]);

        write_config(&sandbox, &builder_instructions(&url, Some("v1")));

        let (product_dir, result) = build(&sandbox, "1.0.0").await;

        result.unwrap();

        assert_eq!(read_built(&product_dir), "a v1");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn clones_the_default_branch_without_a_reference() {
        let sandbox = create_empty_sandbox();
        let url = create_builder_repo(&sandbox, "a", &["v1", "v2"]);

        write_config(&sandbox, &builder_instructions(&url, None));

        let (product_dir, result) = build(&sandbox, "1.0.0").await;

        result.unwrap();

        assert_eq!(read_built(&product_dir), "a v2");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn uses_a_changed_reference_or_url_on_the_next_build() {
        let sandbox = create_empty_sandbox();
        let url_a = create_builder_repo(&sandbox, "a", &["v1", "v2"]);
        let url_b = create_builder_repo(&sandbox, "b", &["v1", "v2"]);

        write_config(&sandbox, &builder_instructions(&url_a, Some("v1")));

        let (product_dir, result) = build(&sandbox, "1.0.0").await;

        result.unwrap();

        assert_eq!(read_built(&product_dir), "a v1");

        // The clone of the previous build is still in the temporary
        // directory, as only the manager clears it after installing
        write_config(&sandbox, &builder_instructions(&url_a, Some("v2")));

        let (product_dir, result) = build(&sandbox, "1.0.0").await;

        result.unwrap();

        assert_eq!(read_built(&product_dir), "a v2");

        write_config(&sandbox, &builder_instructions(&url_b, Some("v1")));

        let (product_dir, result) = build(&sandbox, "1.0.0").await;

        result.unwrap();

        assert_eq!(read_built(&product_dir), "b v1");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn doesnt_clone_into_the_shared_builders_dir() {
        let sandbox = create_empty_sandbox();
        let url = create_builder_repo(&sandbox, "a", &["v1"]);

        write_config(&sandbox, &builder_instructions(&url, None));

        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto).await;
        let spec = resolved_spec("1.0.0");
        let installer = Installer::new(&tool, &spec);

        installer.install(build_options()).await.unwrap();

        assert!(!proto.store.builders_dir.join("test-builder").exists());
        assert!(
            installer
                .temp_dir
                .join("builders/test-builder/build.sh")
                .exists()
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn runs_concurrent_builds_with_the_same_builder() {
        let sandbox = create_empty_sandbox();
        let url = create_builder_repo(&sandbox, "a", &["v1"]);

        write_config(&sandbox, &builder_instructions(&url, None));

        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto).await;
        let specs = ["1.0.0", "2.0.0", "3.0.0"].map(resolved_spec);
        let installers = specs.each_ref().map(|spec| Installer::new(&tool, spec));

        let results = tokio::join!(
            installers[0].install(build_options()),
            installers[1].install(build_options()),
            installers[2].install(build_options()),
        );

        for result in [results.0, results.1, results.2] {
            result.unwrap();
        }

        for installer in installers {
            assert_eq!(read_built(&installer.product_dir), "a v1");
        }
    }
}

mod env_vars {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn passes_env_vars_to_commands_without_setting_them_on_the_process() {
        let sandbox = create_empty_sandbox();

        write_config(
            &sandbox,
            r#"
  { type = "set-env-var", instruction = ["PROTO_TEST_BUILD_VAR", "build"] },
  { type = "set-env-var", instruction = ["PROTO_TEST_OWN_VAR", "build"] },
  { type = "run-command", instruction = { exe = "sh", args = ["-c", 'echo "$PROTO_TEST_BUILD_VAR $PROTO_TEST_OWN_VAR $PROTO_API_USAGE_VERSION" > env.txt'], env = { PROTO_TEST_OWN_VAR = "own" }, builder = false } },
"#,
        );

        let (product_dir, result) = build(&sandbox, "1.0.0").await;

        result.unwrap();

        // A command's own variables take precedence
        assert_eq!(
            std::fs::read_to_string(product_dir.join("env.txt"))
                .unwrap()
                .trim(),
            "build own *"
        );

        for name in [
            "PROTO_TEST_BUILD_VAR",
            "PROTO_TEST_OWN_VAR",
            "PROTO_API_USAGE_VERSION",
        ] {
            assert!(std::env::var_os(name).is_none(), "{name} should not be set");
        }
    }
}

mod insecure_urls {
    use super::*;

    // Every build first runs a command that creates a file in the sandbox,
    // so that a test can tell whether the build started
    fn write_insecure_config(sandbox: &Sandbox, instruction: &str, source: &str, settings: &str) {
        sandbox.create_file(
            ".prototools",
            format!(
                r#"
[settings.http]
retry-count = 0
{settings}

[tools.api-usage]
build-instructions = [
  {{ type = "run-command", instruction = {{ exe = "touch", args = ["{marker}"], builder = false }} }},
  {instruction}
]
{source}
"#,
                marker = started_marker(sandbox).display(),
            ),
        );
    }

    fn started_marker(sandbox: &Sandbox) -> PathBuf {
        sandbox.path().join("started.txt")
    }

    fn is_insecure_url_error(error: &ProtoInstallError, expected: &str) -> bool {
        matches!(
            error,
            ProtoInstallError::Build(error)
                if matches!(&**error, ProtoBuildError::InsecureUrl { url, .. } if url == expected)
        )
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_for_an_insecure_request_script_url() {
        let sandbox = create_empty_sandbox();

        write_insecure_config(
            &sandbox,
            r#"{ type = "request-script", instruction = "http://example.invalid/script.sh" }"#,
            "",
            "",
        );

        let (_, result) = build(&sandbox, "1.0.0").await;
        let error = result.unwrap_err();

        assert!(
            is_insecure_url_error(&error, "http://example.invalid/script.sh"),
            "{error}"
        );
        assert!(!started_marker(&sandbox).exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_for_an_insecure_builder_url() {
        let sandbox = create_empty_sandbox();

        write_insecure_config(
            &sandbox,
            r#"{ type = "install-builder", instruction = { id = "test-builder", exe = "build.sh", git = { url = "http://example.invalid/builder.git" } } }"#,
            "",
            "",
        );

        let (_, result) = build(&sandbox, "1.0.0").await;
        let error = result.unwrap_err();

        assert!(
            is_insecure_url_error(&error, "http://example.invalid/builder.git"),
            "{error}"
        );
        assert!(!started_marker(&sandbox).exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_for_an_insecure_source_url() {
        for (source, url) in [
            (
                r#"build-source = { type = "archive", url = "http://example.invalid/source.tar.gz" }"#,
                "http://example.invalid/source.tar.gz",
            ),
            (
                r#"build-source = { type = "git", url = "http://example.invalid/source.git" }"#,
                "http://example.invalid/source.git",
            ),
        ] {
            let sandbox = create_empty_sandbox();

            write_insecure_config(&sandbox, "", source, "");

            let (_, result) = build(&sandbox, "1.0.0").await;
            let error = result.unwrap_err();

            assert!(is_insecure_url_error(&error, url), "{error}");
            assert!(!started_marker(&sandbox).exists());
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_rewritten_to_an_insecure_url() {
        let sandbox = create_empty_sandbox();

        write_insecure_config(
            &sandbox,
            r#"{ type = "request-script", instruction = "https://example.invalid/script.sh" }"#,
            r#"build-source = { type = "archive", url = "https://example.invalid/source.tar.gz" }"#,
            r#"
[settings.url-rewrites]
"^https://example\\.invalid/script" = "http://mirror.invalid/script"
"#,
        );

        let (_, result) = build(&sandbox, "1.0.0").await;
        let error = result.unwrap_err();

        assert!(
            is_insecure_url_error(&error, "http://mirror.invalid/script.sh"),
            "{error}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn builds_with_insecure_urls_when_allowed() {
        let sandbox = create_empty_sandbox();

        write_insecure_config(
            &sandbox,
            r#"{ type = "request-script", instruction = "http://example.invalid/script.sh" }"#,
            "",
            "allow-insecure-urls = true",
        );

        let (_, result) = build(&sandbox, "1.0.0").await;
        let error = result.unwrap_err();

        // The script is requested, but the host doesn't exist
        assert!(
            !is_insecure_url_error(&error, "http://example.invalid/script.sh"),
            "{error}"
        );
        assert!(started_marker(&sandbox).exists());
    }
}

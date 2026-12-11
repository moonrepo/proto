#[cfg(not(windows))]
mod install_one_backend {
    use proto_core::test_utils::*;
    use proto_core::{ToolContext, ToolSpec, UnresolvedVersionSpec};
    use starbase_sandbox::predicates::prelude::*;

    // Tests that install use act, which downloads about 7 MB from GitHub releases.
    // Zig downloads 45 MB from ziglang.org, which is rate limited per connection,
    // so each install took minutes and timed out in CI.
    #[test]
    fn installs_and_uninstalls_asdf_tool() {
        let sandbox = create_empty_proto_sandbox();
        let tool_dir = sandbox.path().join(".proto/tools/act/0.2.70");

        assert!(!tool_dir.exists());

        // Install
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("asdf:act").arg("0.2.70");
            })
            .success();

        assert!(tool_dir.exists());

        assert.stdout(predicate::str::contains(
            "asdf:act 0.2.70 has been installed",
        ));

        // Uninstall
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("uninstall")
                    .arg("asdf:act")
                    .arg("0.2.70")
                    .arg("--yes");
            })
            .success();

        assert!(!tool_dir.exists());

        assert.stdout(predicate::str::contains(
            "asdf:act 0.2.70 has been uninstalled!",
        ));
    }

    #[test]
    fn installs_and_pins_backend() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install")
                    .arg("asdf:act")
                    .arg("0.2.70")
                    .arg("--pin")
                    .arg("local");
            })
            .success();

        let config = load_config(sandbox.path());

        assert_eq!(
            config
                .versions
                .get(&ToolContext::parse("asdf:act").unwrap())
                .unwrap(),
            &ToolSpec::new(UnresolvedVersionSpec::parse("0.2.70").unwrap())
        );
    }

    #[test]
    fn installs_with_shortname() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[tools."asdf:newrelic"]
asdf-shortname = "newrelic-cli"
"#,
        );

        let tool_dir = sandbox.path().join(".proto/tools/newrelic/0.97.0");

        assert!(!tool_dir.exists());

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("asdf:newrelic").arg("0.97.0");
            })
            .success();

        assert!(tool_dir.exists());

        assert.stdout(predicate::str::contains(
            "asdf:newrelic 0.97.0 has been installed",
        ));
    }

    #[test]
    fn installs_with_custom_repo() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(
            ".prototools",
            r#"
[tools."asdf:newrelic"]
asdf-repository = "https://github.com/NeoHsu/asdf-newrelic-cli"
"#,
        );

        let tool_dir = sandbox.path().join(".proto/tools/newrelic/0.97.0");

        assert!(!tool_dir.exists());

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("asdf:newrelic").arg("0.97.0");
            })
            .success();

        assert!(tool_dir.exists());

        assert.stdout(predicate::str::contains(
            "asdf:newrelic 0.97.0 has been installed",
        ));
    }
}

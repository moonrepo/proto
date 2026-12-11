use proto_core::test_utils::*;
use starbase_sandbox::predicates::prelude::*;

mod plugin_info {
    use super::*;

    // Windows doesn't support asdf. Installs act instead of zig, as zig's
    // download from ziglang.org is slow enough to time out in CI.
    #[cfg(not(windows))]
    #[test]
    fn supports_tools_with_a_backend() {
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

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("plugin").arg("info").arg("asdf:act");
        });

        assert.success().stdout(
            predicate::str::contains("asdf:act")
                .and(predicate::str::contains("Backend"))
                .and(predicate::str::contains("Inventory"))
                .and(predicate::str::contains("0.2.70")),
        );

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("plugin").arg("info").arg("asdf:act").arg("--json");
        });
        let stdout = assert.stdout();
        assert.success();
        let output: serde_json::Value = serde_json::from_str(&stdout).unwrap();

        assert_eq!(output["context"], "asdf:act");
        assert_eq!(output["id"], "act");
        assert!(
            output["exe_file"]
                .as_str()
                .is_some_and(|file| file.contains("act/0.2.70"))
        );
    }
}

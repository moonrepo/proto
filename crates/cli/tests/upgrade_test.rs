#[cfg(unix)]
mod upgrade {
    use proto_core::test_utils::*;
    use proto_shim::get_exe_file_name;
    use starbase_sandbox::predicates::prelude::*;

    // Routes every request through a proxy that refuses connections,
    // so that any request to GitHub fails
    fn block_network(cmd: &mut starbase_sandbox::assert_cmd::Command) {
        cmd.env("PROTO_OFFLINE", "false")
            .env("HTTP_PROXY", "http://127.0.0.1:1")
            .env("HTTPS_PROXY", "http://127.0.0.1:1")
            .env_remove("NO_PROXY")
            .env_remove("no_proxy");
    }

    #[test]
    fn upgrades_to_a_version() {
        let sandbox = create_empty_proto_sandbox();
        let main_exe = get_exe_file_name("proto");
        let shim_exe = get_exe_file_name("proto-shim");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("upgrade").arg("0.39.0");
            })
            .success();

        assert!(sandbox.path().join(".proto/bin").join(main_exe).exists());
        assert!(sandbox.path().join(".proto/bin").join(shim_exe).exists());
    }

    #[test]
    fn fetches_latest_version_without_a_target() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("upgrade").arg("--check");
                block_network(cmd);
            })
            .failure();

        assert.stderr(predicate::str::contains(
            "api.github.com/repos/moonrepo/proto/releases/latest",
        ));
    }

    #[test]
    fn doesnt_fetch_latest_version_with_a_target() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("upgrade").arg("0.39.0").arg("--check");
                block_network(cmd);
            })
            .success();

        assert.stdout(predicate::str::contains(
            "An explicit version of proto will be used",
        ));
    }
}

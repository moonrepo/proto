#[cfg(unix)]
mod upgrade {
    use proto_core::test_utils::*;
    use proto_shim::get_exe_file_name;
    use starbase_sandbox::assert_cmd::{Command, assert::Assert};
    use starbase_sandbox::predicates::prelude::*;
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    // Copies the proto binary into a directory of the sandbox, as upgrading
    // replaces the running executable, and only within the store
    fn copy_proto(sandbox: &ProtoSandbox, dir: &str) -> PathBuf {
        let exe = sandbox.path().join(dir).join(get_exe_file_name("proto"));

        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::copy(env!("CARGO_BIN_EXE_proto"), &exe).unwrap();

        exe
    }

    fn run_proto(sandbox: &ProtoSandbox, exe: &Path, handler: impl FnOnce(&mut Command)) -> Assert {
        let mut cmd = Command::new(exe);
        cmd.current_dir(sandbox.path());
        cmd.timeout(Duration::from_secs(sandbox.settings.timeout));
        cmd.envs(&sandbox.settings.env);

        handler(&mut cmd);

        cmd.assert()
    }

    // Routes every request through a proxy that refuses connections,
    // so that any request to GitHub fails
    fn block_network(cmd: &mut Command) {
        cmd.env("PROTO_OFFLINE", "false")
            .env("HTTP_PROXY", "http://127.0.0.1:1")
            .env("HTTPS_PROXY", "http://127.0.0.1:1")
            .env_remove("NO_PROXY")
            .env_remove("no_proxy");
    }

    #[test]
    fn upgrades_to_a_version() {
        let sandbox = create_empty_proto_sandbox();
        let exe = copy_proto(&sandbox, ".proto/bin");

        run_proto(&sandbox, &exe, |cmd| {
            cmd.arg("upgrade").arg("0.39.0");
        })
        .success();

        run_proto(&sandbox, &exe, |cmd| {
            cmd.arg("--version");
        })
        .success()
        .stdout(predicate::str::contains("proto 0.39.0"));

        // Without temporary or backup files
        let mut files = fs::read_dir(sandbox.path().join(".proto/bin"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
            .collect::<Vec<_>>();
        files.sort();

        assert_eq!(files, ["proto", "proto-shim"]);
    }

    #[test]
    fn refuses_an_executable_outside_the_store() {
        let sandbox = create_empty_proto_sandbox();
        let exe = copy_proto(&sandbox, "other/bin");
        let size = fs::metadata(&exe).unwrap().len();

        run_proto(&sandbox, &exe, |cmd| {
            cmd.arg("upgrade").arg("0.39.0");
            block_network(cmd);
        })
        .failure()
        .stderr(predicate::str::contains("Unable to upgrade proto"))
        .stderr(predicate::str::contains("other/bin"));

        assert_eq!(fs::metadata(&exe).unwrap().len(), size);
        assert!(!sandbox.path().join(".proto/bin").exists());
        assert!(!sandbox.path().join(".proto/tools/proto").exists());
    }

    #[test]
    fn checks_an_executable_outside_the_store() {
        let sandbox = create_empty_proto_sandbox();
        let exe = copy_proto(&sandbox, "other/bin");

        run_proto(&sandbox, &exe, |cmd| {
            cmd.arg("upgrade").arg("0.39.0").arg("--check");
            block_network(cmd);
        })
        .success()
        .stdout(predicate::str::contains(
            "An explicit version of proto will be used",
        ));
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

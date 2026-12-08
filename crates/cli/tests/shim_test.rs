use proto_core::test_utils::*;
use starbase_sandbox::{assert_snapshot, get_assert_output, locate_fixture};
use std::path::PathBuf;

mod shim_bin {
    use super::*;

    fn get_fixture(name: &str) -> PathBuf {
        locate_fixture("shim").join(name)
    }

    #[test]
    fn standard_output() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("--pin");
            })
            .success();

        let mut shim = create_shim_command(sandbox.path(), "node");
        shim.arg(get_fixture("shim-standard.mjs"));
        shim.env_remove("PROTO_LOG");

        let assert = shim.assert();

        assert_snapshot!(get_assert_output(&assert));
    }

    #[test]
    fn waits_for_timeout() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("--pin");
            })
            .success();

        let mut shim = create_shim_command(sandbox.path(), "node");
        shim.arg(get_fixture("shim-timeout.mjs"));
        shim.env_remove("PROTO_LOG");

        let assert = shim.assert();

        assert_snapshot!(get_assert_output(&assert));
    }

    #[test]
    fn waits_for_top_level_await() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("--pin");
            })
            .success();

        let mut shim = create_shim_command(sandbox.path(), "node");
        shim.arg(get_fixture("shim-tla.mjs"));
        shim.env_remove("PROTO_LOG");

        let assert = shim.assert();

        assert_snapshot!(get_assert_output(&assert));
    }

    #[test]
    fn handles_stdin_piped_data() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("--pin");
            })
            .success();

        let mut shim = create_shim_command(sandbox.path(), "node");
        shim.arg(get_fixture("shim-piped-stdin.mjs"));
        shim.env_remove("PROTO_LOG");
        shim.write_stdin("this data comes from stdin");

        let assert = shim.assert();

        assert_snapshot!(get_assert_output(&assert));
    }

    #[test]
    fn handles_file_piped_data() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("--pin");
            })
            .success();

        let mut shim = create_shim_command(sandbox.path(), "node");
        shim.arg(get_fixture("shim-piped-stdin.mjs"));
        shim.env_remove("PROTO_LOG");
        shim.pipe_stdin(get_fixture("piped-data.txt")).unwrap();

        let assert = shim.assert();

        assert_snapshot!(get_assert_output(&assert));
    }

    #[test]
    fn handles_exit_codes() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("--pin");
            })
            .success();

        let mut shim = create_shim_command(sandbox.path(), "node");
        shim.arg(get_fixture("shim-code-0.mjs"));
        shim.assert().code(0);

        let mut shim = create_shim_command(sandbox.path(), "node");
        shim.arg(get_fixture("shim-code-1.mjs"));
        shim.assert().code(1);
    }

    #[test]
    #[cfg(not(windows))]
    fn handles_signals() {
        use shared_child::SharedChild;
        use shared_child::unix::SharedChildExt;
        use std::os::unix::process::ExitStatusExt;

        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("--pin");
            })
            .success();

        let mut shim = create_shim_command_std(sandbox.path(), "node");
        shim.arg(get_fixture("shim-signal.mjs"));
        shim.env_remove("PROTO_LOG");

        // Interrupt / SIGINT
        let child = SharedChild::spawn(&mut shim).unwrap();
        child.send_signal(2).unwrap();

        assert_eq!(child.wait().unwrap().signal().unwrap(), 2);

        // Terminate / SIGTERM
        let child = SharedChild::spawn(&mut shim).unwrap();
        child.send_signal(15).unwrap();

        assert_eq!(child.wait().unwrap().signal().unwrap(), 15);

        // Hangup / SIGHUP
        let child = SharedChild::spawn(&mut shim).unwrap();
        child.send_signal(1).unwrap();

        assert_eq!(child.wait().unwrap().signal().unwrap(), 1);
    }

    #[test]
    #[cfg(windows)]
    fn works_with_a_different_casing() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("--pin");
            })
            .success();

        let mut shim =
            std::process::Command::new(sandbox.path().join(".proto/shims").join("nOde.EXE"));
        shim.env("PROTO_LOG", "trace");
        shim.env("PROTO_HOME", sandbox.path().join(".proto"));
        shim.env("PROTO_NODE_VERSION", "latest");
        shim.arg(get_fixture("shim-code-0.mjs"));

        let mut cmd = starbase_sandbox::assert_cmd::Command::from_std(shim);
        cmd.assert().success();
    }

    #[test]
    #[cfg(windows)]
    fn kills_the_tool_when_the_shim_is_killed() {
        use std::process::Command;
        use std::thread::sleep;
        use std::time::{Duration, Instant};

        let is_running = |pid: &str| {
            let output = Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
                .output()
                .unwrap();

            String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
        };

        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("--pin");
            })
            .success();

        let pid_file = sandbox.path().join("node.pid");
        let mut shim = create_shim_command_std(sandbox.path(), "node");
        shim.arg(get_fixture("shim-pid.mjs"));
        shim.arg(&pid_file);
        shim.env_remove("PROTO_LOG");

        let mut child = shim.spawn().unwrap();

        // Wait for the tool (not proto) to start
        let started = Instant::now();
        let pid = loop {
            if let Ok(pid) = std::fs::read_to_string(&pid_file)
                && !pid.trim().is_empty()
            {
                break pid.trim().to_owned();
            }

            assert!(
                started.elapsed() < Duration::from_secs(60),
                "tool did not start"
            );

            sleep(Duration::from_millis(100));
        };

        assert!(is_running(&pid));

        // Terminate only the shim, like `taskkill /F` or Node.js `subprocess.kill()`
        child.kill().unwrap();
        child.wait().unwrap();

        let killed = Instant::now();

        while is_running(&pid) && killed.elapsed() < Duration::from_secs(10) {
            sleep(Duration::from_millis(100));
        }

        let still_running = is_running(&pid);

        if still_running {
            let _ = Command::new("taskkill").args(["/F", "/PID", &pid]).output();
        }

        assert!(!still_running, "tool should be terminated with the shim");
    }
}

// Shims are named after executables, which are case-sensitive on Unix
#[cfg(unix)]
mod shim_name {
    use super::*;
    use proto_core::warpgate::{PluginLocator, find_debug_locator};
    use starbase_sandbox::predicates::prelude::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn runs_tools_with_mixed_case_names() {
        let sandbox = create_empty_proto_sandbox();
        let plugin = match find_debug_locator("proto_mocked_tool")
            .expect("Test plugins not available. Run `just build-wasm` to build them!")
        {
            PluginLocator::File(file) => file.file,
            _ => unreachable!(),
        };

        sandbox.create_file(
            ".prototools",
            format!(
                r#"
MockStar = "1.0.0"

[plugins.tools]
MockStar = "{plugin}"
"#
            ),
        );

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("MockStar").arg("1.0.0");
            })
            .success();

        // The mocked executables are empty files, so make them print their name
        let install_dir = sandbox.path().join(".proto/tools/MockStar/1.0.0");

        for exe in [
            install_dir.join("MockStar"),
            install_dir.join("lib/MockStarx"),
        ] {
            std::fs::write(&exe, "#!/bin/sh\necho \"ran $(basename \"$0\")\"\n").unwrap();
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        for name in ["MockStar", "MockStarx"] {
            let mut shim = create_shim_command(sandbox.path(), name);
            shim.env("PATH", "/usr/bin:/bin");
            shim.current_dir(sandbox.path());

            shim.assert()
                .success()
                .stdout(predicate::str::contains(format!("ran {name}\n")));
        }
    }
}

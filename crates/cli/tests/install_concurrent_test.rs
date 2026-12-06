use proto_core::test_utils::*;
use starbase_sandbox::create_command_with_name;
use starbase_utils::{fs, hash};
use std::path::PathBuf;
use std::process::Output;
use std::thread;
use std::time::Duration;

// Concurrent installs of the same resolved version must block each other
// through a lock on the version-keyed temp directory, and only the first
// process to acquire it should do the actual work. These tests hold that
// lock up front so that every spawned process reaches it before any of
// them can finish. See issue #1063.
mod install_concurrent {
    use super::*;

    fn get_version_temp_dir(sandbox: &ProtoSandbox, version: &str) -> PathBuf {
        sandbox
            .path()
            .join(".proto/temp/protostar")
            .join(hash::base64::from_bytes(version))
    }

    fn spawn_install(sandbox: &ProtoSandbox, req: &str) -> thread::JoinHandle<Output> {
        let mut cmd = create_command_with_name(sandbox.path(), "proto", &sandbox.settings);
        cmd.arg("install").arg("protostar").arg(req);

        thread::spawn(move || cmd.output().unwrap())
    }

    fn join_and_count_installs(children: Vec<thread::JoinHandle<Output>>) -> usize {
        let mut installs = 0;

        for child in children {
            let output = child.join().unwrap();

            assert!(
                output.status.success(),
                "install process failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );

            installs += String::from_utf8_lossy(&output.stderr)
                .matches("Installing tool natively")
                .count();
        }

        installs
    }

    #[test]
    fn only_one_process_installs_when_racing_the_same_version() {
        let sandbox = create_empty_proto_sandbox();

        let mut lock = fs::lock_directory(get_version_temp_dir(&sandbox, "5.0.0")).unwrap();

        let children = (0..3)
            .map(|_| spawn_install(&sandbox, "5.0.0"))
            .collect::<Vec<_>>();

        // Give every process time to start and block on the lock
        thread::sleep(Duration::from_secs(3));

        lock.unlock().unwrap();

        assert_eq!(join_and_count_installs(children), 1);

        assert!(sandbox.path().join(".proto/tools/protostar/5.0.0").exists());
    }

    #[test]
    fn different_version_reqs_share_the_install_lock() {
        let sandbox = create_empty_proto_sandbox();

        // Both requirements resolve to version 5.10.15, so both processes
        // must derive the same lock even though the requirement strings
        // (and thus their hashes) differ
        let mut lock = fs::lock_directory(get_version_temp_dir(&sandbox, "5.10.15")).unwrap();

        let children = ["5.10.15", "~5"]
            .into_iter()
            .map(|req| spawn_install(&sandbox, req))
            .collect::<Vec<_>>();

        thread::sleep(Duration::from_secs(3));

        lock.unlock().unwrap();

        assert_eq!(join_and_count_installs(children), 1);

        assert!(
            sandbox
                .path()
                .join(".proto/tools/protostar/5.10.15")
                .exists()
        );
    }
}

// Installs of different versions take different locks, so they run in
// parallel and both record themselves in the tool's manifest. These tests
// hold one install mid-download (through a gated download server) while
// other commands change the manifest, so that the held install writes
// its manifest last.
mod install_concurrent_manifest {
    use super::*;
    use proto_core::ToolManifest;
    use proto_core::warpgate::{PluginLocator, find_debug_locator};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};

    struct GatedServer {
        // Receives the path of a gated request once it has arrived
        arrived: mpsc::Receiver<String>,
        // Gated requests are answered once this is opened
        gate: Arc<(Mutex<bool>, std::sync::Condvar)>,
        url: String,
    }

    impl GatedServer {
        fn wait_for_gated_request(&self) -> String {
            self.arrived
                .recv_timeout(Duration::from_secs(60))
                .expect("gated download was never requested")
        }

        fn open_gate(&self) {
            let (open, cvar) = &*self.gate;
            *open.lock().unwrap() = true;
            cvar.notify_all();
        }
    }

    // Serve each request with its path as the body, but hold requests
    // whose path contains `gated` until the gate is opened.
    fn spawn_gated_server(gated: &'static str) -> GatedServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = mpsc::channel();
        let gate = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let server_gate = Arc::clone(&gate);

        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    break;
                };
                let tx = tx.clone();
                let gate = Arc::clone(&server_gate);

                thread::spawn(move || {
                    let mut request = Vec::new();
                    let mut buffer = [0u8; 1024];

                    while let Ok(bytes) = stream.read(&mut buffer) {
                        request.extend_from_slice(&buffer[..bytes]);

                        if bytes == 0 || request.windows(4).any(|w| w == b"\r\n\r\n") {
                            break;
                        }
                    }

                    let request = String::from_utf8_lossy(&request);
                    let path = request.split(' ').nth(1).unwrap_or_default().to_owned();

                    if path.contains(gated) {
                        let _ = tx.send(path.clone());

                        let (open, cvar) = &*gate;
                        let mut open = open.lock().unwrap();

                        while !*open {
                            open = cvar.wait(open).unwrap();
                        }
                    }

                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{path}",
                        path.len(),
                    );
                });
            }
        });

        GatedServer {
            arrived: rx,
            gate,
            url: format!("http://{addr}"),
        }
    }

    fn create_sandbox(server: &GatedServer) -> ProtoSandbox {
        let sandbox = create_empty_proto_sandbox();
        let plugin = match find_debug_locator("proto_api_usage")
            .expect("Test plugins not available. Run `just build-wasm` to build them!")
        {
            PluginLocator::File(file) => file.file.replace('\\', "/"),
            _ => unreachable!(),
        };

        sandbox.create_file(
            ".prototools",
            format!(
                r#"
[plugins.tools]
api-usage = "{plugin}"

[settings]
builtin-backends = false
builtin-tools = false

[tools.api-usage]
prebuilt-url = "{}"
"#,
                server.url,
            ),
        );

        sandbox
    }

    fn spawn_command(sandbox: &ProtoSandbox, args: &[&str]) -> thread::JoinHandle<Output> {
        let mut cmd = create_command_with_name(sandbox.path(), "proto", &sandbox.settings);
        cmd.args(args);

        thread::spawn(move || cmd.output().unwrap())
    }

    fn run_command(sandbox: &ProtoSandbox, args: &[&str]) {
        let output = spawn_command(sandbox, args).join().unwrap();

        assert!(
            output.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn join_command(handle: thread::JoinHandle<Output>) {
        let output = handle.join().unwrap();

        assert!(
            output.status.success(),
            "held command failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    fn load_versions(sandbox: &ProtoSandbox) -> Vec<String> {
        ToolManifest::load_from(sandbox.path().join(".proto/tools/api-usage"))
            .unwrap()
            .installed_versions
            .iter()
            .map(|version| version.to_string())
            .collect()
    }

    #[test]
    fn keeps_both_versions_when_installing_different_versions_in_parallel() {
        let server = spawn_gated_server("/1.0.0/");
        let sandbox = create_sandbox(&server);

        let held = spawn_command(&sandbox, &["install", "api-usage", "1.0.0"]);

        server.wait_for_gated_request();

        // Install another version while the first is downloading
        run_command(&sandbox, &["install", "api-usage", "1.1.0"]);

        assert_eq!(load_versions(&sandbox), ["1.1.0"]);

        server.open_gate();
        join_command(held);

        assert_eq!(load_versions(&sandbox), ["1.0.0", "1.1.0"]);
        assert!(sandbox.path().join(".proto/tools/api-usage/1.0.0").exists());
        assert!(sandbox.path().join(".proto/tools/api-usage/1.1.0").exists());
    }

    #[test]
    fn doesnt_restore_a_version_uninstalled_during_an_install() {
        let server = spawn_gated_server("/1.0.0/");
        let sandbox = create_sandbox(&server);

        run_command(&sandbox, &["install", "api-usage", "1.1.0"]);

        let held = spawn_command(&sandbox, &["install", "api-usage", "1.0.0"]);

        server.wait_for_gated_request();

        // Uninstall the other version while the first is downloading
        run_command(&sandbox, &["uninstall", "api-usage", "1.1.0", "--yes"]);

        assert!(load_versions(&sandbox).is_empty());

        server.open_gate();
        join_command(held);

        assert_eq!(load_versions(&sandbox), ["1.0.0"]);
        assert!(!sandbox.path().join(".proto/tools/api-usage/1.1.0").exists());
    }

    fn load_locked_specs(sandbox: &ProtoSandbox) -> Vec<String> {
        proto_core::ProtoLock::load(sandbox.path().join(".protolock"))
            .unwrap()
            .tools
            .get("api-usage")
            .map(|records| {
                records
                    .iter()
                    .map(|record| record.spec.as_ref().unwrap().to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn keeps_both_lockfile_records_when_installing_different_versions_in_parallel() {
        let server = spawn_gated_server("/1.0.0/");
        let sandbox = create_sandbox(&server);

        let config = std::fs::read_to_string(sandbox.path().join(".prototools")).unwrap();

        sandbox.create_file(
            ".prototools",
            config.replace("[settings]\n", "[settings]\nlockfile = true\n"),
        );

        let held = spawn_command(&sandbox, &["install", "api-usage", "1.0.0"]);

        server.wait_for_gated_request();

        // Install another version while the first is downloading, after the
        // first loaded the lockfile
        run_command(&sandbox, &["install", "api-usage", "1.1.0"]);

        assert_eq!(load_locked_specs(&sandbox), ["1.1.0"]);

        server.open_gate();
        join_command(held);

        assert_eq!(load_locked_specs(&sandbox), ["1.0.0", "1.1.0"]);
    }

    #[test]
    fn records_a_version_installed_by_another_project_while_waiting() {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};

        let server = spawn_gated_server("/1.0.0/");
        let sandbox = create_sandbox(&server);
        let project_dir = sandbox.path().join("project");
        // Joined one component at a time, so it has the same separators as
        // the logged path on Windows
        let install_lock = sandbox
            .path()
            .join(".proto")
            .join("temp")
            .join("api-usage")
            .join(hash::base64::from_bytes("1.0.0"))
            .join(fs::LOCK_FILE);

        sandbox.create_file("project/.prototools", "[settings]\nlockfile = true\n");

        let held = spawn_command(&sandbox, &["install", "api-usage", "1.0.0"]);

        server.wait_for_gated_request();

        // Install the same version in a project that has enabled a lockfile,
        // which waits on the install lock of the first, and then finds the
        // version installed
        let mut waiting = Command::new(env!("CARGO_BIN_EXE_proto"))
            .current_dir(&project_dir)
            .env("STARBASE_LOG", "trace")
            .env("STARBASE_TEST", "true")
            .envs(&sandbox.settings.env)
            .args(["install", "api-usage", "1.0.0"])
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();

        let (waits_tx, waits_rx) = mpsc::channel();
        let stderr = waiting.stderr.take().unwrap();
        // Logged with debug formatting, which escapes backslashes on Windows
        let lock_path = format!("{install_lock:?}");

        let reader = thread::spawn(move || {
            let mut output = String::new();

            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                if line.contains("Waiting to acquire exclusive lock") && line.contains(&lock_path) {
                    let _ = waits_tx.send(());
                }

                output.push_str(&line);
                output.push('\n');
            }

            output
        });

        let waits = waits_rx.recv_timeout(Duration::from_secs(60));

        server.open_gate();
        join_command(held);

        let status = waiting.wait().unwrap();
        let output = reader.join().unwrap();

        assert!(waits.is_ok(), "never waited on the install lock: {output}");
        assert!(status.success(), "waiting install failed: {output}");
        assert!(output.contains("Tool was installed by another process while waiting"));

        // The first project hasn't enabled a lockfile
        assert!(!sandbox.path().join(".protolock").exists());

        let installed = ToolManifest::load_from(sandbox.path().join(".proto/tools/api-usage"))
            .unwrap()
            .versions
            .get(&proto_core::VersionSpec::parse("1.0.0").unwrap())
            .and_then(|version| version.lock.clone())
            .unwrap();

        let lockfile = proto_core::ProtoLock::load(project_dir.join(".protolock")).unwrap();
        let records = lockfile.tools.get("api-usage").unwrap();

        assert_eq!(records.len(), 1);
        assert_eq!(records[0].version.as_ref().unwrap().to_string(), "1.0.0");
        assert_eq!(records[0].checksum, installed.checksum);
    }
}

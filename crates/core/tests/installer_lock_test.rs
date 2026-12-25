use proto_core::flow::install::{InstallOptions, Installer, ProtoInstallError};
use proto_core::flow::lock::{LockOutcome, LockSkipReason, Locker, ProtoLockError};
use proto_core::flow::manage::Manager;
use proto_core::verify::{ProtoVerifyError, hash_reader};
use proto_core::{
    Id, LockRecord, ProtoEnvironment, ProtoLock, Tool, ToolContext, ToolSpec,
    load_tool_from_locator,
};
use proto_pdk_api::{Checksum, ChecksumAlgorithm, InstallStrategy};
use starbase_sandbox::{Sandbox, create_empty_sandbox};
use std::collections::{BTreeSet, HashMap};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use system_env::{SystemArch, SystemLibc, SystemOS, SystemPlatform};
use version_spec::{UnresolvedVersionSpec, VersionSpec};

struct PrebuiltServer {
    requests: Arc<AtomicUsize>,
    url: String,
}

impl PrebuiltServer {
    fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

// Serve each request with its path as the response body, so that every
// platform and version downloads a different file (and has a different
// checksum). Paths for riscv64 are not found, to mimic a missing pre-built.
fn spawn_prebuilt_server() -> PrebuiltServer {
    spawn_prebuilt_server_with([])
}

// Serve specific paths with another response body, like a checksum file
fn spawn_prebuilt_server_with<const N: usize>(bodies: [(&str, Vec<u8>); N]) -> PrebuiltServer {
    let bodies = bodies
        .into_iter()
        .map(|(path, body)| (path.to_owned(), body))
        .collect::<HashMap<_, _>>();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let requests = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&requests);

    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                break;
            };

            let mut request = Vec::new();
            let mut buffer = [0u8; 1024];

            while let Ok(bytes) = stream.read(&mut buffer) {
                request.extend_from_slice(&buffer[..bytes]);

                if bytes == 0 || request.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }

            counter.fetch_add(1, Ordering::SeqCst);

            let request = String::from_utf8_lossy(&request);
            let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
            let status = if path.contains("riscv64") {
                "404 Not Found"
            } else {
                "200 OK"
            };

            let body = bodies
                .get(&path)
                .map(Vec::as_slice)
                .unwrap_or(path.as_bytes());

            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len(),
            );
            let _ = stream.write_all(body);
        }
    });

    PrebuiltServer {
        requests,
        url: format!("http://{addr}"),
    }
}

fn create_sandbox(server: &PrebuiltServer, lockfile: bool) -> Sandbox {
    let sandbox = create_empty_sandbox();

    write_config(&sandbox, server, lockfile, "");

    sandbox
}

fn write_config(sandbox: &Sandbox, server: &PrebuiltServer, lockfile: bool, extra: &str) {
    sandbox.create_file(
        ".prototools",
        format!(
            r#"
api-usage = "1"
protostar = "1"

[settings]
lockfile = {lockfile}

[tools.api-usage]
prebuilt-url = "{}"
{extra}
"#,
            server.url
        ),
    );
}

fn create_proto(sandbox: &Sandbox) -> ProtoEnvironment {
    let mut proto = ProtoEnvironment::new_testing(sandbox.path()).unwrap();
    proto.working_dir = sandbox.path().to_path_buf();
    proto
}

async fn load_tool_with_plugin(proto: &ProtoEnvironment, id: &str, plugin: &str) -> Tool {
    load_tool_from_locator(
        ToolContext::parse(id).unwrap(),
        proto,
        warpgate::find_debug_locator(plugin)
            .expect("Test plugins not available. Run `just build-wasm` to build them!"),
    )
    .await
    .unwrap()
}

// Tools for every platform must be derived from the same environment,
// so that they share the same lockfile state, like the lock command
async fn load_tool(proto: &ProtoEnvironment, platform: &str) -> Tool {
    load_tool_with_plugin(
        &proto.for_platform(SystemPlatform::parse(platform).unwrap()),
        "api-usage",
        "proto_api_usage",
    )
    .await
}

fn resolved_spec(req: &str, version: &str) -> ToolSpec {
    let mut spec = ToolSpec::parse(req).unwrap();
    spec.resolve(VersionSpec::parse(version).unwrap());
    spec
}

async fn lock(tool: &Tool, spec: &ToolSpec) -> Result<LockOutcome, ProtoInstallError> {
    lock_with_options(tool, spec, InstallOptions::default()).await
}

async fn lock_with_options(
    tool: &Tool,
    spec: &ToolSpec,
    options: InstallOptions,
) -> Result<LockOutcome, ProtoInstallError> {
    Installer::new(tool, spec).lock(options).await
}

fn load_records(sandbox: &Sandbox) -> Vec<LockRecord> {
    ProtoLock::load_from(sandbox.path())
        .unwrap()
        .tools
        .remove(&Id::raw("api-usage"))
        .unwrap_or_default()
}

fn save_records(sandbox: &Sandbox, records: Vec<LockRecord>) {
    let mut lock = ProtoLock::load_from(sandbox.path()).unwrap();
    lock.tools.insert(Id::raw("api-usage"), records);
    lock.save().unwrap();
}

fn make_record(version: &str, platform: &str) -> LockRecord {
    let mut record = LockRecord {
        spec: Some(UnresolvedVersionSpec::parse("1").unwrap()),
        version: Some(VersionSpec::parse(version).unwrap()),
        checksum: Some(Checksum::sha256("existing".into())),
        ..Default::default()
    };
    record.set_platform(&SystemPlatform::parse(platform).unwrap());
    record
}

// The server responds with the path that was requested
fn hash_download(algorithm: ChecksumAlgorithm) -> Checksum {
    hash_reader(b"/1.0.0/x64-linux-gnu.txt".as_slice(), &[algorithm])
        .unwrap()
        .remove(0)
}

fn make_record_with(checksum: Checksum) -> LockRecord {
    LockRecord {
        checksum: Some(checksum),
        ..make_record("1.0.0", "x64-linux")
    }
}

// Write the lockfile by hand, for checksums that we never write
fn write_lockfile(sandbox: &Sandbox, id: &str, platform: &str, checksum: &str) {
    sandbox.create_file(
        ".protolock",
        format!(
            "[[tools.{id}]]\n{platform}\nspec = \"1\"\nversion = \"1.0.0\"\nchecksum = \"{checksum}\"\n"
        ),
    );
}

const LINUX: &str = "os = \"linux\"\narch = \"x64\"\nlibc = \"gnu\"";

// Resolve the version with the lockfile, like an install does
fn locked_spec(tool: &Tool, immutable: bool) -> ToolSpec {
    let mut spec = ToolSpec::parse("1").unwrap();
    spec.immutable = immutable;
    spec.update_lockfile = !immutable;
    spec.version_locked = Locker::new(tool).resolve_locked_record(&spec).unwrap();
    spec.resolve(VersionSpec::parse("1.0.0").unwrap());

    assert!(spec.version_locked.is_some());

    spec
}

fn unwrap_locked(outcome: LockOutcome) -> LockRecord {
    match outcome {
        LockOutcome::Locked(record) => record,
        other => panic!("Expected a locked outcome, received {other:?}"),
    }
}

mod installer_lock {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn locks_each_platform_with_its_own_checksum() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let proto = create_proto(&sandbox);
        let spec = resolved_spec("1", "1.0.0");

        // The plugin downloads `<version>/<arch>-<os>-<libc>.txt`
        for (platform, file) in [
            ("x64-linux", "x64-linux-gnu.txt"),
            ("x64-linux-musl", "x64-linux-musl.txt"),
            ("arm64-macos", "arm64-macos-unknown.txt"),
        ] {
            let tool = load_tool(&proto, platform).await;
            let record = unwrap_locked(lock(&tool, &spec).await.unwrap());

            assert!(record.checksum.is_some());
            assert_eq!(record.source, Some(format!("{}/1.0.0/{file}", server.url)));

            // Nothing is installed
            assert!(!tool.get_product_dir(&spec).exists());
        }

        let records = load_records(&sandbox);

        assert_eq!(records.len(), 3);
        assert_eq!(server.requests(), 3);

        for record in &records {
            assert_eq!(
                record.spec,
                Some(UnresolvedVersionSpec::parse("1").unwrap())
            );
            assert_eq!(record.version, Some(VersionSpec::parse("1.0.0").unwrap()));
            assert!(record.source.is_none());
        }

        let platforms = records
            .iter()
            .map(|record| (record.os, record.arch, record.libc))
            .collect::<Vec<_>>();

        assert!(platforms.contains(&(
            Some(SystemOS::Linux),
            Some(SystemArch::X64),
            Some(SystemLibc::Gnu)
        )));
        assert!(platforms.contains(&(
            Some(SystemOS::Linux),
            Some(SystemArch::X64),
            Some(SystemLibc::Musl)
        )));
        assert!(platforms.contains(&(Some(SystemOS::MacOS), Some(SystemArch::Arm64), None)));

        let checksums = records
            .iter()
            .map(|record| record.checksum.clone().unwrap().to_string())
            .collect::<BTreeSet<_>>();

        assert_eq!(checksums.len(), 3);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn locks_each_variant_with_its_own_record() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let spec = resolved_spec("1", "1.0.0");

        let default = unwrap_locked(
            lock(
                &load_tool(&create_proto(&sandbox), "x64-linux").await,
                &spec,
            )
            .await
            .unwrap(),
        );

        // The plugin now chooses another build for the same platform
        write_config(&sandbox, &server, true, r#"prebuilt-variant = "baseline""#);

        let tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
        let baseline = unwrap_locked(lock(&tool, &spec).await.unwrap());

        assert_eq!(default.variant, None);
        assert_eq!(baseline.variant, Some("baseline".into()));
        assert_ne!(default.checksum, baseline.checksum);
        assert_eq!(
            load_records(&sandbox),
            vec![default.for_lockfile(), baseline.for_lockfile()]
        );

        // Already locked for this variant, so nothing is downloaded
        assert_eq!(
            lock(&tool, &spec).await.unwrap(),
            LockOutcome::AlreadyLocked(baseline.for_lockfile())
        );
        assert_eq!(server.requests(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn doesnt_download_when_already_locked() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;
        let spec = resolved_spec("1", "1.0.0");

        let record = unwrap_locked(lock(&tool, &spec).await.unwrap());

        assert_eq!(
            lock(&tool, &spec).await.unwrap(),
            LockOutcome::AlreadyLocked(record.for_lockfile())
        );
        assert_eq!(server.requests(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn force_redownloads_and_verifies_the_record() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;
        let spec = resolved_spec("1", "1.0.0");

        let first = unwrap_locked(lock(&tool, &spec).await.unwrap());
        let second = unwrap_locked(
            lock_with_options(
                &tool,
                &spec,
                InstallOptions {
                    force: true,
                    ..Default::default()
                },
            )
            .await
            .unwrap(),
        );

        assert_eq!(first.checksum, second.checksum);
        assert_eq!(load_records(&sandbox).len(), 1);

        // Forced downloads are never served from the HTTP cache
        assert_eq!(server.requests(), 2);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn force_errors_when_checksum_doesnt_match_the_record() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);

        save_records(&sandbox, vec![make_record("1.0.0", "x64-linux")]);

        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;
        let spec = resolved_spec("1", "1.0.0");

        let error = lock_with_options(
            &tool,
            &spec,
            InstallOptions {
                force: true,
                ..Default::default()
            },
        )
        .await
        .unwrap_err()
        .to_string();

        assert!(error.contains("Checksum mismatch"), "{error}");

        // The record is left untouched
        assert_eq!(
            load_records(&sandbox),
            vec![make_record("1.0.0", "x64-linux")]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn force_keeps_the_locked_algorithm() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let existing = make_record_with(hash_download(ChecksumAlgorithm::Sha512));

        save_records(&sandbox, vec![existing.clone()]);

        let tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
        let record = unwrap_locked(
            lock_with_options(
                &tool,
                &resolved_spec("1", "1.0.0"),
                InstallOptions {
                    force: true,
                    ..Default::default()
                },
            )
            .await
            .unwrap(),
        );

        assert_eq!(record.checksum, existing.checksum);
        assert_eq!(load_records(&sandbox), vec![existing]);
        assert_eq!(server.requests(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn force_replaces_a_weak_checksum() {
        for algorithm in [ChecksumAlgorithm::Md5, ChecksumAlgorithm::Sha1] {
            let server = spawn_prebuilt_server();
            let sandbox = create_sandbox(&server, true);
            let existing = make_record_with(hash_download(algorithm));

            save_records(&sandbox, vec![existing.clone()]);

            let tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
            let spec = resolved_spec("1", "1.0.0");

            // Already locked, so nothing is downloaded unless forced
            assert_eq!(
                lock(&tool, &spec).await.unwrap(),
                LockOutcome::AlreadyLocked(existing.clone())
            );
            assert_eq!(load_records(&sandbox), vec![existing]);
            assert_eq!(server.requests(), 0);

            unwrap_locked(
                lock_with_options(
                    &tool,
                    &spec,
                    InstallOptions {
                        force: true,
                        ..Default::default()
                    },
                )
                .await
                .unwrap(),
            );

            assert_eq!(
                load_records(&sandbox),
                vec![make_record_with(hash_download(ChecksumAlgorithm::Sha256))]
            );
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn force_errors_when_another_algorithm_doesnt_match_the_record() {
        for checksum in [
            Checksum::sha512("existing".into()),
            Checksum::md5("existing".into()),
        ] {
            let server = spawn_prebuilt_server();
            let sandbox = create_sandbox(&server, true);
            let existing = make_record_with(checksum);

            save_records(&sandbox, vec![existing.clone()]);

            let tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
            let error = lock_with_options(
                &tool,
                &resolved_spec("1", "1.0.0"),
                InstallOptions {
                    force: true,
                    ..Default::default()
                },
            )
            .await
            .unwrap_err()
            .to_string();

            assert!(error.contains("Checksum mismatch"), "{error}");
            assert_eq!(load_records(&sandbox), vec![existing]);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_the_lockfile_has_an_unreadable_checksum() {
        for checksum in ["blake3:abc", "sha25:abc", "abc", ""] {
            let server = spawn_prebuilt_server();
            let sandbox = create_sandbox(&server, true);
            let path = sandbox.path().join(".protolock");
            let tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
            let spec = resolved_spec("1", "1.0.0");

            // Load the lockfile before it's damaged, like a long-lived process
            assert!(Locker::new(&tool).has_lockfile().unwrap());

            write_lockfile(&sandbox, "api-usage", LINUX, checksum);

            let content = std::fs::read_to_string(&path).unwrap();

            let error = lock(&tool, &spec).await.unwrap_err().to_string();

            assert!(error.contains("Failed to parse TOML file"), "{error}");
            assert!(error.contains(".protolock"), "{error}");

            // While a new process fails before it does anything
            assert!(create_proto(&sandbox).load_file_manager().is_err());

            assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn replaces_record_for_another_version() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);

        // A higher version, which an install would not replace
        save_records(&sandbox, vec![make_record("1.2.0", "x64-linux")]);

        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;
        let record = unwrap_locked(lock(&tool, &resolved_spec("1", "1.0.0")).await.unwrap());

        assert_eq!(load_records(&sandbox), vec![record.for_lockfile()]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn replaces_record_without_a_libc() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);

        let mut legacy = make_record("1.0.0", "x64-linux");
        legacy.libc = None;

        save_records(&sandbox, vec![legacy]);

        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;
        let record = unwrap_locked(lock(&tool, &resolved_spec("1", "1.0.0")).await.unwrap());

        assert_eq!(record.libc, Some(SystemLibc::Gnu));
        assert_eq!(load_records(&sandbox), vec![record.for_lockfile()]);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn keeps_records_for_other_platforms() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let other = make_record("1.0.0", "x64-linux-musl");

        save_records(&sandbox, vec![other.clone()]);

        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;

        unwrap_locked(lock(&tool, &resolved_spec("1", "1.0.0")).await.unwrap());

        let records = load_records(&sandbox);

        assert_eq!(records.len(), 2);
        assert!(records.contains(&other));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_the_download_fails() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "riscv64-linux").await;

        let error = lock(&tool, &resolved_spec("1", "1.0.0"))
            .await
            .unwrap_err()
            .to_string();

        assert!(error.contains("riscv64-linux-gnu.txt"), "{error}");
        assert!(load_records(&sandbox).is_empty());

        // The staged download is removed
        assert!(!tool.get_temp_dir().join("lock").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn skips_when_lockfile_is_disabled() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, false);
        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;

        assert_eq!(
            lock(&tool, &resolved_spec("1", "1.0.0")).await.unwrap(),
            LockOutcome::Skipped(LockSkipReason::NoLockfile)
        );
        assert_eq!(server.requests(), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn skips_when_building_from_source() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;

        assert_eq!(
            lock_with_options(
                &tool,
                &resolved_spec("1", "1.0.0"),
                InstallOptions {
                    strategy: InstallStrategy::BuildFromSource,
                    ..Default::default()
                },
            )
            .await
            .unwrap(),
            LockOutcome::Skipped(LockSkipReason::BuildFromSource)
        );
        assert_eq!(server.requests(), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn skips_when_installed_natively() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let proto = create_proto(&sandbox);
        let tool = load_tool_with_plugin(&proto, "protostar", "proto_mocked_tool").await;

        assert_eq!(
            lock(&tool, &resolved_spec("1", "1.0.0")).await.unwrap(),
            LockOutcome::Skipped(LockSkipReason::NativeInstall)
        );
    }
}

mod installer_temp_dir {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn passes_version_temp_dir_to_native_install() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, false);
        let proto = create_proto(&sandbox);
        let tool = load_tool_with_plugin(&proto, "protostar", "proto_mocked_tool").await;
        let spec = resolved_spec("1", "1.0.0");
        let installer = Installer::new(&tool, &spec);

        installer.install(InstallOptions::default()).await.unwrap();

        assert_eq!(installer.temp_dir, tool.get_version_temp_dir(&spec));
        assert!(installer.temp_dir.join("native_install").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn passes_version_temp_dir_to_download_prebuilt() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, false);
        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;
        let spec = resolved_spec("1", "1.0.0");
        let installer = Installer::new(&tool, &spec);

        installer.install(InstallOptions::default()).await.unwrap();

        // Downloads are staged in a directory of their own
        assert_eq!(installer.temp_dir, tool.get_version_temp_dir(&spec));
        assert!(installer.temp_dir.join("in/download_prebuilt").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn creates_temp_dir_for_download_prebuilt_when_locking() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;

        // The plugin errors if the directory doesn't exist when called
        unwrap_locked(lock(&tool, &resolved_spec("1", "1.0.0")).await.unwrap());

        // And it's removed once locked
        assert!(!tool.get_temp_dir().join("lock").exists());
    }
}

mod installer_verify {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_before_unpacking_when_checksum_doesnt_match_the_record() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;
        let mut spec = resolved_spec("1", "1.0.0");
        spec.version_locked = Some(make_record("1.0.0", "x64-linux"));
        let installer = Installer::new(&tool, &spec);

        let error = installer
            .install(InstallOptions::default())
            .await
            .unwrap_err()
            .to_string();

        assert!(error.contains("Checksum mismatch"), "{error}");

        // Nothing was unpacked into the install directory, so a
        // post-install script (which lives there) couldn't have run
        assert!(!installer.product_dir.exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn installs_when_checksum_matches_the_record() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;
        let mut spec = resolved_spec("1", "1.0.0");
        spec.version_locked = Some(unwrap_locked(lock(&tool, &spec).await.unwrap()));
        let installer = Installer::new(&tool, &spec);

        installer.install(InstallOptions::default()).await.unwrap();

        assert!(installer.product_dir.exists());
    }
}

mod installer_verify_algorithm {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn installs_and_keeps_the_locked_algorithm() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let existing = make_record_with(hash_download(ChecksumAlgorithm::Sha512));

        save_records(&sandbox, vec![existing.clone()]);

        let mut tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
        let mut spec = locked_spec(&tool, false);

        Manager::new(&mut tool)
            .install(&mut spec, InstallOptions::default())
            .await
            .unwrap();

        assert!(tool.get_product_dir(&spec).exists());
        assert_eq!(load_records(&sandbox), vec![existing.clone()]);

        // Recorded in the manifest too
        assert_eq!(
            tool.inventory
                .get_locked_record(&VersionSpec::parse("1.0.0").unwrap())
                .unwrap()
                .checksum,
            existing.checksum
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn installs_and_replaces_a_weak_checksum() {
        for algorithm in [ChecksumAlgorithm::Md5, ChecksumAlgorithm::Sha1] {
            let server = spawn_prebuilt_server();
            let sandbox = create_sandbox(&server, true);

            save_records(&sandbox, vec![make_record_with(hash_download(algorithm))]);

            let mut tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
            let mut spec = locked_spec(&tool, false);

            Manager::new(&mut tool)
                .install(&mut spec, InstallOptions::default())
                .await
                .unwrap();

            assert!(tool.get_product_dir(&spec).exists());
            assert_eq!(
                load_records(&sandbox),
                vec![make_record_with(hash_download(ChecksumAlgorithm::Sha256))]
            );
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn installs_with_a_weak_checksum_when_immutable() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);

        save_records(
            &sandbox,
            vec![make_record_with(hash_download(ChecksumAlgorithm::Md5))],
        );

        let path = sandbox.path().join(".protolock");
        let content = std::fs::read_to_string(&path).unwrap();
        let mut tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
        let mut spec = locked_spec(&tool, true);

        Manager::new(&mut tool)
            .install(&mut spec, InstallOptions::default())
            .await
            .unwrap();

        assert!(tool.get_product_dir(&spec).exists());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_before_unpacking_when_the_locked_algorithm_doesnt_match() {
        for checksum in [
            Checksum::sha512("existing".into()),
            Checksum::md5("existing".into()),
        ] {
            let server = spawn_prebuilt_server();
            let sandbox = create_sandbox(&server, true);
            let existing = make_record_with(checksum);

            save_records(&sandbox, vec![existing.clone()]);

            let mut tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
            let mut spec = locked_spec(&tool, false);

            let error = Manager::new(&mut tool)
                .install(&mut spec, InstallOptions::default())
                .await
                .unwrap_err()
                .to_string();

            assert!(error.contains("Checksum mismatch"), "{error}");
            assert!(!tool.get_product_dir(&spec).exists());
            assert_eq!(load_records(&sandbox), vec![existing]);
        }
    }

    // Written by older versions for signed downloads
    const PUBLIC_KEYS: [&str; 2] = [
        "minisign:key",
        r"gpg:-----BEGIN PGP PUBLIC KEY BLOCK-----\n\nabc\n-----END PGP PUBLIC KEY BLOCK-----",
    ];

    fn assert_missing_checksum<T: std::fmt::Debug>(result: Result<T, ProtoInstallError>) {
        match result {
            Err(ProtoInstallError::Lock(error)) => {
                assert!(
                    matches!(*error, ProtoLockError::ImmutableMissingChecksum { .. }),
                    "{error:?}"
                );
            }
            result => panic!("Expected a missing checksum, received {result:?}"),
        };
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_immutable_and_only_a_public_key_was_locked() {
        for checksum in PUBLIC_KEYS {
            let server = spawn_prebuilt_server();
            let sandbox = create_sandbox(&server, true);

            write_lockfile(&sandbox, "api-usage", LINUX, checksum);

            let tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
            let spec = locked_spec(&tool, true);
            let installer = Installer::new(&tool, &spec);

            assert_missing_checksum(installer.install(InstallOptions::default()).await);
            assert!(!installer.product_dir.exists());
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn replaces_a_locked_public_key_when_installing() {
        for checksum in PUBLIC_KEYS {
            let server = spawn_prebuilt_server();
            let sandbox = create_sandbox(&server, true);

            write_lockfile(&sandbox, "api-usage", LINUX, checksum);

            let mut tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
            let mut spec = locked_spec(&tool, false);

            Manager::new(&mut tool)
                .install(&mut spec, InstallOptions::default())
                .await
                .unwrap();

            assert!(tool.get_product_dir(&spec).exists());
            assert_eq!(
                load_records(&sandbox),
                vec![make_record_with(hash_download(ChecksumAlgorithm::Sha256))]
            );
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn replaces_a_locked_public_key_when_locking_without_force() {
        for checksum in PUBLIC_KEYS {
            let server = spawn_prebuilt_server();
            let sandbox = create_sandbox(&server, true);

            write_lockfile(&sandbox, "api-usage", LINUX, checksum);

            let tool = load_tool(&create_proto(&sandbox), "x64-linux").await;

            unwrap_locked(lock(&tool, &resolved_spec("1", "1.0.0")).await.unwrap());

            assert_eq!(
                load_records(&sandbox),
                vec![make_record_with(hash_download(ChecksumAlgorithm::Sha256))]
            );

            // And can now be installed
            let tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
            let spec = locked_spec(&tool, true);

            Installer::new(&tool, &spec)
                .install(InstallOptions::default())
                .await
                .unwrap();
        }
    }

    // The plugin returns a public key as the checksum for this tool
    #[tokio::test(flavor = "multi_thread")]
    async fn doesnt_record_a_public_key_of_a_native_install() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let mut tool =
            load_tool_with_plugin(&create_proto(&sandbox), "protokey", "proto_mocked_tool").await;
        let mut spec = resolved_spec("1", "1.0.0");
        spec.update_lockfile = true;

        let record = Manager::new(&mut tool)
            .install(&mut spec, InstallOptions::default())
            .await
            .unwrap()
            .unwrap();

        assert_eq!(record.checksum, None);

        let content = std::fs::read_to_string(sandbox.path().join(".protolock")).unwrap();

        assert!(content.contains("[[tools.protokey]]"), "{content}");
        assert!(!content.contains("checksum"), "{content}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_immutable_and_a_native_install_reports_a_public_key() {
        for checksum in ["", "checksum = \"minisign:key\"\n"] {
            let server = spawn_prebuilt_server();
            let sandbox = create_sandbox(&server, true);

            sandbox.create_file(
                ".protolock",
                format!("[[tools.protokey]]\nspec = \"1\"\nversion = \"1.0.0\"\n{checksum}"),
            );

            let tool =
                load_tool_with_plugin(&create_proto(&sandbox), "protokey", "proto_mocked_tool")
                    .await;
            let spec = locked_spec(&tool, true);

            assert_missing_checksum(
                Installer::new(&tool, &spec)
                    .install(InstallOptions::default())
                    .await,
            );
        }
    }

    // The plugin returns an md5 checksum for this tool
    #[tokio::test(flavor = "multi_thread")]
    async fn records_and_verifies_a_weak_checksum_of_a_native_install() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let path = sandbox.path().join(".protolock");
        let force = || InstallOptions {
            force: true,
            ..Default::default()
        };

        let mut tool = load_weak_tool(&sandbox).await;
        let mut spec = resolved_spec("1", "1.0.0");
        spec.update_lockfile = true;

        Manager::new(&mut tool)
            .install(&mut spec, InstallOptions::default())
            .await
            .unwrap();

        let content = std::fs::read_to_string(&path).unwrap();

        assert!(content.contains("checksum = \"md5:"), "{content}");

        // Matches when installed again
        for immutable in [false, true] {
            let mut tool = load_weak_tool(&sandbox).await;
            let mut spec = locked_spec(&tool, immutable);

            Manager::new(&mut tool)
                .install(&mut spec, force())
                .await
                .unwrap();

            assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
        }

        // But not when another was locked
        let content = content.replace("\"md5:", "\"md5:0");
        sandbox.create_file(".protolock", &content);

        for immutable in [false, true] {
            let mut tool = load_weak_tool(&sandbox).await;
            let mut spec = locked_spec(&tool, immutable);

            let error = Manager::new(&mut tool)
                .install(&mut spec, force())
                .await
                .unwrap_err()
                .to_string();

            assert!(error.contains("Checksum mismatch"), "{error}");
            assert_eq!(std::fs::read_to_string(&path).unwrap(), content);
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_immutable_and_a_native_install_isnt_locked_with_a_checksum() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);

        sandbox.create_file(
            ".protolock",
            "[[tools.protoweak]]\nspec = \"1\"\nversion = \"1.0.0\"\n",
        );

        let tool = load_weak_tool(&sandbox).await;
        let spec = locked_spec(&tool, true);

        assert_missing_checksum(
            Installer::new(&tool, &spec)
                .install(InstallOptions::default())
                .await,
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_for_a_weak_checksum_of_a_native_install_when_locked_with_another() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);

        write_lockfile(&sandbox, "protoweak", "", "sha256:abc");

        let tool = load_weak_tool(&sandbox).await;
        let spec = locked_spec(&tool, false);

        let error = Installer::new(&tool, &spec)
            .install(InstallOptions::default())
            .await
            .unwrap_err()
            .to_string();

        assert!(error.contains("Received md5:"), "{error}");
        assert!(error.contains("expected sha256:abc"), "{error}");
    }

    async fn load_weak_tool(sandbox: &Sandbox) -> Tool {
        load_tool_with_plugin(&create_proto(sandbox), "protoweak", "proto_mocked_tool").await
    }
}

mod installer_verifiers {
    use super::*;
    use pgp::composed::{
        ArmorOptions, DetachedSignature, EncryptionCaps, KeyType, SecretKeyParamsBuilder,
        SignedPublicKey, SignedSecretKey,
    };
    use pgp::crypto::hash::HashAlgorithm;
    use pgp::types::Password;
    use rand::{SeedableRng, rngs::StdRng};
    use std::path::{Path, PathBuf};

    const DOWNLOAD_NAME: &str = "x64-linux-gnu.txt";

    // From the tests of the `minisign-verify` crate, signed for a file
    // named "test", which contains "test"
    const MINISIGN_KEY: &str = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
    const MINISIGN_SIGNATURE: &str = "untrusted comment: signature from minisign secret key
RUQf6LRCGA9i559r3g7V1qNyJDApGip8MfqcadIgT9CuhV3EMhHoN1mGTkUidF/z7SrlQgXdy8ofjb7bNJJylDOocrCo8KLzZwo=
trusted comment: timestamp:1556193335\tfile:test
y/rUw2y8/hOUYjZU71eHp/Wo1KZ40fGy2VJEDl34XMJM+TX48Ss/17u3IvIfbVR1FkZZSNCisQbuQY+bHwhEBg==";

    struct GpgKey(SignedSecretKey);

    impl GpgKey {
        fn new(seed: u64) -> Self {
            Self(
                SecretKeyParamsBuilder::default()
                    .key_type(KeyType::Ed25519Legacy)
                    .can_certify(true)
                    .can_sign(true)
                    .can_encrypt(EncryptionCaps::None)
                    .primary_user_id("Proto Test <test@moonrepo.dev>".into())
                    .build()
                    .unwrap()
                    .generate(&mut StdRng::seed_from_u64(seed))
                    .unwrap(),
            )
        }

        fn public(&self) -> String {
            SignedPublicKey::from(self.0.clone())
                .to_armored_string(ArmorOptions::default())
                .unwrap()
        }

        fn sign(&self, contents: &str) -> Vec<u8> {
            DetachedSignature::sign_binary_data(
                &mut StdRng::seed_from_u64(100),
                &self.0.primary_key,
                &Password::empty(),
                HashAlgorithm::Sha256,
                contents.as_bytes(),
            )
            .unwrap()
            .to_armored_string(ArmorOptions::default())
            .unwrap()
            .into()
        }
    }

    struct Installed {
        product_dir: PathBuf,
        temp_dir: PathBuf,
        result: Result<Option<LockRecord>, ProtoInstallError>,
        _sandbox: Sandbox,
    }

    impl Installed {
        fn checksum(self) -> Checksum {
            let record = self.result.unwrap().unwrap();

            assert!(self.product_dir.exists());

            record.checksum.unwrap()
        }

        // Nothing is unpacked, or moved into the install directory
        fn error(self) -> ProtoInstallError {
            assert!(!self.product_dir.exists());
            assert!(!self.temp_dir.join("out").exists());

            self.result.unwrap_err()
        }

        fn verify_error(self) -> ProtoVerifyError {
            match self.error() {
                ProtoInstallError::Verify(error) => *error,
                error => panic!("Expected a verify error, received {error:?}"),
            }
        }
    }

    async fn install(server: &PrebuiltServer, extra: &str) -> Installed {
        let sandbox = create_empty_sandbox();

        write_config(&sandbox, server, true, extra);

        let tool = load_tool(&create_proto(&sandbox), "x64-linux").await;
        let spec = resolved_spec("1", "1.0.0");
        let installer = Installer::new(&tool, &spec);
        let result = installer.install(InstallOptions::default()).await;

        Installed {
            product_dir: installer.product_dir,
            temp_dir: installer.temp_dir,
            result,
            _sandbox: sandbox,
        }
    }

    // A line in a checksum file for the download
    fn manifest(algorithm: ChecksumAlgorithm) -> String {
        format!(
            "{}  {DOWNLOAD_NAME}\n",
            hash_download(algorithm).hash.unwrap()
        )
    }

    fn read_installed(dir: &Path) -> String {
        let entry = std::fs::read_dir(dir).unwrap().next().unwrap().unwrap();

        std::fs::read_to_string(entry.path()).unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn verifies_with_a_legacy_checksum_url() {
        let sha256 = || manifest(ChecksumAlgorithm::Sha256).into_bytes();
        let server = spawn_prebuilt_server_with([
            ("/SHASUMS256.txt", sha256()),
            ("/checksums", sha256()),
            (
                "/tool.sha512",
                manifest(ChecksumAlgorithm::Sha512).into_bytes(),
            ),
            ("/tool.md5", manifest(ChecksumAlgorithm::Md5).into_bytes()),
        ]);

        for (path, algorithm) in [
            ("/SHASUMS256.txt", ChecksumAlgorithm::Sha256),
            ("/checksums", ChecksumAlgorithm::Sha256),
            ("/tool.sha512", ChecksumAlgorithm::Sha512),
            // Never locked for a download, as we can hash it ourselves
            ("/tool.md5", ChecksumAlgorithm::Sha256),
        ] {
            let installed = install(
                &server,
                &format!("prebuilt-checksum-url = \"{}{path}\"", server.url),
            )
            .await;

            assert_eq!(installed.checksum(), hash_download(algorithm), "{path}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn verifies_with_a_legacy_inline_checksum() {
        let server = spawn_prebuilt_server();

        for (algorithm, locked) in [
            (ChecksumAlgorithm::Sha256, ChecksumAlgorithm::Sha256),
            (ChecksumAlgorithm::Sha512, ChecksumAlgorithm::Sha512),
            (ChecksumAlgorithm::Sha1, ChecksumAlgorithm::Sha256),
        ] {
            let installed = install(
                &server,
                &format!("prebuilt-checksum = \"{}\"", hash_download(algorithm)),
            )
            .await;

            assert_eq!(installed.checksum(), hash_download(locked));
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn verifies_with_a_legacy_signature() {
        let server = spawn_prebuilt_server_with([
            ("/1.0.0/x64-linux-gnu.txt", b"test".to_vec()),
            ("/test.minisig", MINISIGN_SIGNATURE.into()),
            ("/test.sig", GpgKey::new(1).sign("test")),
        ]);

        for (path, key) in [
            ("/test.minisig", MINISIGN_KEY.to_owned()),
            ("/test.sig", GpgKey::new(1).public()),
        ] {
            let installed = install(
                &server,
                &format!(
                    r#"
prebuilt-download-name = "test"
prebuilt-checksum-url = "{}{path}"
prebuilt-checksum-public-key = """{key}"""
"#,
                    server.url
                ),
            )
            .await;

            // The digest of the download, and not the key
            assert_eq!(
                installed.checksum().to_string(),
                "sha256:9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_before_unpacking_when_a_legacy_checksum_doesnt_match() {
        let server = spawn_prebuilt_server_with([(
            "/tool.sha256",
            format!("{}  {DOWNLOAD_NAME}", "a".repeat(64)).into(),
        )]);

        for extra in [
            format!("prebuilt-checksum-url = \"{}/tool.sha256\"", server.url),
            format!("prebuilt-checksum = \"sha256:{}\"", "a".repeat(64)),
        ] {
            let error = install(&server, &extra).await.verify_error();

            assert!(
                matches!(error, ProtoVerifyError::MismatchedHash { .. }),
                "{error:?}"
            );
        }
    }

    // Including nested ones, as they would otherwise fail after downloading the tool
    #[tokio::test(flavor = "multi_thread")]
    async fn errors_before_downloading_when_a_verifier_is_invalid() {
        let server = spawn_prebuilt_server();

        for extra in [
            // Missing a public key
            r#"prebuilt-checksum-url = "{url}/tool.sig""#,
            r#"prebuilt-verify = [{ type = "minisign", url = "{url}/tool.minisig" }]"#,
            r#"prebuilt-verify = [{ type = "checksum", url = "{url}/tool.sha256", verify = [{ type = "gpg", url = "{url}/tool.sig" }] }]"#,
            // Is a public key, and not a hash
            r#"prebuilt-checksum = "minisign:key""#,
            // Missing a source
            r#"prebuilt-verify = [{ type = "checksum" }]"#,
        ] {
            let error = install(&server, &extra.replace("{url}", &server.url))
                .await
                .verify_error();

            assert!(
                matches!(error, ProtoVerifyError::InvalidVerifier { .. }),
                "{error:?}"
            );
        }

        assert_eq!(server.requests(), 0);
    }

    fn signed_config(server: &PrebuiltServer, signature_url: &str, key: &GpgKey) -> String {
        format!(
            r#"
[[tools.api-usage.prebuilt-verify]]
type = "checksum"
url = "{}/SHASUMS256.txt"

[[tools.api-usage.prebuilt-verify.verify]]
type = "gpg"
url = "{signature_url}"
public_keys = ["""{}"""]
"#,
            server.url,
            key.public()
        )
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn verifies_a_signed_checksum_file() {
        let contents = manifest(ChecksumAlgorithm::Sha256);
        let key = GpgKey::new(1);
        let server = spawn_prebuilt_server_with([
            ("/SHASUMS256.txt", contents.clone().into()),
            ("/SHASUMS256.txt.sig", key.sign(&contents)),
        ]);
        let extra = signed_config(&server, &format!("{}/SHASUMS256.txt.sig", server.url), &key);
        let installed = install(&server, &extra).await;

        assert_eq!(
            installed.checksum(),
            hash_download(ChecksumAlgorithm::Sha256)
        );
        assert_eq!(server.requests(), 3);

        // The hash matches, but another key is expected
        let extra = signed_config(
            &server,
            &format!("{}/SHASUMS256.txt.sig", server.url),
            &GpgKey::new(2),
        );
        let error = install(&server, &extra).await.verify_error();

        assert!(
            matches!(error, ProtoVerifyError::NoMatchingKey { .. }),
            "{error:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_a_signature_doesnt_exist() {
        let server = spawn_prebuilt_server_with([(
            "/SHASUMS256.txt",
            manifest(ChecksumAlgorithm::Sha256).into(),
        )]);
        let extra = signed_config(
            &server,
            &format!("{}/riscv64.sig", server.url),
            &GpgKey::new(1),
        );
        let error = install(&server, &extra).await.error();

        assert!(matches!(error, ProtoInstallError::Net(_)), "{error:?}");
        assert!(error.to_string().contains("riscv64.sig"), "{error}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_for_an_insecure_nested_url() {
        let server = spawn_prebuilt_server_with([(
            "/SHASUMS256.txt",
            manifest(ChecksumAlgorithm::Sha256).into(),
        )]);

        for (signature_url, extra) in [
            ("http://example.invalid/tool.sig", ""),
            (
                "https://example.invalid/tool.sig",
                "\n[settings.url-rewrites]\n\"^https://example\" = \"http://example\"\n",
            ),
        ] {
            let extra = signed_config(&server, signature_url, &GpgKey::new(1)) + extra;
            let error = install(&server, &extra).await.error();

            assert!(
                matches!(&error, ProtoInstallError::InsecureUrl { url, .. } if url == "http://example.invalid/tool.sig"),
                "{error:?}"
            );
        }

        assert_eq!(server.requests(), 0);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn requires_every_verifier() {
        let server = spawn_prebuilt_server();
        let good = hash_download(ChecksumAlgorithm::Sha512).hash.unwrap();
        let bad = "a".repeat(64);

        let error = install(
            &server,
            &format!(
                r#"prebuilt-verify = [{{ type = "checksum", hash = "{good}" }}, {{ type = "checksum", hash = "{bad}" }}]"#
            ),
        )
        .await
        .verify_error();

        assert!(
            matches!(error, ProtoVerifyError::MismatchedHash { .. }),
            "{error:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn ignores_legacy_fields_with_verifiers() {
        let server = spawn_prebuilt_server();
        let good = hash_download(ChecksumAlgorithm::Sha256).hash.unwrap();
        let bad = "a".repeat(64);
        let create_extra = |verify: &str, legacy: &str| {
            format!(
                r#"
prebuilt-verify = [{{ type = "checksum", hash = "{verify}" }}]
prebuilt-checksum = "sha256:{legacy}"
"#
            )
        };

        install(&server, &create_extra(&good, &bad))
            .await
            .checksum();

        let error = install(&server, &create_extra(&bad, &good))
            .await
            .verify_error();

        assert!(
            matches!(error, ProtoVerifyError::MismatchedHash { .. }),
            "{error:?}"
        );
    }

    // Each only passes with its own contents, and when the download is kept
    #[tokio::test(flavor = "multi_thread")]
    async fn doesnt_overwrite_files_with_the_same_name() {
        let server = spawn_prebuilt_server_with([
            ("/a/sums", manifest(ChecksumAlgorithm::Sha512).into()),
            ("/b/sums", manifest(ChecksumAlgorithm::Sha256).into()),
            ("/c/sums", manifest(ChecksumAlgorithm::Sha1).into()),
        ]);

        let installed = install(
            &server,
            &format!(
                r#"
prebuilt-verify = [
    {{ type = "checksum", algorithm = "sha512", url = "{url}/a/sums" }},
    {{ type = "checksum", algorithm = "sha256", url = "{url}/b/sums" }},
    {{ type = "checksum", algorithm = "sha1", url = "{url}/c/sums", name = "../{DOWNLOAD_NAME}" }},
]
"#,
                url = server.url
            ),
        )
        .await;

        assert_eq!(
            read_installed(&installed.product_dir),
            format!("/1.0.0/{DOWNLOAD_NAME}")
        );

        for (file, algorithm) in [
            ("sums", ChecksumAlgorithm::Sha512),
            ("verify-1/sums", ChecksumAlgorithm::Sha256),
            ("verify-2/x64-linux-gnu.txt", ChecksumAlgorithm::Sha1),
        ] {
            assert_eq!(
                std::fs::read_to_string(installed.temp_dir.join("in").join(file)).unwrap(),
                manifest(algorithm)
            );
        }

        assert_eq!(
            installed.checksum(),
            hash_download(ChecksumAlgorithm::Sha512)
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn saves_nested_names_within_the_temp_dir() {
        let contents = manifest(ChecksumAlgorithm::Sha256);
        let key = GpgKey::new(1);
        let server = spawn_prebuilt_server_with([
            ("/SHASUMS256.txt", contents.clone().into()),
            ("/SHASUMS256.txt.sig", key.sign(&contents)),
        ]);
        let extra = signed_config(&server, &format!("{}/SHASUMS256.txt.sig", server.url), &key)
            + "name = \"../../escaped.sig\"\n";
        let installed = install(&server, &extra).await;

        assert!(installed.temp_dir.join("in/escaped.sig").exists());
        assert!(!installed.temp_dir.join("escaped.sig").exists());
        assert!(
            !installed
                .temp_dir
                .parent()
                .unwrap()
                .join("escaped.sig")
                .exists()
        );

        installed.checksum();
    }
}

mod installer_insecure_url {
    use super::*;
    use std::path::PathBuf;

    fn write_insecure_config(sandbox: &Sandbox, prebuilt_url: &str, extra: &str) {
        sandbox.create_file(
            ".prototools",
            format!(
                r#"
api-usage = "1"

[settings]
lockfile = true

[settings.http]
retry-count = 0
{extra}

[tools.api-usage]
prebuilt-url = "{prebuilt_url}"
"#
            ),
        );
    }

    // Returns the product directory and the install's error
    async fn install_insecure(sandbox: &Sandbox) -> (PathBuf, ProtoInstallError) {
        let proto = create_proto(sandbox);
        let tool = load_tool(&proto, "x64-linux").await;
        let spec = resolved_spec("1", "1.0.0");
        let installer = Installer::new(&tool, &spec);
        let error = installer
            .install(InstallOptions::default())
            .await
            .unwrap_err();

        (installer.product_dir, error)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_for_an_insecure_download_url() {
        let sandbox = create_empty_sandbox();
        write_insecure_config(&sandbox, "http://example.invalid", "");

        let (product_dir, error) = install_insecure(&sandbox).await;

        assert!(
            matches!(&error, ProtoInstallError::InsecureUrl { url, .. } if url.starts_with("http://example.invalid/")),
            "{error}"
        );
        assert!(!product_dir.exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_rewritten_to_an_insecure_url() {
        let sandbox = create_empty_sandbox();
        write_insecure_config(
            &sandbox,
            "https://example.invalid",
            r#"
[settings.url-rewrites]
"^https://example\\.invalid" = "http://mirror.invalid"
"#,
        );

        let (_, error) = install_insecure(&sandbox).await;

        assert!(
            matches!(&error, ProtoInstallError::InsecureUrl { url, .. } if url.starts_with("http://mirror.invalid/")),
            "{error}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn downloads_from_an_insecure_url_when_allowed() {
        let sandbox = create_empty_sandbox();
        write_insecure_config(
            &sandbox,
            "http://example.invalid",
            "allow-insecure-urls = true",
        );

        let (_, error) = install_insecure(&sandbox).await;

        // The download is attempted, but the host doesn't exist
        assert!(
            !matches!(error, ProtoInstallError::InsecureUrl { .. }),
            "{error}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn downloads_from_a_loopback_url() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, true);
        let proto = create_proto(&sandbox);
        let tool = load_tool(&proto, "x64-linux").await;
        let spec = resolved_spec("1", "1.0.0");

        assert!(server.url.starts_with("http://127.0.0.1:"));

        lock(&tool, &spec).await.unwrap();

        assert_eq!(server.requests(), 1);
    }
}

mod installer_file_names {
    use super::*;
    use std::path::PathBuf;

    // Resolve the names that a plugin may give a download (or its checksum)
    async fn resolve_file_names(names: &[&str]) -> Vec<Option<String>> {
        let sandbox = create_empty_sandbox();
        let proto = create_proto(&sandbox);
        let tool = load_tool_with_plugin(&proto, "api-usage", "proto_api_usage").await;
        let spec = resolved_spec("1", "1.0.0");
        let installer = Installer::new(&tool, &spec);

        names
            .iter()
            .map(|name| {
                installer
                    .resolve_file_name(Some(&name.to_string()), "https://example.com/unused")
                    .ok()
            })
            .collect()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn reduces_names_to_their_file_name() {
        let names = [
            "tool.tar.gz",
            "dist/tool.tar.gz",
            "../tool.tar.gz",
            "../../../tool.tar.gz",
            "/tmp/tool.tar.gz",
            "./tool.tar.gz",
            "tool.tar.gz/",
        ];

        for (name, resolved) in names.iter().zip(resolve_file_names(&names).await) {
            assert_eq!(resolved.as_deref(), Some("tool.tar.gz"), "{name}");
        }
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread")]
    async fn reduces_windows_names_to_their_file_name() {
        let names = [
            "C:\\Windows\\tool.zip",
            "..\\..\\tool.zip",
            "\\\\server\\share\\tool.zip",
        ];

        for (name, resolved) in names.iter().zip(resolve_file_names(&names).await) {
            assert_eq!(resolved.as_deref(), Some("tool.zip"), "{name}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_without_a_file_name() {
        let names = ["", ".", "..", "/", "dist/..", "../.."];

        for (name, resolved) in names.iter().zip(resolve_file_names(&names).await) {
            assert_eq!(resolved, None, "{name}");
        }
    }

    // Returns the temporary directory and the install's result
    async fn install_named(
        sandbox: &Sandbox,
        extra: &str,
    ) -> (PathBuf, Result<(), ProtoInstallError>) {
        let server = spawn_prebuilt_server();

        write_config(sandbox, &server, false, extra);

        let proto = create_proto(sandbox);
        let tool = load_tool_with_plugin(&proto, "api-usage", "proto_api_usage").await;
        let spec = resolved_spec("1", "1.0.0");
        let installer = Installer::new(&tool, &spec);
        let result = installer
            .install(InstallOptions::default())
            .await
            .map(|_| ());

        (installer.temp_dir, result)
    }

    // The server responds with the URL's path, which isn't an archive, so
    // unpacking fails and the download is kept where it was saved (a file
    // that isn't an archive would be moved into the install directory)
    #[tokio::test(flavor = "multi_thread")]
    async fn saves_a_download_name_with_parent_dirs_within_the_temp_dir() {
        let sandbox = create_empty_sandbox();

        let (temp_dir, result) = install_named(
            &sandbox,
            r#"prebuilt-download-name = "../../escaped.tar.gz""#,
        )
        .await;

        assert!(result.is_err());
        assert!(temp_dir.join("in/escaped.tar.gz").exists());
        assert!(!temp_dir.join("escaped.tar.gz").exists());
        assert!(!temp_dir.parent().unwrap().join("escaped.tar.gz").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn saves_an_absolute_download_name_within_the_temp_dir() {
        let sandbox = create_empty_sandbox();
        let outside = sandbox.path().join("outside/escaped.tar.gz");

        let (temp_dir, result) = install_named(
            &sandbox,
            &format!("prebuilt-download-name = '{}'", outside.to_str().unwrap()),
        )
        .await;

        assert!(result.is_err());
        assert!(temp_dir.join("in/escaped.tar.gz").exists());
        assert!(!outside.exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn installs_with_a_reduced_download_name() {
        let sandbox = create_empty_sandbox();

        let (_, result) =
            install_named(&sandbox, r#"prebuilt-download-name = "nested/tool.txt""#).await;

        result.unwrap();
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn saves_a_checksum_name_with_parent_dirs_within_the_temp_dir() {
        let sandbox = create_empty_sandbox();
        let server = spawn_prebuilt_server();

        // The checksum doesn't match (the server responds with the URL's path),
        // but the file is saved before it's verified
        let (temp_dir, result) = install_named(
            &sandbox,
            &format!(
                r#"
prebuilt-checksum-url = "{}/checksum.txt"
prebuilt-checksum-name = "../../escaped.sha256"
"#,
                server.url
            ),
        )
        .await;

        assert!(result.is_err());
        assert!(temp_dir.join("in/escaped.sha256").exists());
        assert!(!temp_dir.join("escaped.sha256").exists());
        assert!(!temp_dir.parent().unwrap().join("escaped.sha256").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_for_a_download_name_without_a_file_name() {
        let sandbox = create_empty_sandbox();

        let (_, result) = install_named(&sandbox, r#"prebuilt-download-name = "..""#).await;

        assert!(matches!(
            result.unwrap_err(),
            ProtoInstallError::InvalidFileName { .. }
        ));
    }
}

mod installer_unpack {
    use super::*;
    use proto_core::flow::manage::{Manager, ProtoManageError};
    use starbase_archive::Archiver;
    use std::path::{Path, PathBuf};

    // Serves the same body for every request
    fn spawn_file_server(body: Vec<u8>) -> PrebuiltServer {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&requests);

        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    break;
                };

                let mut request = Vec::new();
                let mut buffer = [0u8; 1024];

                while let Ok(bytes) = stream.read(&mut buffer) {
                    request.extend_from_slice(&buffer[..bytes]);

                    if bytes == 0 || request.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }

                counter.fetch_add(1, Ordering::SeqCst);

                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    body.len(),
                );
                let _ = stream.write_all(&body);
            }
        });

        PrebuiltServer {
            requests,
            url: format!("http://{addr}"),
        }
    }

    // Packs the files into a `.tar.gz` archive, within the prefix directory
    fn create_archive(dir: &Path, prefix: &str, files: &[(&str, &str)]) -> Vec<u8> {
        let source_dir = dir.join("archive-source");
        let archive_file = dir.join("archive.tar.gz");
        let mut archiver = Archiver::new(&source_dir, &archive_file);

        for (name, contents) in files {
            let file = source_dir.join(name);

            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, contents).unwrap();

            archiver.add_source_file(name, None);
        }

        archiver.set_prefix(prefix);
        archiver.pack_from_ext().unwrap();

        std::fs::read(archive_file).unwrap()
    }

    fn create_tool_archive(dir: &Path) -> Vec<u8> {
        create_archive(
            dir,
            "tool-1.0.0",
            &[("bin/api-usage", "#!/bin/sh"), ("README.md", "")],
        )
    }

    fn write_archive_config(sandbox: &Sandbox, server: &PrebuiltServer, extra: &str) {
        sandbox.create_file(
            ".prototools",
            format!(
                r#"
api-usage = "1"

[tools.api-usage]
prebuilt-url = "{}"
prebuilt-ext = "tar.gz"
prebuilt-archive-prefix = "tool-1.0.0"
primary-exe = "bin/api-usage"
{extra}
"#,
                server.url
            ),
        );
    }

    async fn install(
        sandbox: &Sandbox,
        force: bool,
    ) -> (PathBuf, PathBuf, Result<(), ProtoInstallError>) {
        let proto = create_proto(sandbox);
        let tool = load_tool_with_plugin(&proto, "api-usage", "proto_api_usage").await;
        let spec = resolved_spec("1.0.0", "1.0.0");
        let installer = Installer::new(&tool, &spec);
        let result = installer
            .install(InstallOptions {
                force,
                ..Default::default()
            })
            .await
            .map(|_| ());

        (installer.product_dir, installer.temp_dir, result)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn unpacks_into_the_install_directory() {
        let sandbox = create_empty_sandbox();
        let server = spawn_file_server(create_tool_archive(sandbox.path()));
        write_archive_config(&sandbox, &server, "");

        let (product_dir, temp_dir, result) = install(&sandbox, false).await;

        result.unwrap();

        assert!(product_dir.join("bin/api-usage").exists());
        assert!(product_dir.join("README.md").exists());
        assert!(!temp_dir.join("out").exists());
        assert!(!temp_dir.join("old").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_the_archive_prefix_doesnt_match() {
        let sandbox = create_empty_sandbox();
        let server = spawn_file_server(create_archive(
            sandbox.path(),
            "tool-v1.0.0",
            &[("bin/api-usage", "#!/bin/sh")],
        ));
        write_archive_config(&sandbox, &server, "");

        let proto = create_proto(&sandbox);
        let mut tool = load_tool_with_plugin(&proto, "api-usage", "proto_api_usage").await;
        let mut spec = resolved_spec("1.0.0", "1.0.0");
        let product_dir = tool.get_product_dir(&spec);

        // Through the manager, which cleans up the failed install
        let error = Manager::new(&mut tool)
            .install(&mut spec, InstallOptions::default())
            .await
            .unwrap_err();

        assert!(
            matches!(
                &error,
                ProtoManageError::Install(error) if matches!(
                    error.as_ref(),
                    ProtoInstallError::MissingExecutableWithPrefix { prefix, .. } if prefix == "tool-1.0.0"
                )
            ),
            "{error}"
        );
        assert!(
            miette::Diagnostic::help(&error)
                .unwrap()
                .to_string()
                .contains("the tool-1.0.0 directory")
        );
        assert!(!product_dir.exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn removes_files_of_the_previous_install_when_forced() {
        let sandbox = create_empty_sandbox();
        let server = spawn_file_server(create_tool_archive(sandbox.path()));
        write_archive_config(&sandbox, &server, "");

        let (product_dir, _, result) = install(&sandbox, false).await;

        result.unwrap();
        std::fs::write(product_dir.join("stale.txt"), "").unwrap();

        let (_, temp_dir, result) = install(&sandbox, true).await;

        result.unwrap();

        assert!(product_dir.join("bin/api-usage").exists());
        assert!(!product_dir.join("stale.txt").exists());
        assert!(!temp_dir.join("old").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn restores_the_previous_install_when_forced_and_failing() {
        let sandbox = create_empty_sandbox();
        let server = spawn_file_server(create_tool_archive(sandbox.path()));
        write_archive_config(&sandbox, &server, "");

        let (product_dir, _, result) = install(&sandbox, false).await;

        result.unwrap();
        std::fs::write(product_dir.join("marker"), "").unwrap();

        // The new install fails after it has been moved into place
        let server = spawn_file_server(create_archive(
            sandbox.path(),
            "tool-1.0.0",
            &[("bin/other", "")],
        ));
        write_archive_config(&sandbox, &server, "");

        let (_, _, result) = install(&sandbox, true).await;

        result.unwrap_err();

        assert!(product_dir.join("marker").exists());
        assert!(product_dir.join("bin/api-usage").exists());
        assert!(!product_dir.join("bin/other").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn ignores_files_from_a_killed_unpack() {
        let sandbox = create_empty_sandbox();
        let server = spawn_file_server(create_tool_archive(sandbox.path()));
        write_archive_config(&sandbox, &server, "");

        let proto = create_proto(&sandbox);
        let tool = load_tool_with_plugin(&proto, "api-usage", "proto_api_usage").await;
        let temp_dir = tool.get_version_temp_dir(&resolved_spec("1.0.0", "1.0.0"));

        std::fs::create_dir_all(temp_dir.join("out")).unwrap();
        std::fs::write(temp_dir.join("out/leftover.txt"), "").unwrap();

        let (product_dir, _, result) = install(&sandbox, false).await;

        result.unwrap();

        assert!(product_dir.join("bin/api-usage").exists());
        assert!(!product_dir.join("leftover.txt").exists());
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn runs_a_post_install_script_that_isnt_executable() {
        let sandbox = create_empty_sandbox();
        let server = spawn_file_server(create_archive(
            sandbox.path(),
            "tool-1.0.0",
            &[
                ("bin/api-usage", "#!/bin/sh"),
                ("post.sh", "#!/bin/sh\ntouch post-ran\n"),
            ],
        ));
        write_archive_config(&sandbox, &server, r#"prebuilt-post-script = "post.sh""#);

        let (product_dir, _, result) = install(&sandbox, false).await;

        result.unwrap();

        // Runs within the install directory, once moved into place
        assert!(product_dir.join("post-ran").exists());
    }

    // Another user could otherwise replace a tool's files
    #[cfg(unix)]
    #[tokio::test(flavor = "multi_thread")]
    async fn strips_group_and_other_write_access() {
        use std::os::unix::fs::PermissionsExt;

        let sandbox = create_empty_sandbox();
        let source_dir = sandbox.path().join("archive-source");
        let archive_file = sandbox.path().join("archive.tar.gz");
        let mut archiver = Archiver::new(&source_dir, &archive_file);

        for (name, mode) in [("bin/api-usage", 0o777), ("share/data.txt", 0o666)] {
            let file = source_dir.join(name);

            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "#!/bin/sh").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();

            archiver.add_source_file(name, None);
        }

        archiver.set_prefix("tool-1.0.0");
        archiver.pack_from_ext().unwrap();

        let server = spawn_file_server(std::fs::read(archive_file).unwrap());
        write_archive_config(&sandbox, &server, "");

        let (product_dir, _, result) = install(&sandbox, false).await;

        result.unwrap();

        for (name, mode) in [("bin/api-usage", 0o755), ("share/data.txt", 0o644)] {
            let metadata = std::fs::metadata(product_dir.join(name)).unwrap();

            assert_eq!(metadata.permissions().mode() & 0o777, mode, "{name}");
        }
    }
}

mod manager_install {
    use super::*;

    #[tokio::test(flavor = "multi_thread")]
    async fn failing_install_keeps_the_install_of_a_similar_version() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, false);
        let proto = create_proto(&sandbox);
        // Downloads for riscv64 are not found
        let mut tool = load_tool(&proto, "riscv64-linux").await;

        let existing_dir = tool.get_product_dir(&resolved_spec("1.0.0", "1.0.0"));

        std::fs::create_dir_all(&existing_dir).unwrap();
        std::fs::write(existing_dir.join("marker"), "").unwrap();

        // Was previously encoded to the directory of 1.0.0
        let mut spec = resolved_spec("1.0.0--", "1.0.0--");

        assert_ne!(tool.get_product_dir(&spec), existing_dir);

        Manager::new(&mut tool)
            .install(&mut spec, InstallOptions::default())
            .await
            .unwrap_err();

        assert!(existing_dir.join("marker").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn failing_forced_install_keeps_the_existing_install() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, false);
        let proto = create_proto(&sandbox);
        // Downloads for riscv64 are not found
        let mut tool = load_tool(&proto, "riscv64-linux").await;
        let mut spec = resolved_spec("1.0.0", "1.0.0");
        let existing_dir = tool.get_product_dir(&spec);

        std::fs::create_dir_all(&existing_dir).unwrap();
        std::fs::write(existing_dir.join("marker"), "").unwrap();

        Manager::new(&mut tool)
            .install(
                &mut spec,
                InstallOptions {
                    force: true,
                    ..Default::default()
                },
            )
            .await
            .unwrap_err();

        assert!(existing_dir.join("marker").exists());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn failing_install_removes_the_directory_it_created() {
        let server = spawn_prebuilt_server();
        let sandbox = create_sandbox(&server, false);
        let proto = create_proto(&sandbox);
        let mut tool = load_tool_with_plugin(&proto, "protostar", "proto_mocked_tool").await;
        // The plugin creates the directory and then errors for this version
        let mut spec = resolved_spec("7.0.0", "7.0.0");
        let product_dir = tool.get_product_dir(&spec);

        let error = Manager::new(&mut tool)
            .install(&mut spec, InstallOptions::default())
            .await
            .unwrap_err()
            .to_string();

        assert!(error.contains("Invalid version"), "{error}");
        assert!(!product_dir.exists());
    }
}

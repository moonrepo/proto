use crate::commands::install::{InstallArgs, install_one};
use crate::error::ProtoCliError;
use crate::helpers::fetch_latest_version;
use crate::session::{ProtoSession, SessionResult};
use crate::telemetry::{Metric, track_usage};
use clap::Args;
use iocraft::prelude::element;
use proto_core::{Id, PROTO_PLUGIN_KEY, ToolContext, UnresolvedVersionSpec, Version, is_offline};
use serde::Serialize;
use starbase_console::ui::*;
use starbase_styles::color;
use starbase_utils::{fs, fs::FsError, path};
use std::env;
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tracing::{debug, instrument};

#[derive(Args, Clone, Debug)]
pub struct UpgradeArgs {
    #[arg(help = "Explicit version to upgrade or downgrade to")]
    target: Option<Version>,

    #[arg(long, help = "Check versions only and avoid upgrading")]
    check: bool,
}

#[derive(Serialize)]
struct UpgradeOutput {
    available: bool,
    current_version: String,
    latest_version: String,
    target_version: String,
}

#[instrument(skip(session))]
pub async fn upgrade(session: ProtoSession, args: UpgradeArgs) -> SessionResult {
    if is_offline() {
        return Err(ProtoCliError::UpgradeRequiresInternet.into());
    }

    let current_version = session.cli_version.clone();
    let current = current_version.to_string();

    // An explicit target doesn't need the latest version, so only look it up
    // for the JSON output, which includes it
    let has_explicit_target = args.target.is_some();
    let (target_version, latest_version) = match args.target {
        Some(target) => {
            let latest = if session.is_json_format() {
                Some(fetch_latest_version(&session.env).await?)
            } else {
                None
            };

            (target, latest)
        }
        None => {
            let latest = fetch_latest_version(&session.env).await?;

            (latest.clone(), Some(latest))
        }
    };
    let target = target_version.to_string();

    debug!(
        "Comparing target version {} to current version {}",
        color::hash(&target),
        color::hash(&current),
    );

    let not_available = !has_explicit_target && target_version <= current_version
        || target_version == current_version;

    // Output in JSON so other tools can utilize it
    if session.is_json_format() {
        session.console.write_json_for_format(UpgradeOutput {
            available: !not_available,
            current_version: current,
            latest_version: latest_version
                .map(|version| version.to_string())
                .unwrap_or_default(),
            target_version: target,
        })?;

        return Ok(None);
    }

    // Only compare versions instead of upgrading
    if args.check {
        let target_chain = format!(
            "<version>{current}</version> <mutedlight>→</mutedlight> <version>{target}</version>"
        );

        session.console.notice(
            Variant::Info,
            if target_version == current_version {
                format!("You're already on version <version>{current}</version> of proto!")
            } else if has_explicit_target {
                format!("An explicit version of proto will be used: {target_chain}")
            } else if target_version > current_version {
                format!("A newer version of proto is available: {target_chain}")
            } else {
                format!("An older version of proto is available: {target_chain}")
            },
        )?;

        return Ok(None);
    }

    // Already on the version, so exit early
    if not_available {
        session.console.notice(
            Variant::Info,
            format!("You're already on version <version>{current}</version> of proto!"),
        )?;

        return Ok(None);
    }

    // Only the executables in the store are replaced, so refuse when this
    // one was installed elsewhere, like by a package manager
    let bin_dir = session.env.store.bin_dir.clone();
    let tool_dir = session.env.store.inventory_dir.join(PROTO_PLUGIN_KEY);

    if let Some(exe) = find_unmanaged_exe(&bin_dir, &tool_dir) {
        return Err(ProtoCliError::UpgradeUnmanagedExe { exe, bin_dir }.into());
    }

    // Confirm upgrade if another process is running
    if let Some(pid) = is_running() {
        session.console.notice(
            Variant::Caution,
            format!("Another instance of <shell>proto</shell> is currently running with the process ID {}. You may run into issues if you continue.", pid),
        )?;

        let skip_prompts = session.should_skip_prompts();
        let mut confirmed = false;

        if !skip_prompts {
            session
                .console
                .render_interactive(element! {
                    Confirm(
                        label: if target_version >= current_version {
                            "Continue upgrade?"
                        } else {
                            "Continue downgrade?"
                        },
                        on_confirm: &mut confirmed,
                    )
                })
                .await?;
        }

        if !skip_prompts && !confirmed {
            return Ok(None);
        }
    }

    // Load the tool and install the new version
    install_one(
        session.clone(),
        InstallArgs {
            internal: true,
            spec: Some(UnresolvedVersionSpec::Version(target_version.clone()).into()),
            ..Default::default()
        },
        ToolContext::new(Id::raw(PROTO_PLUGIN_KEY)),
    )
    .await?;

    // Check that the new version runs on this machine before replacing
    // the current binaries with it
    let source_dir = tool_dir.join(target_version.to_string());
    let proto_path = source_dir.join(path::exe_name("proto"));

    if !proto_path.exists() {
        return Err(ProtoCliError::UpgradeFailed {
            bin: "proto".into(),
        }
        .into());
    }

    verify_binary(&proto_path, &target_version)?;

    // Replace the global binaries
    let upgraded = replace_binaries(source_dir, bin_dir)?;

    // Track usage metrics
    track_usage(
        &session.env,
        Metric::UpgradeProto {
            old_version: current.clone(),
            new_version: target.clone(),
        },
    )
    .await;

    if upgraded {
        session.console.notice(
            Variant::Success,
            if target_version >= current_version {
                format!("Upgraded proto to <version>{target}</version>!")
            } else {
                format!("Downgraded proto to <version>{target}</version>!")
            },
        )?;

        return Ok(None);
    }

    Err(ProtoCliError::UpgradeFailed {
        bin: "proto".into(),
    }
    .into())
}

#[cfg(not(debug_assertions))]
fn is_running() -> Option<sysinfo::Pid> {
    use sysinfo::{ProcessStatus, ProcessesToUpdate};

    let self_pid = std::process::id();

    debug!(
        self_pid = self_pid,
        "Checking if proto is currently running in a separate process"
    );

    let mut system = match sysinfo::System::new() {
        Ok(system) => system,
        Err(error) => {
            debug!(
                "Unable to check for running proto processes, as system information couldn't be loaded: {error}"
            );

            return None;
        }
    };

    system.refresh_processes(ProcessesToUpdate::All, true);

    for process in system.processes_by_name("proto".as_ref()) {
        if process.pid().as_u32() == self_pid {
            continue;
        }

        let name = process.name();
        let status = process.status();

        debug!(
            pid = process.pid().as_u32(),
            name = name.to_str(),
            exe = ?process.exe(),
            status = ?status,
            "Found a potential process"
        );

        if (name == "proto"
            || name == "proto-shim"
            || name == "proto.exe"
            || name == "proto-shim.exe")
            && matches!(status, ProcessStatus::Run)
        {
            return Some(process.pid());
        }
    }

    None
}

// Don't check in tests!
#[cfg(debug_assertions)]
fn is_running() -> Option<sysinfo::Pid> {
    None
}

/// Return the real path of the running executable, when it's outside of the
/// store's bin directory, and not a version of proto installed in the store
/// (which a repository may pin).
fn find_unmanaged_exe(bin_dir: &Path, tool_dir: &Path) -> Option<PathBuf> {
    match env::current_exe() {
        Ok(exe) => check_unmanaged_exe(exe, bin_dir, tool_dir),
        Err(error) => {
            debug!(
                "Unable to determine the running executable, so assuming it's within the store: {error}"
            );

            None
        }
    }
}

fn check_unmanaged_exe(exe: PathBuf, bin_dir: &Path, tool_dir: &Path) -> Option<PathBuf> {
    // Compare real paths, as the executable may be run through a symlink,
    // and the store may be within a symlinked directory
    let exe = exe.canonicalize().unwrap_or(exe);
    let bin_dir = bin_dir.canonicalize().ok();
    let tool_dir = tool_dir.canonicalize().ok();

    let is_managed = bin_dir.is_some_and(|dir| exe.parent() == Some(dir.as_path()))
        || tool_dir.is_some_and(|dir| exe.starts_with(dir));

    if is_managed { None } else { Some(exe) }
}

/// Run the new binary to check that it works on this machine (it may require
/// a newer libc, for example), and is the expected version.
#[instrument]
fn verify_binary(exe: &Path, version: &Version) -> Result<(), ProtoCliError> {
    let reason = match Command::new(exe)
        .arg("--version")
        .stdin(Stdio::null())
        .output()
    {
        Ok(output) => {
            let stdout = String::from_utf8_lossy(&output.stdout);

            if !output.status.success() {
                format!(
                    "{}, {}",
                    output.status,
                    String::from_utf8_lossy(&output.stderr).trim()
                )
            } else if stdout
                .split_whitespace()
                .any(|word| word == version.to_string())
            {
                return Ok(());
            } else {
                format!("printed {}", stdout.trim())
            }
        }
        Err(error) => error.to_string(),
    };

    Err(ProtoCliError::UpgradeVerifyFailed {
        exe: exe.to_path_buf(),
        version: version.to_string(),
        reason,
    })
}

#[instrument]
fn replace_binaries(
    source_dir: impl AsRef<Path> + Debug,
    target_dir: impl AsRef<Path> + Debug,
) -> Result<bool, ProtoCliError> {
    let source_dir = source_dir.as_ref();
    let target_dir = target_dir.as_ref();
    let mut staged = vec![];

    // Copy every binary next to the one it replaces first, so that a failure
    // (like a read-only directory or a full disk) keeps the current ones
    for bin_name in [path::exe_name("proto"), path::exe_name("proto-shim")] {
        let input_path = source_dir.join(&bin_name);

        if !input_path.exists() {
            continue;
        }

        let output_path = target_dir.join(&bin_name);

        match stage_binary(&input_path, &output_path) {
            Ok(temp_path) => staged.push((temp_path, output_path)),
            Err(error) => {
                remove_staged_binaries(&staged);

                return Err(error.into());
            }
        }
    }

    // Then move them into place
    for (index, (temp_path, output_path)) in staged.iter().enumerate() {
        if let Err(error) = swap_binary(temp_path, output_path) {
            remove_staged_binaries(&staged[index..]);

            return Err(error.into());
        }
    }

    Ok(!staged.is_empty())
}

fn remove_staged_binaries(staged: &[(PathBuf, PathBuf)]) {
    for (temp_path, _) in staged {
        let _ = fs::remove_file(temp_path);
    }
}

/// Copy a binary to a temporary file in the directory of the binary it
/// replaces, with the same permissions.
fn stage_binary(input_path: &Path, output_path: &Path) -> Result<PathBuf, FsError> {
    let temp_path = output_path.with_file_name(format!(
        ".{}.{}.temp",
        output_path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy(),
        std::process::id()
    ));

    let result = fs::copy_file(input_path, &temp_path).and_then(|_| {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;

            let mode = fs::metadata(output_path)
                .ok()
                .map(|meta| meta.permissions().mode());

            fs::update_perms(&temp_path, mode)?;
        }

        Ok(())
    });

    if let Err(error) = result {
        let _ = fs::remove_file(&temp_path);

        return Err(error);
    }

    Ok(temp_path)
}

#[cfg(unix)]
fn swap_binary(temp_path: &Path, output_path: &Path) -> Result<(), FsError> {
    // Renaming over the current binary replaces it atomically, while a
    // running process keeps executing the previous file
    fs::rename(temp_path, output_path)
}

#[cfg(windows)]
fn swap_binary(temp_path: &Path, output_path: &Path) -> Result<(), FsError> {
    if !output_path.exists() {
        return fs::rename(temp_path, output_path);
    }

    // A running executable can't be replaced or removed, but it can be
    // renamed, so move it aside first. The next command removes it, except
    // for the ones that shims and the activation hook run.
    let backup_path = output_path.with_file_name(format!(
        "{}.backup",
        output_path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
    ));

    fs::rename(output_path, &backup_path)?;

    if let Err(error) = fs::rename(temp_path, output_path) {
        let _ = fs::rename(&backup_path, output_path);

        return Err(error);
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use starbase_sandbox::{Sandbox, create_empty_sandbox};

    fn create_store() -> (Sandbox, PathBuf, PathBuf) {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".proto/bin/proto", "");
        sandbox.create_file(".proto/tools/proto/1.2.3/proto", "");
        sandbox.create_file("other/bin/proto", "");

        let bin_dir = sandbox.path().join(".proto/bin");
        let tool_dir = sandbox.path().join(".proto/tools/proto");

        (sandbox, bin_dir, tool_dir)
    }

    #[test]
    fn exe_in_bin_dir_is_managed() {
        let (_sandbox, bin_dir, tool_dir) = create_store();

        assert_eq!(
            check_unmanaged_exe(bin_dir.join("proto"), &bin_dir, &tool_dir),
            None
        );
    }

    #[test]
    fn exe_in_tool_dir_is_managed() {
        let (_sandbox, bin_dir, tool_dir) = create_store();

        assert_eq!(
            check_unmanaged_exe(tool_dir.join("1.2.3/proto"), &bin_dir, &tool_dir),
            None
        );
    }

    #[test]
    fn exe_outside_store_is_unmanaged() {
        let (sandbox, bin_dir, tool_dir) = create_store();
        let exe = sandbox.path().join("other/bin/proto");

        assert_eq!(
            check_unmanaged_exe(exe.clone(), &bin_dir, &tool_dir),
            Some(exe.canonicalize().unwrap())
        );
    }

    #[test]
    fn exe_below_bin_dir_is_unmanaged() {
        let (sandbox, bin_dir, tool_dir) = create_store();
        sandbox.create_file(".proto/bin/nested/proto", "");

        assert!(check_unmanaged_exe(bin_dir.join("nested/proto"), &bin_dir, &tool_dir).is_some());
    }

    #[test]
    fn exe_without_a_store_is_unmanaged() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file("other/bin/proto", "");

        assert!(
            check_unmanaged_exe(
                sandbox.path().join("other/bin/proto"),
                &sandbox.path().join(".proto/bin"),
                &sandbox.path().join(".proto/tools/proto"),
            )
            .is_some()
        );
    }

    #[cfg(unix)]
    #[test]
    fn exe_linked_to_the_store_is_managed() {
        let (sandbox, bin_dir, tool_dir) = create_store();
        let link = sandbox.path().join("other/bin/link");

        std::os::unix::fs::symlink(bin_dir.join("proto"), &link).unwrap();

        assert_eq!(check_unmanaged_exe(link, &bin_dir, &tool_dir), None);
    }

    #[cfg(unix)]
    #[test]
    fn exe_in_a_linked_store_is_managed() {
        let (sandbox, _, _) = create_store();
        let store = sandbox.path().join("linked-store");

        std::os::unix::fs::symlink(sandbox.path().join(".proto"), &store).unwrap();

        assert_eq!(
            check_unmanaged_exe(
                sandbox.path().join(".proto/bin/proto"),
                &store.join("bin"),
                &store.join("tools/proto"),
            ),
            None
        );
    }

    #[cfg(unix)]
    #[test]
    fn exe_linked_from_the_store_is_unmanaged() {
        let (sandbox, bin_dir, tool_dir) = create_store();
        let link = bin_dir.join("linked");
        let exe = sandbox.path().join("other/bin/proto");

        std::os::unix::fs::symlink(&exe, &link).unwrap();

        assert_eq!(
            check_unmanaged_exe(link, &bin_dir, &tool_dir),
            Some(exe.canonicalize().unwrap())
        );
    }

    #[cfg(unix)]
    mod verify {
        use super::*;

        fn create_exe(script: &str) -> (Sandbox, PathBuf) {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("proto", format!("#!/bin/sh\n{script}\n"));

            let exe = sandbox.path().join("proto");
            fs::update_perms(&exe, None).unwrap();

            (sandbox, exe)
        }

        #[test]
        fn passes_for_the_expected_version() {
            let (_sandbox, exe) = create_exe("echo 'proto 1.2.3'");

            verify_binary(&exe, &Version::new(1, 2, 3)).unwrap();
        }

        #[test]
        fn fails_for_another_version() {
            let (_sandbox, exe) = create_exe("echo 'proto 1.2.30'");

            let error = verify_binary(&exe, &Version::new(1, 2, 3)).unwrap_err();

            assert!(error.to_string().contains("printed proto 1.2.30"));
        }

        #[test]
        fn fails_when_it_errors() {
            let (_sandbox, exe) =
                create_exe("echo 'proto 1.2.3'; echo 'GLIBC_2.39 not found' >&2; exit 1");

            let error = verify_binary(&exe, &Version::new(1, 2, 3)).unwrap_err();

            assert!(error.to_string().contains("GLIBC_2.39 not found"));
        }

        #[test]
        fn fails_when_it_cant_run() {
            let (_sandbox, exe) = create_exe("echo 'proto 1.2.3'");
            fs::update_perms(&exe, Some(0o644)).unwrap();

            assert!(verify_binary(&exe, &Version::new(1, 2, 3)).is_err());
        }
    }

    #[cfg(unix)]
    mod replace {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        fn create_dirs() -> (Sandbox, PathBuf, PathBuf) {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("source/proto", "new proto");
            sandbox.create_file("source/proto-shim", "new shim");

            let source_dir = sandbox.path().join("source");
            let target_dir = sandbox.path().join("target");

            (sandbox, source_dir, target_dir)
        }

        fn read(path: PathBuf) -> String {
            std::fs::read_to_string(path).unwrap()
        }

        fn mode(path: PathBuf) -> u32 {
            std::fs::metadata(path).unwrap().permissions().mode() & 0o777
        }

        fn list(dir: &Path) -> Vec<String> {
            let mut names = std::fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
                .collect::<Vec<_>>();
            names.sort();
            names
        }

        #[test]
        fn creates_missing_binaries() {
            let (_sandbox, source_dir, target_dir) = create_dirs();

            assert!(replace_binaries(&source_dir, &target_dir).unwrap());

            assert_eq!(read(target_dir.join("proto")), "new proto");
            assert_eq!(read(target_dir.join("proto-shim")), "new shim");
            assert_eq!(mode(target_dir.join("proto")), 0o755);
            assert_eq!(list(&target_dir), ["proto", "proto-shim"]);
        }

        #[test]
        fn replaces_binaries_and_keeps_permissions() {
            let (sandbox, source_dir, target_dir) = create_dirs();
            sandbox.create_file("target/proto", "old proto");
            sandbox.create_file("target/proto-shim", "old shim");
            fs::update_perms(target_dir.join("proto"), Some(0o700)).unwrap();

            assert!(replace_binaries(&source_dir, &target_dir).unwrap());

            assert_eq!(read(target_dir.join("proto")), "new proto");
            assert_eq!(read(target_dir.join("proto-shim")), "new shim");
            assert_eq!(mode(target_dir.join("proto")), 0o700);
            // No temporary or backup files are left
            assert_eq!(list(&target_dir), ["proto", "proto-shim"]);
        }

        #[test]
        fn keeps_the_previous_file_for_open_handles() {
            use std::io::Read;

            let (sandbox, source_dir, target_dir) = create_dirs();
            sandbox.create_file("target/proto", "old proto");

            // Like the running executable
            let mut handle = std::fs::File::open(target_dir.join("proto")).unwrap();

            replace_binaries(&source_dir, &target_dir).unwrap();

            let mut content = String::new();
            handle.read_to_string(&mut content).unwrap();

            assert_eq!(content, "old proto");
            assert_eq!(read(target_dir.join("proto")), "new proto");
        }

        #[test]
        fn replaces_a_symlink_instead_of_its_target() {
            let (sandbox, source_dir, target_dir) = create_dirs();
            sandbox.create_file("other/proto", "other proto");
            std::fs::create_dir_all(&target_dir).unwrap();
            std::os::unix::fs::symlink(
                sandbox.path().join("other/proto"),
                target_dir.join("proto"),
            )
            .unwrap();

            replace_binaries(&source_dir, &target_dir).unwrap();

            assert!(!target_dir.join("proto").is_symlink());
            assert_eq!(read(target_dir.join("proto")), "new proto");
            assert_eq!(read(sandbox.path().join("other/proto")), "other proto");
        }

        #[test]
        fn keeps_every_binary_when_one_cant_be_copied() {
            let (sandbox, source_dir, target_dir) = create_dirs();
            sandbox.create_file("target/proto", "old proto");
            sandbox.create_file("target/proto-shim", "old shim");

            // Where the shim would be copied to, so that copying it fails
            std::fs::create_dir_all(
                target_dir.join(format!(".proto-shim.{}.temp", std::process::id())),
            )
            .unwrap();

            assert!(replace_binaries(&source_dir, &target_dir).is_err());

            assert_eq!(read(target_dir.join("proto")), "old proto");
            assert_eq!(read(target_dir.join("proto-shim")), "old shim");
            assert!(
                !target_dir
                    .join(format!(".proto.{}.temp", std::process::id()))
                    .exists()
            );
        }

        #[test]
        fn keeps_binaries_in_a_read_only_dir() {
            // Root can write to read-only directories
            if unsafe { libc::geteuid() } == 0 {
                return;
            }

            let (sandbox, source_dir, target_dir) = create_dirs();
            sandbox.create_file("target/proto", "old proto");
            fs::update_perms(&target_dir, Some(0o555)).unwrap();

            let result = replace_binaries(&source_dir, &target_dir);

            fs::update_perms(&target_dir, Some(0o755)).unwrap();

            assert!(result.is_err());
            assert_eq!(read(target_dir.join("proto")), "old proto");
            assert_eq!(list(&target_dir), ["proto"]);
        }
    }
}

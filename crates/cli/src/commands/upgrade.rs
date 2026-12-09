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

    // Replace the global binaries
    let upgraded = replace_binaries(tool_dir.join(target_version.to_string()), bin_dir)?;

    // Track usage metrics
    track_usage(
        &session.env,
        Metric::UpgradeProto {
            old_version: current.clone(),
            new_version: target.clone(),
        },
    )
    .await?;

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

#[instrument]
fn replace_binaries(
    source_dir: impl AsRef<Path> + Debug,
    target_dir: impl AsRef<Path> + Debug,
) -> Result<bool, ProtoCliError> {
    let source_dir = source_dir.as_ref();
    let target_dir = target_dir.as_ref();
    let mut replaced = false;

    for bin_name in [path::exe_name("proto"), path::exe_name("proto-shim")] {
        let input_path = source_dir.join(&bin_name);

        if !input_path.exists() {
            continue;
        }

        let output_path = target_dir.join(&bin_name);
        let relocate_path = target_dir.join(format!("{bin_name}.backup"));

        if output_path.exists() {
            self_replace(&output_path, &input_path, &relocate_path)?;
        } else {
            fs::copy_file(&input_path, &output_path)?;
            fs::update_perms(&output_path, None)?;
        }

        replaced = true;
    }

    Ok(replaced)
}

#[cfg(unix)]
fn self_replace(
    current_exe: &Path,
    replace_with: &Path,
    relocate_to: &Path,
) -> Result<(), FsError> {
    use std::os::unix::fs::PermissionsExt;

    // If we're a symlink, we need to find the real location and operate on
    // that instead of the link.
    let exe = current_exe.canonicalize().map_err(|error| FsError::Read {
        path: current_exe.to_path_buf(),
        error: Box::new(error),
    })?;
    let perms = fs::metadata(&exe)?.permissions();

    // Relocate the current executable. We do a rename/move as it keeps the
    // same inode's, just changes the literal path. This allows the binary
    // to keep executing without failure. A copy will *not* work!
    fs::rename(exe, relocate_to)?;

    // We then copy the replacement executable to the original location,
    // and attempt to persist the original permissions.
    fs::copy_file(replace_with, current_exe)?;
    fs::update_perms(current_exe, Some(perms.mode()))?;

    Ok(())
}

#[cfg(windows)]
fn self_replace(
    current_exe: &Path,
    replace_with: &Path,
    relocate_to: &Path,
) -> Result<(), FsError> {
    // If we're a symlink, we need to find the real location and operate on
    // that instead of the link.
    let exe = current_exe.canonicalize().map_err(|error| FsError::Read {
        path: current_exe.to_path_buf(),
        error: Box::new(error),
    })?;

    // Relocate the current executable. We do a rename/move as it keeps the
    // same ID/handle, just changes the literal path. This allows the binary
    // to keep executing without failure. A copy will *not* work!
    fs::rename(exe, relocate_to)?;

    // We then copy the replacement executable to a temporary location.
    let mut temp_exe = current_exe.to_path_buf();
    temp_exe.set_extension("temp.exe");

    fs::copy_file(replace_with, &temp_exe)?;

    // And lastly, we move the temporary to the original location. This avoids
    // writing/copying data to the original, and instead does a rename/move.
    fs::rename(temp_exe, current_exe)?;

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
}

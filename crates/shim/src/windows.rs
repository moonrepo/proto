use std::fs;
use std::io::{self, Error};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, exit};
use std::ptr;
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{CloseHandle, FALSE, TRUE};
use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::core::BOOL;

// @see https://github.com/rust-lang/cargo/blob/master/crates/cargo-util/src/process_builder.rs#L605
unsafe extern "system" fn ctrlc_handler(_: u32) -> BOOL {
    // Do nothing; let the child process handle it.
    TRUE
}

// Do "nothing", since Windows sends CTRL-C/BREAK to all processes connected
// to the current console. However, we don't want the shim process to capture it,
// but the underlying process should, so try and pass it through.
pub fn exec_command_and_replace(mut command: Command) -> io::Result<()> {
    unsafe {
        if SetConsoleCtrlHandler(Some(ctrlc_handler), TRUE) == FALSE {
            return Err(Error::other("Could not set Ctrl-C handler."));
        }
    }

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            unsafe {
                let _ = SetConsoleCtrlHandler(Some(ctrlc_handler), FALSE);
            }

            return Err(error);
        }
    };

    kill_child_on_exit(&child);

    let status = child.wait()?;

    exit(status.code().unwrap_or(1))
}

// Unlike signals on Unix, terminating this process (like with `taskkill /F`,
// or Node.js `subprocess.kill()`) doesn't terminate the child, so assign it
// to a job object that terminates its processes when the last handle to it is
// closed, which happens when this process exits. Processes that the child
// creates are not added to the job, so that background processes it starts
// keep running, but proto assigns the tool it executes to a job of its own,
// so the shim, proto and the tool are terminated together. Best effort.
fn kill_child_on_exit(child: &Child) {
    unsafe {
        let job = CreateJobObjectW(ptr::null(), ptr::null());

        if job.is_null() {
            return;
        }

        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;

        let assigned = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION as *const _,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) != FALSE
            && AssignProcessToJobObject(job, child.as_raw_handle()) != FALSE;

        // Otherwise the handle is left open until this process exits
        if !assigned {
            CloseHandle(job);
        }
    }
}

// Always use an `.exe` extension.
pub fn get_exe_file_name(name: &str) -> String {
    if name.ends_with(".exe") {
        name.to_owned()
    } else {
        format!("{name}.exe")
    }
}

// Always use an `.exe` extension.
pub fn get_shim_file_name(name: &str) -> String {
    get_exe_file_name(name)
}

// Shims only differ by file name, so link them to the source executable to
// avoid storing a copy for every shim.
fn link_or_copy_shim(source_path: &Path, shim_path: &Path) -> io::Result<()> {
    // Hard linking a symlink creates another symlink, so resolve it first
    let linked = source_path
        .canonicalize()
        .and_then(|real_path| fs::hard_link(real_path, shim_path));

    // Linking isn't always possible, for example, when the source is on
    // another volume, or the file system or our access doesn't allow it.
    if linked.is_err() {
        fs::copy(source_path, shim_path)?;
    }

    Ok(())
}

// We can't remove or overwrite an executable that is currently running,
// but we can rename it and create the new shim alongside it. The renamed
// shim may still be running when the next shim is created, so it's given a
// unique name, and removed later.
// @see https://stackoverflow.com/a/7198760
pub fn create_shim(source_path: &Path, shim_path: &Path) -> io::Result<()> {
    // Attempt to remove previously renamed exes (but don't fail)
    remove_renamed_shims(shim_path);

    // Rename the current exe
    let renamed_shim_path = get_renamed_shim_path(shim_path);
    let mut renamed_existing = false;

    if shim_path.exists() {
        fs::rename(shim_path, &renamed_shim_path)?;
        renamed_existing = true;
    }

    // Create the new exe
    if let Err(error) = link_or_copy_shim(source_path, shim_path) {
        if renamed_existing {
            let _ = fs::rename(&renamed_shim_path, shim_path);
        }

        return Err(error);
    }

    // Attempt to remove the old exe (but don't fail)
    if renamed_existing {
        let _ = fs::remove_file(renamed_shim_path);
    }

    Ok(())
}

// Like `node.previous-<pid>-<nanos>.exe` for `node.exe`.
fn get_renamed_shim_path(shim_path: &Path) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();

    shim_path.with_extension(format!("previous-{}-{nanos}.exe", std::process::id()))
}

// Remove renamed exes that are no longer running, including
// those with the previous fixed name, like `node.previous.exe`.
fn remove_renamed_shims(shim_path: &Path) {
    let (Some(dir), Some(stem)) = (
        shim_path.parent(),
        shim_path.file_stem().and_then(|stem| stem.to_str()),
    ) else {
        return;
    };

    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    let fixed_name = format!("{stem}.previous.exe");
    let unique_prefix = format!("{stem}.previous-");

    for entry in entries.flatten() {
        let file_name = entry.file_name();

        let Some(name) = file_name.to_str() else {
            continue;
        };

        if name == fixed_name || (name.starts_with(&unique_prefix) && name.ends_with(".exe")) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    fn create_temp_dir(name: &str) -> PathBuf {
        let unique = format!(
            "{name}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let path = std::env::temp_dir().join(unique);

        fs::create_dir_all(&path).unwrap();

        path
    }

    fn list_renamed_shims(dir: &Path) -> Vec<String> {
        let mut names = fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| name.contains(".previous"))
            .collect::<Vec<_>>();

        names.sort();
        names
    }

    // Like a running executable, it can't be removed or replaced
    fn lock_file(path: &Path) -> fs::File {
        OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(path)
            .unwrap()
    }

    #[test]
    fn create_shim_replaces_existing_file() {
        let temp_dir = create_temp_dir("proto-shim-windows");
        let source_path = temp_dir.join("proto-shim.exe");
        let shim_path = temp_dir.join("node.exe");

        fs::write(&source_path, b"new").unwrap();
        fs::write(&shim_path, b"old").unwrap();

        create_shim(&source_path, &shim_path).unwrap();

        assert_eq!(fs::read(&shim_path).unwrap(), b"new");
        assert!(list_renamed_shims(&temp_dir).is_empty());

        fs::remove_dir_all(temp_dir).unwrap();
    }

    #[test]
    fn create_shim_hard_links_source() {
        let temp_dir = create_temp_dir("proto-shim-windows-link");
        let source_path = temp_dir.join("proto-shim.exe");
        let shim_path = temp_dir.join("node.exe");

        fs::write(&source_path, b"before").unwrap();

        create_shim(&source_path, &shim_path).unwrap();

        // Writing in place is only visible through a link to the same file
        fs::write(&source_path, b"after").unwrap();

        assert_eq!(fs::read(&shim_path).unwrap(), b"after");

        fs::remove_dir_all(temp_dir).unwrap();
    }

    #[test]
    fn create_shim_recreates_existing_link() {
        let temp_dir = create_temp_dir("proto-shim-windows-relink");
        let source_path = temp_dir.join("proto-shim.exe");
        let shim_path = temp_dir.join("node.exe");

        fs::write(&source_path, b"shim").unwrap();

        create_shim(&source_path, &shim_path).unwrap();
        create_shim(&source_path, &shim_path).unwrap();

        assert_eq!(fs::read(&shim_path).unwrap(), b"shim");
        assert!(list_renamed_shims(&temp_dir).is_empty());

        fs::remove_dir_all(temp_dir).unwrap();
    }

    #[test]
    fn create_shim_restores_existing_file_on_error() {
        let temp_dir = create_temp_dir("proto-shim-windows-missing");
        let shim_path = temp_dir.join("node.exe");

        fs::write(&shim_path, b"old").unwrap();

        assert!(create_shim(&temp_dir.join("proto-shim.exe"), &shim_path).is_err());
        assert_eq!(fs::read(&shim_path).unwrap(), b"old");

        fs::remove_dir_all(temp_dir).unwrap();
    }

    #[test]
    fn create_shim_while_a_renamed_shim_is_in_use() {
        let temp_dir = create_temp_dir("proto-shim-windows-in-use");
        let source_path = temp_dir.join("proto-shim.exe");
        let shim_path = temp_dir.join("node.exe");
        let renamed_path = temp_dir.join("node.previous.exe");

        fs::write(&source_path, b"new").unwrap();
        fs::write(&shim_path, b"old").unwrap();
        fs::write(&renamed_path, b"older").unwrap();

        let lock = lock_file(&renamed_path);

        create_shim(&source_path, &shim_path).unwrap();

        assert_eq!(fs::read(&shim_path).unwrap(), b"new");
        assert_eq!(list_renamed_shims(&temp_dir), ["node.previous.exe"]);

        // Removed once it's no longer in use
        drop(lock);

        create_shim(&source_path, &shim_path).unwrap();

        assert!(list_renamed_shims(&temp_dir).is_empty());

        fs::remove_dir_all(temp_dir).unwrap();
    }

    #[test]
    fn create_shim_removes_only_its_renamed_shims() {
        let temp_dir = create_temp_dir("proto-shim-windows-cleanup");
        let source_path = temp_dir.join("proto-shim.exe");
        let shim_path = temp_dir.join("node.exe");

        fs::write(&source_path, b"new").unwrap();

        for name in [
            "node.previous-123-456.exe",
            "node.previous.exe",
            "nodejs.previous.exe",
            "npm.previous-123-456.exe",
        ] {
            fs::write(temp_dir.join(name), b"old").unwrap();
        }

        create_shim(&source_path, &shim_path).unwrap();

        assert_eq!(
            list_renamed_shims(&temp_dir),
            ["nodejs.previous.exe", "npm.previous-123-456.exe"]
        );

        fs::remove_dir_all(temp_dir).unwrap();
    }
}

// NOTE: We want to keep the shim binary as lean as possible,
// so these imports primarily use std, and avoid fat crates.

use anyhow::{Result, anyhow};
use proto_shim::{exec_command_and_replace, locate_proto_exe};
use rust_json::{JsonElem as Json, json_parse};
use starbase_utils::envx;
use std::collections::HashMap;
use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::OnceLock;
use std::{env, fs};

static DEBUG: OnceLock<bool> = OnceLock::new();

// We don't want to pull the entire `tracing` or `log` crates
// into this binary, as we want it to be super lean. So we have
// this very rudimentary logging system.
macro_rules! debug {
    ($($arg:tt)*) => {
        if *DEBUG.get_or_init(|| env::var("PROTO_DEBUG_SHIM").is_ok()) {
            eprintln!($($arg)*);
        }
    };
}

fn get_proto_home() -> Result<PathBuf> {
    debug!("Determining proto home direcory");

    if let Some(root) = envx::path_var("PROTO_HOME") {
        debug!(
            "Found in `PROTO_HOME` environment variable: {}",
            root.display()
        );

        return Ok(root);
    }

    if let Some(root) = envx::path_var("XDG_DATA_HOME") {
        let xdg_dir = root.join("proto");

        debug!(
            "Found in `XDG_DATA_HOME` environment variable: {}",
            xdg_dir.display()
        );

        return Ok(xdg_dir);
    }

    #[allow(deprecated)]
    let home_dir = env::home_dir()
        .ok_or_else(|| anyhow!("Unable to determine user home directory."))?
        .join(".proto");

    debug!("Using system home directory: {home_dir:?}");

    Ok(home_dir)
}

/// Return the name of the shim from its file name, which is the name of the
/// executable it runs, minus the `.exe` extension on Windows.
fn get_shim_name(file_name: &str, windows: bool) -> &str {
    if windows {
        let len = file_name.len();

        if len > 4
            && file_name.is_char_boundary(len - 4)
            && file_name[len - 4..].eq_ignore_ascii_case(".exe")
        {
            return &file_name[0..len - 4];
        }
    }

    file_name
}

/// Find the key of the shim in the registry, which is the name of the executable
/// as the plugin wrote it. The shim may be run with a name that differs in case
/// (Windows and macOS file systems are case-insensitive), so when no key matches
/// exactly, a key that only differs in case is used.
fn find_registry_key<'a>(keys: impl IntoIterator<Item = &'a str>, name: &str) -> Option<&'a str> {
    let lower_name = name.to_lowercase();
    let mut found: Option<&str> = None;

    for key in keys {
        if key == name {
            return Some(key);
        }

        // Sorted, so that the same key is always used
        if key.to_lowercase() == lower_name && found.is_none_or(|prev| key < prev) {
            found = Some(key);
        }
    }

    found
}

fn create_command(args: Vec<OsString>, name: &str) -> Result<(Command, String)> {
    let proto_home_dir = get_proto_home()?;
    let registry_path = proto_home_dir.join("shims").join("registry.json");
    let mut shim = Json::Object(HashMap::default());
    let mut shim_name = None;

    // Load the shims registry if it exists
    if registry_path.exists() {
        debug!("Loading shim registry config: {registry_path:?}");

        let file = fs::read_to_string(registry_path)?;
        let mut registry = json_parse(&file).unwrap_or(Json::Null);

        debug!("Loaded: {file}");
        debug!("Extracting {name} config");

        if let Json::Object(shims) = &mut registry {
            if let Some(key) =
                find_registry_key(shims.keys().map(|key| key.as_str()), name).map(String::from)
            {
                let shim_entry = shims.remove(&key).unwrap_or(Json::Null);

                if shim_entry.is_object() {
                    shim = shim_entry;
                    debug!("Extracted from key {key}");
                } else {
                    debug!("Not extracted, config is not an object");
                }

                shim_name = Some(key);
            } else {
                debug!("Not extracted, key does not exist");
            }
        }
    }

    // Built-in tools are lowercase, so without a registry entry,
    // assume the shim is for one of them, regardless of its case
    let resolved_name = shim_name.unwrap_or_else(|| name.to_lowercase());
    let shim_name = resolved_name.as_str();

    debug!("Using shim name: {shim_name}");

    // Determine args to pass to the underlying binary
    let mut passthrough_args = vec![];

    if let Json::Array(before_args) = &shim["before_args"] {
        debug!("Inheriting config `before_args`");

        for arg in before_args {
            if let Json::Str(arg) = arg {
                passthrough_args.push(OsString::from(arg));
            }
        }
    }

    if args.len() > 1 {
        debug!("Inheriting args passed on the command line");

        for (i, arg) in args.into_iter().enumerate() {
            if i == 0 {
                continue; // The exe
            }

            passthrough_args.push(arg);
        }
    }

    if let Json::Array(after_args) = &shim["after_args"] {
        debug!("Inheriting config `after_args`");

        for arg in after_args {
            if let Json::Str(arg) = arg {
                passthrough_args.push(OsString::from(arg));
            }
        }
    }

    // Create the command and handle alternate logic
    let proto_bin = locate_proto_exe("proto").unwrap_or_else(|| "proto".into());

    debug!("Locating proto binary: {proto_bin:?}");

    let mut command = Command::new(proto_bin);
    let mut use_alt = false;

    // command.args(["run", "node", "--"]);
    // command.arg("./docs/shim-test.mjs");
    // command.arg("--version");

    // Old
    if let Json::Str(parent_name) = &shim["parent"] {
        debug!("Inheriting config `parent`");
        debug!("Running tool {parent_name}");

        command.args(["run", parent_name]);
        use_alt = true;
    }
    // New
    else if let Json::Str(context_name) = &shim["context"] {
        debug!("Inheriting config `context`");
        debug!("Running tool {context_name}");

        command.args(["run", context_name]);
        use_alt = true;
    } else {
        debug!("Running tool {shim_name}");

        command.args(["run", shim_name]);
    }

    if use_alt {
        // Old
        if matches!(shim["alt_bin"], Json::Bool(true)) {
            debug!("Inheriting config `alt_bin`");
            debug!("Running tool alternate {shim_name}");

            command.args(["--alt", shim_name]);
        }
        // New
        else if matches!(shim["alt_exe"], Json::Bool(true)) {
            debug!("Inheriting config `alt_exe`");
            debug!("Running tool alternate {shim_name}");

            command.args(["--exe", shim_name]);
        }
    }

    if !passthrough_args.is_empty() {
        debug!("Passing through arguments: {passthrough_args:?}");

        command.arg("--");
        command.args(passthrough_args);
    }

    if let Json::Object(env_vars) = &shim["env_vars"] {
        debug!("Inheriting config `env_vars`");

        for (env, value) in env_vars {
            if let Json::Str(var) = value {
                command.env(env, var);
            }
        }
    }

    debug!("Created proto command");

    Ok((command, resolved_name))
}

pub fn main() -> Result<()> {
    debug!("Running proto shim");

    // Extract arguments to pass-through
    let args = env::args_os().collect::<Vec<_>>();

    debug!("Extracting arguments: {args:?}");

    let exe_path = env::current_exe().unwrap_or_else(|_| PathBuf::from(&args[0]));

    debug!("Extracting current executable: {exe_path:?}");

    // Extract the tool from the shim's file name
    let file_name = exe_path
        .file_name()
        .map(|file| file.to_string_lossy())
        .unwrap_or_default();
    let name = get_shim_name(&file_name, cfg!(windows));

    debug!("Determining tool from shim name: {name}");

    if name.is_empty() || name.to_lowercase().contains("proto-shim") {
        // On error, be very clear that the error was due to proto-shim / proto interaction. The user is expecting to
        // run some external application and may not be aware the the even shim existing.
        return Err(anyhow!(
            "proto-shim: Invalid shim name detected. Unable to execute the appropriate proto tool.\nPlease refer to the documentation or ask for support on Discord."
        ));
    }

    // Create and execute the command
    debug!("Creating proto command with arguments");

    let (mut command, shim_name) = match create_command(args, name) {
        Ok(result) => result,
        Err(err) => {
            return Err(anyhow!(
                "proto-shim: Failed to prepare proto command for the tool: {err}.\nPlease refer to the documentation or ask for support on Discord."
            ));
        }
    };

    command.env("PROTO_SHIM_NAME", shim_name);
    command.env("PROTO_SHIM_PATH", exe_path);

    debug!("Executing proto command");
    debug!("This will replace the current process and stop debugging!");

    // Ensure any buffered debug output reaches the captured stream before
    // exec_command_and_replace takes over the process (Unix) or before the
    // shim process exits with the child's status (Windows). Without this,
    // diagnostics get stranded in the buffer and the log is silent on failures.
    let _ = std::io::stderr().flush();

    // On success, this replaces the current process or exits.
    match exec_command_and_replace(command) {
        Ok(()) => {
            // Note this is dead code. On success this process is no more.
            Ok(())
        }
        Err(err) => Err(anyhow!(
            "proto-shim: Failed to execute proto for the shimmed command: {err}\nPlease refer to the documentation or ask for support on Discord."
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod shim_name {
        use super::*;

        #[test]
        fn keeps_the_name_as_is_on_unix() {
            assert_eq!(get_shim_name("MyTool", false), "MyTool");
            assert_eq!(get_shim_name("node", false), "node");
            assert_eq!(get_shim_name("tool.exe", false), "tool.exe");
        }

        #[test]
        fn removes_a_trailing_exe_on_windows() {
            assert_eq!(get_shim_name("node.exe", true), "node");
            assert_eq!(get_shim_name("nOde.EXE", true), "nOde");
            assert_eq!(get_shim_name("MyTool.Exe", true), "MyTool");
            assert_eq!(get_shim_name("node", true), "node");
        }

        #[test]
        fn keeps_exe_within_the_name() {
            assert_eq!(get_shim_name("run.exec", false), "run.exec");
            assert_eq!(get_shim_name("run.exec.exe", true), "run.exec");
            assert_eq!(get_shim_name(".exe", true), ".exe");
        }
    }

    mod registry_key {
        use super::*;

        fn find<'a>(keys: &[&'a str], name: &str) -> Option<&'a str> {
            find_registry_key(keys.iter().copied(), name)
        }

        #[test]
        fn matches_exactly() {
            assert_eq!(find(&["node", "MyTool"], "MyTool"), Some("MyTool"));
            assert_eq!(find(&["node", "MyTool"], "node"), Some("node"));
        }

        #[test]
        fn matches_a_key_that_differs_in_case() {
            assert_eq!(find(&["node", "MyTool"], "NODE"), Some("node"));
            assert_eq!(find(&["node", "MyTool"], "mytool"), Some("MyTool"));
        }

        #[test]
        fn prefers_an_exact_match() {
            assert_eq!(find(&["r", "R"], "R"), Some("R"));
            assert_eq!(find(&["R", "r"], "r"), Some("r"));
        }

        #[test]
        fn picks_the_same_key_when_multiple_differ_in_case() {
            assert_eq!(find(&["toolX", "ToolX"], "toolx"), Some("ToolX"));
            assert_eq!(find(&["ToolX", "toolX"], "toolx"), Some("ToolX"));
        }

        #[test]
        fn doesnt_match_other_keys() {
            assert_eq!(find(&["node", "npm"], "npx"), None);
            assert_eq!(find(&[], "node"), None);
        }
    }
}

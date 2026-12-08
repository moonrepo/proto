//! Host functions that are executed on the host machine, and are exposed
//! to WASM plugins (the guest) through the PDKs.

use crate::clients::{HttpClient, WarpgateHttpClientError};
use crate::plugin_error::WarpgatePluginError;
use crate::security::{redact_input, redact_map, redact_value};
use extism::{CurrentPlugin, Error, Function, UserData, Val, ValType};
use rustc_hash::FxHashMap;
use starbase_console::EmptyReporter;
use starbase_process::{Command, Env, ProcessError, output_to_string};
use starbase_shell::ShellType;
use starbase_styles::{apply_style_tags, color};
use starbase_utils::net::{self, DownloadOptions};
use starbase_utils::{envx, fs};
use std::env;
use std::path::{Component, PathBuf};
use std::str::FromStr;
use std::sync::Arc;
use std::time::Instant;
use system_env::find_command_on_path;
use tokio::runtime::Handle;
use tracing::{debug, error, instrument, trace, warn};
use warpgate_api::{
    DownloadFileInput, DownloadFileOutput, ExecCommandInput, ExecCommandOutput, HostLogInput,
    HostLogTarget, SendRequestInput, SendRequestMethod, SendRequestOutput,
    convert_to_real_native_path, convert_to_real_path,
};

/// Split a list of paths from a plugin. Plugins may delimit them with `:` or `;`
/// whatever the host's OS (the PDK's `add_host_paths` uses `:`), so both are
/// delimiters, except for the `:` of a Windows drive letter (like `C:\` or `C:/`).
/// Empty paths are skipped, as they'd add the current directory to `PATH`.
fn split_plugin_paths(value: &str, is_windows: bool) -> Vec<&str> {
    let mut paths = vec![];

    for list in value.split(';') {
        let mut start = 0;

        for (index, _) in list.match_indices(':') {
            let bytes = list.as_bytes();
            let is_drive = is_windows
                && index == start + 1
                && bytes[start].is_ascii_alphabetic()
                && matches!(bytes.get(index + 1), Some(b'/' | b'\\'));

            if !is_drive {
                paths.push(&list[start..index]);
                start = index + 1;
            }
        }

        paths.push(&list[start..]);
    }

    paths.retain(|path| !path.is_empty());
    paths
}

/// Data passed to each host function.
#[derive(Clone)]
pub struct HostData {
    /// Location where cached files are stored.
    pub cache_dir: PathBuf,

    /// The platform the plugin is targeting, when it's not the host machine.
    /// Executing a command logs a warning while set, as its output only
    /// reflects the host, and may be wrong for the targeted platform.
    pub foreign_platform: Option<String>,

    /// Instance of our HTTP client, used for sending requests.
    pub http_client: Arc<HttpClient>,

    /// Mapping of virtual paths, from host to guest paths.
    pub virtual_paths: Vec<(PathBuf, PathBuf)>,

    /// Current working directory, in which commands are executed.
    pub working_dir: PathBuf,
}

/// Create a list of our built-in host functions.
pub fn create_host_functions(data: HostData) -> Vec<Function> {
    vec![
        Function::new(
            "download_file",
            [ValType::I64],
            [ValType::I64],
            UserData::new(data.clone()),
            download_file,
        ),
        Function::new(
            "exec_command",
            [ValType::I64],
            [ValType::I64],
            UserData::new(data.clone()),
            exec_command,
        ),
        Function::new(
            "get_env_var",
            [ValType::I64],
            [ValType::I64],
            UserData::new(()),
            get_env_var,
        ),
        Function::new(
            "get_env_vars",
            [ValType::I64],
            [ValType::I64],
            UserData::new(()),
            get_env_vars,
        ),
        Function::new("host_log", [ValType::I64], [], UserData::new(()), host_log),
        Function::new(
            "send_request",
            [ValType::I64],
            [ValType::I64],
            UserData::new(data.clone()),
            send_request,
        ),
        Function::new(
            "set_env_var",
            [ValType::I64, ValType::I64],
            [],
            UserData::new(data.clone()),
            set_env_var,
        ),
        Function::new(
            "set_env_vars",
            [ValType::I64],
            [],
            UserData::new(data.clone()),
            set_env_vars,
        ),
    ]
}

// Logging

#[instrument(name = "host_func_log", skip_all)]
fn host_log(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    _outputs: &mut [Val],
    _user_data: UserData<()>,
) -> Result<(), Error> {
    let input: HostLogInput = serde_json::from_str(plugin.memory_get_val(&inputs[0])?)?;
    let message = apply_style_tags(input.message);

    match input.target {
        HostLogTarget::Stderr => {
            if input.data.is_empty() {
                eprintln!("{message}");
            } else {
                eprintln!(
                    "{message} {}",
                    color::muted_light(format!("({:?})", input.data)),
                );
            }
        }
        HostLogTarget::Stdout => {
            if input.data.is_empty() {
                println!("{message}");
            } else {
                println!(
                    "{message} {}",
                    color::muted_light(format!("({:?})", input.data)),
                );
            }
        }
        // Levels
        HostLogTarget::Debug => {
            debug!(data = ?input.data, "{message}");
        }
        HostLogTarget::Error => {
            error!(data = ?input.data, "{message}");
        }
        HostLogTarget::Warn => {
            warn!(data = ?input.data, "{message}");
        }
        _ => {
            trace!(data = ?input.data, "{message}");
        }
    };

    Ok(())
}

// Commands

#[instrument(name = "host_func_exec_command", skip_all)]
fn exec_command(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    user_data: UserData<HostData>,
) -> Result<(), Error> {
    let instant = Instant::now();
    let input_raw: String = plugin.memory_get_val(&inputs[0])?;
    let input: ExecCommandInput = serde_json::from_str(&input_raw)?;
    let uuid = plugin.id().to_string();

    trace!(
        plugin = &uuid,
        input = %redact_input(&input_raw, "env"),
        "Calling host function {}",
        color::label("exec_command"),
    );

    let data = user_data.get()?;
    let data = data.lock().unwrap();

    // Plugins can check `HostEnvironment.foreign` themselves, but older
    // plugins don't know about it, so call out a potentially wrong result
    if let Some(platform) = &data.foreign_platform {
        warn!(
            plugin = &uuid,
            "Plugin executed command {} while targeting {platform}, but the output reflects the host machine, not {platform}",
            color::shell(&input.command),
        );
    }

    let debug_output = env::var("WARPGATE_DEBUG_COMMAND").ok();
    let should_stream = input.stream
        || debug_output
            .as_ref()
            .is_some_and(|level| level == "all" || level == "stream");

    // Relative or absolute file path
    let maybe_exe = if input.command.contains('/') || input.command.contains('\\') {
        let path = convert_to_real_native_path(&input.command, &data.virtual_paths);

        if path.exists() {
            // This is temporary since WASI does not support updating file permissions yet!
            if input.set_executable && !fs::is_executable(&path) {
                fs::update_perms(&path, None)?;
            }

            Some(path)
        } else {
            None
        }
    }
    // Command on PATH
    else {
        find_command_on_path(&input.command)
    };

    let Some(exe) = &maybe_exe else {
        return Err(WarpgatePluginError::MissingCommand {
            command: input.command.clone(),
        }
        .into());
    };

    // Determine working directory
    let cwd = input
        .cwd
        .as_ref()
        .map(|cwd| convert_to_real_native_path(cwd, &data.virtual_paths))
        .unwrap_or_else(|| data.working_dir.clone());

    // Determine the shell
    let shell_name = input.shell.or_else(|| env::var("PROTO_SHELL").ok());

    // Create the command
    let mut command = Command::<EmptyReporter>::new(exe);
    command.args(&input.args).cwd(&cwd);

    match &shell_name {
        Some(shell_name) => {
            command.set_shell(ShellType::from_str(shell_name)?);
        }
        None => {
            command.no_shell();
        }
    };

    for (key, value) in &input.env {
        if let Some(key) = key.strip_suffix('?') {
            command.env_with_behavior(key, Env::SetIfMissing(value.into()));
        } else if let Some(key) = key.strip_suffix('!') {
            command.env_remove(key);
        } else {
            command.env(key, value);
        }
    }

    if !input.paths.is_empty() {
        let env_paths = envx::paths();
        let mut paths = Vec::with_capacity(env_paths.len() + input.paths.len());

        paths.extend(
            input
                .paths
                .iter()
                .map(|path| convert_to_real_native_path(path, &data.virtual_paths)),
        );
        paths.extend(env_paths);

        // Set explicitly instead of with `prepend_paths`, so that these
        // paths take precedence over a `PATH` passed in `env`
        command.env("PATH", env::join_paths(paths)?);
    }

    // Plugins inspect the exit code themselves (see `error_on_nonzero` in the
    // PDK). The child isn't contained (the default), so it stays in our
    // process group, and can prompt through the terminal (like Git for
    // credentials) without being stopped.
    command.set_error_on_nonzero(false);

    trace!(
        plugin = &uuid,
        shell = &shell_name,
        exe = &input.command,
        args = ?input.args,
        cwd = ?cwd,
        "Executing command on host machine"
    );

    // Host functions are synchronous, so block until the child exits
    let result = if should_stream {
        command.exec_stream_output_blocking()
    } else {
        command.exec_capture_output_blocking()
    }
    // Failing to spawn or communicate with the child wraps the
    // underlying IO error, so return that as-is, as we did before
    .map_err(|report| match report.downcast::<ProcessError>() {
        Ok(
            ProcessError::Capture { error, .. }
            | ProcessError::Stream { error, .. }
            | ProcessError::StreamCapture { error, .. }
            | ProcessError::WriteInput { error, .. },
        ) => Error::new(*error),
        Ok(error) => Error::new(error),
        Err(report) => Error::msg(report.to_string()),
    })?;

    let output = ExecCommandOutput {
        command: input.command.clone(),
        exit_code: result.code().unwrap_or(-1),
        stderr: output_to_string(&result.stderr),
        stdout: output_to_string(&result.stdout),
        streamed: should_stream,
    };

    trace!(
        plugin = plugin.id().to_string(),
        shell = &shell_name,
        exe = ?exe,
        pid = result.pid,
        exit_code = output.exit_code,
        stderr = if debug_output.is_some() {
            Some(&output.stderr)
        } else {
            None
        },
        stderr_len = output.stderr.len(),
        stdout = if debug_output.is_some() {
            Some(&output.stdout)
        } else {
            None
        },
        stdout_len = output.stdout.len(),
        "Called host function {} in {:?}",
        color::label("exec_command"),
        instant.elapsed()
    );

    plugin.memory_set_val(&mut outputs[0], serde_json::to_string(&output)?)?;

    Ok(())
}

#[instrument(name = "host_func_send_request", skip_all)]
fn send_request(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    user_data: UserData<HostData>,
) -> Result<(), Error> {
    let instant = Instant::now();
    let input_raw: String = plugin.memory_get_val(&inputs[0])?;
    let input: SendRequestInput = serde_json::from_str(&input_raw)?;
    let uuid = plugin.id().to_string();

    trace!(
        plugin = &uuid,
        input = %redact_input(&input_raw, "headers"),
        "Calling host function {}",
        color::label("send_request"),
    );

    let data = user_data.get()?;
    let data = data.lock().unwrap();

    trace!(
        plugin = &uuid,
        method = ?input.method,
        url = &input.url,
        "Sending request from host machine"
    );

    let (ok, status, bytes) = Handle::current().block_on(async {
        let mut client = match input.method {
            SendRequestMethod::Get => data.http_client.get(&input.url),
            SendRequestMethod::Post => data.http_client.post(&input.url),
        };

        for (name, value) in input.headers {
            client = client.header(name, data.http_client.expand_env_vars(&value));
        }

        if let Some(timeout) = plugin.time_remaining() {
            client = client.timeout(timeout);
        }

        let response = client
            .send()
            .await
            .map_err(|error| HttpClient::map_error(input.url.clone(), error))?;

        let ok = response.status().is_success();
        let status = response.status().as_u16();
        let bytes = response
            .bytes()
            .await
            .map_err(|error| WarpgateHttpClientError::Http {
                url: input.url.clone(),
                error: Box::new(error),
            })?;

        Ok::<_, WarpgateHttpClientError>((ok, status, bytes))
    })?;

    // Create and return our intermediate shapes
    let memory = plugin.memory_new(Vec::from(bytes))?;

    let output = SendRequestOutput {
        body: Vec::new(),
        body_length: memory.length,
        body_offset: memory.offset,
        status,
    };

    trace!(
        plugin = &uuid,
        ok,
        status,
        length = memory.length,
        "Called host function {} in {:?}",
        color::label("send_request"),
        instant.elapsed()
    );

    plugin.memory_set_val(&mut outputs[0], serde_json::to_string(&output)?)?;

    Ok(())
}

#[instrument(name = "host_func_download_file", skip_all)]
fn download_file(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    user_data: UserData<HostData>,
) -> Result<(), Error> {
    let instant = Instant::now();
    let input_raw: String = plugin.memory_get_val(&inputs[0])?;
    let input: DownloadFileInput = serde_json::from_str(&input_raw)?;
    let uuid = plugin.id().to_string();

    trace!(
        plugin = &uuid,
        input = %redact_input(&input_raw, "headers"),
        "Calling host function {}",
        color::label("download_file"),
    );

    let data = user_data.get()?;
    let data = data.lock().unwrap();

    // Only download into the mapped paths, the same that plugins can write to
    // with WASI, as unmapped paths were used as-is, and `..` could leave them
    let dest_file = input
        .file
        .components()
        .all(|component| component != Component::ParentDir)
        .then(|| convert_to_real_path(&input.file, &data.virtual_paths))
        .flatten()
        .map(|path| path.into_inner())
        .ok_or_else(|| WarpgatePluginError::InvalidDownloadPath {
            path: input.file.to_path_buf(),
        })?;

    trace!(
        plugin = &uuid,
        url = &input.url,
        file = ?dest_file,
        "Downloading file on host machine"
    );

    Handle::current().block_on(net::download_from_url_with_options(
        &input.url,
        &dest_file,
        DownloadOptions {
            downloader: Some(Box::new(
                data.http_client
                    .create_downloader_with_headers(input.headers),
            )),
            ..Default::default()
        },
    ))?;

    let output = DownloadFileOutput {
        file: input.file,
        size: fs::metadata(&dest_file)?.len(),
    };

    trace!(
        plugin = &uuid,
        size = output.size,
        "Called host function {} in {:?}",
        color::label("download_file"),
        instant.elapsed()
    );

    plugin.memory_set_val(&mut outputs[0], serde_json::to_string(&output)?)?;

    Ok(())
}

#[instrument(name = "host_func_get_env_var", skip_all)]
fn get_env_var(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    _user_data: UserData<()>,
) -> Result<(), Error> {
    let name: String = plugin.memory_get_val(&inputs[0])?;
    let uuid = plugin.id().to_string();

    trace!(
        plugin = &uuid,
        name = &name,
        "Calling host function {}",
        color::label("get_env_var"),
    );

    let value = env::var(&name).unwrap_or_default();

    trace!(
        plugin = &uuid,
        value = redact_value(&name, &value),
        "Called host function {}",
        color::label("get_env_var"),
    );

    plugin.memory_set_val(&mut outputs[0], value)?;

    Ok(())
}

#[instrument(name = "host_func_get_env_vars", skip_all)]
fn get_env_vars(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    outputs: &mut [Val],
    _user_data: UserData<()>,
) -> Result<(), Error> {
    let names: Vec<String> = serde_json::from_str(plugin.memory_get_val(&inputs[0])?)?;
    let uuid = plugin.id().to_string();

    trace!(
        plugin = &uuid,
        names = ?names,
        "Calling host function {}",
        color::label("get_env_vars"),
    );

    // Unlike `get_env_var`, variables that are not set (or are not
    // valid Unicode) are omitted, so the guest can tell them apart
    // from variables that are set to an empty value
    let vars = names
        .into_iter()
        .filter_map(|name| env::var(&name).ok().map(|value| (name, value)))
        .collect::<FxHashMap<_, _>>();

    trace!(
        plugin = &uuid,
        vars = ?redact_map(&vars),
        "Called host function {}",
        color::label("get_env_vars"),
    );

    plugin.memory_set_val(&mut outputs[0], serde_json::to_string(&vars)?)?;

    Ok(())
}

#[instrument(name = "host_func_set_env_var", skip_all)]
fn set_env_var(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    _outputs: &mut [Val],
    user_data: UserData<HostData>,
) -> Result<(), Error> {
    let name: String = plugin.memory_get_val(&inputs[0])?;
    let value: String = plugin.memory_get_val(&inputs[1])?;
    let uuid = plugin.id().to_string();

    trace!(
        plugin = &uuid,
        name = &name,
        value = redact_value(&name, &value),
        "Calling host function {}",
        color::label("set_env_var"),
    );

    let data = user_data.get()?;
    let data = data.lock().unwrap();

    set_host_env_var(&uuid, "set_env_var", &data, name, value)
}

#[instrument(name = "host_func_set_env_vars", skip_all)]
fn set_env_vars(
    plugin: &mut CurrentPlugin,
    inputs: &[Val],
    _outputs: &mut [Val],
    user_data: UserData<HostData>,
) -> Result<(), Error> {
    let vars: FxHashMap<String, String> = serde_json::from_str(plugin.memory_get_val(&inputs[0])?)?;
    let uuid = plugin.id().to_string();

    trace!(
        plugin = &uuid,
        vars = ?redact_map(&vars),
        "Calling host function {}",
        color::label("set_env_vars"),
    );

    let data = user_data.get()?;
    let data = data.lock().unwrap();

    for (name, value) in vars {
        set_host_env_var(&uuid, "set_env_vars", &data, name, value)?;
    }

    Ok(())
}

// Shared by `set_env_var` and `set_env_vars`. Setting `PATH` appends
// to the current value instead of overwriting it.
fn set_host_env_var(
    uuid: &str,
    func: &str,
    data: &HostData,
    name: String,
    value: String,
) -> Result<(), Error> {
    if name == "PATH" {
        let new_path = split_plugin_paths(&value, cfg!(windows))
            .into_iter()
            .map(|path| convert_to_real_native_path(path, &data.virtual_paths))
            .collect::<Vec<_>>();

        trace!(
            plugin = uuid,
            name = &name,
            path = ?new_path,
            "Called host function {}",
            color::label(func),
        );

        let mut path = envx::paths();
        path.extend(new_path);

        unsafe { env::set_var("PATH", env::join_paths(path)?) };
    } else {
        trace!(
            plugin = uuid,
            name = &name,
            value = redact_value(&name, &value),
            "Called host function {}",
            color::label(func),
        );

        unsafe { env::set_var(name, value) };
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    mod split_paths {
        use super::*;

        #[test]
        fn splits_on_both_delimiters() {
            assert_eq!(
                split_plugin_paths("/a/bin:/b/bin;/c/bin", false),
                ["/a/bin", "/b/bin", "/c/bin"]
            );
        }

        #[test]
        fn skips_empty_paths() {
            assert_eq!(
                split_plugin_paths(":/a/bin::/b/bin;;", false),
                ["/a/bin", "/b/bin"]
            );
        }

        #[test]
        fn keeps_drive_letters_on_windows() {
            assert_eq!(
                split_plugin_paths("C:\\Users\\a\\.cargo\\bin:/userhome/bin;D:/tools", true),
                ["C:\\Users\\a\\.cargo\\bin", "/userhome/bin", "D:/tools"]
            );
        }

        #[test]
        fn splits_drive_letters_elsewhere() {
            assert_eq!(
                split_plugin_paths("C:\\Users\\a", false),
                ["C", "\\Users\\a"]
            );
            assert_eq!(split_plugin_paths("ab:/c", true), ["ab", "/c"]);
            assert_eq!(split_plugin_paths("C:", true), ["C"]);
        }
    }
}

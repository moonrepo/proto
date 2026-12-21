use crate::utils::tool_record::{ToolRecord, sort_tools_by_dependency};
use futures::StreamExt;
use futures::stream::FuturesOrdered;
use indexmap::{IndexMap, IndexSet};
use miette::IntoDiagnostic;
use proto_core::flow::locate::Locator;
use proto_core::flow::manage::ProtoManageError;
use proto_core::flow::resolve::Resolver;
use proto_core::utils::process::ProtoCommand;
use proto_core::{ProtoConfig, ProtoConfigEnvOptions, ToolContext, ToolSpec};
use proto_pdk_api::{ActivateEnvironmentInput, ActivateEnvironmentOutput, PluginFunction};
use rustc_hash::FxHashMap;
use starbase_process::get_default_shell;
use starbase_shell::{BoxedShell, Quotable, ShellType};
use starbase_utils::envx;
use std::collections::VecDeque;
use std::env;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use tracing::{debug, instrument, trace};

/// Fake marker paths that denote the boundary of the paths that an
/// activation has injected into `PATH`.
pub const ACTIVATE_START_MARKER: &str = "activate-start";
pub const ACTIVATE_STOP_MARKER: &str = "activate-stop";

/// Arguments that are passed to the shell as operators, instead of being quoted.
/// They must be standalone arguments, and any other shell syntax requires `--raw`.
const SHELL_OPERATORS: [&str; 10] = ["|", "||", "&&", ";", ">", ">>", "<", "2>", "2>>", "2>&1"];

fn is_shell_operator(arg: &str) -> bool {
    SHELL_OPERATORS.contains(&arg)
}

/// Quote an argument so that the shell passes it through literally. Plain words
/// are left as-is, as some shells (like nushell and PowerShell) can't execute a
/// quoted command name.
fn quote_arg(shell: &BoxedShell, arg: &OsStr, out: &mut OsString) {
    let bytes = arg.as_encoded_bytes();

    if !bytes.is_empty()
        && bytes
            .iter()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'_' | b'-' | b'.' | b'/' | b':'))
    {
        out.push(arg);

        return;
    }

    let quotable = match arg.to_str() {
        Some(text) => Quotable::from(text),
        None => Quotable::from(bytes),
    };

    out.push(shell.create_quoter(quotable).quote());
}

#[derive(Debug, Default)]
pub struct ExecCommandOptions {
    pub check_shell: bool,
    pub raw_args: bool,
}

#[derive(Default)]
pub struct ExecItem {
    context: ToolContext,
    active: bool,
    env: IndexMap<String, Option<String>>,
    paths: IndexSet<PathBuf>,
    globals_paths: IndexSet<PathBuf>,
}

impl ExecItem {
    pub fn add_path(&mut self, path: PathBuf) {
        // Only add absolute paths that exist, as a relative path would
        // resolve against the current working directory. Many tools provide
        // the same path multiple times, so only check the first one
        if path.is_absolute() && !self.paths.contains(&path) && path.exists() {
            self.globals_paths.shift_remove(&path);
            self.paths.insert(path);
        }
    }

    pub fn add_globals_path(&mut self, path: PathBuf) {
        // Only add absolute paths that exist, and skip paths that were already
        // added with a higher precedence, as some tools install globals into
        // their own executables directory
        if path.is_absolute() && !self.paths.contains(&path) && path.exists() {
            self.globals_paths.insert(path);
        }
    }

    pub fn set_env(&mut self, key: String, value: String) {
        self.env.insert(key, Some(value));
    }
}

#[derive(Clone, Debug, Default)]
pub struct ExecWorkflowParams {
    pub activate_environment: bool,
    pub check_process_env: bool,
    pub fallback_any_spec: bool,
    pub version_env_vars: bool,
}

pub struct ExecWorkflow<'app> {
    pub env: IndexMap<String, Option<String>>,
    pub paths: VecDeque<PathBuf>,
    pub tools: Vec<ToolRecord>,

    config: &'app ProtoConfig,
    /// Index in `paths` where the globals directories of all tools begin.
    globals_index: usize,
    /// Paths of the inherited `PATH`, excluding those that an activation injected.
    inherited_paths: Vec<PathBuf>,
}

impl<'app> ExecWorkflow<'app> {
    pub fn new(tools: Vec<ToolRecord>, config: &'app ProtoConfig) -> Self {
        Self {
            tools,
            env: IndexMap::default(),
            paths: VecDeque::default(),
            config,
            globals_index: 0,
            inherited_paths: vec![],
        }
    }

    /// Inherit the current `PATH`, excluding the paths that an activation
    /// injected, as those are replaced or removed. Globals directories that
    /// are already on it are not prepended, so that they keep the precedence
    /// that the user gave them. Otherwise a directory shared by many programs,
    /// like `~/.local/bin`, would shadow every path that the user placed
    /// before it.
    pub fn inherit_paths(&mut self, store_dir: &Path) {
        self.inherit_paths_from(store_dir, envx::paths());
    }

    fn inherit_paths_from<I>(&mut self, store_dir: &Path, current_paths: I)
    where
        I: IntoIterator<Item = PathBuf>,
    {
        self.inherited_paths = remove_activated_paths(store_dir, current_paths);
    }

    fn is_inherited_path(&self, path: &Path) -> bool {
        self.inherited_paths
            .iter()
            .any(|inherited| is_same_path(inherited, path))
    }

    pub fn collect_item(&mut self, item: ExecItem) {
        for (key, value) in item.env {
            self.env.insert(key, value);
        }

        // Tools run in dependency order, so latter paths must take precedence
        // over former paths, and in regards to `PATH`, that means the paths must
        // come before, so we push to the front. Additionally, since this is pushing
        // in reverse order, we need to reverse the paths first to ensure the
        // original order is preserved.
        for path in item.paths.into_iter().rev() {
            self.paths.push_front(path);
            self.globals_index += 1;
        }

        // The executable paths of every tool take precedence over the globals
        // directories of every tool, otherwise a global package could shadow
        // a tool's own executable (for example, a global `node` package
        // shadowing Node.js when npm shares its globals directory). So globals
        // are pushed to the front of their own section, after all executables.
        for path in item.globals_paths.into_iter().rev() {
            if self.is_inherited_path(&path) {
                debug!(
                    tool = item.context.as_str(),
                    dir = ?path,
                    "Not prepending globals directory to PATH, as it's already on PATH",
                );

                continue;
            }

            self.paths.insert(self.globals_index, path);
        }
    }

    #[instrument(skip(self))]
    pub async fn prepare_environment(
        &mut self,
        mut specs: FxHashMap<ToolContext, ToolSpec>,
        params: ExecWorkflowParams,
    ) -> miette::Result<()> {
        let mut futures = FuturesOrdered::<_>::new();

        // Extract in a background thread
        for tool in sort_tools_by_dependency(std::mem::take(&mut self.tools))? {
            let spec = specs.remove(&tool.context);

            futures.push_back(tokio::spawn(Box::pin(prepare_tool(
                tool,
                spec,
                params.clone(),
            ))));
        }

        // Inherit shared environment variables
        self.env
            .extend(self.config.get_env_vars(&ProtoConfigEnvOptions {
                include_shared: true,
                ..Default::default()
            })?);

        while let Some(item) = futures.next().await {
            let item = item.into_diagnostic()??;

            if item.active {
                // Inherit tool environment variables
                self.env
                    .extend(self.config.get_env_vars(&ProtoConfigEnvOptions {
                        context: Some(&item.context),
                        check_process: params.check_process_env,
                        ..Default::default()
                    })?);

                self.collect_item(item);
            }
        }

        Ok(())
    }

    pub fn create_command_line<I, A>(&self, shell: &BoxedShell, args: I, raw: bool) -> OsString
    where
        I: IntoIterator<Item = A>,
        A: AsRef<OsStr>,
    {
        let mut out = OsString::new();

        if raw {
            for arg in args {
                if !out.is_empty() {
                    out.push(OsStr::new(" "));
                }

                out.push(arg.as_ref());
            }
        } else {
            for arg in args {
                let arg = arg.as_ref();

                if !out.is_empty() {
                    out.push(OsStr::new(" "));
                }

                if arg.to_str().is_some_and(is_shell_operator) {
                    out.push(arg);
                } else {
                    quote_arg(shell, arg, &mut out);
                }
            }
        }

        out
    }

    /// Create a command to execute, which is only built here, and must be
    /// converted with `create_sync_command`, as it replaces the process.
    #[instrument(skip(self))]
    pub fn create_command(
        self,
        mut args: Vec<String>,
        shell_type: Option<ShellType>,
        options: ExecCommandOptions,
    ) -> miette::Result<ProtoCommand> {
        if let Some(shell_type) = shell_type {
            return self.create_command_with_shell(shell_type, args, options.raw_args);
        }

        if options.check_shell && self.requires_shell(&args, options.raw_args) {
            return self.create_command_with_shell(get_default_shell(), args, options.raw_args);
        }

        self.create_command_without_shell(args.remove(0), args)
    }

    pub fn create_command_without_shell<E, I, A>(
        self,
        exe: E,
        args: I,
    ) -> miette::Result<ProtoCommand>
    where
        E: AsRef<OsStr>,
        I: IntoIterator<Item = A>,
        A: AsRef<OsStr>,
    {
        let mut command = ProtoCommand::new(exe);
        command
            .no_shell()
            .args(args.into_iter().map(|arg| arg.as_ref().to_os_string()));

        self.apply_to_command(&mut command);

        Ok(command)
    }

    pub fn create_command_with_shell<I, A>(
        self,
        shell_type: ShellType,
        args: I,
        raw: bool,
    ) -> miette::Result<ProtoCommand>
    where
        I: IntoIterator<Item = A>,
        A: AsRef<OsStr>,
    {
        // The command line is already quoted (or raw) for this shell
        let mut command =
            ProtoCommand::new_script(self.create_command_line(&shell_type.build(), args, raw));
        command.set_shell(shell_type);

        self.apply_to_command(&mut command);

        Ok(command)
    }

    pub fn apply_to_command(self, command: &mut ProtoCommand) {
        // Prepended to the inherited `PATH`, unless `PATH` is explicitly set
        command.prepend_paths(&self.paths);

        for (key, value) in self.env {
            command.env_opt(key, value);
        }

        trace!(
            command = command.get_command_line(true, false),
            "Created command to execute",
        );
    }

    pub fn join_activated_paths_for_shell(
        &self,
        shell_type: &ShellType,
    ) -> miette::Result<Option<OsString>> {
        if !self.paths.is_empty() {
            return Ok(Some(join_paths_for_shell(self.paths.iter(), shell_type)?));
        }

        Ok(None)
    }

    pub fn reset_paths(&self, store_dir: &Path) -> Vec<PathBuf> {
        self.reset_paths_from(store_dir, envx::paths())
    }

    fn reset_paths_from<I>(&self, store_dir: &Path, current_paths: I) -> Vec<PathBuf>
    where
        I: IntoIterator<Item = PathBuf>,
    {
        let start_path = store_dir.join(ACTIVATE_START_MARKER);
        let stop_path = store_dir.join(ACTIVATE_STOP_MARKER);

        // Create a new `PATH` list with our activated tools. Use fake
        // marker paths to indicate a boundary.
        let mut reset_paths = Vec::with_capacity(2 + self.paths.len());
        reset_paths.push(start_path.clone());
        reset_paths.extend(self.paths.iter().cloned());
        reset_paths.push(stop_path.clone());

        // `PATH` may have already been activated, so we need to remove
        // paths that proto has injected, otherwise this paths list
        // will continue to grow and grow. Paths that were inherited from
        // outside of the boundary are kept exactly as they were — including
        // pre-existing duplicates, which resolution ignores anyway — so that
        // deactivating restores the original list by simply dropping
        // everything within the boundary.
        let mut in_activate = false;

        for path in current_paths {
            if path == start_path {
                in_activate = true;
            } else if path == stop_path {
                in_activate = false;
            } else if !in_activate {
                reset_paths.push(path);
            }
        }

        reset_paths
    }

    pub fn reset_paths_for_shell(&self, store_dir: &Path, shell_type: &ShellType) -> Vec<PathBuf> {
        convert_paths_for_shell(self.reset_paths(store_dir).iter(), shell_type)
    }

    pub fn requires_shell(&self, args: &[String], raw: bool) -> bool {
        // If a Windows script, we must execute the command through PowerShell
        if let Some(exe) = args.first().map(|exe| exe.trim_end_matches(['"', '\'']))
            && (exe.ends_with(".ps1") || exe.ends_with(".cmd") || exe.ends_with(".bat"))
        {
            return true;
        }

        // A raw command is a script for the shell, while other commands only
        // need one for an operator, as every other argument is quoted. Shell
        // syntax within an argument is never interpreted, as the argument may
        // come from an untrusted source, like a branch name.
        raw || args.iter().any(|arg| is_shell_operator(arg))
    }
}

/// Remove the paths that a previous activation injected into `PATH`, by
/// dropping everything between the boundary markers, and the markers themselves.
pub fn remove_activated_paths<I>(store_dir: &Path, paths: I) -> Vec<PathBuf>
where
    I: IntoIterator<Item = PathBuf>,
{
    let start_path = store_dir.join(ACTIVATE_START_MARKER);
    let stop_path = store_dir.join(ACTIVATE_STOP_MARKER);

    let mut in_activate = false;
    let mut next_paths = vec![];

    for path in paths {
        if path == start_path {
            in_activate = true;
        } else if path == stop_path {
            in_activate = false;
        } else if !in_activate {
            next_paths.push(path);
        }
    }

    next_paths
}

/// Return true if both paths point to the same location, comparing their
/// components, so that separators (like a trailing slash) don't matter.
/// On Windows, paths are case-insensitive.
fn is_same_path(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        return a.components().count() == b.components().count()
            && a.components()
                .zip(b.components())
                .all(|(a, b)| a.as_os_str().eq_ignore_ascii_case(b.as_os_str()));
    }

    a == b
}

fn convert_path(path: &Path, posix: bool) -> PathBuf {
    if posix {
        return windows_path_to_posix(path);
    }

    path.into()
}

pub fn convert_paths_for_shell<'a, I>(paths: I, shell_type: &ShellType) -> Vec<PathBuf>
where
    I: IntoIterator<Item = &'a PathBuf>,
{
    let posix = is_windows_posix_shell(shell_type);

    paths
        .into_iter()
        .map(|path| convert_path(path.as_path(), posix))
        .collect()
}

fn join_paths_for_shell<'a, I>(paths: I, shell_type: &ShellType) -> miette::Result<OsString>
where
    I: IntoIterator<Item = &'a PathBuf>,
{
    let paths = convert_paths_for_shell(paths, shell_type);

    if is_windows_posix_shell(shell_type) {
        let mut res = OsString::new();

        for path in paths {
            if !res.is_empty() {
                res.push(OsStr::new(":"));
            }

            res.push(path.as_os_str());
        }

        return Ok(res);
    }

    env::join_paths(paths).into_diagnostic()
}

fn is_windows_posix_shell(shell_type: &ShellType) -> bool {
    is_windows_posix_shell_with(shell_type, |key| env::var_os(key))
}

fn is_windows_posix_shell_with<F>(shell_type: &ShellType, get_env: F) -> bool
where
    F: Fn(&str) -> Option<OsString>,
{
    if !cfg!(windows) {
        return false;
    }

    matches!(
        shell_type,
        ShellType::Bash | ShellType::Zsh | ShellType::Fish | ShellType::Murex | ShellType::Elvish
    ) && (get_env("MSYSTEM").is_some()
        || get_env("MINGW").is_some()
        || get_env("MSYS").is_some()
        || get_env("OSTYPE")
            .map(|value| {
                let value = value.to_string_lossy().to_ascii_lowercase();
                value.contains("msys") || value.contains("cygwin")
            })
            .unwrap_or(false))
}

#[cfg(windows)]
fn windows_path_to_posix(path: &Path) -> PathBuf {
    use std::path::{Component, Prefix};

    let mut components = path.components();

    let Some(first) = components.next() else {
        return path.into();
    };

    let Component::Prefix(prefix) = first else {
        // Already POSIX-style (starts with RootDir) or relative path - return as-is
        return path.into();
    };

    let prefix = match prefix.kind() {
        Prefix::Disk(drive) | Prefix::VerbatimDisk(drive) => {
            format!("/{}", (drive as char).to_ascii_lowercase())
        }
        Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
            format!(
                "/unc/{}/{}",
                server.to_string_lossy(),
                share.to_string_lossy()
            )
        }
        _ => return path.into(),
    };

    // Skip the RootDir separator that immediately follows the prefix on Windows
    let mut remaining = components.peekable();

    if matches!(remaining.peek(), Some(Component::RootDir)) {
        remaining.next();
    }

    let mut res = OsString::from(prefix);

    for component in remaining {
        res.push("/");
        res.push(component.as_os_str());
    }

    PathBuf::from(res)
}

#[cfg(not(windows))]
fn windows_path_to_posix(path: &Path) -> PathBuf {
    path.into()
}

async fn prepare_tool(
    tool: ToolRecord,
    provided_spec: Option<ToolSpec>,
    params: ExecWorkflowParams,
) -> Result<ExecItem, ProtoManageError> {
    let mut item = ExecItem {
        context: tool.context.clone(),
        ..Default::default()
    };

    // Extract the spec, otherwise return early
    let mut spec = match provided_spec {
        Some(inner) => inner,
        None => {
            if params.fallback_any_spec {
                ToolSpec::parse("*")?
            } else {
                return Ok(item);
            }
        }
    };

    item.active = true;

    // Resolve the version and locate executables
    Resolver::resolve(&tool, &mut spec, true).await?;

    if !tool.is_known_installed(&spec) && !tool.is_installed(&spec) {
        return Ok(item);
    }

    if params.version_env_vars {
        item.set_env(
            format!("{}_VERSION", tool.get_env_var_prefix()),
            spec.get_resolved_version().to_string(),
        );
    }

    // Extract vars/paths for environment
    let locations = Locator::locate(&tool, &spec).await?;

    if params.activate_environment
        && tool
            .plugin
            .has_func(PluginFunction::ActivateEnvironment)
            .await
    {
        let output: ActivateEnvironmentOutput = tool
            .plugin
            .call_func_with(
                PluginFunction::ActivateEnvironment,
                ActivateEnvironmentInput {
                    context: tool.create_plugin_context(&spec),
                    globals_dir: locations
                        .globals_dir
                        .as_ref()
                        .map(|dir| tool.to_virtual_path(dir)),
                },
            )
            .await?;

        for (key, value) in output.env {
            item.set_env(key, value);
        }

        for path in output.paths {
            item.add_path(path);
        }
    }

    // Extract executable directories, but only use the primary executable's
    // directory if it provides a bin or shim, otherwise the plugin has chosen
    // to not expose it as a command
    if locations.use_exe_file_dir
        && let Some(dir) = locations.exe_file.as_deref().and_then(|file| file.parent())
    {
        item.add_path(dir.to_path_buf());
    }

    for exes_dir in locations.exes_dirs {
        item.add_path(exes_dir);
    }

    // Extract globals directories, which have a lower precedence
    for globals_dir in locations.globals_dirs {
        item.add_globals_path(globals_dir);
    }

    // Mark it as used so that auto-clean doesn't remove it!
    if std::env::var("PROTO_SKIP_USED_AT").is_err()
        && let Some(version) = &spec.version
    {
        let _ = tool.inventory.create_product(version).track_used_at();
    }

    Ok(item)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto_core::ProtoConfig;

    fn make_item(paths: Vec<PathBuf>, env: Vec<(&str, &str)>) -> ExecItem {
        let mut item = ExecItem {
            active: true,
            paths: paths.into_iter().collect(),
            ..Default::default()
        };

        for (k, v) in env {
            item.set_env(k.to_string(), v.to_string());
        }

        item
    }

    mod exec_item_tests {
        use super::*;

        #[test]
        fn add_path_only_adds_existing() {
            let mut item = ExecItem::default();
            item.add_path(std::env::temp_dir());
            item.add_path(PathBuf::from("/nonexistent_proto_test_xyz_12345"));

            assert_eq!(item.paths.len(), 1);
            assert!(item.paths.contains(&std::env::temp_dir()));
        }

        #[test]
        fn add_path_deduplicates() {
            let mut item = ExecItem::default();
            let tmp = std::env::temp_dir();
            item.add_path(tmp.clone());
            item.add_path(tmp.clone());

            assert_eq!(item.paths.len(), 1);
        }

        #[test]
        fn add_path_preserves_insertion_order() {
            let mut item = ExecItem::default();
            // Use two paths that definitely exist
            let tmp = std::env::temp_dir();
            let root = if cfg!(windows) {
                PathBuf::from("C:\\")
            } else {
                PathBuf::from("/")
            };
            item.add_path(tmp.clone());
            item.add_path(root.clone());

            let paths: Vec<_> = item.paths.into_iter().collect();
            assert_eq!(paths, vec![tmp, root]);
        }

        #[test]
        fn add_globals_path_only_adds_existing() {
            let mut item = ExecItem::default();
            item.add_globals_path(std::env::temp_dir());
            item.add_globals_path(PathBuf::from("/nonexistent_proto_test_xyz_12345"));

            assert!(item.paths.is_empty());
            assert_eq!(item.globals_paths.len(), 1);
            assert!(item.globals_paths.contains(&std::env::temp_dir()));
        }

        #[test]
        fn add_path_skips_relative() {
            // Tests run in the crate root, so this exists relative to it
            let relative = PathBuf::from("src");
            assert!(relative.exists());

            let mut item = ExecItem::default();
            item.add_path(relative);

            assert!(item.paths.is_empty());
        }

        #[test]
        fn add_globals_path_skips_relative() {
            let relative = PathBuf::from("src");
            assert!(relative.exists());

            let mut item = ExecItem::default();
            item.add_globals_path(relative);

            assert!(item.globals_paths.is_empty());
        }

        #[test]
        fn add_globals_path_skips_executable_paths() {
            let mut item = ExecItem::default();
            let tmp = std::env::temp_dir();
            item.add_path(tmp.clone());
            item.add_globals_path(tmp.clone());

            assert_eq!(item.paths.len(), 1);
            assert!(item.globals_paths.is_empty());
        }

        #[test]
        fn add_path_takes_over_globals_paths() {
            let mut item = ExecItem::default();
            let tmp = std::env::temp_dir();
            item.add_globals_path(tmp.clone());
            item.add_path(tmp.clone());

            assert_eq!(item.paths.len(), 1);
            assert!(item.globals_paths.is_empty());
        }
    }

    mod exec_workflow_tests {
        use super::*;

        fn make_workflow() -> ExecWorkflow<'static> {
            // Use a leaked static ref for the config to satisfy the lifetime
            let config: &'static ProtoConfig = Box::leak(Box::new(ProtoConfig::default()));
            ExecWorkflow::new(vec![], config)
        }

        #[test]
        fn collect_item_preserves_path_order() {
            let mut wf = make_workflow();

            let paths = vec![
                PathBuf::from("/first"),
                PathBuf::from("/second"),
                PathBuf::from("/third"),
            ];
            wf.collect_item(make_item(paths.clone(), vec![]));

            let result: Vec<_> = wf.paths.iter().collect();
            assert_eq!(result, paths.iter().collect::<Vec<_>>());
        }

        #[test]
        fn collect_item_puts_globals_after_executables() {
            let mut wf = make_workflow();

            let mut item = make_item(vec![PathBuf::from("/tool/bin")], vec![]);
            item.globals_paths.insert(PathBuf::from("/tool/globals"));
            wf.collect_item(item);

            assert_eq!(
                wf.paths,
                [PathBuf::from("/tool/bin"), PathBuf::from("/tool/globals")]
            );
        }

        #[test]
        fn collect_item_puts_globals_after_executables_of_every_tool() {
            let mut wf = make_workflow();

            // Dependency first, like node before npm
            let mut dep = make_item(vec![PathBuf::from("/node/bin")], vec![]);
            dep.globals_paths.insert(PathBuf::from("/node/globals"));
            wf.collect_item(dep);

            let mut tool = make_item(
                vec![PathBuf::from("/npm/shims"), PathBuf::from("/npm/bin")],
                vec![],
            );
            tool.globals_paths.insert(PathBuf::from("/npm/globals-a"));
            tool.globals_paths.insert(PathBuf::from("/npm/globals-b"));
            wf.collect_item(tool);

            assert_eq!(
                wf.paths,
                [
                    // Latter tools take precedence, in their original order
                    PathBuf::from("/npm/shims"),
                    PathBuf::from("/npm/bin"),
                    PathBuf::from("/node/bin"),
                    // And so do their globals, but only after all executables
                    PathBuf::from("/npm/globals-a"),
                    PathBuf::from("/npm/globals-b"),
                    PathBuf::from("/node/globals"),
                ]
            );
        }

        #[test]
        fn collect_item_skips_globals_already_inherited() {
            let mut wf = make_workflow();
            wf.inherit_paths_from(
                Path::new("/store"),
                [
                    PathBuf::from("/wrappers"),
                    PathBuf::from("/home/.local/bin/"),
                    PathBuf::from("/usr/bin"),
                ],
            );

            let mut item = make_item(vec![PathBuf::from("/tool/bin")], vec![]);
            item.globals_paths.insert(PathBuf::from("/tool/globals"));
            item.globals_paths.insert(PathBuf::from("/home/.local/bin"));
            wf.collect_item(item);

            // Keeps the precedence that it has on the inherited `PATH`
            assert_eq!(
                wf.paths,
                [PathBuf::from("/tool/bin"), PathBuf::from("/tool/globals")]
            );
        }

        #[test]
        fn collect_item_keeps_executables_already_inherited() {
            let mut wf = make_workflow();
            wf.inherit_paths_from(
                Path::new("/store"),
                [PathBuf::from("/tool/bin"), PathBuf::from("/usr/bin")],
            );

            wf.collect_item(make_item(vec![PathBuf::from("/tool/bin")], vec![]));

            // A tool's executables must always take precedence
            assert_eq!(wf.paths, [PathBuf::from("/tool/bin")]);
        }

        #[test]
        fn collect_item_keeps_globals_within_a_previous_activation() {
            let mut wf = make_workflow();
            wf.inherit_paths_from(
                Path::new("/store"),
                [
                    PathBuf::from("/store/activate-start"),
                    PathBuf::from("/tool/globals"),
                    PathBuf::from("/store/activate-stop"),
                    PathBuf::from("/usr/bin"),
                ],
            );

            let mut item = make_item(vec![PathBuf::from("/tool/bin")], vec![]);
            item.globals_paths.insert(PathBuf::from("/tool/globals"));
            wf.collect_item(item);

            // Otherwise reactivating would remove it from `PATH` entirely
            assert_eq!(
                wf.paths,
                [PathBuf::from("/tool/bin"), PathBuf::from("/tool/globals")]
            );
        }

        #[test]
        fn compares_paths_by_components() {
            assert!(is_same_path(Path::new("/a/b"), Path::new("/a/b/")));
            assert!(is_same_path(Path::new("/a/b"), Path::new("/a//b")));
            assert!(!is_same_path(Path::new("/a/b"), Path::new("/a/b/c")));
            assert!(!is_same_path(Path::new("/a/b"), Path::new("/a")));
        }

        #[cfg(windows)]
        #[test]
        fn compares_paths_case_insensitively_on_windows() {
            assert!(is_same_path(
                Path::new("C:\\Users\\Me\\.local\\bin"),
                Path::new("c:\\users\\me\\.LOCAL\\bin\\")
            ));
            assert!(!is_same_path(
                Path::new("C:\\Users\\Me\\.local\\bin"),
                Path::new("C:\\Users\\You\\.local\\bin")
            ));
        }

        #[cfg(not(windows))]
        #[test]
        fn compares_paths_case_sensitively() {
            assert!(!is_same_path(Path::new("/a/B"), Path::new("/a/b")));
        }

        #[test]
        fn collect_item_env_later_overrides_earlier() {
            let mut wf = make_workflow();

            wf.collect_item(make_item(vec![], vec![("KEY", "first")]));
            wf.collect_item(make_item(vec![], vec![("KEY", "second")]));

            assert_eq!(wf.env.get("KEY"), Some(&Some("second".to_string())));
        }

        #[test]
        fn reset_paths_keeps_inherited_paths_that_were_also_activated() {
            let mut wf = make_workflow();
            wf.paths.push_back(PathBuf::from("/store/shims"));
            wf.paths.push_back(PathBuf::from("/store/bin"));

            let store = PathBuf::from("/store");
            let current = vec![
                PathBuf::from("/store/shims"),
                PathBuf::from("/store/bin"),
                PathBuf::from("/usr/bin"),
            ];

            assert_eq!(
                wf.reset_paths_from(&store, current),
                vec![
                    PathBuf::from("/store/activate-start"),
                    PathBuf::from("/store/shims"),
                    PathBuf::from("/store/bin"),
                    PathBuf::from("/store/activate-stop"),
                    // Inherited from the profile, so they must survive
                    PathBuf::from("/store/shims"),
                    PathBuf::from("/store/bin"),
                    PathBuf::from("/usr/bin"),
                ]
            );
        }

        #[test]
        fn reset_paths_is_stable_when_reactivating() {
            let mut wf = make_workflow();
            wf.paths.push_back(PathBuf::from("/store/shims"));

            let store = PathBuf::from("/store");
            let current = vec![PathBuf::from("/store/shims"), PathBuf::from("/usr/bin")];

            let once = wf.reset_paths_from(&store, current);
            let twice = wf.reset_paths_from(&store, once.clone());

            assert_eq!(once, twice);
        }

        #[test]
        fn deactivating_restores_the_paths_before_activating() {
            let mut wf = make_workflow();
            wf.paths.push_back(PathBuf::from("/store/shims"));
            wf.paths.push_back(PathBuf::from("/store/bin"));
            wf.paths
                .push_back(PathBuf::from("/store/tools/node/1.2.3/bin"));

            let store = PathBuf::from("/store");

            for current in [
                // A profile that puts proto on `PATH` itself
                vec![
                    PathBuf::from("/store/shims"),
                    PathBuf::from("/store/bin"),
                    PathBuf::from("/usr/bin"),
                ],
                // And one that relies on activation entirely
                vec![PathBuf::from("/usr/bin"), PathBuf::from("/bin")],
                // CI runners carry pre-existing duplicates, which must
                // survive the round trip untouched
                vec![
                    PathBuf::from("/store/shims"),
                    PathBuf::from("/store/bin"),
                    PathBuf::from("/store/shims"),
                    PathBuf::from("/usr/bin"),
                    PathBuf::from("/bin"),
                    PathBuf::from("/usr/bin"),
                ],
            ] {
                let activated = wf.reset_paths_from(&store, current.clone());

                assert_eq!(remove_activated_paths(&store, activated), current);
            }
        }

        #[test]
        fn removes_activated_paths_and_markers() {
            let store = PathBuf::from("/store");
            let paths = vec![
                PathBuf::from("/store/activate-start"),
                PathBuf::from("/store/shims"),
                PathBuf::from("/store/bin"),
                PathBuf::from("/store/activate-stop"),
                PathBuf::from("/usr/bin"),
                PathBuf::from("/bin"),
            ];

            assert_eq!(
                remove_activated_paths(&store, paths),
                vec![PathBuf::from("/usr/bin"), PathBuf::from("/bin")]
            );
        }

        #[test]
        fn removes_activated_paths_when_not_leading() {
            let store = PathBuf::from("/store");
            let paths = vec![
                PathBuf::from("/usr/bin"),
                PathBuf::from("/store/activate-start"),
                PathBuf::from("/store/shims"),
                PathBuf::from("/store/activate-stop"),
                PathBuf::from("/bin"),
            ];

            assert_eq!(
                remove_activated_paths(&store, paths),
                vec![PathBuf::from("/usr/bin"), PathBuf::from("/bin")]
            );
        }

        #[test]
        fn keeps_paths_when_never_activated() {
            let store = PathBuf::from("/store");
            let paths = vec![PathBuf::from("/usr/bin"), PathBuf::from("/bin")];

            assert_eq!(remove_activated_paths(&store, paths.clone()), paths);
        }

        #[test]
        fn keeps_paths_from_another_store() {
            let store = PathBuf::from("/store");
            let paths = vec![
                PathBuf::from("/other/activate-start"),
                PathBuf::from("/other/shims"),
                PathBuf::from("/other/activate-stop"),
            ];

            assert_eq!(remove_activated_paths(&store, paths.clone()), paths);
        }

        fn get_env(command: &std::process::Command, key: &str) -> Option<Option<OsString>> {
            command
                .get_envs()
                .find(|(k, _)| *k == OsStr::new(key))
                .map(|(_, v)| v.map(|v| v.to_os_string()))
        }

        #[test]
        fn doesnt_set_path_when_no_paths() {
            let wf = make_workflow();
            let command = wf
                .create_command_without_shell("node", ["--version"])
                .unwrap()
                .create_sync_command()
                .unwrap();

            assert_eq!(command.get_program(), "node");
            assert_eq!(command.get_args().collect::<Vec<_>>(), ["--version"]);
            assert!(get_env(&command, "PATH").is_none());
        }

        #[test]
        fn prepends_paths_to_path() {
            let mut wf = make_workflow();
            wf.paths.push_back(PathBuf::from("/test/bin"));
            wf.paths.push_back(PathBuf::from("/test/other"));

            let command = wf
                .create_command_without_shell("node", Vec::<String>::new())
                .unwrap()
                .create_sync_command()
                .unwrap();

            let path = get_env(&command, "PATH").unwrap().unwrap();
            let paths = env::split_paths(&path).collect::<Vec<_>>();

            assert_eq!(paths[0], PathBuf::from("/test/bin"));
            assert_eq!(paths[1], PathBuf::from("/test/other"));
        }

        #[test]
        fn sets_and_removes_env_vars() {
            let mut wf = make_workflow();
            wf.env.insert("SET".into(), Some("value".into()));
            wf.env.insert("UNSET".into(), None);

            let command = wf
                .create_command_without_shell("node", Vec::<String>::new())
                .unwrap()
                .create_sync_command()
                .unwrap();

            assert_eq!(get_env(&command, "SET"), Some(Some("value".into())));
            assert_eq!(get_env(&command, "UNSET"), Some(None));
        }

        #[cfg(unix)]
        #[test]
        fn wraps_in_shell_with_quoted_args() {
            let wf = make_workflow();
            let command = wf
                .create_command_with_shell(ShellType::Bash, ["echo", "a b", "$HOME"], false)
                .unwrap()
                .create_sync_command()
                .unwrap();

            // Resolved to an absolute path when found on `PATH`
            assert_eq!(
                Path::new(command.get_program()).file_name().unwrap(),
                "bash"
            );
            // Variables are not expanded, use `--raw` for that
            assert_eq!(command.get_args().last().unwrap(), "echo $'a b' $'$HOME'");
        }

        #[cfg(unix)]
        #[test]
        fn wraps_in_shell_with_raw_args() {
            let wf = make_workflow();
            let command = wf
                .create_command_with_shell(ShellType::Bash, ["echo", "a", "&&", "$HOME"], true)
                .unwrap()
                .create_sync_command()
                .unwrap();

            assert_eq!(
                Path::new(command.get_program()).file_name().unwrap(),
                "bash"
            );
            assert_eq!(command.get_args().last().unwrap(), "echo a && $HOME");
        }

        // Arguments that a shell would otherwise interpret
        const SHELL_SYNTAX_ARGS: [&str; 16] = [
            "x>created",
            "a;echo${IFS}X",
            "a|b",
            "a&&b",
            "$(echo INJECTED)",
            "`echo INJECTED`",
            "$HOME",
            "*",
            "~",
            "!x",
            "#x",
            "%s\\n",
            "a b",
            "'single'",
            "\"double\"",
            "line\nbreak",
        ];

        #[test]
        fn requires_shell_for_operators() {
            let wf = make_workflow();

            for operator in SHELL_OPERATORS {
                let args = ["echo", "a", operator, "b"].map(String::from);

                assert!(wf.requires_shell(&args, false), "{operator}");
            }
        }

        #[test]
        fn requires_shell_for_raw_commands() {
            let wf = make_workflow();

            assert!(wf.requires_shell(&["echo a".into()], true));
        }

        #[test]
        fn requires_shell_for_windows_scripts() {
            let wf = make_workflow();

            assert!(wf.requires_shell(&["script.ps1".into()], false));
        }

        #[test]
        fn doesnt_require_shell_for_syntax_within_args() {
            let wf = make_workflow();

            for arg in SHELL_SYNTAX_ARGS {
                let args = ["printf".into(), "%s\\n".into(), arg.into()];

                assert!(!wf.requires_shell(&args, false), "{arg}");
            }
        }

        #[test]
        fn keeps_operators_and_plain_words_unquoted() {
            let wf = make_workflow();
            let line = wf.create_command_line(
                &ShellType::Bash.build(),
                ["./bin/run", "--flag", "a.b:c", "|", "tr", "a-z", "A-Z"],
                false,
            );

            assert_eq!(line, "./bin/run --flag a.b:c | tr a-z A-Z");
        }

        // Run the command line in a real shell, and check that every argument
        // is passed through literally
        #[cfg(unix)]
        #[test]
        fn passes_args_with_shell_syntax_literally() {
            let wf = make_workflow();
            let sandbox = starbase_sandbox::create_empty_sandbox();

            // So that an unquoted `*` would expand
            sandbox.create_file("file", "");

            for shell_type in [ShellType::Bash, ShellType::Sh] {
                let mut args = vec!["printf", "[%s]\\n"];
                args.extend(SHELL_SYNTAX_ARGS);
                args.push("");

                let line = wf.create_command_line(&shell_type.build(), &args, false);
                let output = std::process::Command::new(shell_type.to_string())
                    .arg("-c")
                    .arg(&line)
                    .current_dir(sandbox.path())
                    .output()
                    .unwrap();

                let expected = SHELL_SYNTAX_ARGS
                    .iter()
                    .chain([&""])
                    .map(|arg| format!("[{arg}]\n"))
                    .collect::<String>();

                assert_eq!(
                    String::from_utf8_lossy(&output.stdout),
                    expected,
                    "{shell_type}: {line:?}"
                );
                assert!(!sandbox.path().join("created").exists());
            }
        }

        #[cfg(windows)]
        #[test]
        fn converts_windows_paths_to_posix() {
            let path = PathBuf::from("C:\\Users\\Alice\\proto\\bin");
            assert_eq!(
                windows_path_to_posix(&path),
                PathBuf::from("/c/Users/Alice/proto/bin")
            );
        }

        #[cfg(windows)]
        #[test]
        fn converts_unc_windows_paths_to_posix() {
            let path = PathBuf::from("\\\\server\\share\\bin");
            assert_eq!(
                windows_path_to_posix(&path),
                PathBuf::from("/unc/server/share/bin")
            );
        }

        #[cfg(windows)]
        #[test]
        fn ignores_posix_and_relative_paths() {
            assert_eq!(
                windows_path_to_posix(Path::new("/usr/local/bin")),
                PathBuf::from("/usr/local/bin")
            );
            assert_eq!(
                windows_path_to_posix(Path::new("relative\\bin")),
                PathBuf::from("relative\\bin")
            );
        }

        #[cfg(windows)]
        #[test]
        fn detects_emulated_posix_shells() {
            let env_vars = [("MSYSTEM", std::ffi::OsString::from("MINGW64"))];

            assert!(is_windows_posix_shell_with(&ShellType::Bash, |key| {
                env_vars
                    .iter()
                    .find(|(env_key, _)| *env_key == key)
                    .map(|(_, value)| value.clone())
            }));

            assert!(!is_windows_posix_shell_with(&ShellType::Pwsh, |key| {
                env_vars
                    .iter()
                    .find(|(env_key, _)| *env_key == key)
                    .map(|(_, value)| value.clone())
            }));
        }
    }
}

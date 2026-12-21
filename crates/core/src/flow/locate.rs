pub use super::locate_error::ProtoLocateError;
use crate::helpers::ENV_VAR;
use crate::layout::{BinManager, LATEST_BUCKET};
use crate::tool::Tool;
use crate::tool_spec::ToolSpec;
use indexmap::IndexSet;
use proto_pdk_api::{
    ExecutableConfig, LocateExecutablesInput, LocateExecutablesOutput, PluginFunction,
};
use proto_shim::{get_exe_file_name, get_shim_file_name};
use serde::Serialize;
use starbase_utils::{fs, path};
use std::env;
use std::fs::DirEntry;
use std::path::{Component, Path, PathBuf};
use tracing::{debug, instrument};
use version_spec::VersionSpec;

// Executable = File within the tool's install directory
// Binary/shim = File within proto's store directories

#[derive(Clone, Debug, Default, Serialize)]
pub struct ExecutableLocation {
    pub config: ExecutableConfig,
    pub name: String,
    pub path: PathBuf,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<VersionSpec>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct LocatorResponse {
    /// The primary executable, if the tool has one. Some tools (like backends)
    /// only provide secondary executables, none of which are named after the tool.
    pub exe_file: Option<PathBuf>,
    pub exes_dirs: Vec<PathBuf>,
    pub globals_dir: Option<PathBuf>,
    pub globals_dirs: Vec<PathBuf>,
    pub globals_prefix: Option<String>,
    /// Whether the directory of the primary executable should be added to `PATH`.
    /// Only true when the primary executable provides a bin or shim, as otherwise
    /// the plugin has chosen to not expose it (and its siblings) as a command.
    pub use_exe_file_dir: bool,
}

/// Locates executables for installed tools.
pub struct Locator<'tool> {
    tool: &'tool Tool,
    spec: &'tool ToolSpec,

    exe_file: Option<PathBuf>,
    exe_file_linked: bool,
    exes_dirs: Vec<PathBuf>,
    globals_dir: Option<PathBuf>,
    globals_dirs: Vec<PathBuf>,
    globals_prefix: Option<String>,

    pub product_dir: PathBuf,
}

impl<'tool> Locator<'tool> {
    pub fn new(tool: &'tool Tool, spec: &'tool ToolSpec) -> Self {
        Self {
            product_dir: tool.get_product_dir(spec),
            tool,
            spec,
            exe_file: None,
            exe_file_linked: false,
            exes_dirs: vec![],
            globals_dir: None,
            globals_dirs: vec![],
            globals_prefix: None,
        }
    }

    #[instrument]
    pub async fn locate(
        tool: &'tool Tool,
        spec: &'tool ToolSpec,
    ) -> Result<LocatorResponse, ProtoLocateError> {
        Self::new(tool, spec).locate_all().await
    }

    /// Locate all applicable executable and global paths.
    #[instrument(skip(self))]
    pub async fn locate_all(&mut self) -> Result<LocatorResponse, ProtoLocateError> {
        Ok(LocatorResponse {
            globals_dirs: self.locate_globals_dirs().await?,
            globals_dir: self.locate_globals_dir().await?,
            globals_prefix: self.locate_globals_prefix().await?,
            exe_file: self.try_locate_exe_file().await?,
            exes_dirs: self.locate_exes_dirs().await?,
            // Must come after `try_locate_exe_file`, which sets it
            use_exe_file_dir: self.exe_file_linked,
        })
    }

    pub(crate) async fn call_locate_executables(
        &self,
    ) -> Result<LocateExecutablesOutput, ProtoLocateError> {
        let output = self
            .tool
            .plugin
            .cache_func_with(
                PluginFunction::LocateExecutables,
                LocateExecutablesInput {
                    context: self.tool.create_plugin_context(self.spec),
                    install_dir: self.tool.to_virtual_path(&self.product_dir),
                },
            )
            .await?;

        validate_executables(self.tool.get_name(), &output)?;

        Ok(output)
    }

    /// Return location information for the primary executable within the tool directory.
    #[instrument(skip(self))]
    pub async fn locate_primary_exe(&self) -> Result<Option<ExecutableLocation>, ProtoLocateError> {
        let output = self.call_locate_executables().await?;
        let mut primary = None;

        for (name, config) in output.exes {
            let Some(exe_path) = &config.exe_path else {
                continue;
            };

            let path = self.product_dir.join(path::normalize_separators(exe_path));

            if config.update_perms {
                ensure_executable(&path)?;
            }

            if config.primary {
                primary = Some(ExecutableLocation {
                    path,
                    name,
                    config,
                    version: None,
                });
            }
        }

        Ok(primary)
    }

    /// Return location information for all secondary executables within the tool directory.
    #[instrument(skip(self))]
    pub async fn locate_secondary_exes(&self) -> Result<Vec<ExecutableLocation>, ProtoLocateError> {
        let output = self.call_locate_executables().await?;
        let mut locations = vec![];

        for (name, config) in output.exes {
            if config.primary {
                continue;
            }

            if let Some(exe_path) = &config.exe_path {
                locations.push(ExecutableLocation {
                    path: self.product_dir.join(path::normalize_separators(exe_path)),
                    name,
                    config,
                    version: None,
                });
            }
        }

        Ok(locations)
    }

    /// Return a list of all binaries that get created in `~/.proto/bin`.
    /// The list will contain the executable config, and an absolute path
    /// to the binaries final location.
    #[instrument(skip(self))]
    pub async fn locate_bins(
        &self,
        focused_version: Option<&VersionSpec>,
    ) -> Result<Vec<ExecutableLocation>, ProtoLocateError> {
        self.locate_bins_with_manager(
            &BinManager::from_manifest(&self.tool.inventory.manifest),
            focused_version,
        )
        .await
    }

    pub async fn locate_bins_with_manager(
        &self,
        bin_manager: &BinManager,
        focused_version: Option<&VersionSpec>,
    ) -> Result<Vec<ExecutableLocation>, ProtoLocateError> {
        let mut locations = vec![];
        let versions = match focused_version {
            Some(version) => bin_manager.get_buckets_focused_to_version(version),
            None => bin_manager.get_buckets(),
        };

        // Loop through each version, extract the locations,
        // and append it to the master list
        for (bucket_version, resolved_version) in versions {
            // Locate the executables for this specific version,
            // as the logic in how they are located may have changed
            // between versions, and we simply can't rely on the
            // latest version being completely backwards compatible
            let spec = ToolSpec::new_resolved(resolved_version.to_owned());

            let output: LocateExecutablesOutput = self
                .tool
                .plugin
                .cache_func_with(
                    PluginFunction::LocateExecutables,
                    LocateExecutablesInput {
                        context: self.tool.create_plugin_context(&spec),
                        install_dir: self.tool.to_virtual_path(self.tool.get_product_dir(&spec)),
                    },
                )
                .await?;

            validate_executables(self.tool.get_name(), &output)?;

            let mut add = |name: String, config: ExecutableConfig| {
                if !config.no_bin
                    && config
                        .exe_link_path
                        .as_ref()
                        .or(config.exe_path.as_ref())
                        .is_some()
                {
                    let versioned_name = if *bucket_version == LATEST_BUCKET {
                        name.clone()
                    } else {
                        format!("{name}-{bucket_version}")
                    };

                    locations.push(ExecutableLocation {
                        path: self
                            .tool
                            .proto
                            .store
                            .bin_dir
                            .join(get_exe_file_name(&versioned_name)),
                        name: versioned_name,
                        config: config.clone(),
                        version: Some((*resolved_version).to_owned()),
                    });
                }
            };

            if !output.exes.is_empty() {
                for (name, config) in output.exes {
                    add(name, config);
                }
            }
        }

        locations.sort_by(|a, d| a.name.cmp(&d.name));

        Ok(locations)
    }

    /// Return a list of all shims that get created in `~/.proto/shims`.
    /// The list will contain the executable config, and an absolute path
    /// to the shims final location.
    #[instrument(skip(self))]
    pub async fn locate_shims(&self) -> Result<Vec<ExecutableLocation>, ProtoLocateError> {
        let output = self.call_locate_executables().await?;
        let mut locations = vec![];

        let mut add = |name: String, config: ExecutableConfig| {
            if !config.no_shim {
                locations.push(ExecutableLocation {
                    path: self
                        .tool
                        .proto
                        .store
                        .shims_dir
                        .join(get_shim_file_name(&name)),
                    name,
                    config,
                    version: None,
                });
            }
        };

        if !output.exes.is_empty() {
            for (name, config) in output.exes {
                add(name, config);
            }
        }

        Ok(locations)
    }

    /// Return an absolute path to the primary executable file, after it has been located.
    pub fn get_exe_file(&self) -> Option<&PathBuf> {
        self.exe_file.as_ref()
    }

    /// Locate the primary executable from the tool directory, and error if it
    /// could not be found.
    #[instrument(skip(self))]
    pub async fn locate_exe_file(&mut self) -> Result<PathBuf, ProtoLocateError> {
        match self.try_locate_exe_file().await? {
            Some(exe_file) => Ok(exe_file),
            None => Err(ProtoLocateError::MissingToolExecutable {
                tool: self.tool.get_name().to_owned(),
                path: self.get_fallback_exe_file(),
            }),
        }
    }

    /// Locate the primary executable from the tool directory. If the plugin did not
    /// mark an executable as primary, fall back to a file named after the tool, and
    /// return `None` if that does not exist either, as the tool may only provide
    /// secondary executables. Errors if the primary executable does not exist.
    #[instrument(skip(self))]
    pub async fn try_locate_exe_file(&mut self) -> Result<Option<PathBuf>, ProtoLocateError> {
        if let Some(exe) = &self.exe_file {
            return Ok(Some(exe.to_owned()));
        }

        debug!(
            tool = self.tool.context.as_str(),
            "Locating primary executable for tool"
        );

        // The fallback file is not a configured executable,
        // so it never provides a bin or shim
        let (exe_file, is_primary, is_linked) = match self.locate_primary_exe().await? {
            Some(location) => (
                location.path,
                true,
                !location.config.no_bin || !location.config.no_shim,
            ),
            None => (self.get_fallback_exe_file(), false, false),
        };

        if exe_file.exists() {
            debug!(tool = self.tool.context.as_str(), exe_path = ?exe_file, "Found an executable");

            self.exe_file = Some(exe_file.clone());
            self.exe_file_linked = is_linked;

            return Ok(Some(exe_file));
        }

        if is_primary {
            return Err(ProtoLocateError::MissingToolExecutable {
                tool: self.tool.get_name().to_owned(),
                path: exe_file,
            });
        }

        debug!(
            tool = self.tool.context.as_str(),
            "Tool has no primary executable",
        );

        Ok(None)
    }

    fn get_fallback_exe_file(&self) -> PathBuf {
        self.product_dir.join(path::exe_name(path::encode_component(
            self.tool.get_file_name(),
        )))
    }

    /// Return an absolute path to the primary executables directory (first in the list),
    /// after it has been located.
    pub fn get_exes_dir(&self) -> Option<&PathBuf> {
        self.exes_dirs.first()
    }

    /// Return an absolute path to all executable directories, after they have been located.
    pub fn get_exes_dirs(&self) -> &[PathBuf] {
        &self.exes_dirs
    }

    /// Locate the directory that local executables are installed to.
    #[instrument(skip(self))]
    pub async fn locate_exes_dirs(&mut self) -> Result<Vec<PathBuf>, ProtoLocateError> {
        if !self.exes_dirs.is_empty() {
            return Ok(self.exes_dirs.clone());
        }

        let mut dirs = vec![];

        if self
            .tool
            .plugin
            .has_func(PluginFunction::LocateExecutables)
            .await
        {
            let output = self.call_locate_executables().await?;

            for dir in output.exes_dirs {
                if dir.to_str().is_some_and(|dir| dir == ".") {
                    dirs.push(self.product_dir.clone());
                } else {
                    dirs.push(self.product_dir.join(path::normalize_separators(dir)));
                }
            }
        }

        self.exes_dirs = dirs.clone();

        Ok(dirs)
    }

    /// Return an absolute path to the globals directory, after it has been located.
    pub fn get_globals_dir(&self) -> Option<&PathBuf> {
        self.globals_dir.as_ref()
    }

    /// Return an absolute path to the globals directory that actually exists
    /// and contains files (executables).
    #[instrument(skip(self))]
    pub async fn locate_globals_dir(&mut self) -> Result<Option<PathBuf>, ProtoLocateError> {
        if let Some(dir) = &self.globals_dir {
            return Ok(Some(dir.to_owned()));
        }

        let globals_dirs = self.locate_globals_dirs().await?;
        let mut found_dir = None;
        let mut found_exists = false;

        for dir in &globals_dirs {
            // Don't use starbase as it collects all files
            let list = std::fs::read_dir(dir);

            // Applies to the last entry when none are usable
            found_exists = list.is_ok();

            if list.is_ok_and(|list| {
                list.into_iter()
                    .any(|entry| entry.is_ok_and(|entry| is_file_entry(&entry)))
            }) {
                debug!(
                    tool = self.tool.context.as_str(), dir = ?dir,
                    "Found a usable globals directory"
                );

                found_dir = Some(dir.to_owned());
                break;
            }
        }

        if found_dir.is_none()
            && let Some(dir) = globals_dirs.last()
        {
            debug!(
                tool = self.tool.context.as_str(),
                dir = ?dir,
                "No usable globals directory found, falling back to the last entry",
            );

            found_dir = Some(dir.to_owned());
        }

        // Ensure directory exists as some tools require it
        if !found_exists && let Some(dir) = &found_dir {
            let _ = fs::create_dir_all(dir);
        }

        self.globals_dir = found_dir.clone();

        Ok(found_dir)
    }

    /// Return an absolute path to all globals directories, after they have been located.
    pub fn get_globals_dirs(&self) -> &[PathBuf] {
        &self.globals_dirs
    }

    /// Locate the directories that global packages are installed to.
    /// Will expand environment variables, and filter out invalid paths.
    #[instrument(skip(self))]
    pub async fn locate_globals_dirs(&mut self) -> Result<Vec<PathBuf>, ProtoLocateError> {
        if !self.globals_dirs.is_empty() {
            return Ok(self.globals_dirs.clone());
        }

        if !self
            .tool
            .plugin
            .has_func(PluginFunction::LocateExecutables)
            .await
        {
            return Ok(vec![]);
        }

        debug!(
            tool = self.tool.context.as_str(),
            "Locating globals directories for tool"
        );

        let output = self.call_locate_executables().await?;

        // Set the prefix for simpler caching
        self.globals_prefix = output.globals_prefix;

        // Find all possible global directories that packages can be installed to
        let mut resolved_dirs = IndexSet::new();

        'outer: for dir_lookup in output.globals_lookup_dirs {
            let mut dir = dir_lookup.clone();

            // If a lookup contains an env var, find and replace it.
            // If the var is not defined or is empty, skip this lookup.
            for cap in ENV_VAR.captures_iter(&dir_lookup) {
                let find_by = cap.get(0).unwrap().as_str();

                let replace_with = match find_by {
                    "$CWD" | "$PWD" => self.tool.proto.working_dir.clone(),
                    "$HOME" | "$USERHOME" | "$USERPROFILE" => self.tool.proto.home_dir.clone(),
                    "$PROTO_HOME" | "$PROTO_ROOT" => self.tool.proto.store.dir.clone(),
                    "$TOOL_DIR" => self.product_dir.clone(),
                    _ => match env::var_os(cap.get(1).unwrap().as_str()) {
                        Some(value) if !value.is_empty() => PathBuf::from(value),
                        _ => {
                            continue 'outer;
                        }
                    },
                };

                if let Some(replacement) = replace_with.to_str() {
                    dir = dir.replace(find_by, replacement);
                } else {
                    continue 'outer;
                }
            }

            let dir = expand_home_dir(&dir, &self.tool.proto.home_dir);

            // A relative directory would resolve against the current working
            // directory, which may be an untrusted repository
            if !dir.is_absolute() {
                debug!(
                    tool = self.tool.context.as_str(),
                    lookup = dir_lookup.as_str(),
                    dir = ?dir,
                    "Skipping globals directory as it's not an absolute path",
                );

                continue;
            }

            resolved_dirs.insert(dir);
        }

        debug!(
            tool = self.tool.context.as_str(),
            dirs = ?resolved_dirs,
            "Located possible globals directories",
        );

        self.globals_dirs = resolved_dirs.into_iter().collect();

        Ok(self.globals_dirs.clone())
    }

    /// Return the globals prefix, after it has been located.
    pub fn get_globals_prefix(&self) -> Option<&str> {
        self.globals_prefix.as_deref()
    }

    /// Return a string that all globals are prefixed with. Will be used for filtering and listing.
    #[instrument(skip(self))]
    pub async fn locate_globals_prefix(&mut self) -> Result<Option<String>, ProtoLocateError> {
        if let Some(prefix) = &self.globals_prefix {
            return Ok(Some(prefix.to_owned()));
        }

        if !self
            .tool
            .plugin
            .has_func(PluginFunction::LocateExecutables)
            .await
        {
            return Ok(None);
        }

        let output = self.call_locate_executables().await?;
        let prefix = output.globals_prefix;

        self.globals_prefix = prefix.clone();

        Ok(prefix)
    }
}

/// Validate the executables that a plugin located, as their names become the
/// file names of bins and shims, and their paths are joined to the install
/// directory, so they must not replace proto's own files, or escape the
/// directories they are created or located in.
fn validate_executables(
    tool: &str,
    output: &LocateExecutablesOutput,
) -> Result<(), ProtoLocateError> {
    let check_path = |path: &PathBuf| {
        if is_within_dir(path) {
            Ok(())
        } else {
            Err(ProtoLocateError::InvalidExecutablePath {
                tool: tool.to_owned(),
                path: path.to_owned(),
            })
        }
    };

    for (name, config) in &output.exes {
        // Only a bin or shim would replace proto's own binary, so the proto
        // tool can still locate them, as it creates neither
        if !is_file_name(name) || (is_reserved_name(name) && !(config.no_bin && config.no_shim)) {
            return Err(ProtoLocateError::InvalidExecutableName {
                tool: tool.to_owned(),
                name: name.to_owned(),
            });
        }

        if let Some(path) = &config.exe_path {
            check_path(path)?;
        }

        if let Some(path) = &config.exe_link_path {
            check_path(path)?;
        }
    }

    for dir in &output.exes_dirs {
        check_path(dir)?;
    }

    Ok(())
}

/// Return true if the name is a single file name.
fn is_file_name(name: &str) -> bool {
    let mut components = Path::new(name).components();

    !name.contains(['/', '\\'])
        && matches!(components.next(), Some(Component::Normal(_)))
        && components.next().is_none()
}

/// Make a file executable if it isn't already. Files that don't exist are ignored.
#[cfg(unix)]
fn ensure_executable(path: &Path) -> Result<(), ProtoLocateError> {
    use std::os::unix::fs::PermissionsExt;

    if std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && metadata.permissions().mode() & 0o111 == 0)
    {
        fs::update_perms(path, None)?;
    }

    Ok(())
}

#[cfg(not(unix))]
fn ensure_executable(_path: &Path) -> Result<(), ProtoLocateError> {
    Ok(())
}

/// Return true if the directory entry is a file, or a symlink to
/// one. The type of an entry is known without another file check.
fn is_file_entry(entry: &DirEntry) -> bool {
    entry
        .file_type()
        .is_ok_and(|ty| ty.is_file() || ty.is_symlink() && entry.path().is_file())
}

/// Return true if the name is one of proto's own binaries. They're compared
/// ignoring case, as file systems on macOS and Windows do.
fn is_reserved_name(name: &str) -> bool {
    ["proto", "proto.exe", "proto-shim", "proto-shim.exe"]
        .iter()
        .any(|reserved| name.eq_ignore_ascii_case(reserved))
}

/// Return true if the path is relative, and stays within the directory
/// it's joined to, when its `.` and `..` components are applied.
fn is_within_dir(path: &Path) -> bool {
    let mut depth = 0;

    for component in Path::new(&path::normalize_separators(path)).components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir => {
                if depth == 0 {
                    return false;
                }

                depth -= 1;
            }
            Component::Prefix(_) | Component::RootDir => return false,
        }
    }

    true
}

/// Expand a leading `~`, `~/` or `~\` to the home directory. Other forms,
/// like `~user/bin`, are kept as-is, and are skipped as relative paths.
fn expand_home_dir(dir: &str, home_dir: &Path) -> PathBuf {
    if dir == "~" {
        return home_dir.to_path_buf();
    }

    if let Some(dir_suffix) = dir.strip_prefix("~/").or_else(|| dir.strip_prefix("~\\")) {
        // Joining an absolute path would replace the home directory
        return home_dir.join(path::normalize_separators(
            dir_suffix.trim_start_matches(['/', '\\']),
        ));
    }

    PathBuf::from(path::normalize_separators(dir))
}

#[cfg(test)]
mod tests {
    use super::*;
    use starbase_sandbox::create_empty_sandbox;

    #[cfg(unix)]
    #[test]
    fn makes_files_executable() {
        use std::os::unix::fs::PermissionsExt;

        let sandbox = create_empty_sandbox();
        sandbox.create_file("none", "");
        sandbox.create_file("some", "");

        let get_mode = |name: &str| {
            std::fs::metadata(sandbox.path().join(name))
                .unwrap()
                .permissions()
                .mode()
                & 0o777
        };

        for (name, mode, expected) in [("none", 0o644, 0o755), ("some", 0o700, 0o700)] {
            let file = sandbox.path().join(name);

            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
            ensure_executable(&file).unwrap();

            assert_eq!(get_mode(name), expected, "{name}");
        }

        ensure_executable(&sandbox.path().join("missing")).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn detects_files_and_links_to_files() {
        use std::os::unix::fs::symlink;

        let sandbox = create_empty_sandbox();
        let dir = sandbox.path().join("bin");
        sandbox.create_file("bin/file", "");
        sandbox.create_file("bin/dir/file", "");

        // Global packages are often links
        symlink(dir.join("file"), dir.join("file-link")).unwrap();
        symlink(dir.join("dir"), dir.join("dir-link")).unwrap();
        symlink(dir.join("missing"), dir.join("broken-link")).unwrap();

        let mut files = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(is_file_entry)
            .map(|entry| entry.file_name())
            .collect::<Vec<_>>();
        files.sort();

        assert_eq!(files, ["file", "file-link"]);
    }

    #[test]
    fn accepts_file_names() {
        for name in ["node", "npx", "python3.12", "node-gyp", "tsc.cmd", "proto"] {
            assert!(is_file_name(name), "{name}");
        }
    }

    #[test]
    fn rejects_other_names() {
        for name in ["", ".", "..", "../escape", "a/b", "a\\b", "a/", "/abs"] {
            assert!(!is_file_name(name), "{name}");
        }
    }

    #[test]
    fn reserves_proto_names() {
        for name in [
            "proto",
            "Proto",
            "PROTO.EXE",
            "proto-shim",
            "proto-shim.exe",
        ] {
            assert!(is_reserved_name(name), "{name}");
        }

        for name in ["proto-tool", "protoc", "node"] {
            assert!(!is_reserved_name(name), "{name}");
        }
    }

    #[test]
    fn accepts_paths_within_dir() {
        for path in [
            "node",
            "bin/node",
            "./bin/node",
            "bin\\node.exe",
            "a/../b",
            ".",
            "",
        ] {
            assert!(is_within_dir(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn rejects_paths_outside_dir() {
        for path in [
            "/abs/node",
            "..",
            "../node",
            "a/../../node",
            "bin/../../node",
            "..\\node",
        ] {
            assert!(!is_within_dir(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn expands_home_dir() {
        let home_dir = env::temp_dir().join("home");

        assert_eq!(expand_home_dir("~", &home_dir), home_dir);
        assert_eq!(expand_home_dir("~/", &home_dir), home_dir);

        for dir in [
            "~/.tool/bin",
            "~\\.tool\\bin",
            "~//.tool/bin",
            "~/\\.tool/bin",
        ] {
            assert_eq!(
                expand_home_dir(dir, &home_dir),
                home_dir.join(".tool").join("bin"),
                "{dir}"
            );
        }
    }

    #[test]
    fn doesnt_expand_other_home_dir_forms() {
        let home_dir = env::temp_dir().join("home");

        // Skipped as relative paths
        for dir in ["~user/bin", "~user", "~.tool/bin", "bin/~/tool"] {
            let path = expand_home_dir(dir, &home_dir);

            assert!(!path.is_absolute(), "{dir}");
            assert!(!path.starts_with(&home_dir), "{dir}");
        }

        assert_eq!(
            expand_home_dir("/opt/tool/bin", &home_dir),
            PathBuf::from("/opt/tool/bin")
        );
    }

    #[cfg(windows)]
    #[test]
    fn rejects_windows_paths_outside_dir() {
        for path in [
            "C:\\node.exe",
            "C:node.exe",
            "\\\\host\\share\\node.exe",
            "\\node.exe",
        ] {
            assert!(!is_within_dir(Path::new(path)), "{path}");
        }
    }

    fn create_output(name: &str, exe_path: &str, exes_dir: &str) -> LocateExecutablesOutput {
        let mut output = LocateExecutablesOutput::default();

        output
            .exes
            .insert(name.into(), ExecutableConfig::new_primary(exe_path));
        output.exes_dirs.push(exes_dir.into());
        output
    }

    #[test]
    fn validates_located_executables() {
        assert!(validate_executables("Tool", &create_output("tool", "bin/tool", ".")).is_ok());

        assert!(matches!(
            validate_executables("Tool", &create_output("proto", "bin/tool", ".")),
            Err(ProtoLocateError::InvalidExecutableName { name, .. }) if name == "proto"
        ));
        assert!(matches!(
            validate_executables("Tool", &create_output("../tool", "bin/tool", ".")),
            Err(ProtoLocateError::InvalidExecutableName { name, .. }) if name == "../tool"
        ));
        assert!(matches!(
            validate_executables("Tool", &create_output("tool", "/etc/tool", ".")),
            Err(ProtoLocateError::InvalidExecutablePath { .. })
        ));
        assert!(matches!(
            validate_executables("Tool", &create_output("tool", "bin/tool", "../bin")),
            Err(ProtoLocateError::InvalidExecutablePath { .. })
        ));
    }

    // Like the proto tool, which locates proto's own binaries
    #[test]
    fn allows_reserved_names_without_bins_or_shims() {
        let mut output = create_output("proto", "proto", ".");

        for config in output.exes.values_mut() {
            config.no_bin = true;
            config.no_shim = true;
        }

        assert!(validate_executables("proto", &output).is_ok());

        for config in output.exes.values_mut() {
            config.no_shim = false;
        }

        assert!(validate_executables("proto", &output).is_err());
    }
}

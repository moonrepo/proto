use crate::activated_env::OriginalEnvVars;
use crate::config_error::ProtoConfigError;
use crate::get_builtin_registry;
use crate::helpers::{ENV_VAR_SUB, fast_map_clone, is_missing_file};
use crate::tool_context::ToolContext;
use crate::tool_spec::ToolSpec;
use dotenv::{EnvLoader, EnvSequence};
use indexmap::IndexMap;
use rustc_hash::FxHashMap;
use schematic::{
    Config, ConfigError, ConfigLoader, PartialConfig, Path as ErrorPath, ValidateError,
    ValidateResult, ValidatorError, merge,
};
use serde::Serialize;
use starbase_styles::color;
use starbase_utils::envx::bool_var;
use starbase_utils::fs::{self, FsError};
use starbase_utils::toml::{self, TomlValue};
use std::collections::BTreeMap;
use std::env;
use std::ffi::OsStr;
use std::fmt::Debug;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::iter;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use toml_edit::DocumentMut;
use tracing::{debug, instrument, trace};
use warpgate::{Id, PluginLocator, RegistryLocator, UrlLocator, find_debug_locator};

// Re-export settings from here!
pub use crate::settings::*;

pub const PROTO_CONFIG_NAME: &str = ".prototools";
pub const SCHEMA_PLUGIN_KEY: &str = "internal-schema";
pub const PROTO_PLUGIN_KEY: &str = "proto";
pub const ENV_FILE_KEY: &str = "file";

// proto's own plugin can't be replaced, like in `[plugins]`,
// as it's the plugin that proto installs and upgrades itself with
fn create_reserved_plugin_error() -> ValidateError {
    ValidateError::with_path(
        "proto is a reserved keyword, cannot configure a plugin for it",
        ErrorPath::default()
            .join_key(PROTO_PLUGIN_KEY)
            .join_key("plugin"),
    )
}

fn validate_reserved_backend_plugin<T>(
    value: &BTreeMap<Id, PartialProtoBackendConfig>,
    _partial: &T,
    _context: &(),
    _finalize: bool,
) -> ValidateResult {
    if value
        .get(PROTO_PLUGIN_KEY)
        .is_some_and(|backend| backend.plugin.is_some())
    {
        return Err(create_reserved_plugin_error());
    }

    Ok(())
}

fn validate_reserved_tool_plugin<T>(
    value: &BTreeMap<ToolContext, PartialProtoToolConfig>,
    _partial: &T,
    _context: &(),
    _finalize: bool,
) -> ValidateResult {
    if value
        .get(PROTO_PLUGIN_KEY)
        .is_some_and(|tool| tool.plugin.is_some())
    {
        return Err(create_reserved_plugin_error());
    }

    Ok(())
}

#[derive(Clone, Config, Debug, Serialize)]
#[config(allow_unknown_fields)]
#[serde(rename_all = "kebab-case")]
pub struct ProtoConfig {
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[setting(nested, merge = merge_partials_iter, validate = validate_reserved_backend_plugin)]
    pub backends: BTreeMap<Id, ProtoBackendConfig>,

    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    #[setting(nested, merge = merge_iter)]
    pub env: IndexMap<String, EnvVar>,

    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    #[setting(nested, merge = merge_partials_iter, validate = validate_reserved_tool_plugin)]
    pub tools: BTreeMap<ToolContext, ProtoToolConfig>,

    #[setting(nested)]
    pub plugins: ProtoPluginsConfig,

    #[setting(nested)]
    pub shell: ProtoShellConfig,

    #[setting(nested)]
    pub settings: ProtoSettingsConfig,

    #[serde(flatten)]
    #[setting(merge = merge_iter)]
    pub versions: BTreeMap<ToolContext, ToolSpec>,

    #[serde(flatten, skip_serializing)]
    #[setting(merge = merge_iter)]
    pub unknown: FxHashMap<String, TomlValue>,

    #[serde(skip)]
    #[setting(exclude, merge = merge::append_vec)]
    pub(crate) _env_files: Vec<EnvFile>,
}

impl PartialProtoConfig {
    /// Order the `.env` files of this config after those of every config with
    /// a lower rank, without changing their order within this config.
    pub(crate) fn rank_env_files(&mut self, rank: usize) {
        let tools = self.tools.iter_mut().flatten();
        let backends = self.backends.iter_mut().flatten();

        for file in tools
            .map(|(_, tool)| &mut tool._env_files)
            .chain(backends.map(|(_, backend)| &mut backend._env_files))
            .chain([&mut self._env_files])
            .flatten()
            .flatten()
        {
            // Higher than the weight of every level within a config
            file.weight += rank * 10;
        }
    }
}

impl ProtoConfig {
    /// Convert a partial config, that every config file has been merged into,
    /// into a full config, by layering setting defaults under it and environment
    /// variables over the result, and then finalizing it. Finalizing a partial
    /// on its own does not apply defaults or variables.
    pub fn from_merged_partial(
        partial: PartialProtoConfig,
    ) -> Result<ProtoConfig, ProtoConfigError> {
        let context = &();

        // Defaults are read against the sources, and go under them
        let mut partial = match partial.default_values(context)? {
            Some(mut defaults) => {
                defaults.merge(context, partial)?;
                defaults
            }
            None => partial,
        };

        // Variables are read against the result, and go over it
        if let Some(env) = partial.env_values()? {
            partial.merge(context, env)?;
        }

        Ok(ProtoConfig::from_partial(partial.finalize(context)?))
    }

    pub fn get_backend_config(&self, context: &ToolContext) -> Option<&ProtoBackendConfig> {
        context
            .backend
            .as_ref()
            .and_then(|id| self.backends.get(id.as_str()))
    }

    pub fn get_tool_config(&self, context: &ToolContext) -> Option<&ProtoToolConfig> {
        self.tools.get(context)
    }

    pub fn setup_env_vars(&self) {
        if env::var("PROTO_OFFLINE_OVERRIDE_HOSTS").is_err()
            && self.settings.offline.override_default_hosts
        {
            unsafe { env::set_var("PROTO_OFFLINE_OVERRIDE_HOSTS", "true") };
        }

        if env::var("PROTO_OFFLINE_HOSTS").is_err()
            && !self.settings.offline.custom_hosts.is_empty()
        {
            unsafe {
                env::set_var(
                    "PROTO_OFFLINE_HOSTS",
                    self.settings.offline.custom_hosts.join(","),
                )
            };
        }

        if env::var("PROTO_OFFLINE_TIMEOUT").is_err() {
            unsafe {
                env::set_var(
                    "PROTO_OFFLINE_TIMEOUT",
                    self.settings.offline.timeout.to_string(),
                )
            };
        }
    }

    pub fn builtin_plugins(&self) -> ProtoPluginsConfig {
        let mut config = ProtoConfig::default();

        // Inherit this setting in case builtins have been disabled
        config.settings.builtin_backends = self.settings.builtin_backends.clone();
        config.settings.builtin_tools = self.settings.builtin_tools.clone();

        // Then inherit all the available builtins
        config.inherit_builtin_plugins();

        config.plugins
    }

    pub fn builtin_proto_plugin(&self) -> PluginLocator {
        find_debug_locator_with_fallback("proto_tool", "0.6.1")
    }

    pub fn builtin_schema_plugin(&self) -> PluginLocator {
        find_debug_locator_with_fallback("schema_tool", "0.20.1")
    }

    pub fn inherit_builtin_plugins(&mut self) {
        let is_backend_allowed = |id: &str| self.settings.builtin_backends.is_allowed(id);
        let is_tool_allowed = |id: &str| self.settings.builtin_tools.is_allowed(id);

        let proto_locator = self.builtin_proto_plugin();
        let schema_locator = self.builtin_schema_plugin();
        let backends = &mut self.plugins.backends;
        let tools = &mut self.plugins.tools;

        // BACKENDS

        if !backends.contains_key("asdf") && is_backend_allowed("asdf") {
            backends.insert(
                Id::raw("asdf"),
                find_debug_locator_with_fallback("asdf_backend", "0.4.1"),
            );
        }

        if !backends.contains_key("cargo") && is_backend_allowed("cargo") {
            backends.insert(
                Id::raw("cargo"),
                find_debug_locator_with_fallback("cargo_backend", "0.2.1"),
            );
        }

        if !backends.contains_key("npm") && is_backend_allowed("npm") {
            backends.insert(
                Id::raw("npm"),
                find_debug_locator_with_fallback("npm_backend", "0.2.1"),
            );
        }

        // TOOLS

        if !tools.contains_key("bun") && is_tool_allowed("bun") {
            tools.insert(
                Id::raw("bun"),
                find_debug_locator_with_fallback("bun_tool", "0.17.2"),
            );
        }

        if !tools.contains_key("deno") && is_tool_allowed("deno") {
            tools.insert(
                Id::raw("deno"),
                find_debug_locator_with_fallback("deno_tool", "0.16.2"),
            );
        }

        if !tools.contains_key("dotnet") && is_tool_allowed("dotnet") {
            tools.insert(
                Id::raw("dotnet"),
                find_debug_locator_with_fallback("dotnet_tool", "0.1.1"),
            );
        }

        if !tools.contains_key("go") && is_tool_allowed("go") {
            tools.insert(
                Id::raw("go"),
                find_debug_locator_with_fallback("go_tool", "0.17.1"),
            );
        }

        for id in ["java", "jdk", "jre"] {
            if !tools.contains_key(id) && is_tool_allowed(id) {
                tools.insert(
                    Id::raw(id),
                    find_debug_locator_with_fallback("java_tool", "0.2.1"),
                );
            }
        }

        if !tools.contains_key("kotlin") && is_tool_allowed("kotlin") {
            tools.insert(
                Id::raw("kotlin"),
                find_debug_locator_with_fallback("kotlin_tool", "0.2.1"),
            );
        }

        if !tools.contains_key("moon") && is_tool_allowed("moon") {
            tools.insert(
                Id::raw("moon"),
                find_debug_locator_with_fallback("moon_tool", "0.5.1"),
            );
        }

        if !tools.contains_key("node") && is_tool_allowed("node") {
            tools.insert(
                Id::raw("node"),
                find_debug_locator_with_fallback("node_tool", "0.18.2"),
            );
        }

        for depman in ["npm", "nub", "pnpm", "yarn"] {
            if !tools.contains_key(depman) && is_tool_allowed(depman) {
                tools.insert(
                    Id::raw(depman),
                    find_debug_locator_with_fallback("node_depman_tool", "0.21.2"),
                );
            }
        }

        if !tools.contains_key("poetry") && is_tool_allowed("poetry") {
            tools.insert(
                Id::raw("poetry"),
                find_debug_locator_with_fallback("python_poetry_tool", "0.2.1"),
            );
        }

        if !tools.contains_key("python") && is_tool_allowed("python") {
            tools.insert(
                Id::raw("python"),
                find_debug_locator_with_fallback("python_tool", "0.16.1"),
            );
        }

        if !tools.contains_key("uv") && is_tool_allowed("uv") {
            tools.insert(
                Id::raw("uv"),
                find_debug_locator_with_fallback("python_uv_tool", "0.4.1"),
            );
        }

        if !tools.contains_key("ruby") && is_tool_allowed("ruby") {
            tools.insert(
                Id::raw("ruby"),
                find_debug_locator_with_fallback("ruby_tool", "0.4.1"),
            );
        }

        if !tools.contains_key("rust") && is_tool_allowed("rust") {
            tools.insert(
                Id::raw("rust"),
                find_debug_locator_with_fallback("rust_tool", "0.14.2"),
            );
        }

        if !tools.contains_key("swift") && is_tool_allowed("swift") {
            tools.insert(
                Id::raw("swift"),
                find_debug_locator_with_fallback("swift_tool", "0.2.2"),
            );
        }

        if !tools.contains_key("zig") && is_tool_allowed("zig") {
            tools.insert(
                Id::raw("zig"),
                find_debug_locator_with_fallback("zig_tool", "0.2.1"),
            );
        }

        if !tools.contains_key("zls") && is_tool_allowed("zls") {
            tools.insert(
                Id::raw("zls"),
                find_debug_locator_with_fallback("zig_ls_tool", "0.2.1"),
            );
        }

        if !tools.contains_key(SCHEMA_PLUGIN_KEY) {
            tools.insert(Id::raw(SCHEMA_PLUGIN_KEY), schema_locator);
        }

        if !tools.contains_key(PROTO_PLUGIN_KEY) {
            tools.insert(Id::raw(PROTO_PLUGIN_KEY), proto_locator);
        }

        #[cfg(all(any(debug_assertions, test), feature = "test-plugins"))]
        {
            let locator = warpgate::find_debug_locator("proto_mocked_tool")
                .expect("Test plugins not available. Run `just build-wasm` to build them!");

            for id in [
                "moonbase",
                "moonstone",
                "protoform",
                "protogen",
                "protostar",
            ] {
                if !tools.contains_key(id) {
                    tools.insert(Id::raw(id), locator.clone());
                }
            }
        }
    }

    pub fn load_from<P: AsRef<Path>>(
        dir: P,
        with_lock: bool,
    ) -> Result<PartialProtoConfig, ProtoConfigError> {
        Self::load(Self::resolve_path(dir), with_lock)
    }

    #[instrument(name = "load_config")]
    pub fn load<P: AsRef<Path> + Debug>(
        path: P,
        with_lock: bool,
    ) -> Result<PartialProtoConfig, ProtoConfigError> {
        let path = path.as_ref();

        Self::resolve_paths(Self::parse(path, with_lock)?, path)
    }

    /// Parse and validate a config file, with its settings exactly as written.
    /// Use [`ProtoConfig::load`] to also resolve the file paths within it.
    pub fn parse(path: &Path, with_lock: bool) -> Result<PartialProtoConfig, ProtoConfigError> {
        Ok(Self::parse_if_exists(path, with_lock)?.unwrap_or_default())
    }

    /// Like [`ProtoConfig::parse`], but returns `None` if the file doesn't exist. Most
    /// directories don't have a config, so only open the file, without checking for it.
    pub(crate) fn parse_if_exists(
        path: &Path,
        with_lock: bool,
    ) -> Result<Option<PartialProtoConfig>, ProtoConfigError> {
        // A config is rewritten in place within an exclusive lock (see
        // `update_document`), so a shared lock waits for that to finish,
        // instead of reading a truncated file. On file systems that don't
        // support locking (like some network mounts), read it without a lock,
        // instead of failing every command and shim
        let result = if with_lock {
            match fs::read_file_with_lock(path) {
                Err(FsError::Lock { error, .. }) => {
                    debug!(file = ?path, "Unable to lock config, reading it without: {error}");

                    fs::read_file(path)
                }
                result => result,
            }
        } else {
            fs::read_file(path)
        };

        let config_content = match result {
            Ok(content) => content,
            Err(error) if is_missing_file(path, &error) => return Ok(None),
            Err(error) => return Err(error.into()),
        };

        debug!(file = ?path, "Loading {}", PROTO_CONFIG_NAME);

        Self::parse_content(config_content, path).map(Some)
    }

    /// Parse and validate the content of a config file, with its settings exactly
    /// as written. The path is only used for error messages.
    pub fn parse_content(
        content: String,
        path: &Path,
    ) -> Result<PartialProtoConfig, ProtoConfigError> {
        let config = ConfigLoader::<ProtoConfig>::new()
            .code(content, format!("{}.toml", PROTO_CONFIG_NAME))?
            .load_partial(&())?;

        config.validate(&(), true).map_err(|error| match error {
            ConfigError::Validator { error, .. } => ConfigError::Validator {
                location: path.to_string_lossy().to_string(),
                error,
                help: Some(color::muted_light("https://titon.dev/proto/docs/config")),
            },
            _ => error,
        })?;

        // Because of serde flatten, unknown and invalid fields
        // do not trigger validation, so we need to manually handle it
        if let Some(fields) = &config.unknown {
            let mut error = ValidatorError { errors: vec![] };

            for (field, value) in fields {
                let message = if value.is_array() || value.is_table() {
                    format!("unknown field `{field}`")
                } else {
                    match ToolContext::parse(field) {
                        Ok(context) => {
                            // Versions show up in both flattened maps...
                            if config
                                .versions
                                .as_ref()
                                .is_some_and(|versions| versions.contains_key(&context))
                            {
                                continue;
                            } else {
                                format!("invalid version value `{value}`")
                            }
                        }
                        Err(error) => error.to_string(),
                    }
                };

                error.errors.push(ValidateError::with_path(
                    message,
                    ErrorPath::default().join_key(field),
                ));
            }

            if !error.errors.is_empty() {
                return Err(ConfigError::Validator {
                    location: path.to_string_lossy().to_string(),
                    error: Box::new(error),
                    help: Some(color::muted_light("https://titon.dev/proto/docs/config")),
                }
                .into());
            }
        }

        Ok(config)
    }

    /// Resolve relative file paths within a parsed config to be absolute,
    /// relative to the config file, and extract `.env` files.
    pub(crate) fn resolve_paths(
        mut config: PartialProtoConfig,
        path: &Path,
    ) -> Result<PartialProtoConfig, ProtoConfigError> {
        // Update file paths to be absolute
        fn make_absolute<T: AsRef<OsStr>>(file: T, current_path: &Path) -> PathBuf {
            let file = PathBuf::from(file.as_ref());
            let mut log = true;

            let abs_file = if file.is_absolute() {
                log = false;

                file.clone()
            } else if let Some(dir) = current_path.parent() {
                dir.join(&file)
            } else {
                std::env::current_dir().unwrap().join(&file)
            };

            if log {
                trace!(
                    in_file = ?file,
                    out_file = ?abs_file,
                    "Making file path absolute",
                );
            }

            abs_file
        }

        if let Some(plugins) = &mut config.plugins {
            if let Some(backends) = &mut plugins.backends {
                for locator in backends.values_mut() {
                    if let PluginLocator::File(inner) = locator {
                        inner.path = Some(make_absolute(inner.get_unresolved_path(), path));
                    }
                }
            }

            if let Some(tools) = &mut plugins.tools {
                for locator in tools.values_mut() {
                    if let PluginLocator::File(inner) = locator {
                        inner.path = Some(make_absolute(inner.get_unresolved_path(), path));
                    }
                }
            }

            if let Some(tools) = &mut plugins.legacy {
                for locator in tools.values_mut() {
                    if let PluginLocator::File(inner) = locator {
                        inner.path = Some(make_absolute(inner.get_unresolved_path(), path));
                    }
                }
            }
        }

        if let Some(settings) = &mut config.settings
            && let Some(http) = &mut settings.http
            && let Some(root_cert) = &mut http.root_cert
        {
            *root_cert = make_absolute(&root_cert, path);
        }

        let push_env_file = |env_map: Option<&mut IndexMap<String, PartialEnvVar>>,
                             file_list: &mut Option<Vec<EnvFile>>,
                             weight: usize|
         -> Result<(), ProtoConfigError> {
            if let Some(map) = env_map {
                if let Some(PartialEnvVar::Value(env_file)) = map.get(ENV_FILE_KEY) {
                    // Whether the file exists is checked when env files are
                    // gathered, so that the path of an untrusted config, which
                    // could be a network share, is never accessed
                    file_list.get_or_insert(vec![]).push(EnvFile {
                        path: make_absolute(env_file, path),
                        weight,
                    });
                }

                map.shift_remove(ENV_FILE_KEY);
            }

            Ok(())
        };

        if let Some(tools) = &mut config.tools {
            for tool in tools.values_mut() {
                if let Some(PluginLocator::File(inner)) = &mut tool.plugin {
                    inner.path = Some(make_absolute(inner.get_unresolved_path(), path));
                }

                push_env_file(tool.env.as_mut(), &mut tool._env_files, 5)?;
            }
        }

        if let Some(backends) = &mut config.backends {
            for backend in backends.values_mut() {
                if let Some(PluginLocator::File(inner)) = &mut backend.plugin {
                    inner.path = Some(make_absolute(inner.get_unresolved_path(), path));
                }

                push_env_file(backend.env.as_mut(), &mut backend._env_files, 3)?;
            }
        }

        push_env_file(config.env.as_mut(), &mut config._env_files, 0)?;

        Ok(config)
    }

    #[instrument(name = "save_config", skip(config))]
    pub fn save_to<P: AsRef<Path> + Debug, C: AsRef<[u8]>>(
        dir: P,
        config: C,
    ) -> Result<PathBuf, ProtoConfigError> {
        let file = Self::resolve_path(dir);

        fs::write_file_with_lock(&file, &config)?;

        Ok(file)
    }

    pub fn save_partial_to<P: AsRef<Path> + Debug>(
        dir: P,
        config: PartialProtoConfig,
    ) -> Result<PathBuf, ProtoConfigError> {
        Self::save_to(dir, toml::format(&config, true)?)
    }

    #[instrument(name = "update_config", skip(op))]
    pub fn update<P: AsRef<Path> + Debug, F: FnOnce(&mut PartialProtoConfig)>(
        dir: P,
        op: F,
    ) -> Result<PathBuf, ProtoConfigError> {
        let dir = dir.as_ref();
        let mut config = Self::load_from(dir, true)?;

        op(&mut config);

        Self::save_partial_to(dir, config)
    }

    #[instrument(name = "update_config_document", skip(op))]
    pub fn update_document<P: AsRef<Path> + Debug, F: FnOnce(&mut DocumentMut)>(
        dir: P,
        op: F,
    ) -> Result<PathBuf, ProtoConfigError> {
        let path = Self::resolve_path(dir);

        // A config file is shared by every tool, while the commands that mutate it
        // (`install --pin`, `pin`, `unpin`, `alias`, `uninstall`, and so on) may run
        // concurrently across processes. Read, modify, and write within a single
        // exclusive lock, otherwise both processes read the same content and the
        // last writer erases every entry the first one added.
        let mut lock = fs::FileLock::with_file(path.clone(), open_config_for_update(&path)?)?;

        let mut config = String::new();

        lock.file
            .read_to_string(&mut config)
            .map_err(|error| FsError::Read {
                path: path.clone(),
                error: Box::new(error),
            })?;

        let mut document =
            config
                .parse::<DocumentMut>()
                .map_err(|error| ProtoConfigError::FailedUpdate {
                    path: path.clone(),
                    error: Box::new(error),
                })?;

        op(&mut document);

        // Readers acquire a shared lock, so they block until we release ours and
        // never observe the truncated file
        fs::truncate_file_handle(&path, &mut lock.file)?;

        trace!(file = ?path, "Writing file");

        lock.file
            .write_all(document.to_string().as_bytes())
            .map_err(|error| FsError::Write {
                path: path.clone(),
                error: Box::new(error),
            })?;

        Ok(path)
    }

    pub fn get_plugin(&self, context: &ToolContext, ty: PluginType) -> Option<&PluginLocator> {
        if ty == PluginType::Backend
            && let Some(id) = &context.backend
        {
            self.backends
                .get(id)
                .and_then(|backend| backend.plugin.as_ref())
                .or_else(|| self.plugins.get(id, ty))
        } else {
            self.tools
                .get(context)
                .and_then(|tool| tool.plugin.as_ref())
                .or_else(|| self.plugins.get(&context.id, ty))
        }
    }

    #[instrument(skip(self))]
    pub fn get_env_files(&self, options: &ProtoConfigEnvOptions) -> Vec<&PathBuf> {
        let mut paths: Vec<&EnvFile> = vec![];

        if options.include_shared {
            paths.extend(&self._env_files);
        }

        if let Some(context) = options.context {
            if let Some(backend_config) = self.get_backend_config(context) {
                paths.extend(&backend_config._env_files);
            }

            if let Some(tool_config) = self.get_tool_config(context) {
                paths.extend(&tool_config._env_files);
            }
        }

        // Sort by weight so that we persist the order of env files
        // when layers across directories exist!
        paths.sort_by_key(|a| a.weight);

        // Then only return the paths of files that exist
        paths
            .into_iter()
            .map(|file| &file.path)
            .filter(|path| path.exists())
            .collect()
    }

    // We don't use a `BTreeMap` for env vars, so that variable interpolation
    // and order of declaration can work correctly!
    #[instrument(skip(self))]
    pub fn get_env_vars(
        &self,
        options: &ProtoConfigEnvOptions,
    ) -> Result<IndexMap<String, Option<String>>, ProtoConfigError> {
        let env_files = self.get_env_files(options);

        let mut base_vars = IndexMap::new();

        if !env_files.is_empty() {
            base_vars.extend(self.load_env_files(&env_files)?);
        }

        if options.include_shared {
            base_vars.extend(fast_map_clone(&self.env));
        }

        if let Some(context) = options.context {
            if let Some(backend_config) = self.get_backend_config(context) {
                base_vars.extend(fast_map_clone(&backend_config.env));
            }

            if let Some(tool_config) = self.get_tool_config(context) {
                base_vars.extend(fast_map_clone(&tool_config.env));
            }
        }

        let originals = OriginalEnvVars::load();
        let mut vars = IndexMap::<String, Option<String>>::new();

        for (key, value) in base_vars {
            if key == ENV_FILE_KEY {
                continue;
            }

            let key_exists =
                options.check_process && std::env::var(&key).is_ok_and(|v| !v.is_empty());
            let value = value.to_value();

            // Don't override parent inherited vars
            if key_exists && value.is_some() {
                continue;
            }

            // Interpolate nested vars
            let value = value.map(|val| {
                ENV_VAR_SUB
                    .replace_all(&val, |cap: &regex::Captures| {
                        let name = cap.get(1).unwrap().as_str();

                        // When extending itself, ignore what an activation applied,
                        // otherwise it's extended again each time
                        let existing = if name == key {
                            originals.get(name)
                        } else {
                            std::env::var(name).ok()
                        };

                        if let Some(existing) = existing {
                            existing
                        } else if let Some(Some(existing)) = vars.get(name) {
                            existing.to_owned()
                        } else {
                            String::new()
                        }
                    })
                    .to_string()
            });

            vars.insert(key, value);
        }

        Ok(vars)
    }

    /// Return true if an environment variable extends itself in any `env`
    /// table, like `NODE_OPTIONS = "--foo ${NODE_OPTIONS}"`.
    pub fn is_self_extending_env_var(&self, key: &str) -> bool {
        iter::once(&self.env)
            .chain(self.backends.values().map(|backend| &backend.env))
            .chain(self.tools.values().map(|tool| &tool.env))
            .any(|env| env.get(key).is_some_and(|value| value.references(key)))
    }

    #[instrument(skip(self))]
    pub fn load_env_files(
        &self,
        paths: &[&PathBuf],
    ) -> Result<IndexMap<String, EnvVar>, ProtoConfigError> {
        let mut vars = IndexMap::default();

        let loaded = EnvLoader::with_paths(paths)
            .sequence(EnvSequence::InputOnly)
            .substitution(true)
            .load()
            .map_err(|error| ProtoConfigError::FailedParseEnvFile {
                error: Box::new(error),
            })?;

        for (key, value) in loaded {
            vars.insert(key, EnvVar::Value(value));
        }

        Ok(vars)
    }

    pub fn rewrite_url(&self, url: impl AsRef<str>) -> String {
        let mut url = url.as_ref().to_owned();

        for (pattern, replacement) in &self.settings.url_rewrites {
            url = pattern.replace_all(&url, replacement).to_string();
        }

        url
    }

    /// Return true if the provided path is a proto config file, either the
    /// base `.prototools` or an environment scoped `.prototools.<env>`.
    pub fn is_config_file<P: AsRef<Path>>(path: P) -> bool {
        path.as_ref()
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(PROTO_CONFIG_NAME))
            .is_some_and(|suffix| suffix.is_empty() || suffix.len() > 1 && suffix.starts_with('.'))
    }

    pub(crate) fn resolve_path(path: impl AsRef<Path>) -> PathBuf {
        let path = path.as_ref();

        if Self::is_config_file(path) {
            path.to_path_buf()
        } else {
            path.join(PROTO_CONFIG_NAME)
        }
    }
}

// Open a handle that can both read and write, unlike `fs::create_file_if_missing`,
// so that the same handle holding the lock can also read the current content
fn open_config_for_update(path: &Path) -> Result<File, FsError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|error| FsError::Create {
            path: path.to_path_buf(),
            error: Box::new(error),
        })
}

#[derive(Clone, Debug, Default)]
pub struct ProtoConfigEnvOptions<'ctx> {
    pub context: Option<&'ctx ToolContext>,
    pub check_process: bool,
    pub include_shared: bool,
}

pub fn find_debug_locator_with_fallback(name: &str, version: &str) -> PluginLocator {
    static URL_CACHE: OnceLock<bool> = OnceLock::new();

    let use_urls = *URL_CACHE.get_or_init(|| bool_var("PROTO_PLUGINS_USE_URL_DIST"));

    find_debug_locator(name).unwrap_or_else(|| {
        if use_urls {
            PluginLocator::Url(Box::new(UrlLocator {
                url: format!(
                    "https://github.com/titon/plugins/releases/download/{name}-v{version}/{name}.wasm"
                ),
            }))
        } else {
            let builtin_registry = get_builtin_registry().to_owned();

            PluginLocator::Registry(Box::new(RegistryLocator {
                registry: Some(builtin_registry.registry),
                namespace: builtin_registry.namespace,
                image: name.into(),
                tag: Some(version.into()),
            }))
        }
    })
}

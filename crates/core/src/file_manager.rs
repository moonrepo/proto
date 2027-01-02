use crate::config::*;
use crate::config_error::ProtoConfigError;
use crate::config_trust::*;
use crate::id::Id;
use crate::lockfile::*;
use crate::tool_context::ToolContext;
use once_cell::sync::OnceCell;
use schematic::PartialConfig;
use serde::Serialize;
use starbase_styles::encode_style_tags;
use starbase_utils::fs;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};
use tracing::debug;
use version_spec::UnresolvedVersionSpec;
use warpgate::PluginLocator;

/// A plugin that was loaded for a tool, and where it came from.
#[derive(Clone, Debug, Serialize)]
pub struct TrustedPluginRecord {
    /// Path of the closest config file that configured the plugin.
    /// Is `None` when it wasn't configured, like a built-in plugin.
    pub config: Option<PathBuf>,

    /// The tool or backend that the plugin was loaded for.
    pub context: ToolContext,

    /// The locally built WASM file that replaced the built-in
    /// plugin. This only occurs in debug builds.
    pub debug_file: Option<PathBuf>,

    /// The plugin that was loaded.
    pub locator: PluginLocator,

    /// All other plugins applied for the tool that this one took
    /// precedence over, closest first, ending with the built-in plugin.
    pub overrides: Vec<PluginLocator>,

    /// Whether the plugin is for a tool or a backend.
    #[serde(rename = "type")]
    pub type_of: PluginType,
}

/// A plugin that was configured in a config file, but was
/// ignored because the config has not been trusted.
#[derive(Clone, Debug, Serialize)]
pub struct UntrustedPluginRecord {
    /// Path of the config file that configured the plugin.
    pub config: PathBuf,

    /// The tool or backend that the plugin was configured for.
    pub context: ToolContext,

    /// The plugin that was ignored.
    pub locator: PluginLocator,

    /// Whether the plugin is for a tool or a backend.
    #[serde(rename = "type")]
    pub type_of: PluginType,
}

impl UntrustedPluginRecord {
    /// Return the locator for displaying in a terminal. It was written in a
    /// config that has not been trusted, so remove control characters (terminal
    /// escape sequences), and encode anything that looks like a style tag.
    pub fn get_display_locator(&self) -> String {
        encode_style_tags(
            self.locator
                .to_string()
                .chars()
                .filter(|ch| !ch.is_control())
                .collect::<String>(),
        )
    }
}

/// Find all plugins for a tool in a config, ordered by the
/// same precedence as [`ProtoConfig::get_plugin`].
fn find_plugins<'config>(
    config: &'config PartialProtoConfig,
    context: &ToolContext,
    ty: PluginType,
) -> Vec<&'config PluginLocator> {
    let plugins = config.plugins.as_ref();

    if ty == PluginType::Backend
        && let Some(id) = &context.backend
    {
        [
            config
                .backends
                .as_ref()
                .and_then(|backends| backends.get(id))
                .and_then(|backend| backend.plugin.as_ref()),
            plugins
                .and_then(|plugins| plugins.backends.as_ref())
                .and_then(|backends| backends.get(id)),
        ]
        .into_iter()
        .flatten()
        .collect()
    } else {
        [
            config
                .tools
                .as_ref()
                .and_then(|tools| tools.get(context))
                .and_then(|tool| tool.plugin.as_ref()),
            plugins
                .and_then(|plugins| plugins.tools.as_ref())
                .and_then(|tools| tools.get(&context.id)),
            plugins
                .and_then(|plugins| plugins.legacy.as_ref())
                .and_then(|tools| tools.get(&context.id)),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

#[derive(Debug, Serialize)]
pub struct ProtoConfigFile {
    pub exists: bool,
    pub path: PathBuf,
    pub config: PartialProtoConfig,

    /// Whether the sibling lockfile of this config has been enabled
    /// and loaded. Each config owns its own lockfile: `.prototools`
    /// is locked to `.protolock`, and `.prototools.<env>` is locked
    /// to `.protolock.<env>`.
    pub locked: bool,

    /// Whether the security-sensitive settings of this config are applied.
    pub trust: TrustState,

    /// Paths of the security-sensitive settings in this config,
    /// like `env` or `plugins.tools`. Empty when it has none.
    pub sensitive: Vec<String>,

    /// The security-sensitive settings that were removed from `config`,
    /// because the config has not been trusted.
    #[serde(skip)]
    pub untrusted_config: Option<PartialProtoConfig>,

    /// Whether the trust settings (`settings.trust`) of this config were
    /// removed from `config`. They're only applied from the configs owned
    /// by the user (the user and global configs), and are ignored in every
    /// other config, even a trusted one.
    #[serde(skip)]
    pub trust_settings_ignored: bool,
}

impl ProtoConfigFile {
    /// Return all plugins for the provided tool that were configured
    /// in this config and have been applied, ordered by precedence.
    pub fn get_plugins(&self, context: &ToolContext, ty: PluginType) -> Vec<&PluginLocator> {
        find_plugins(&self.config, context, ty)
    }

    /// Return the plugin for the provided tool that was configured in
    /// this config, but was ignored because the config is not trusted.
    pub fn get_untrusted_plugin(
        &self,
        context: &ToolContext,
        ty: PluginType,
    ) -> Option<&PluginLocator> {
        self.untrusted_config
            .as_ref()
            .and_then(|config| find_plugins(config, context, ty).into_iter().next())
    }

    /// Return all plugins that were configured in this config,
    /// but were ignored because the config is not trusted.
    pub fn get_untrusted_plugins(&self) -> Vec<UntrustedPluginRecord> {
        let Some(config) = &self.untrusted_config else {
            return vec![];
        };

        let mut tools = BTreeMap::new();
        let mut backends = BTreeMap::new();

        // From lowest to highest precedence, so that each
        // tool lists the plugin that it would have loaded
        if let Some(plugins) = &config.plugins {
            for (id, locator) in plugins.legacy.iter().chain(&plugins.tools).flatten() {
                tools.insert(ToolContext::new(id.to_owned()), locator);
            }

            for (id, locator) in plugins.backends.iter().flatten() {
                backends.insert(ToolContext::new(id.to_owned()), locator);
            }
        }

        for (context, tool) in config.tools.iter().flatten() {
            if let Some(locator) = &tool.plugin {
                tools.insert(context.to_owned(), locator);
            }
        }

        for (id, backend) in config.backends.iter().flatten() {
            if let Some(locator) = &backend.plugin {
                backends.insert(ToolContext::new(id.to_owned()), locator);
            }
        }

        [(tools, PluginType::Tool), (backends, PluginType::Backend)]
            .into_iter()
            .flat_map(|(plugins, type_of)| {
                plugins
                    .into_iter()
                    .map(move |(context, locator)| UntrustedPluginRecord {
                        config: self.path.clone(),
                        context,
                        locator: locator.to_owned(),
                        type_of,
                    })
            })
            .collect()
    }

    /// Gather the version specifications defined in this config only. Since a
    /// lockfile is scoped to the config in which it was enabled, these are the
    /// only specifications that dictate which of its records are still in use.
    pub fn get_config_specs(&self) -> BTreeMap<&ToolContext, BTreeSet<&UnresolvedVersionSpec>> {
        let mut specs: BTreeMap<&ToolContext, BTreeSet<&UnresolvedVersionSpec>> =
            BTreeMap::default();

        if let Some(versions) = &self.config.versions {
            for (context, spec) in versions {
                specs.entry(context).or_default().insert(&spec.req);
            }
        }

        specs
    }

    /// Return true if a plugin for the provided tool was configured in
    /// this config, but was ignored because the config is not trusted.
    pub fn has_untrusted_plugin(&self, context: &ToolContext, ty: PluginType) -> bool {
        self.get_untrusted_plugin(context, ty).is_some()
    }
}

#[derive(Debug, Serialize)]
pub struct ProtoDirEntry {
    pub path: PathBuf,
    pub location: PinLocation,
    // Configs are ordered by precedence, so the environment
    // config (when enabled) comes before the base config
    pub configs: Vec<ProtoConfigFile>,
}

#[derive(Debug)]
pub struct ProtoFileManager {
    // Paths are sorted from current working directory,
    // up until the root or user directory, whichever is first.
    // The special `~/.proto/.prototools` config is always
    // loaded last, and is the last entry in the list.
    // For directories without a config, we still insert
    // an empty entry. This helps with traversal logic.
    pub entries: Vec<ProtoDirEntry>,

    /// The trust store that was applied to the configs, which includes the
    /// trust settings (`settings.trust`) of the user and global configs. Only
    /// set by [`ProtoEnvironment::load_file_manager`](crate::ProtoEnvironment::load_file_manager),
    /// so read it with [`ProtoEnvironment::load_trust_store`](crate::ProtoEnvironment::load_trust_store).
    pub(crate) trust: TrustStore,

    /// Whether the environment variables of the active config mode were set.
    pub(crate) env_vars_setup: OnceCell<()>,

    all_config: Arc<OnceCell<ProtoConfig>>,
    all_config_no_global_versions: Arc<OnceCell<ProtoConfig>>,
    global_config: Arc<OnceCell<ProtoConfig>>,
    local_config: Arc<OnceCell<ProtoConfig>>,

    // Lockfiles keyed by the path of the config
    // in which they were enabled
    locks: BTreeMap<PathBuf, Arc<RwLock<ProtoLock>>>,

    // Paths of lockfiles that their config doesn't enable, which only
    // explicit flows that write lockfiles remove. Most don't exist, which
    // isn't checked while loading, as every command and shim loads
    disabled_locks: Vec<PathBuf>,
}

impl ProtoFileManager {
    pub fn load(
        start_dir: impl AsRef<Path>,
        end_dir: Option<&Path>,
        env_mode: Option<&String>,
    ) -> Result<Self, ProtoConfigError> {
        Self::load_with_owner_check(start_dir, end_dir, env_mode, is_owned_by_current_user)
    }

    /// Like [`ProtoFileManager::load`], with the check of whether a file
    /// is owned by the current user (or root).
    fn load_with_owner_check(
        start_dir: impl AsRef<Path>,
        end_dir: Option<&Path>,
        env_mode: Option<&String>,
        is_owned: impl Fn(&Path) -> bool,
    ) -> Result<Self, ProtoConfigError> {
        let mut current_dir = Some(start_dir.as_ref());
        let mut entries = vec![];
        let mut locks = BTreeMap::default();
        let mut disabled_locks = vec![];

        while let Some(dir) = current_dir {
            let is_end = end_dir.is_some_and(|end| end == dir);
            let location = if is_end {
                PinLocation::User
            } else {
                PinLocation::Local
            };

            // Anyone can create files in a directory like `/tmp`, and they
            // would apply to every directory below it (or fail them, when
            // invalid), so ignore the files that another user created there
            let is_shared = is_shared_dir(dir);
            let is_ignored = |path: &Path| {
                let ignored = is_shared && !is_owned(path);

                if ignored {
                    debug!(
                        file = ?path,
                        "Ignoring file owned by another user, in a directory that anyone can write to",
                    );
                }

                ignored
            };

            // Config and lockfile paths, ordered by precedence
            let mut paths = vec![];

            if let Some(env) = env_mode {
                paths.push((
                    dir.join(format!("{PROTO_CONFIG_NAME}.{env}")),
                    dir.join(format!("{PROTO_LOCK_NAME}.{env}")),
                ));
            }

            paths.push((dir.join(PROTO_CONFIG_NAME), dir.join(PROTO_LOCK_NAME)));

            let mut configs = Vec::with_capacity(paths.len());
            let mut inherited_lockfile = None;

            // Load in reverse so that the base config comes first,
            // as environment configs inherit settings from it
            for (config_path, lock_path) in paths.into_iter().rev() {
                let config_ignored = is_ignored(&config_path);
                let lock_ignored = is_ignored(&lock_path);

                // Extract the sensitive settings before paths are resolved,
                // so that trust is based on what's written in the file. Read
                // within a lock, as a config read while it's being updated by
                // another process would be empty, losing its settings
                let config = if config_ignored {
                    None
                } else {
                    ProtoConfig::parse_if_exists(&config_path, true)?
                };
                let exists = config.is_some();
                let config = config.unwrap_or_default();
                let sensitive = get_sensitive_fields(&config)?;

                let mut file = ProtoConfigFile {
                    config: ProtoConfig::resolve_paths(config, &config_path)?,
                    exists,
                    path: config_path,
                    locked: false,
                    trust: TrustState::default(),
                    sensitive,
                    untrusted_config: None,
                    trust_settings_ignored: false,
                };

                // A lockfile is scoped to the config in which it was enabled,
                // and is never enabled for user or global configs. Since an
                // environment config layers on top of the base config in the
                // same directory, it inherits the setting when not set
                let lockfile = file
                    .config
                    .settings
                    .as_ref()
                    .and_then(|settings| settings.lockfile)
                    .or(inherited_lockfile);

                inherited_lockfile = lockfile;

                // An ignored lockfile is neither loaded nor removed. A disabled
                // lockfile isn't removed here either, as loading happens on every
                // command and shim (also in read-only checkouts), and a config
                // read while it's being written would appear to disable it
                if !lock_ignored
                    && location == PinLocation::Local
                    && file.exists
                    && lockfile.unwrap_or(false)
                {
                    locks.insert(
                        file.path.clone(),
                        Arc::new(RwLock::new(ProtoLock::load(&lock_path)?)),
                    );

                    file.locked = true;
                } else if !lock_ignored {
                    disabled_locks.push(lock_path);
                }

                configs.push(file);
            }

            // Restore precedence order
            configs.reverse();

            entries.push(ProtoDirEntry {
                path: dir.to_path_buf(),
                location,
                configs,
            });

            if is_end {
                break;
            }

            current_dir = dir.parent();
        }

        Ok(Self {
            entries,
            trust: TrustStore::default(),
            env_vars_setup: OnceCell::new(),
            all_config: Arc::new(OnceCell::new()),
            all_config_no_global_versions: Arc::new(OnceCell::new()),
            global_config: Arc::new(OnceCell::new()),
            local_config: Arc::new(OnceCell::new()),
            locks,
            disabled_locks,
        })
    }

    /// Return the config whose lockfile applies to the provided tool, if
    /// there is one. A lockfile is scoped to the config in which it was
    /// enabled: it only applies to tools with versions defined in that config,
    /// or ad-hoc installs within that config's directory scope, and never to
    /// tools defined in other (nested, sibling, global, or user) configs.
    pub fn get_locked_config(&self, context: &ToolContext) -> Option<&ProtoConfigFile> {
        // The closest config that defines a version for the tool
        // owns its lock records
        for file in self.entries.iter().flat_map(|dir| &dir.configs) {
            if file.exists
                && file
                    .config
                    .versions
                    .as_ref()
                    .is_some_and(|versions| versions.contains_key(context))
            {
                return file.locked.then_some(file);
            }
        }

        // When not defined in any config, treat the tool as an ad-hoc
        // install owned by the closest directory with a config. Since
        // ad-hoc installs are not environment specific, prefer the base
        // config over the environment config in that directory
        for entry in &self.entries {
            if entry.location == PinLocation::Local
                && let Some(file) = entry.configs.iter().rev().find(|file| file.exists)
            {
                return file.locked.then_some(file);
            }
        }

        None
    }

    /// Return the lockfile that was enabled by the config at the provided path.
    pub fn get_lock(
        &self,
        config_path: &Path,
    ) -> Result<Option<RwLockReadGuard<'_, ProtoLock>>, ProtoConfigError> {
        self.locks
            .get(config_path)
            .map(|lock| {
                lock.read()
                    .map_err(|_| ProtoConfigError::FailedLockfileLock)
            })
            .transpose()
    }

    /// Return the lockfile that was enabled by the config at the provided path,
    /// for mutation.
    pub fn get_lock_mut(
        &self,
        config_path: &Path,
    ) -> Result<Option<RwLockWriteGuard<'_, ProtoLock>>, ProtoConfigError> {
        self.locks
            .get(config_path)
            .map(|lock| {
                lock.write()
                    .map_err(|_| ProtoConfigError::FailedLockfileLock)
            })
            .transpose()
    }

    /// Remove the lockfiles that exist without their config enabling them,
    /// because the setting is off or missing, the config doesn't exist, or the
    /// config is the user's. Lockfiles of other users in directories that
    /// anyone can write to are kept. A lockfile that can't be removed (like in
    /// a read-only checkout) is skipped.
    ///
    /// This should only be triggered from explicit flows that write lockfiles,
    /// and never from loading. Returns the number of lockfiles removed.
    pub fn remove_disabled_lockfiles(&self) -> usize {
        let mut removed = 0;

        for path in &self.disabled_locks {
            if !path.exists() {
                continue;
            }

            match fs::remove_file(path) {
                Ok(_) => {
                    debug!(file = ?path, "Removed lockfile, as its config doesn't enable it");

                    removed += 1;
                }
                Err(error) => {
                    debug!(
                        file = ?path,
                        "Failed to remove lockfile that its config doesn't enable: {error}",
                    );
                }
            };
        }

        removed
    }

    pub fn get_config_files(&self) -> Vec<&ProtoConfigFile> {
        self.entries.iter().flat_map(|dir| &dir.configs).collect()
    }

    /// Return config files whose security-sensitive settings were ignored,
    /// because they have not been trusted.
    pub fn get_untrusted_config_files(&self) -> Vec<&ProtoConfigFile> {
        self.entries
            .iter()
            .flat_map(|dir| &dir.configs)
            .filter(|file| file.trust == TrustState::Untrusted)
            .collect()
    }

    pub fn get_global_config(&self) -> Result<&ProtoConfig, ProtoConfigError> {
        self.global_config.get_or_try_init(|| {
            debug!("Loading global config only");

            self.merge_configs(
                self.entries
                    .iter()
                    .filter(|dir| dir.location == PinLocation::Global),
                true,
            )
        })
    }

    pub fn get_local_config(&self, cwd: &Path) -> Result<&ProtoConfig, ProtoConfigError> {
        self.local_config.get_or_try_init(|| {
            debug!("Loading local config only");

            self.merge_configs(self.entries.iter().filter(|dir| dir.path == cwd), true)
        })
    }

    pub fn get_merged_config(&self) -> Result<&ProtoConfig, ProtoConfigError> {
        self.all_config.get_or_try_init(|| {
            debug!("Merging loaded configs with global");

            self.merge_configs(self.entries.iter(), true)
        })
    }

    /// Like [`ProtoFileManager::get_merged_config`], but without the versions
    /// pinned in the global config. Everything else in it is inherited.
    pub fn get_merged_config_without_global_versions(
        &self,
    ) -> Result<&ProtoConfig, ProtoConfigError> {
        self.all_config_no_global_versions.get_or_try_init(|| {
            debug!("Merging loaded configs without global versions");

            self.merge_configs(self.entries.iter(), false)
        })
    }

    /// Remove the pinned `proto` version from configs owned by the user (user
    /// and global configs), even when reached by traversal, for example when
    /// the working directory is within the proto store.
    pub(crate) fn remove_proto_pins(&mut self, is_owned_by_user: impl Fn(&Path) -> bool) {
        let context = ToolContext::new(Id::raw(PROTO_PLUGIN_KEY));

        self.entries.iter_mut().for_each(|dir| {
            dir.configs
                .iter_mut()
                .filter(|file| dir.location != PinLocation::Local || is_owned_by_user(&file.path))
                .for_each(|file| {
                    if let Some(versions) = &mut file.config.versions {
                        versions.remove(&context);
                    }

                    if let Some(unknown) = &mut file.config.unknown {
                        unknown.remove(PROTO_PLUGIN_KEY);
                    }
                });
        });
    }

    /// Remove the security-sensitive settings from local configs that have not
    /// been trusted. Configs owned by the user (user and global configs) are
    /// always trusted, even when reached by traversal, for example when the
    /// working directory is within the proto store.
    ///
    /// The trust settings (`settings.trust`) of the configs owned by the user
    /// are applied to the provided store first, and are removed from every
    /// other config, trusted or not, as a config would otherwise trust itself,
    /// or a trusted config would trust everything else. They apply regardless
    /// of the config mode, as they're a policy of the machine, and some modes
    /// don't use the user or global configs otherwise.
    pub(crate) fn apply_trust(
        &mut self,
        store: &TrustStore,
        home_dir: &Path,
        is_owned_by_user: impl Fn(&Path) -> bool,
    ) {
        let mut store = store.clone();

        // From the lowest to the highest precedence, like when merging
        for dir in self.entries.iter_mut().rev() {
            for file in dir.configs.iter_mut().rev() {
                let Some(settings) = &mut file.config.settings else {
                    continue;
                };

                if !settings.trust.as_ref().is_some_and(has_trust_settings) {
                    continue;
                }

                if dir.location != PinLocation::Local || is_owned_by_user(&file.path) {
                    if let Some(trust) = &settings.trust {
                        store.apply_settings(&file.path, trust, home_dir);
                    }
                } else {
                    debug!(
                        config = ?file.path,
                        "Ignoring trust settings, as they're only applied from the user and global configs",
                    );

                    settings.trust = None;
                    file.trust_settings_ignored = true;
                }
            }
        }

        self.trust = store;

        let store = &self.trust;
        let records = TrustRecordNames::default();

        for dir in &mut self.entries {
            if dir.location != PinLocation::Local {
                continue;
            }

            for file in &mut dir.configs {
                if !file.exists || file.sensitive.is_empty() || is_owned_by_user(&file.path) {
                    continue;
                }

                if store.get_trust_source_with(&file.path, &records).is_some() {
                    file.trust = TrustState::Trusted;

                    continue;
                }

                debug!(
                    config = ?file.path,
                    fields = ?file.sensitive,
                    "Config has not been trusted, ignoring its security-sensitive settings",
                );

                let (safe, untrusted) = split_config(std::mem::take(&mut file.config));

                file.config = safe;
                file.untrusted_config = Some(untrusted);
                file.trust = TrustState::Untrusted;
            }
        }
    }

    fn merge_configs<'a>(
        &self,
        entries: impl DoubleEndedIterator<Item = &'a ProtoDirEntry>,
        include_global_versions: bool,
    ) -> Result<ProtoConfig, ProtoConfigError> {
        let mut partial = PartialProtoConfig::default();
        let mut count = 0;
        let context = &();

        for dir in entries.rev() {
            // Check the location instead of the path, as the store can also be
            // the working directory, and is then a local entry whose versions apply
            let include_versions = include_global_versions || dir.location != PinLocation::Global;

            for file in dir.configs.iter().rev() {
                if file.exists {
                    let mut config = file.config.to_owned();

                    if !include_versions {
                        config.versions = None;
                        config.unknown = None;
                    }

                    config.rank_env_files(count);

                    partial.merge(context, config)?;
                    count += 1;
                }
            }
        }

        let mut config = ProtoConfig::from_merged_partial(partial)?;
        config.inherit_builtin_plugins();

        debug!("Merged {} configs", count);

        Ok(config)
    }
}

/// Return true if anyone can create files in the directory, like `/tmp`.
#[cfg(unix)]
fn is_shared_dir(dir: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    std::fs::metadata(dir).is_ok_and(|meta| meta.permissions().mode() & 0o002 != 0)
}

#[cfg(not(unix))]
fn is_shared_dir(_dir: &Path) -> bool {
    false
}

/// Return true if the file is owned by the current user or root, or doesn't
/// exist. A symlink is checked itself, as its owner is who created it.
#[cfg(unix)]
fn is_owned_by_current_user(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;

    // SAFETY: Always succeeds, and has no side effects
    let uid = unsafe { libc::geteuid() };

    std::fs::symlink_metadata(path).map_or(true, |meta| meta.uid() == uid || meta.uid() == 0)
}

#[cfg(not(unix))]
fn is_owned_by_current_user(_path: &Path) -> bool {
    true
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use starbase_sandbox::{Sandbox, create_empty_sandbox};
    use std::os::unix::fs::PermissionsExt;

    // Files in `dir`, which is below the sandbox root, where the walk ends
    fn create_sandbox(mode: u32, files: &[(&str, &str)]) -> Sandbox {
        let sandbox = create_empty_sandbox();

        for (name, content) in files {
            sandbox.create_file(format!("dir/{name}"), content);
        }

        sandbox.create_file("dir/inner/file", "");

        std::fs::set_permissions(
            sandbox.path().join("dir"),
            std::fs::Permissions::from_mode(mode),
        )
        .unwrap();

        sandbox
    }

    fn load(sandbox: &Sandbox, is_owned: bool) -> Result<ProtoFileManager, ProtoConfigError> {
        ProtoFileManager::load_with_owner_check(
            sandbox.path().join("dir/inner"),
            Some(sandbox.path()),
            None,
            |_| is_owned,
        )
    }

    fn get_config<'a>(manager: &'a ProtoFileManager, sandbox: &Sandbox) -> &'a ProtoConfigFile {
        manager
            .entries
            .iter()
            .find(|entry| entry.path == sandbox.path().join("dir"))
            .and_then(|entry| entry.configs.first())
            .unwrap()
    }

    #[test]
    fn ignores_configs_of_other_users_in_shared_dirs() {
        let sandbox = create_sandbox(0o777, &[(".prototools", "invalid = [")]);

        let manager = load(&sandbox, false).unwrap();

        assert!(!get_config(&manager, &sandbox).exists);
    }

    #[test]
    fn uses_configs_of_other_users_in_other_dirs() {
        let sandbox = create_sandbox(0o755, &[(".prototools", "node = \"20\"")]);

        let manager = load(&sandbox, false).unwrap();

        assert!(get_config(&manager, &sandbox).exists);
    }

    #[test]
    fn uses_own_configs_in_shared_dirs() {
        let sandbox = create_sandbox(0o777, &[(".prototools", "invalid = [")]);

        assert!(load(&sandbox, true).is_err());
    }

    // Like running as another user, in a directory of which a parent denies access
    #[test]
    fn ignores_configs_in_inaccessible_dirs() {
        let sandbox = create_sandbox(0o000, &[]);

        let result =
            ProtoFileManager::load(sandbox.path().join("dir/inner"), Some(sandbox.path()), None);

        std::fs::set_permissions(
            sandbox.path().join("dir"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();

        assert!(!get_config(&result.unwrap(), &sandbox).exists);
    }

    #[test]
    fn errors_for_configs_that_cant_be_read() {
        let sandbox = create_sandbox(0o755, &[]);
        sandbox.create_file("dir/.prototools/file", "");

        assert!(load(&sandbox, true).is_err());
    }

    #[test]
    fn keeps_lockfiles_of_other_users_in_shared_dirs() {
        let sandbox = create_sandbox(0o777, &[(".protolock", "")]);

        load(&sandbox, false).unwrap().remove_disabled_lockfiles();

        assert!(sandbox.path().join("dir/.protolock").exists());

        // While an own stale lockfile is removed (but only when requested)
        let manager = load(&sandbox, true).unwrap();

        assert!(sandbox.path().join("dir/.protolock").exists());

        manager.remove_disabled_lockfiles();

        assert!(!sandbox.path().join("dir/.protolock").exists());
    }

    #[test]
    fn ignores_lockfiles_of_other_users_for_own_configs() {
        let sandbox = create_sandbox(
            0o777,
            &[
                (".prototools", "[settings]\nlockfile = true"),
                (".protolock", ""),
            ],
        );

        let manager = ProtoFileManager::load_with_owner_check(
            sandbox.path().join("dir/inner"),
            Some(sandbox.path()),
            None,
            |path| !path.ends_with(".protolock"),
        )
        .unwrap();

        assert!(!get_config(&manager, &sandbox).locked);

        manager.remove_disabled_lockfiles();

        assert!(sandbox.path().join("dir/.protolock").exists());
    }

    #[test]
    fn detects_shared_dirs() {
        let sandbox = create_sandbox(0o777, &[]);

        assert!(is_shared_dir(&sandbox.path().join("dir")));
        assert!(!is_shared_dir(&sandbox.path().join("dir/inner")));
    }

    #[test]
    fn owns_created_and_missing_files() {
        let sandbox = create_sandbox(0o755, &[(".prototools", "")]);

        assert!(is_owned_by_current_user(
            &sandbox.path().join("dir/.prototools")
        ));
        assert!(is_owned_by_current_user(
            &sandbox.path().join("dir/missing")
        ));
    }
}

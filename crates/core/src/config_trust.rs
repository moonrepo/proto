use crate::config::{
    BuiltinPlugins, PROTO_PLUGIN_KEY, PartialProtoConfig, PartialProtoSettingsConfig,
    PartialProtoToolConfig, PartialProtoTrustConfig, ProtoConfig, ProtoPluginsConfig,
};
use crate::config_error::ProtoConfigError;
use crate::tool_context::ToolContext;
use once_cell::unsync::OnceCell;
use rustc_hash::{FxHashMap, FxHashSet};
use schematic::derive_enum;
use serde::{Deserialize, Serialize};
use starbase_utils::json::{self, JsonError, JsonValue};
use starbase_utils::{fs, hash};
use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tracing::{debug, trace, warn};

derive_enum!(
    /// The trust state of a config file.
    ///
    /// A config that is not owned by the user, like one in a cloned repository,
    /// can execute code on the host through its security-sensitive settings:
    /// environment variables and shell aliases that are applied to the shell,
    /// plugins that are loaded and executed, and settings that change where
    /// plugins and tools are downloaded from. These settings are only applied
    /// once the directory of the config has been trusted.
    #[derive(Copy, Default)]
    pub enum TrustState {
        /// The config is owned by the user (user or global config),
        /// or does not contain security-sensitive settings.
        #[default]
        NotRequired,

        /// The security-sensitive settings are applied.
        Trusted,

        /// The security-sensitive settings have been ignored.
        Untrusted,
    }
);

/// Return the security-sensitive settings configured in the provided config,
/// with unconfigured settings removed, for display purposes. Returns `None`
/// if the config has none, in which case it does not need to be trusted.
pub fn get_sensitive_config(
    config: &PartialProtoConfig,
) -> Result<Option<JsonValue>, ProtoConfigError> {
    let (_, sensitive) = split_config(config.to_owned());

    let value = json::serde_json::to_value(&sensitive).map_err(|error| {
        Box::new(JsonError::Format {
            error: Box::new(error),
        })
    })?;

    Ok(prune_json(value))
}

/// Return the paths of the security-sensitive settings configured in the
/// provided config, like `env` or `plugins.tools`, for display purposes.
/// Returns an empty list if the config has none.
pub fn get_sensitive_fields(config: &PartialProtoConfig) -> Result<Vec<String>, ProtoConfigError> {
    Ok(get_sensitive_config(config)?
        .map(|value| collect_fields(&value))
        .unwrap_or_default())
}

/// Split a config into the settings that are safe to apply from any config,
/// and the settings that are security-sensitive and require trust.
///
/// This is an allowlist, so that settings added in the future are
/// treated as sensitive until deemed otherwise.
pub fn split_config(mut config: PartialProtoConfig) -> (PartialProtoConfig, PartialProtoConfig) {
    let mut safe = PartialProtoConfig::default();

    // Version pins are safe when they resolve to a built-in plugin
    if let Some(versions) = config.versions.take() {
        let (safe_versions, sensitive_versions): (BTreeMap<_, _>, BTreeMap<_, _>) = versions
            .into_iter()
            .partition(|(context, _)| is_safe_pin(context));

        safe.versions = Some(safe_versions);
        config.versions = Some(sensitive_versions);
    }

    // Versions also show up in the unknown fields, because of flattening
    if let Some(unknown) = config.unknown.take() {
        let (safe_unknown, sensitive_unknown): (FxHashMap<_, _>, FxHashMap<_, _>) =
            unknown.into_iter().partition(|(key, _)| {
                ToolContext::parse(key).is_ok_and(|context| is_safe_pin(&context))
            });

        safe.unknown = Some(safe_unknown);
        config.unknown = Some(sensitive_unknown);
    }

    // Version aliases are safe, while the tool's environment
    // variables, plugin, and plugin configuration are not
    if let Some(tools) = &mut config.tools {
        for (context, tool) in tools.iter_mut() {
            if let Some(aliases) = tool.aliases.take() {
                safe.tools.get_or_insert_default().insert(
                    context.to_owned(),
                    PartialProtoToolConfig {
                        aliases: Some(aliases),
                        ..Default::default()
                    },
                );
            }
        }
    }

    if let Some(settings) = &mut config.settings {
        // Trust settings are neither safe nor sensitive. They're only applied
        // from the configs owned by the user, which never require trust, and
        // are ignored in every other config, even a trusted one, as a config
        // would otherwise trust itself (or everything else)
        settings.trust.take();

        safe.settings = Some(PartialProtoSettingsConfig {
            detect_strategy: settings.detect_strategy.take(),
            lockfile: settings.lockfile.take(),
            pin_latest: settings.pin_latest.take(),
            telemetry: settings.telemetry.take(),
            ..Default::default()
        });
    }

    (safe, config)
}

/// Return true if a version pin for the provided tool can be applied without
/// trust. Loading a tool downloads and executes its plugin, and resolving a
/// version may execute more (for example, the scripts of an asdf plugin), all
/// of which happens during activation. That is only safe for the tools
/// that ship with proto:
///
/// - `proto` itself is excluded, as it determines which proto binary is
///   executed, and a version released before trust existed would not enforce it.
/// - Tools using a backend are excluded, even a built-in one, as the config
///   chooses the package: the `npm` and `cargo` backends install it (running
///   its install scripts or build script), and the `asdf` backend clones and
///   runs third-party scripts.
/// - Tools without a built-in plugin are excluded, as the plugin is loaded
///   from a community registry.
pub fn is_safe_pin(context: &ToolContext) -> bool {
    static BUILTINS: OnceLock<ProtoPluginsConfig> = OnceLock::new();

    let builtins = BUILTINS.get_or_init(|| {
        let mut config = ProtoConfig::default();
        config.settings.builtin_tools = BuiltinPlugins::Enabled(true);
        config.inherit_builtin_plugins();
        config.plugins
    });

    if context.id == PROTO_PLUGIN_KEY || context.backend.is_some() {
        return false;
    }

    builtins.tools.contains_key(&context.id)
}

/// Remove nulls and empty objects (settings that were not configured)
/// from a JSON value. Returns `None` if nothing remains.
fn prune_json(value: JsonValue) -> Option<JsonValue> {
    match value {
        JsonValue::Null => None,
        JsonValue::Object(map) => {
            let map = map
                .into_iter()
                .filter_map(|(key, value)| prune_json(value).map(|value| (key, value)))
                .collect::<json::JsonMap<_, _>>();

            (!map.is_empty()).then_some(JsonValue::Object(map))
        }
        other => Some(other),
    }
}

/// Collect the paths of the configured settings, 2 levels deep for tables.
fn collect_fields(value: &JsonValue) -> Vec<String> {
    let mut fields = vec![];

    if let JsonValue::Object(map) = value {
        for (key, value) in map {
            match value {
                JsonValue::Object(inner) if key != "env" => {
                    for inner_key in inner.keys() {
                        fields.push(format!("{key}.{inner_key}"));
                    }
                }
                _ => {
                    fields.push(key.to_owned());
                }
            }
        }
    }

    fields.sort();
    fields
}

/// Why a config file is trusted.
#[derive(Clone, Debug, PartialEq)]
pub enum TrustSource {
    /// All configs are trusted, as we're running in CI.
    Ci,

    /// All configs are trusted, as the `settings.trust.dangerously-allow-all`
    /// setting is enabled in the user or global config at `config`.
    AllowAllSetting { config: PathBuf },

    /// Within a directory listed in `PROTO_TRUSTED_PATHS`.
    TrustedPath(PathBuf),

    /// Within the directory `path`, which is listed in the `settings.trust.paths`
    /// setting of the user or global config at `config`.
    PathSetting { path: PathBuf, config: PathBuf },

    /// The config file itself, or a directory it's within,
    /// was trusted with `proto trust`.
    Record(PathBuf),
}

/// Return true if a trust setting (`settings.trust`) has been
/// configured, and not only an empty table.
pub(crate) fn has_trust_settings(settings: &PartialProtoTrustConfig) -> bool {
    settings.dangerously_allow_all.is_some() || settings.paths.is_some()
}

/// Expand a leading `~` to the home directory.
fn expand_home_dir(path: &Path, home_dir: &Path) -> PathBuf {
    match path.strip_prefix("~") {
        Ok(rest) if rest.as_os_str().is_empty() => home_dir.to_path_buf(),
        Ok(rest) => home_dir.join(rest),
        Err(_) => path.to_path_buf(),
    }
}

/// Return true if running in CI, when `CI` is set (and not to `false`). Unlike
/// `ci_env::is_ci`, the variables of CI providers (like `VERCEL` or `BUILD_ID`)
/// aren't used, as they're ordinary variables that a shell profile may set,
/// or a trusted config may apply to the shell through activation, which would
/// then trust every config. For the same reason, `CI` is ignored when a previous
/// activation applied it (see `ACTIVATED_ENV_KEY` in the CLI).
fn is_ci(get_var: impl Fn(&str) -> Option<String>) -> bool {
    let activated = get_var("_PROTO_ACTIVATED_ENV").unwrap_or_default();

    !activated.split(',').any(|key| key == "CI")
        && get_var("CI").is_some_and(|value| !value.is_empty() && value != "false")
}

/// Parse the paths of `PROTO_TRUSTED_PATHS`. Relative paths are ignored with a
/// warning, as they would be resolved against the current directory, so an
/// entry like `.` would trust every directory that a command runs in.
fn parse_trusted_paths(value: &OsStr) -> Vec<PathBuf> {
    let mut paths = vec![];

    for path in env::split_paths(value) {
        if path.as_os_str().is_empty() {
            continue;
        }

        if path.is_relative() {
            warn!(
                "Ignoring {} in PROTO_TRUSTED_PATHS, as it's a relative path, which would trust a different directory depending on the current directory. Use an absolute path instead.",
                path.display()
            );

            continue;
        }

        paths.push(normalize_path(&path));
    }

    paths
}

/// A record that a config file, or the configs within a directory,
/// have been trusted by the user.
#[derive(Deserialize, Serialize)]
struct TrustRecord {
    path: PathBuf,
}

/// The file names of all trust records, which are only listed once. A config may be trusted by
/// a record for any of its parent directories, so this avoids checking the disk for each one.
/// Trust can be changed at any time, so only use this for checks that are made at once.
#[derive(Default)]
pub(crate) struct TrustRecordNames {
    // `None` when the directory can't be listed
    names: OnceCell<Option<FxHashSet<OsString>>>,
}

impl TrustRecordNames {
    /// Return false if the record doesn't exist. When it's unknown,
    /// returns true, so that the record is read instead.
    fn may_contain(&self, record_path: &Path) -> bool {
        let (Some(dir), Some(name)) = (record_path.parent(), record_path.file_name()) else {
            return true;
        };

        self.names
            .get_or_init(|| {
                match std::fs::read_dir(dir).and_then(|entries| {
                    entries
                        .map(|entry| entry.map(|entry| entry.file_name()))
                        .collect::<io::Result<_>>()
                }) {
                    Ok(names) => Some(names),
                    // Nothing has been trusted yet
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        Some(FxHashSet::default())
                    }
                    Err(_) => None,
                }
            })
            .as_ref()
            .is_none_or(|names| names.contains(name))
    }
}

/// Determines which config files are trusted. A config is trusted when the
/// user has trusted the file itself or a directory it's within (with
/// `proto trust`), when it's within a directory listed in
/// `PROTO_TRUSTED_PATHS` or the `settings.trust.paths` setting, when the
/// `settings.trust.dangerously-allow-all` setting is enabled, or when
/// running in CI.
///
/// The settings are only known once the configs have been loaded, so use
/// [`ProtoEnvironment::load_trust_store`](crate::ProtoEnvironment::load_trust_store)
/// to check whether a config is trusted.
#[derive(Clone, Debug, Default)]
pub struct TrustStore {
    /// Directory of trust records: `~/.proto/trust`.
    pub dir: PathBuf,

    /// Trust all config files, regardless of their settings.
    pub trust_all: bool,

    /// Trust all config files within these directories.
    pub trusted_paths: Vec<PathBuf>,

    /// Trust all config files, as the `settings.trust.dangerously-allow-all`
    /// setting is enabled in the user or global config at this path.
    pub allow_all_config: Option<PathBuf>,

    /// Trust all config files within these directories, which are listed in
    /// the `settings.trust.paths` setting. Each directory is paired with the
    /// user or global config that listed it.
    pub config_paths: Vec<(PathBuf, PathBuf)>,
}

impl TrustStore {
    pub fn new(dir: PathBuf) -> Self {
        // Variables applied to the shell by a previous activation must not
        // influence trust, otherwise a trusted config could trust the next
        // directory that's entered. See `ACTIVATED_ENV_KEY` in the CLI.
        let activated = env::var("_PROTO_ACTIVATED_ENV").unwrap_or_default();
        let from_shell = |key: &str| !activated.split(',').any(|activated| activated == key);

        let mut trusted_paths = vec![];

        if from_shell("PROTO_TRUSTED_PATHS")
            && let Some(value) = env::var_os("PROTO_TRUSTED_PATHS")
        {
            trusted_paths.extend(parse_trusted_paths(&value));
        }

        Self {
            dir,
            // In CI, the checked out repository is the code being
            // built, and there's no user around to trust it
            trust_all: is_ci(|key| env::var(key).ok()),
            trusted_paths,
            allow_all_config: None,
            config_paths: vec![],
        }
    }

    /// Trust all config files within the provided directory.
    pub fn add_trusted_path(&mut self, dir: &Path) {
        self.trusted_paths.push(normalize_path(dir));
    }

    /// Apply the trust settings (`settings.trust`) of the config at the
    /// provided path, which must be owned by the user (the user or global
    /// config), as the settings of any other config would trust itself.
    ///
    /// Apply configs from the lowest to the highest precedence, as
    /// `dangerously-allow-all` overrides the configs before it, while `paths`
    /// accumulate. Relative paths are ignored with a warning, and a leading
    /// `~` is expanded to the home directory.
    pub fn apply_settings(
        &mut self,
        config_path: &Path,
        settings: &PartialProtoTrustConfig,
        home_dir: &Path,
    ) {
        if let Some(allow_all) = settings.dangerously_allow_all {
            self.allow_all_config = allow_all.then(|| config_path.to_path_buf());
        }

        for path in settings.paths.iter().flatten() {
            if path.as_os_str().is_empty() {
                continue;
            }

            let path = expand_home_dir(path, home_dir);

            if path.is_relative() {
                warn!(
                    "Ignoring {} in the settings.trust.paths setting of {}, as it's a relative path. Use an absolute path, or one that starts with ~ for the home directory, instead.",
                    path.display(),
                    config_path.display(),
                );

                continue;
            }

            let path = normalize_path(&path);

            if !self.config_paths.iter().any(|(dir, _)| dir == &path) {
                self.config_paths.push((path, config_path.to_path_buf()));
            }
        }
    }

    /// Return why the provided config file is trusted, or `None` if it's not.
    pub fn get_trust_source(&self, config_path: &Path) -> Option<TrustSource> {
        self.get_trust_source_with(config_path, &TrustRecordNames::default())
    }

    /// Like [`TrustStore::get_trust_source`], but for checking
    /// multiple config files at once, with the same list of records.
    pub(crate) fn get_trust_source_with(
        &self,
        config_path: &Path,
        records: &TrustRecordNames,
    ) -> Option<TrustSource> {
        if self.trust_all {
            trace!(config = ?config_path, "Trusting config as all configs are trusted (CI)");

            return Some(TrustSource::Ci);
        }

        if let Some(config) = &self.allow_all_config {
            trace!(
                config = ?config_path,
                "Trusting config as all configs are trusted (settings.trust.dangerously-allow-all)",
            );

            return Some(TrustSource::AllowAllSetting {
                config: config.to_owned(),
            });
        }

        let config_path = normalize_path(config_path);

        if let Some(dir) = self
            .trusted_paths
            .iter()
            .find(|dir| config_path.starts_with(dir))
        {
            trace!(config = ?config_path, "Trusting config as it's within a trusted path");

            return Some(TrustSource::TrustedPath(dir.to_owned()));
        }

        if let Some((dir, config)) = self
            .config_paths
            .iter()
            .find(|(dir, _)| config_path.starts_with(dir))
        {
            trace!(
                config = ?config_path,
                "Trusting config as it's within a trusted path (settings.trust.paths)",
            );

            return Some(TrustSource::PathSetting {
                path: dir.to_owned(),
                config: config.to_owned(),
            });
        }

        // The file itself may be trusted
        if self.has_record(&config_path, records) {
            trace!(config = ?config_path, "Trusting config as the file is trusted");

            return Some(TrustSource::Record(config_path));
        }

        // Otherwise trust applies to a directory and everything within it
        let mut current = config_path.parent();

        while let Some(dir) = current {
            if self.has_record(dir, records) {
                trace!(config = ?config_path, dir = ?dir, "Trusting config as its directory is trusted");

                return Some(TrustSource::Record(dir.to_owned()));
            }

            current = dir.parent();
        }

        None
    }

    /// Return true if the provided config file is trusted.
    pub fn is_trusted(&self, config_path: &Path) -> bool {
        self.get_trust_source(config_path).is_some()
    }

    /// Trust the provided config file, or the config files within the provided
    /// directory and its sub-directories. Returns the normalized path.
    pub fn trust(&self, path: &Path) -> Result<PathBuf, ProtoConfigError> {
        let path = normalize_path(path);
        let record_path = self.get_record_path(&path);

        debug!(path = ?path, "Trusting path");

        fs::write_file_atomic(
            &record_path,
            json::format(&TrustRecord { path: path.clone() }, true)?,
        )?;

        Ok(path)
    }

    /// Remove trust for the provided config file or directory. Returns true
    /// if it was previously trusted.
    pub fn untrust(&self, path: &Path) -> Result<bool, ProtoConfigError> {
        let path = normalize_path(path);
        let record_path = self.get_record_path(&path);

        if !record_path.exists() {
            return Ok(false);
        }

        debug!(path = ?path, "Untrusting path");

        fs::remove_file(record_path)?;

        Ok(true)
    }

    /// Remove records for paths that no longer exist, and records that can't be
    /// read. Otherwise a repository cloned later at a previously trusted path
    /// would inherit its trust. Returns the paths that are no longer trusted.
    pub fn prune(&self) -> Result<Vec<PathBuf>, ProtoConfigError> {
        let mut pruned = vec![];

        if !self.dir.is_dir() {
            return Ok(pruned);
        }

        for entry in fs::read_dir(&self.dir)? {
            let record_path = entry.path();

            if record_path.extension().is_none_or(|ext| ext != "json") {
                continue;
            }

            let path = match json::read_file::<TrustRecord>(&record_path) {
                Ok(record) if record.path.exists() => continue,
                Ok(record) => record.path,
                Err(_) => record_path.clone(),
            };

            debug!(path = ?path, record = ?record_path, "Pruning trust record");

            fs::remove_file(&record_path)?;
            pruned.push(path);
        }

        pruned.sort();

        Ok(pruned)
    }

    fn has_record(&self, path: &Path, records: &TrustRecordNames) -> bool {
        let record_path = self.get_record_path(path);

        if !records.may_contain(&record_path) || !record_path.exists() {
            return false;
        }

        // Treat unreadable records as untrusted
        match json::read_file::<TrustRecord>(&record_path) {
            Ok(record) => record.path == path,
            Err(error) => {
                debug!(
                    record = ?record_path,
                    error = ?error,
                    "Failed to read trust record, treating path as untrusted"
                );

                false
            }
        }
    }

    // One file per trusted path, so that trusting multiple paths concurrently
    // never has to read, modify, and write a shared file
    fn get_record_path(&self, path: &Path) -> PathBuf {
        self.dir.join(format!("{}.json", hash_path(path)))
    }
}

/// Hash a path, for use as an identifier.
pub fn hash_path(path: &Path) -> String {
    hash::sha256::from_bytes(path.as_os_str().as_encoded_bytes())
}

/// Resolve symlinks and relative components so that a path is trusted
/// regardless of the path used to reach it.
///
/// A config file is never resolved itself, only its directory. Otherwise a
/// repository could symlink its config to a trusted one and inherit its trust,
/// while relative paths within the config (plugins, `.env` files) would still
/// resolve against the repository. A config may also not exist yet.
pub fn normalize_path(path: &Path) -> PathBuf {
    if !ProtoConfig::is_config_file(path)
        && let Ok(path) = std::fs::canonicalize(path)
    {
        return path;
    }

    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(parent) = std::fs::canonicalize(parent)
    {
        return parent.join(name);
    }

    path.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::id::Id;
    use starbase_sandbox::create_empty_sandbox;

    fn parse(content: &str) -> PartialProtoConfig {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".prototools", content);

        ProtoConfig::parse(&sandbox.path().join(".prototools"), false).unwrap()
    }

    fn sensitive(content: &str) -> Vec<String> {
        get_sensitive_fields(&parse(content)).unwrap()
    }

    mod sensitive {
        use super::*;

        #[test]
        fn none_for_empty_config() {
            assert!(sensitive("").is_empty());
        }

        #[test]
        fn none_for_safe_settings() {
            assert!(
                sensitive(
                    r#"
node = "20"
npm = "10.0.0"

[tools.node.aliases]
work = "18"

[settings]
detect-strategy = "prefer-prototools"
lockfile = true
pin-latest = "local"
telemetry = false
"#
                )
                .is_empty()
            );
        }

        #[test]
        fn none_for_empty_tables() {
            assert!(sensitive("[env]\n[settings]\n[shell]\n[tools.node]\n").is_empty());
        }

        #[test]
        fn includes_env_vars() {
            assert_eq!(sensitive("[env]\nBASH_ENV = \"script.sh\"\n"), ["env"]);
        }

        #[test]
        fn includes_env_files() {
            assert_eq!(sensitive("[env]\nfile = \".env\"\n"), ["env"]);
        }

        #[test]
        fn includes_shell_aliases() {
            assert_eq!(
                sensitive("[shell.aliases]\nls = \"echo\"\n"),
                ["shell.aliases"]
            );
        }

        #[test]
        fn includes_plugins() {
            assert_eq!(
                sensitive(
                    r#"
[plugins.tools]
foo = "file://./foo.wasm"

[tools.bar]
plugin = "https://example.com/bar.wasm"
"#,
                ),
                ["plugins.tools", "tools.bar"]
            );
        }

        #[test]
        fn includes_tool_and_backend_config() {
            assert_eq!(
                sensitive(
                    r#"
[tools.node]
dist-url = "https://example.com"

[tools.node.env]
KEY = "value"

[backends.asdf]
repository = "https://example.com"
"#,
                ),
                ["backends.asdf", "tools.node"]
            );
        }

        #[test]
        fn includes_unsafe_settings() {
            assert_eq!(
                sensitive(
                    r#"
[settings]
auto-install = true
lockfile = true

[settings.url-rewrites]
"github.com" = "example.com"
"#,
                ),
                ["settings.auto-install", "settings.url-rewrites"]
            );
        }

        #[test]
        fn includes_proto_pin() {
            assert_eq!(sensitive("node = \"20\"\nproto = \"0.40.0\"\n"), ["proto"]);
        }

        // Never applied from a config that requires trust,
        // so there's nothing to trust
        #[test]
        fn none_for_trust_settings() {
            assert!(
                sensitive(
                    r#"
[settings.trust]
dangerously-allow-all = true
paths = ["/work"]
"#
                )
                .is_empty()
            );
        }

        #[test]
        fn includes_pins_that_load_third_party_plugins() {
            assert_eq!(
                sensitive(
                    r#"
node = "20"
"npm:typescript" = "5"
"cargo:ripgrep" = "14"
"asdf:foo" = "1"
sometool = "latest"
"#
                ),
                ["asdf:foo", "cargo:ripgrep", "npm:typescript", "sometool"]
            );
        }
    }

    mod split {
        use super::*;

        #[test]
        fn keeps_safe_settings() {
            let (safe, _) = split_config(parse(
                r#"
node = "20"
proto = "0.40.0"

[env]
KEY = "value"

[tools.node]
dist-url = "https://example.com"
requires = ["asdf:foo"]

[tools.node.aliases]
work = "18"

[settings]
auto-install = true
lockfile = true
"#,
            ));

            let versions = safe.versions.unwrap();

            assert!(versions.contains_key(&ToolContext::new(Id::raw("node"))));
            assert!(!versions.contains_key(&ToolContext::new(Id::raw("proto"))));
            assert!(safe.env.is_none());
            assert!(safe.plugins.is_none());
            assert!(safe.shell.is_none());
            assert!(safe.backends.is_none());

            let tool = safe
                .tools
                .unwrap()
                .remove(&ToolContext::new(Id::raw("node")))
                .unwrap();

            assert!(tool.aliases.is_some());
            assert!(tool.config.is_none());
            assert!(tool.requires.is_none());

            let settings = safe.settings.unwrap();

            assert_eq!(settings.lockfile, Some(true));
            assert_eq!(settings.auto_install, None);
        }

        #[test]
        fn drops_trust_settings() {
            let (safe, sensitive) = split_config(parse(
                r#"
[settings]
auto-install = true
lockfile = true

[settings.trust]
dangerously-allow-all = true
paths = ["/work"]
"#,
            ));

            let safe = safe.settings.unwrap();
            let sensitive = sensitive.settings.unwrap();

            assert_eq!(safe.lockfile, Some(true));
            assert_eq!(sensitive.auto_install, Some(true));
            assert!(safe.trust.is_none());
            assert!(sensitive.trust.is_none());
        }

        #[test]
        fn moves_backend_pins_to_sensitive() {
            let (safe, sensitive) = split_config(parse(
                r#"
node = "20"
"npm:typescript" = "5"
"cargo:ripgrep" = "14"
"asdf:foo" = "1"
"#,
            ));

            let safe_versions = safe.versions.unwrap();
            let sensitive_versions = sensitive.versions.unwrap();

            assert!(safe_versions.contains_key(&ToolContext::new(Id::raw("node"))));

            for pin in ["npm:typescript", "cargo:ripgrep", "asdf:foo"] {
                let context = ToolContext::parse(pin).unwrap();

                assert!(!safe_versions.contains_key(&context), "{pin}");
                assert!(sensitive_versions.contains_key(&context), "{pin}");
            }
        }
    }

    mod ci {
        use super::*;

        fn detect(vars: &[(&str, &str)]) -> bool {
            is_ci(|key| {
                vars.iter()
                    .find(|(name, _)| *name == key)
                    .map(|(_, value)| value.to_string())
            })
        }

        #[test]
        fn detected_from_ci() {
            assert!(detect(&[("CI", "true")]));
            assert!(detect(&[("CI", "1")]));
            assert!(detect(&[("CI", "true"), ("_PROTO_ACTIVATED_ENV", "KEY")]));
        }

        #[test]
        fn not_detected_without_ci() {
            assert!(!detect(&[]));
            assert!(!detect(&[("CI", "")]));
            assert!(!detect(&[("CI", "false")]));
        }

        #[test]
        fn not_detected_from_provider_variables() {
            for key in ["VERCEL", "BUILD_ID", "GITHUB_ACTIONS", "JENKINS_URL"] {
                assert!(!detect(&[(key, "1")]), "{key}");
            }
        }

        // A trusted config would otherwise trust every config
        #[test]
        fn not_detected_when_applied_by_activation() {
            assert!(!detect(&[
                ("CI", "true"),
                ("_PROTO_ACTIVATED_ENV", "KEY,CI")
            ]));
        }
    }

    mod trusted_paths {
        use super::*;
        use std::ffi::OsString;

        #[test]
        fn keeps_absolute_paths() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/.prototools", "");
            sandbox.create_file("b/.prototools", "");

            let value =
                env::join_paths([sandbox.path().join("a"), sandbox.path().join("b")]).unwrap();

            assert_eq!(
                parse_trusted_paths(&value),
                vec![
                    normalize_path(&sandbox.path().join("a")),
                    normalize_path(&sandbox.path().join("b"))
                ]
            );
        }

        #[test]
        fn ignores_relative_and_empty_paths() {
            let sandbox = create_empty_sandbox();
            let absolute = sandbox.path().to_path_buf();

            let value = env::join_paths([
                PathBuf::from("."),
                PathBuf::from(".."),
                PathBuf::from("repo"),
                PathBuf::from("~/work"),
                PathBuf::new(),
                absolute.clone(),
            ])
            .unwrap();

            assert_eq!(parse_trusted_paths(&value), vec![normalize_path(&absolute)]);
            assert!(parse_trusted_paths(&OsString::new()).is_empty());
        }
    }

    mod store {
        use super::*;

        fn create_store(sandbox: &Path) -> TrustStore {
            TrustStore {
                dir: sandbox.join("trust"),
                ..Default::default()
            }
        }

        #[test]
        fn not_trusted_by_default() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let store = create_store(sandbox.path());

            assert_eq!(
                store.get_trust_source(&sandbox.path().join(".prototools")),
                None
            );
        }

        #[test]
        fn trusts_directory() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/.prototools", "");
            sandbox.create_file("b/.prototools", "");

            let store = create_store(sandbox.path());
            let dir = store.trust(&sandbox.path().join("a")).unwrap();

            assert_eq!(
                store.get_trust_source(&sandbox.path().join("a/.prototools")),
                Some(TrustSource::Record(dir))
            );
            assert!(!store.is_trusted(&sandbox.path().join("b/.prototools")));
        }

        #[test]
        fn trusts_nested_directories() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/b/c/.prototools", "");

            let store = create_store(sandbox.path());
            store.trust(&sandbox.path().join("a")).unwrap();

            assert!(store.is_trusted(&sandbox.path().join("a/b/c/.prototools")));
            assert!(store.is_trusted(&sandbox.path().join("a/b/.prototools.prod")));
            assert!(!store.is_trusted(&sandbox.path().join(".prototools")));
        }

        #[test]
        fn trusts_file() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");
            sandbox.create_file(".prototools.prod", "");
            sandbox.create_file("child/.prototools", "");

            let store = create_store(sandbox.path());
            let file = store.trust(&sandbox.path().join(".prototools")).unwrap();

            assert_eq!(
                store.get_trust_source(&sandbox.path().join(".prototools")),
                Some(TrustSource::Record(file))
            );

            // Only that file
            assert!(!store.is_trusted(&sandbox.path().join(".prototools.prod")));
            assert!(!store.is_trusted(&sandbox.path().join("child/.prototools")));
        }

        #[test]
        fn file_and_directory_trust_are_independent() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let store = create_store(sandbox.path());
            let file = sandbox.path().join(".prototools");

            store.trust(sandbox.path()).unwrap();
            store.trust(&file).unwrap();

            assert!(store.untrust(&file).unwrap());
            assert!(matches!(
                store.get_trust_source(&file),
                Some(TrustSource::Record(dir)) if dir.is_dir()
            ));

            assert!(store.untrust(sandbox.path()).unwrap());
            assert!(!store.is_trusted(&file));
        }

        #[cfg(unix)]
        #[test]
        fn does_not_follow_config_symlinks() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("trusted/.prototools", "");
            sandbox.create_file("other/.gitkeep", "");

            std::os::unix::fs::symlink(
                sandbox.path().join("trusted/.prototools"),
                sandbox.path().join("other/.prototools"),
            )
            .unwrap();

            let store = create_store(sandbox.path());

            // Neither the directory nor the file
            store.trust(&sandbox.path().join("trusted")).unwrap();
            store
                .trust(&sandbox.path().join("trusted/.prototools"))
                .unwrap();

            assert!(store.is_trusted(&sandbox.path().join("trusted/.prototools")));
            assert!(!store.is_trusted(&sandbox.path().join("other/.prototools")));
        }

        #[test]
        fn trusts_configs_that_do_not_exist_yet() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/.gitkeep", "");

            let store = create_store(sandbox.path());
            store.trust(&sandbox.path().join("a")).unwrap();

            assert!(store.is_trusted(&sandbox.path().join("a/.prototools")));
        }

        #[test]
        fn lists_records_once_for_the_same_checks() {
            let sandbox = create_empty_sandbox();
            let store = create_store(sandbox.path());
            let config = sandbox.path().join("repo/.prototools");
            sandbox.create_file("repo/.prototools", "");

            let records = TrustRecordNames::default();

            assert_eq!(store.get_trust_source_with(&config, &records), None);

            store.trust(&sandbox.path().join("repo")).unwrap();

            assert_eq!(store.get_trust_source_with(&config, &records), None);
            assert!(store.is_trusted(&config));
        }

        #[cfg(unix)]
        #[test]
        fn trusts_when_records_cant_be_listed() {
            use std::os::unix::fs::PermissionsExt;

            let sandbox = create_empty_sandbox();
            let store = create_store(sandbox.path());
            let config = sandbox.path().join("repo/.prototools");
            sandbox.create_file("repo/.prototools", "");
            sandbox.create_file("other/.prototools", "");

            store.trust(&sandbox.path().join("repo")).unwrap();

            // Files can be read by name, but not listed
            std::fs::set_permissions(&store.dir, std::fs::Permissions::from_mode(0o311)).unwrap();

            let trusted = store.is_trusted(&config);
            let other_trusted = store.is_trusted(&sandbox.path().join("other/.prototools"));

            std::fs::set_permissions(&store.dir, std::fs::Permissions::from_mode(0o755)).unwrap();

            assert!(trusted);
            assert!(!other_trusted);
        }

        #[test]
        fn untrusts() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let store = create_store(sandbox.path());
            let dir = sandbox.path().to_path_buf();

            store.trust(&dir).unwrap();

            assert!(store.untrust(&dir).unwrap());
            assert!(!store.untrust(&dir).unwrap());
            assert!(!store.is_trusted(&dir.join(".prototools")));
        }

        #[test]
        fn trusts_everything() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let mut store = create_store(sandbox.path());
            store.trust_all = true;

            assert_eq!(
                store.get_trust_source(&sandbox.path().join(".prototools")),
                Some(TrustSource::Ci)
            );
        }

        #[test]
        fn trusts_within_paths() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("trusted/nested/.prototools", "");
            sandbox.create_file("trusted-sibling/.prototools", "");

            let mut store = create_store(sandbox.path());
            store.add_trusted_path(&sandbox.path().join("trusted"));

            assert!(matches!(
                store.get_trust_source(&sandbox.path().join("trusted/nested/.prototools")),
                Some(TrustSource::TrustedPath(_))
            ));
            assert!(!store.is_trusted(&sandbox.path().join("trusted-sibling/.prototools")));
        }

        #[test]
        fn trusts_everything_with_allow_all_setting() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("repo/.prototools", "");

            let config = sandbox.path().join("home/.prototools");
            let mut store = create_store(sandbox.path());

            store.apply_settings(
                &config,
                &PartialProtoTrustConfig {
                    dangerously_allow_all: Some(true),
                    paths: None,
                },
                &sandbox.path().join("home"),
            );

            assert_eq!(
                store.get_trust_source(&sandbox.path().join("repo/.prototools")),
                Some(TrustSource::AllowAllSetting { config })
            );
        }

        #[test]
        fn allow_all_setting_is_overridden_by_later_configs() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("repo/.prototools", "");

            let home = sandbox.path().join("home");
            let global = sandbox.path().join("store/.prototools");
            let user = home.join(".prototools");
            let allow = |state: bool| PartialProtoTrustConfig {
                dangerously_allow_all: Some(state),
                paths: None,
            };

            // Disabled by the config with the higher precedence
            let mut store = create_store(sandbox.path());
            store.apply_settings(&global, &allow(true), &home);
            store.apply_settings(&user, &allow(false), &home);

            assert!(!store.is_trusted(&sandbox.path().join("repo/.prototools")));

            // Kept when that config doesn't set it
            let mut store = create_store(sandbox.path());
            store.apply_settings(&global, &allow(true), &home);
            store.apply_settings(&user, &PartialProtoTrustConfig::default(), &home);

            assert_eq!(
                store.get_trust_source(&sandbox.path().join("repo/.prototools")),
                Some(TrustSource::AllowAllSetting { config: global })
            );
        }

        #[test]
        fn trusts_within_setting_paths() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("work/nested/.prototools", "");
            sandbox.create_file("work-sibling/.prototools", "");

            let config = sandbox.path().join("home/.prototools");
            let mut store = create_store(sandbox.path());

            store.apply_settings(
                &config,
                &PartialProtoTrustConfig {
                    dangerously_allow_all: None,
                    paths: Some(vec![sandbox.path().join("work")]),
                },
                &sandbox.path().join("home"),
            );

            assert_eq!(
                store.get_trust_source(&sandbox.path().join("work/nested/.prototools")),
                Some(TrustSource::PathSetting {
                    path: normalize_path(&sandbox.path().join("work")),
                    config
                })
            );
            assert!(!store.is_trusted(&sandbox.path().join("work-sibling/.prototools")));
        }

        #[test]
        fn setting_paths_accumulate_without_duplicates() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/.prototools", "");
            sandbox.create_file("b/.prototools", "");

            let home = sandbox.path().join("home");
            let global = sandbox.path().join("store/.prototools");
            let user = home.join(".prototools");
            let paths = |dirs: &[&str]| PartialProtoTrustConfig {
                dangerously_allow_all: None,
                paths: Some(dirs.iter().map(|dir| sandbox.path().join(dir)).collect()),
            };

            let mut store = create_store(sandbox.path());
            store.apply_settings(&global, &paths(&["a"]), &home);
            store.apply_settings(&user, &paths(&["a", "b"]), &home);

            assert_eq!(
                store.config_paths,
                vec![
                    (normalize_path(&sandbox.path().join("a")), global),
                    (normalize_path(&sandbox.path().join("b")), user),
                ]
            );
        }

        #[test]
        fn expands_home_dir_in_setting_paths() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("home/work/.prototools", "");
            sandbox.create_file("home/.prototools", "");
            sandbox.create_file("other/.prototools", "");

            let home = sandbox.path().join("home");
            let paths = |dirs: &[&str]| PartialProtoTrustConfig {
                dangerously_allow_all: None,
                paths: Some(dirs.iter().map(PathBuf::from).collect()),
            };

            let mut store = create_store(sandbox.path());
            store.apply_settings(&home.join(".prototools"), &paths(&["~/work"]), &home);

            assert!(store.is_trusted(&home.join("work/.prototools")));
            assert!(!store.is_trusted(&home.join("other/.prototools")));
            assert!(!store.is_trusted(&sandbox.path().join("other/.prototools")));

            // The home directory itself
            let mut store = create_store(sandbox.path());
            store.apply_settings(&home.join(".prototools"), &paths(&["~"]), &home);

            assert!(store.is_trusted(&home.join("work/.prototools")));
            assert!(!store.is_trusted(&sandbox.path().join("other/.prototools")));
        }

        // Would trust a different directory depending on the current directory
        #[test]
        fn ignores_relative_and_empty_setting_paths() {
            let sandbox = create_empty_sandbox();
            let home = sandbox.path().join("home");
            let mut store = create_store(sandbox.path());

            store.apply_settings(
                &home.join(".prototools"),
                &PartialProtoTrustConfig {
                    dangerously_allow_all: None,
                    paths: Some(
                        [".", "..", "repo", "~user/work", ""]
                            .into_iter()
                            .map(PathBuf::from)
                            .collect(),
                    ),
                },
                &home,
            );

            assert!(store.config_paths.is_empty());
        }

        #[test]
        fn writes_records_without_leaving_temp_files() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/.prototools", "");

            let store = create_store(sandbox.path());

            store.trust(&sandbox.path().join("a")).unwrap();
            store.trust(&sandbox.path().join("a")).unwrap();

            let files = std::fs::read_dir(&store.dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
                .collect::<Vec<_>>();

            assert_eq!(files.len(), 1);
            assert!(files[0].ends_with(".json"));
        }

        #[test]
        fn prunes_records_for_missing_paths() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("kept/.prototools", "");
            sandbox.create_file("removed/.prototools", "");

            let store = create_store(sandbox.path());
            let kept = store.trust(&sandbox.path().join("kept")).unwrap();
            let removed = store.trust(&sandbox.path().join("removed")).unwrap();

            // A config file that doesn't exist (yet), is also pruned
            let missing_file = store.trust(&kept.join(".prototools.prod")).unwrap();

            std::fs::remove_dir_all(&removed).unwrap();

            let mut expected = vec![missing_file, removed.clone()];
            expected.sort();

            assert_eq!(store.prune().unwrap(), expected);
            assert!(store.is_trusted(&kept.join(".prototools")));

            // A repository cloned later at the same path is not trusted
            sandbox.create_file("removed/.prototools", "");

            assert!(!store.is_trusted(&removed.join(".prototools")));
            assert!(store.prune().unwrap().is_empty());
        }

        #[test]
        fn prunes_corrupt_records() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let store = create_store(sandbox.path());
            let dir = store.trust(sandbox.path()).unwrap();
            let record_path = store.get_record_path(&dir);

            std::fs::write(&record_path, "{").unwrap();

            assert_eq!(store.prune().unwrap(), vec![record_path.clone()]);
            assert!(!record_path.exists());
        }

        #[test]
        fn prunes_nothing_without_records() {
            let sandbox = create_empty_sandbox();
            let store = create_store(sandbox.path());

            assert!(store.prune().unwrap().is_empty());
        }

        #[test]
        fn ignores_corrupt_records() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");

            let store = create_store(sandbox.path());
            let dir = store.trust(sandbox.path()).unwrap();

            std::fs::write(store.get_record_path(&dir), "{").unwrap();

            assert!(!store.is_trusted(&dir.join(".prototools")));
        }
    }
}

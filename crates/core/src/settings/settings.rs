use super::{DetectStrategy, PinLocation, merge_iter, merge_unique_vec};
use crate::helpers::get_builtin_registry;
use indexmap::{IndexMap, IndexSet};
use rustc_hash::FxHashMap;
use schematic::{Config, DefaultValueResult, RegexSetting, env};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use system_env::{SystemOS, SystemPackageManager};
use warpgate::{HttpOptions, RegistryConfig};

// `[settings.build]`
#[derive(Clone, Config, Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct ProtoBuildConfig {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[setting(env = "PROTO_BUILD_EXCLUDE_PACKAGES", parse_env = env::split_comma)]
    pub exclude_packages: Vec<String>,

    #[setting(
        default = true,
        env = "PROTO_BUILD_INSTALL_SYSTEM_PACKAGES",
        parse_env = env::parse_bool,
    )]
    pub install_system_packages: bool,

    #[serde(skip_serializing_if = "FxHashMap::is_empty")]
    pub system_package_manager: FxHashMap<SystemOS, Option<SystemPackageManager>>,

    #[setting(env = "PROTO_BUILD_WRITE_LOG_FILE", parse_env = env::parse_bool)]
    pub write_log_file: bool,
}

// `[settings.offline]`
#[derive(Clone, Config, Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct ProtoOfflineConfig {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[setting(env = "PROTO_OFFLINE_HOSTS", parse_env = env::split_comma)]
    pub custom_hosts: Vec<String>,

    #[setting(env = "PROTO_OFFLINE_OVERRIDE_HOSTS", parse_env = env::parse_bool)]
    pub override_default_hosts: bool,

    #[setting(default = 750, env = "PROTO_OFFLINE_TIMEOUT")]
    pub timeout: u64,
}

// `[settings.trust]`
//
// Only applied from the configs owned by the user (the user and global
// configs), and ignored in every other config, as a config in a cloned
// repository would otherwise trust itself. Because of this, the settings
// can't be set with environment variables, which a trusted config could
// apply to the shell through activation.
//
// Like its other settings, the user config is only loaded when the working
// directory (with symlinks resolved) is within the home directory, so the
// settings of the global config are the only ones that apply outside of it.
#[derive(Clone, Config, Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct ProtoTrustConfig {
    /// Trust every config on this machine, including those in
    /// repositories cloned in the future.
    pub dangerously_allow_all: bool,

    /// Trust every config within these directories. Must be absolute
    /// paths, or start with `~` for the home directory.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[setting(merge = merge_unique_vec)]
    pub paths: Vec<PathBuf>,
}

#[derive(Clone, Config, Debug, Deserialize, PartialEq, Serialize)]
#[serde(untagged)]
pub enum BuiltinPlugins {
    Enabled(bool),
    Allowed(Vec<String>),
}

impl BuiltinPlugins {
    pub fn is_allowed(&self, id: &str) -> bool {
        match self {
            BuiltinPlugins::Enabled(state) => *state,
            BuiltinPlugins::Allowed(list) => list.iter().any(|aid| aid == id),
        }
    }
}

fn default_builtin_plugins(_context: &()) -> DefaultValueResult<BuiltinPlugins> {
    Ok(Some(BuiltinPlugins::Enabled(true)))
}

fn default_registries(_context: &()) -> DefaultValueResult<IndexSet<RegistryConfig>> {
    Ok(Some(IndexSet::from_iter([
        get_builtin_registry().to_owned()
    ])))
}

// `[settings]`
#[derive(Clone, Config, Debug, Serialize)]
#[serde(rename_all = "kebab-case")]
pub struct ProtoSettingsConfig {
    #[setting(env = "PROTO_AUTO_CLEAN", parse_env = env::parse_bool)]
    pub auto_clean: bool,

    #[setting(env = "PROTO_AUTO_INSTALL", parse_env = env::parse_bool)]
    pub auto_install: bool,

    #[setting(nested)]
    pub build: ProtoBuildConfig,

    #[setting(default = default_builtin_plugins)]
    pub builtin_backends: BuiltinPlugins,

    #[setting(default = default_builtin_plugins, alias = "builtin-plugins")]
    pub builtin_tools: BuiltinPlugins,

    #[setting(env = "PROTO_CACHE_DURATION")]
    pub cache_duration: Option<u64>,

    #[setting(
        default = true,
        env = "PROTO_COMMUNITY_TOOLS",
        parse_env = env::parse_bool,
    )]
    pub community_tools: bool,

    #[setting(env = "PROTO_DETECT_STRATEGY")]
    pub detect_strategy: DetectStrategy,

    pub http: HttpOptions,

    #[serde(alias = "unstable-lockfile")]
    pub lockfile: bool,

    #[setting(nested)]
    pub offline: ProtoOfflineConfig,

    #[serde(skip_serializing_if = "Option::is_none")]
    #[setting(env = "PROTO_PIN_LATEST")]
    pub pin_latest: Option<PinLocation>,

    #[serde(
        alias = "unstable-registries",
        skip_serializing_if = "IndexSet::is_empty"
    )]
    #[setting(default = default_registries, merge = merge_iter)]
    pub registries: IndexSet<RegistryConfig>,

    #[setting(default = true, env = "PROTO_TELEMETRY", parse_env = env::parse_bool)]
    pub telemetry: bool,

    #[setting(nested)]
    pub trust: ProtoTrustConfig,

    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    #[setting(merge = merge_iter)]
    pub url_rewrites: IndexMap<RegexSetting, String>,
}

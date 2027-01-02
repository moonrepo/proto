#![allow(clippy::module_inception)]

mod backends;
mod plugins;
mod settings;
mod shell;
mod tools;

pub use backends::*;
pub use plugins::*;
pub use settings::*;
pub use shell::*;
pub use tools::*;

use crate::helpers::ENV_VAR_SUB;
use schematic::{Config, ConfigEnum, MergeError, MergeResult, PartialConfig, derive_enum};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::PathBuf;

derive_enum!(
    #[derive(ConfigEnum, Copy, Default)]
    pub enum PluginType {
        Backend,
        #[default]
        Tool,
    }
);

derive_enum!(
    #[derive(ConfigEnum, Copy, Default)]
    #[cfg_attr(feature = "clap", derive(clap::ValueEnum))]
    pub enum ConfigMode {
        Global,
        Local,
        Upwards,
        #[default]
        #[serde(alias = "all")]
        #[cfg_attr(feature = "clap", value(alias("all")))]
        UpwardsGlobal,
    }
);

impl ConfigMode {
    /// Return true if versions pinned in the global config apply.
    pub fn includes_global_versions(&self) -> bool {
        matches!(self, Self::Global | Self::UpwardsGlobal)
    }

    pub fn only_global(&self) -> bool {
        matches!(self, Self::Global)
    }

    pub fn only_local(&self) -> bool {
        matches!(self, Self::Local)
    }
}

derive_enum!(
    #[derive(ConfigEnum, Copy, Default)]
    pub enum DetectStrategy {
        #[default]
        FirstAvailable,
        PreferPrototools,
        OnlyPrototools,
    }
);

derive_enum!(
    #[derive(ConfigEnum, Copy, Default)]
    #[cfg_attr(feature = "clap", derive(clap::ValueEnum))]
    pub enum PinLocation {
        #[default]
        Closest,
        #[serde(alias = "store")]
        #[cfg_attr(feature = "clap", value(alias("store")))]
        Global,
        #[serde(alias = "cwd")]
        #[cfg_attr(feature = "clap", value(alias("cwd")))]
        Local,
        #[serde(alias = "home")]
        #[cfg_attr(feature = "clap", value(alias("home")))]
        User,
    }
);

#[derive(Clone, Debug, PartialEq)]
pub struct EnvFile {
    pub path: PathBuf,

    /// Files are loaded from the lowest to the highest weight, and the last one
    /// wins. Based on the precedence of the config, then on the level within it:
    /// shared, backend, or tool.
    pub weight: usize,
}

#[derive(Clone, Config, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum EnvVar {
    State(bool),
    Value(String),
}

impl EnvVar {
    pub fn to_value(&self) -> Option<String> {
        match self {
            Self::State(state) => state.then(|| "true".to_owned()),
            Self::Value(value) => Some(value.to_owned()),
        }
    }

    /// Return true if the value interpolates the variable, using `${NAME}`.
    pub fn references(&self, name: &str) -> bool {
        match self {
            Self::State(_) => false,
            Self::Value(value) => ENV_VAR_SUB
                .captures_iter(value)
                .any(|cap| &cap["name"] == name),
        }
    }
}

pub(crate) fn merge_iter<I, V>(mut prev: I, next: I, _context: &()) -> MergeResult<I>
where
    I: IntoIterator<Item = V> + Extend<V>,
{
    prev.extend(next);

    Ok(Some(prev))
}

pub(crate) fn merge_unique_vec<V>(
    mut prev: Vec<V>,
    next: Vec<V>,
    _context: &(),
) -> MergeResult<Vec<V>>
where
    V: PartialEq,
{
    for item in next {
        if !prev.contains(&item) {
            prev.push(item);
        }
    }

    Ok(Some(prev))
}

pub(crate) fn merge_partials_iter<K, V>(
    mut prev: BTreeMap<K, V>,
    next: BTreeMap<K, V>,
    context: &V::Context,
) -> MergeResult<BTreeMap<K, V>>
where
    K: Ord,
    V: Default + PartialConfig,
{
    for (key, value) in next {
        prev.entry(key)
            .or_default()
            .merge(context, value)
            .map_err(MergeError::new)?;
    }

    Ok(Some(prev))
}

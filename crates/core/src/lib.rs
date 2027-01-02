mod activated_env;
mod config;
mod config_error;
mod config_trust;
mod env;
mod env_error;
mod file_manager;
pub mod flow;
mod helpers;
mod host;
mod id;
pub mod layout;
mod loader;
mod loader_error;
mod lockfile;
pub mod registry;
pub mod reporter;
mod settings;
mod telemetry;
#[cfg(feature = "test")]
pub mod test_utils;
mod tool;
mod tool_context;
mod tool_error;
mod tool_manifest;
mod tool_spec;
pub mod utils;
pub mod verify;
mod version_resolver;

pub use activated_env::*;
pub use config::*;
pub use config_error::*;
pub use config_trust::*;
pub use env::*;
pub use env_error::*;
pub use file_manager::*;
pub use helpers::*;
pub use host::*;
pub use id::*;
pub use loader::*;
pub use loader_error::*;
pub use lockfile::*;
pub use tool::*;
pub use tool_context::*;
pub use tool_error::*;
pub use tool_manifest::*;
pub use tool_spec::*;
pub use version_resolver::*;
pub use version_spec::*;

// Only export things consumers will actually need
pub use version_spec;
pub use version_spec::{
    Range, Requirement, UnresolvedVersionSpec, Version, VersionKind, VersionSpec,
};
pub use warpgate;
pub use warpgate::{
    DataLocator, FileLocator, GitHubLocator, PluginLocator, RegistryConfig, RegistryLocator,
    UrlLocator,
};

// For document editing
pub mod cfg {
    pub use toml_edit::*;

    pub fn implicit_table() -> Item {
        let mut item = table();
        item.as_table_mut().unwrap().set_implicit(true);
        item
    }
}

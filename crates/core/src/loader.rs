use crate::config::{PluginType, SCHEMA_PLUGIN_KEY};
use crate::env::ProtoEnvironment;
use crate::id::Id;
use crate::loader_error::ProtoLoaderError;
use crate::tool::Tool;
use crate::tool_context::ToolContext;
use crate::tool_error::ProtoToolError;
use convert_case::{Case, Casing};
use proto_pdk_api::HostEnvironment;
use rustc_hash::FxHashSet;
use starbase_utils::envx::{is_ci, is_docker, is_podman};
use starbase_utils::{fs, json, toml, yaml};
use std::fmt::Debug;
use std::path::{Path, PathBuf};
use tracing::{debug, instrument, trace, warn};
use warpgate::{
    PluginLocator, PluginManifest, VirtualPath, WarpgatePluginError, Wasm,
    inject_default_manifest_config,
};

#[instrument(skip(manifest))]
pub fn inject_proto_manifest_config(
    context: &ToolContext,
    proto: &ProtoEnvironment,
    manifest: &mut PluginManifest,
) -> Result<(), ProtoLoaderError> {
    let config = proto.load_config()?;

    // Derive the host environment from proto's platform, instead of letting
    // warpgate detect it when injecting its defaults (which must happen after
    // this), so that a plugin can target another platform
    if !manifest.config.contains_key("host_environment") {
        let platform = proto.get_host_platform();
        let value = json::format(
            &HostEnvironment {
                arch: platform.arch,
                ci: is_ci(),
                container: is_docker() || is_podman(),
                details: proto.get_host_details().cloned(),
                foreign: proto.is_foreign_platform(),
                libc: platform.libc,
                os: platform.os,
                home_dir: VirtualPath::new("/userhome"),
            },
            false,
        )?;

        trace!(env = %value, "Storing host environment");

        manifest
            .config
            .insert("host_environment".to_string(), value);
    }

    if let Some(backend_id) = &context.backend {
        manifest
            .config
            .insert("proto_backend_id".to_string(), backend_id.to_string());

        if let Some(backend_config) = config.get_backend_config(context) {
            let value = json::format(&backend_config.config, false)?;

            trace!(config = %value, "Storing proto backend configuration");

            manifest
                .config
                .insert("proto_backend_config".to_string(), value);
        }
    }

    manifest
        .config
        .insert("proto_tool_id".to_string(), context.id.to_string());

    if let Some(tool_config) = config.get_tool_config(context) {
        let value = json::format(&tool_config.config, false)?;

        trace!(config = %value, "Storing proto tool configuration");

        manifest
            .config
            .insert("proto_tool_config".to_string(), value);
    }

    Ok(())
}

#[instrument]
pub async fn locate_plugin(
    context: &ToolContext,
    proto: &ProtoEnvironment,
    ty: PluginType,
) -> Result<PluginLocator, ProtoLoaderError> {
    let mut locator = None;
    let config = proto.load_config()?;

    debug!(context = context.as_str(), type = ?ty, "Finding a configured plugin");

    // Check config files for plugins
    if let Some(maybe_locator) = config.get_plugin(context, ty) {
        debug!(
            context = context.as_str(),
            plugin = maybe_locator.to_string(),
            "Found a plugin"
        );

        locator = Some(maybe_locator.to_owned());
    }

    let id = context.backend.as_ref().unwrap_or(&context.id);

    // Then check the built-in plugins (must include global config)
    if locator.is_none()
        && let Some(maybe_locator) = config.builtin_plugins().get(id, ty)
    {
        debug!(
            context = context.as_str(),
            plugin = maybe_locator.to_string(),
            "Using a built-in plugin"
        );

        locator = Some(maybe_locator.to_owned());
    }

    // The plugin may have been configured in a config that has not been
    // trusted, so fail instead of falling back to a different plugin
    if locator.is_none()
        && let Some(file) = proto
            .load_file_manager()?
            .get_untrusted_config_files()
            .into_iter()
            .find(|file| file.has_untrusted_plugin(context, ty))
    {
        return Err(ProtoLoaderError::UntrustedPlugin {
            context: context.to_owned(),
            config: file.path.clone(),
        });
    }

    // Then check the remote community plugins registry
    if locator.is_none() && ty == PluginType::Tool && config.settings.community_tools {
        let registry = proto.load_registry()?;

        match registry.load_community_plugin(id).await {
            Ok(Some(plugin)) => {
                debug!(
                    context = context.as_str(),
                    plugin = plugin.locator.to_string(),
                    "Using a community plugin"
                );

                locator = Some(plugin.locator.to_owned());
            }
            Ok(None) => {}
            Err(error) => {
                warn!(
                    error = ?error,
                    "Failed to load the community plugins registry; continuing without it"
                );
            }
        }
    }

    // Search in registries
    if locator.is_none()
        && let Some(registry) = config
            .settings
            .registries
            .iter()
            .find(|registry| registry.default)
        && let Ok(maybe_locator) =
            PluginLocator::try_from(format!("registry://{}", registry.get_reference(id)))
    {
        debug!(
            context = context.as_str(),
            plugin = maybe_locator.to_string(),
            "Using a registry plugin"
        );

        locator = Some(maybe_locator.to_owned());
    }

    let Some(mut locator) = locator else {
        return Err(ProtoLoaderError::UnknownTool {
            context: context.to_owned(),
        });
    };

    // Rewrite if a URL
    if let PluginLocator::Url(inner) = &mut locator {
        inner.url = config.rewrite_url(&inner.url);
    }

    Ok(locator)
}

#[instrument]
pub async fn load_schema_plugin_with_proto(
    proto: impl AsRef<ProtoEnvironment> + Debug,
) -> Result<PathBuf, ProtoLoaderError> {
    let proto = proto.as_ref();
    let config = proto.load_config()?;
    let context = ToolContext::new(Id::raw(SCHEMA_PLUGIN_KEY));

    // Like other plugins, the built-in can be overridden in `[plugins.tools]`
    let mut locator = config
        .get_plugin(&context, PluginType::Tool)
        .cloned()
        .unwrap_or_else(|| config.builtin_schema_plugin());

    // Rewrite if a URL
    if let PluginLocator::Url(inner) = &mut locator {
        inner.url = config.rewrite_url(&inner.url);
    }

    let plugin_loaded = proto.create_metric().record_plugin_load(
        &context,
        &locator,
        proto
            .get_plugin_loader()?
            .load_plugin_with_metadata(&context.id, locator.clone())
            .await,
    )?;

    Ok(plugin_loaded.path)
}

#[instrument]
pub fn load_schema_config(plugin_path: &Path) -> Result<json::JsonValue, ProtoLoaderError> {
    let mut is_toml = false;
    let mut schema: json::JsonValue = match plugin_path.extension().and_then(|ext| ext.to_str()) {
        Some("toml") => {
            is_toml = true;
            toml::read_file(plugin_path)?
        }
        Some("json" | "jsonc") => json::read_file(plugin_path)?,
        Some("yaml" | "yml") => yaml::read_file(plugin_path)?,
        // Only called for plugins with one of the extensions above
        _ => unreachable!("unsupported schema plugin file {}", plugin_path.display()),
    };

    let is_v2_format = schema.get("format").is_some_and(|format| {
        format.is_string() && format == "2" || format.is_number() && format == 2
    });

    // These are maps with user provided keys, so we shouldn't conver the casing
    let preserved_keys = FxHashSet::from_iter([
        "aliases",
        "arch",
        "exes",
        "libc",
        "platform",
        "secondary",
        "shim-env-vars",
    ]);

    // Convert object keys to kebab-case since the original
    // configuration format was based on TOML
    fn convert_config(
        config: &mut json::JsonValue,
        preserved_keys: &FxHashSet<&str>,
        parent_key: &str,
        preserve: bool,
    ) {
        match config {
            json::JsonValue::Array(array) => {
                for item in array {
                    convert_config(item, preserved_keys, parent_key, preserve);
                }
            }
            json::JsonValue::Object(object) => {
                let mut map = json::JsonMap::default();

                for (key, value) in object.iter_mut() {
                    let next_key = if preserve || preserved_keys.contains(parent_key) {
                        key.to_owned()
                    } else {
                        key.from_case(Case::Camel).to_case(Case::Kebab)
                    };

                    convert_config(value, preserved_keys, &next_key, preserve);

                    map.insert(next_key, value.to_owned());
                }

                // serde_json doesn't allow mutating keys in place,
                // so we need to rebuild the entire map...
                object.clear();
                object.extend(map);
            }
            _ => {}
        }
    }

    convert_config(&mut schema, &preserved_keys, "", is_toml || is_v2_format);

    Ok(schema)
}

#[instrument]
pub async fn load_tool_from_locator(
    context: impl AsRef<ToolContext> + Debug,
    proto: impl AsRef<ProtoEnvironment> + Debug,
    locator: impl AsRef<PluginLocator> + Debug,
) -> Result<Tool, ProtoLoaderError> {
    let context = context.as_ref();
    let proto = proto.as_ref();
    let locator = locator.as_ref();

    let plugin_loaded = proto.create_metric().record_plugin_load(
        context,
        locator,
        proto
            .get_plugin_loader()?
            .load_plugin_with_metadata(&context.id, locator)
            .await,
    )?;

    let plugin_path = plugin_loaded.path.clone();

    let result = async move {
        let plugin_path = plugin_loaded.path;
        let plugin_ext = plugin_path.extension().and_then(|ext| ext.to_str());

        let mut manifest = match plugin_ext {
            Some("wasm") => {
                debug!(source = ?plugin_path, "Loading WASM plugin");

                Tool::create_plugin_manifest(proto, Wasm::file(plugin_path))?
            }
            Some("toml" | "json" | "jsonc" | "yaml" | "yml") => {
                debug!(format = plugin_ext, source = ?plugin_path, "Loading non-WASM plugin");

                let mut manifest = Tool::create_plugin_manifest(
                    proto,
                    Wasm::file(load_schema_plugin_with_proto(proto).await?),
                )?;

                let schema = json::format(&load_schema_config(&plugin_path)?, false)?;

                trace!(schema = %schema, "Storing schema settings");

                manifest.config.insert("proto_schema".to_string(), schema);
                manifest
            }
            // The plugin loader only returns files with the extensions above,
            // as added to it in `ProtoEnvironment::get_plugin_loader`
            _ => unreachable!("unsupported plugin file {}", plugin_path.display()),
        };

        inject_proto_manifest_config(context, proto, &mut manifest)?;
        inject_default_manifest_config(&context.id, &proto.home_dir, &mut manifest)?;

        let mut tool = Tool::load_from_manifest(context, proto, manifest).await?;
        tool.locator = Some(locator.to_owned());
        Ok(tool)
    };

    let result = result.await;

    // A downloaded plugin that can't be loaded (like a corrupt or truncated
    // download) would otherwise be used until its cache expires, so remove it
    // to download it again next time. A plugin from a `file://` is never removed
    if let Err(error) = &result
        && is_invalid_plugin_error(error)
        && !matches!(locator, PluginLocator::File(_))
        && plugin_path.extension().is_some_and(|ext| ext == "wasm")
        && plugin_path.starts_with(&proto.store.plugins_dir)
    {
        debug!(
            plugin = ?plugin_path,
            "Removing downloaded plugin as it can't be loaded, so that it's downloaded again"
        );

        let _ = fs::remove_file(&plugin_path);
    }

    proto
        .create_metric()
        .record_plugin_create(context, locator, result)
}

fn is_invalid_plugin_error(error: &ProtoLoaderError) -> bool {
    let plugin_error = match error {
        ProtoLoaderError::Plugin(error) => error.as_ref(),
        ProtoLoaderError::Tool(error) => match error.as_ref() {
            ProtoToolError::Plugin(error) => error.as_ref(),
            _ => return false,
        },
        _ => return false,
    };

    matches!(plugin_error, WarpgatePluginError::FailedContainer { .. })
}

#[instrument]
pub async fn load_tool(
    context: &ToolContext,
    proto: &ProtoEnvironment,
) -> Result<Tool, ProtoLoaderError> {
    let locator = locate_plugin(
        context,
        proto,
        if context.backend.is_some() {
            PluginType::Backend
        } else {
            PluginType::Tool
        },
    )
    .await?;

    let tool = load_tool_from_locator(&context, proto, locator).await?;

    Ok(tool)
}

use crate::error::ProtoCliError;
use crate::session::{ProtoSession, SessionResult};
use clap::Args;
use proto_core::reporter::NoticeOutput;
use proto_core::{
    Id, PROTO_PLUGIN_KEY, PinLocation, PluginLocator, PluginType, ToolContext, cfg,
    load_tool_from_locator,
};
use starbase_console::ui::*;
use tracing::instrument;

#[derive(Args, Clone, Debug)]
pub struct PluginAddArgs {
    #[arg(required = true, help = "ID of plugin")]
    id: Id,

    #[arg(required = true, help = "Locator string to find and load the plugin")]
    plugin: PluginLocator,

    #[arg(long, default_value_t, help = "Location of .prototools to add to")]
    to: PinLocation,

    #[arg(long = "type", default_value_t, help = "The type of plugin to add")]
    ty: PluginType,
}

#[instrument(skip(session))]
pub async fn add(session: ProtoSession, args: PluginAddArgs) -> SessionResult {
    // Also rejected when the config is loaded, but check before writing it
    if args.id == PROTO_PLUGIN_KEY {
        return Err(ProtoCliError::PluginReservedId {
            id: args.id.to_string(),
        }
        .into());
    }

    let config_dir = session.env.get_config_dir(args.to)?;
    let mut locator = args.plugin.clone();

    // Load the plugin as it will be once configured: a relative file is
    // resolved from the directory of the config it's written to, and a URL
    // is rewritten. The config keeps the locator as it was given
    match &mut locator {
        PluginLocator::File(file) => {
            let path = file.get_unresolved_path();

            file.path = Some(if path.is_absolute() {
                path
            } else {
                config_dir.join(path)
            });
        }
        PluginLocator::Url(url) => {
            url.url = session.env.load_config()?.rewrite_url(&url.url);
        }
        _ => {}
    }

    // Load the tool and verify it works before writing the config, so that a
    // plugin that fails to load is never added. We can't load the tool with
    // the session as it loads the plugin configured for the ID, if any!
    let tool =
        load_tool_from_locator(ToolContext::parse(&args.id)?, &session.env, &locator).await?;

    if !tool.metadata.deprecations.is_empty() {
        session.console.notice_with(NoticeOutput {
            variant: Variant::Info,
            title: Some("Deprecations".into()),
            items: tool.metadata.deprecations,
            ..Default::default()
        })?;
    }

    let config_path = session.env.update_config_document(config_dir, |doc| {
        let key = if args.ty == PluginType::Backend {
            "backends"
        } else {
            "tools"
        };

        // Convert legacy [plugins] to [plugins.tools]
        if doc.contains_key("plugins")
            && doc["plugins"].as_table().is_some_and(|table| {
                !table.contains_key("backends") && !table.contains_key("tools")
            })
        {
            let existing = doc["plugins"].clone();

            doc.remove("plugins");

            let plugins = doc["plugins"].or_insert(cfg::implicit_table());
            plugins["tools"] = existing;
        }

        // Add plugin to nested tables
        if doc.contains_key("plugins") {
            let plugins = doc["plugins"].or_insert(cfg::implicit_table());
            let table = plugins[key].or_insert(cfg::table());
            table[args.id.as_str()] = cfg::value(args.plugin.to_string());
        } else {
            let plugins = doc[key].or_insert(cfg::implicit_table());
            let table = plugins[args.id.as_str()].or_insert(cfg::table());
            table["plugin"] = cfg::value(args.plugin.to_string());
        }
    })?;

    session.console.notice(
        Variant::Success,
        format!(
            "Added <id>{}</id> plugin to config <path>{}</path>",
            args.id,
            config_path.display(),
        ),
    )?;

    Ok(None)
}

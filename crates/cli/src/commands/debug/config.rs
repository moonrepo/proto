use crate::components::CodeBlock;
use crate::session::{ProtoSession, SessionResult};
use crate::utils::redact::{redact_config, redact_partial_config};
use clap::Args;
use iocraft::prelude::*;
use proto_core::{PartialProtoConfig, ProtoConfig, ProtoLock, TrustState};
use serde::Serialize;
use starbase_console::ui::*;
use starbase_utils::toml;
use std::collections::BTreeMap;
use std::path::PathBuf;
use tracing::instrument;

#[derive(Args, Clone, Debug)]
pub struct DebugConfigArgs {
    #[arg(
        long,
        help = "Dump raw configuration objects, without redacting credentials"
    )]
    raw: bool,

    #[arg(
        long,
        help = "Show credentials, like proxy passwords and secret environment variables"
    )]
    reveal: bool,
}

#[derive(Serialize)]
struct DebugConfigOutput<'a> {
    config: ProtoConfig,
    files: BTreeMap<&'a PathBuf, PartialProtoConfig>,
    locks: BTreeMap<PathBuf, ProtoLock>,
}

#[instrument(skip(session))]
pub async fn config(session: ProtoSession, args: DebugConfigArgs) -> SessionResult {
    let env = &session.env;
    let manager = env.load_file_manager()?;
    let config = env.load_config()?;

    if args.raw {
        dbg!(manager);
        dbg!(config);

        return Ok(None);
    }

    // Users paste the output into issues, so credentials are redacted
    let redact = |config: &ProtoConfig| {
        if args.reveal {
            config.clone()
        } else {
            redact_config(config)
        }
    };
    let redact_partial = |config: &PartialProtoConfig| {
        if args.reveal {
            config.clone()
        } else {
            redact_partial_config(config)
        }
    };

    if session.is_json_format() {
        let mut locks = BTreeMap::default();

        for file in manager.get_config_files() {
            if file.locked
                && let Some(lock) = manager.get_lock(&file.path)?
            {
                locks.insert(lock.path.clone(), (*lock).clone());
            }
        }

        session.console.write_json_for_format(DebugConfigOutput {
            config: redact(config),
            files: manager
                .get_config_files()
                .into_iter()
                .rev()
                .map(|file| (&file.path, redact_partial(&file.config)))
                .collect::<BTreeMap<_, _>>(),
            locks,
        })?;

        return Ok(None);
    }

    // Render from lowest to highest precedence, with each
    // config followed by the lockfile it enabled
    for file in manager.get_config_files().into_iter().rev() {
        if file.exists {
            let code = toml::format(&redact_partial(&file.config), true)?;
            let mut title = file.path.to_string_lossy().to_string();

            // The config has been rendered without its sensitive settings
            if file.trust == TrustState::Untrusted {
                title.push_str(" (untrusted)");
            }

            session.console.render(element! {
                Container {
                    Section(
                        title,
                        title_color: style_to_color(Style::Path)
                    )
                    CodeBlock(code, format: "toml")
                }
            })?;
        }

        if file.locked
            && let Some(lock) = manager.get_lock(&file.path)?
        {
            let code = toml::format(&*lock, true)?;

            session.console.render(element! {
                Container {
                    Section(
                        title: lock.path.to_string_lossy(),
                        title_color: style_to_color(Style::Path)
                    )
                    CodeBlock(code, format: "toml")
                }
            })?;
        }
    }

    let code = toml::format(&redact(config), true)?;

    session.console.render(element! {
        Container {
            Section(
                title: "Final configuration",
                title_color: style_to_color(Style::Shell), // pink brand
            )
            CodeBlock(code, format: "toml")
        }
    })?;

    Ok(None)
}

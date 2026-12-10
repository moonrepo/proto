use crate::components::is_path_like;
use crate::session::{ProtoSession, SessionResult};
use crate::utils::redact::redact_env_value;
use clap::Args;
use indexmap::IndexMap;
use iocraft::prelude::*;
use proto_core::get_proto_version;
use proto_core::layout::Store;
use proto_pdk_api::{HostArch, HostOS};
use serde::Serialize;
use starbase_console::ui::*;
use std::collections::BTreeMap;
use std::env;
use std::path::PathBuf;
use tracing::instrument;

#[derive(Args, Clone, Debug)]
pub struct DebugEnvArgs {
    #[arg(long, help = "Dump raw environment objects")]
    raw: bool,

    #[arg(long, help = "Show the values of secret environment variables")]
    reveal: bool,
}

#[derive(Serialize)]
struct DebugEnvOutput<'a> {
    store: &'a Store,
    env: &'a EnvironmentInfo,
}

#[derive(Debug, Serialize)]
struct EnvironmentInfo {
    arch: HostArch,
    configs: Vec<PathBuf>,
    os: HostOS,
    proto_version: String,
    vars: BTreeMap<String, String>,
    virtual_paths: IndexMap<PathBuf, PathBuf>,
}

#[instrument(skip(session))]
pub async fn env(session: ProtoSession, args: DebugEnvArgs) -> SessionResult {
    let env = &session.env;
    let manager = env.load_file_manager()?;

    let environment = EnvironmentInfo {
        arch: HostArch::from_env(),
        configs: manager
            .get_config_files()
            .into_iter()
            .filter_map(|file| {
                if file.exists {
                    Some(file.path.to_path_buf())
                } else {
                    None
                }
            })
            .collect(),
        os: HostOS::from_env(),
        proto_version: get_proto_version().to_string(),
        // Users paste the output into issues, so credentials are redacted
        vars: env::vars()
            .filter_map(|(k, v)| {
                if !k.starts_with("PROTO_") {
                    None
                } else if args.reveal {
                    Some((k, v))
                } else {
                    let v = redact_env_value(&k, &v);

                    Some((k, v))
                }
            })
            .collect(),
        virtual_paths: env.get_virtual_paths().into_iter().collect(),
    };

    if args.raw {
        dbg!(env);
        dbg!(environment);

        return Ok(None);
    }

    if session.is_json_format() {
        session.console.write_json_for_format(DebugEnvOutput {
            store: &env.store,
            env: &environment,
        })?;

        return Ok(None);
    }

    let store_paths = vec![
        ("Root", &env.store.dir),
        ("Bins", &env.store.bin_dir),
        ("Shims", &env.store.shims_dir),
        ("Plugins", &env.store.plugins_dir),
        ("Tools", &env.store.inventory_dir),
        ("Temp", &env.store.temp_dir),
    ];

    session.console.render(element! {
        Container {
            Section(title: "Store") {
                #(store_paths.into_iter().map(|(name, path)| {
                    element! {
                        Entry(
                            name,
                            value: element! {
                                StyledText(content: path.to_string_lossy(), style: Style::Path)
                            }.into_any(),
                        )
                    }
                }))
            }
            Section(title: "Environment") {
                Entry(
                    name: "Proto version",
                    content: environment.proto_version,
                )
                Entry(
                    name: "Operating system",
                    content: environment.os.to_string(),
                )
                Entry(
                    name: "Architecture",
                    content: environment.arch.to_string(),
                )
                Entry(
                    name: "Config sources",
                    no_children: environment.configs.is_empty(),
                ) {
                    List {
                        #(environment.configs.into_iter().map(|file| {
                            element! {
                                ListItem {
                                    StyledText(
                                        content: file.to_string_lossy(),
                                        style: Style::Path,
                                    )
                                }
                            }
                        }))
                    }
                }
                Entry(
                    name: "Virtual paths",
                    no_children: environment.virtual_paths.is_empty(),
                ) {
                    Map {
                        #(environment.virtual_paths.into_iter().map(|(host, guest)| {
                            let name = element! {
                                StyledText(
                                    content: guest.to_string_lossy(),
                                    style: Style::File
                                )
                            }.into_any();

                            let value = element! {
                                StyledText(
                                    content: host.to_string_lossy(),
                                    style: Style::Path
                                )
                            }.into_any();

                            element! {
                                MapItem(name, value)
                            }
                        }))
                    }
                }
                Entry(
                    name: "Environment variables",
                    no_children: environment.vars.is_empty(),
                ) {
                    Map {
                        #(environment.vars.into_iter().map(|(name, value)| {
                            let name = element! {
                                StyledText(
                                    content: name,
                                    style: Style::Property
                                )
                            }.into_any();

                            let value = element! {
                                StyledText(
                                    content: &value,
                                    style: if is_path_like(&value) {
                                        Style::Path
                                    } else {
                                        Style::MutedLight
                                    }
                                )
                            }.into_any();

                            element! {
                                MapItem(name, value)
                            }
                        }))
                    }
                }
            }
        }
    })?;

    Ok(None)
}

use crate::session::{ProtoSession, SessionResult};
use crate::shell::{
    Export, ProfileSetup, detect_profile_setup, find_setup_profile, format_exports,
    prompt_for_shell, prompt_for_shell_profile, update_profile,
};
use clap::Args;
use iocraft::FlexDirection;
use iocraft::prelude::{View, element};
use proto_shim::get_exe_file_name;
use starbase_console::ui::*;
use starbase_shell::ShellType;
use starbase_styles::color;
use starbase_utils::envx;
use std::env;
use std::path::PathBuf;
use tracing::{debug, instrument};

mod path_entry;
#[cfg(windows)]
mod windows;

#[derive(Args, Clone, Debug)]
pub struct SetupArgs {
    #[arg(long, help = "Shell to setup for")]
    shell: Option<ShellType>,

    #[arg(
        long,
        help = "Don't update a shell profile",
        alias = "no-profile",
        env = "PROTO_NO_MODIFY_PROFILE"
    )]
    no_modify_profile: bool,

    #[arg(
        long,
        help = "Don't update the system path",
        env = "PROTO_NO_MODIFY_PATH"
    )]
    no_modify_path: bool,
}

const DISCORD: &str = "https://discord.gg/qCh9MEynv2";

const SETUP_ENV_VAR: &str = "PROTO_HOME";

#[instrument(skip(session))]
pub async fn setup(session: ProtoSession, args: SetupArgs) -> SessionResult {
    let paths = envx::paths();

    if paths.contains(&session.env.store.shims_dir) || paths.contains(&session.env.store.bin_dir) {
        debug!("Skipping setup, proto already exists in PATH");

        session.console.render(element! {
            Notice(variant: Variant::Success) {
                StyledText(
                    content: format!(
                        "Successfully installed proto to <path>{}</path>!",
                        session.env.store.bin_dir.join(get_exe_file_name("proto")).display()
                    ),
                )
                StyledText(
                    content: format!(
                        "Need help? Join our Discord <url>{}</url>",
                        DISCORD
                    ),
                    style: Style::MutedLight
                )
            }
        })?;

        return Ok(None);
    }

    debug!("Determining the shell to use");

    let interactive = !session.should_skip_prompts();

    let shell_type = match args.shell.or_else(ShellType::detect) {
        Some(value) => value,
        None => {
            if interactive {
                debug!("Unable to detect, prompting the user to select a shell");

                prompt_for_shell(&session.console).await?
            } else {
                ShellType::default()
            }
        }
    };

    let shell = shell_type.build();
    let home_export = Export::Var(
        "PROTO_HOME".into(),
        env::var("PROTO_HOME")
            .ok()
            .filter(|home| !home.is_empty())
            .unwrap_or_else(|| {
                if envx::path_var("XDG_DATA_HOME").is_some() {
                    "$XDG_DATA_HOME/proto"
                } else {
                    "$HOME/.proto"
                }
                .into()
            }),
    );
    let path_export = || Export::Path(vec!["$PROTO_HOME/shims".into(), "$PROTO_HOME/bin".into()]);
    let exported_content = format_exports(&shell, "proto", vec![home_export, path_export()]);
    let path_content = format_exports(&shell, "proto", vec![path_export()]);

    let profile = if args.no_modify_profile {
        None
    } else {
        update_shell_profile(
            &session,
            shell_type,
            &exported_content,
            &path_content,
            interactive,
        )
        .await?
    };

    // Only Windows has a system path to modify, otherwise it's set
    // in the shell profile
    #[allow(clippy::needless_bool)]
    let modified_system_env_path = if args.no_modify_path {
        false
    } else {
        #[cfg(windows)]
        {
            windows::do_add_to_path(vec![
                session.env.store.shims_dir.clone(),
                session.env.store.bin_dir.clone(),
            ])?
        }

        #[cfg(unix)]
        false
    };

    let bin_path = session.env.store.bin_dir.join(get_exe_file_name("proto"));
    // The profile may have already been set up, but it hasn't been loaded
    // by this shell, otherwise proto would already be on `PATH`
    let should_launch_terminal = modified_system_env_path || profile.is_some();
    let should_print_exports = !exported_content.is_empty() && profile.is_none();

    session.console.render(element! {
        Notice(variant: Variant::Success) {
            #(if let Some((shell_path, modified)) = profile {
                element! {
                    Stack {
                        StyledText(
                            content: format!(
                                "Successfully installed proto to <path>{}</path>,",
                                bin_path.display()
                            ),
                        )
                        StyledText(
                            content: if modified {
                                format!(
                                    "and updated the shell profile at <path>{}</path>!",
                                    shell_path.display()
                                )
                            } else {
                                format!(
                                    "and the shell profile at <path>{}</path> is already set up!",
                                    shell_path.display()
                                )
                            },
                        )
                    }
                }.into_any()
            } else {
                element! {
                    StyledText(
                        content: format!(
                            "Successfully installed proto to <path>{}</path>!",
                            bin_path.display()
                        ),
                    )
                }.into_any()
            })

            #(if should_launch_terminal {
                element! {
                    View(margin_top: 1) {
                        StyledText(
                            content: "Launch a new terminal to start using proto!",
                            style: Style::Success
                        )
                    }
                }
            } else {
                element! {
                    View(margin_top: 1, flex_direction: FlexDirection::Column) {
                        #(if should_print_exports {
                            element! {
                                Stack {
                                    StyledText(
                                        content: "Add the following to your shell profile and launch a new terminal to get started:"
                                    )
                                    View(padding_top: 1, padding_left: 2) {
                                        StyledText(
                                            content: exported_content.trim(),
                                            style: Style::MutedLight
                                        )
                                    }
                                }
                            }
                        } else {
                            element! {
                                Stack {
                                    StyledText(
                                        content: "Add the following to your <property>PATH</property> to get started:",
                                    )
                                    View(padding_top: 1, padding_left: 2) {
                                        StyledText(
                                            content: if cfg!(windows) {
                                                format!(
                                                    "{};{}",
                                                    session.env.store.shims_dir.display(),
                                                    session.env.store.bin_dir.display()
                                                )
                                            } else {
                                                "$HOME/.proto/shims:$HOME/.proto/bin".into()
                                            },
                                            style: Style::MutedLight
                                        )
                                    }
                                }
                            }
                        })
                    }
                }
            })

            View(margin_top: 1) {
                StyledText(
                    content: format!(
                        "Need help? Join our Discord <url>{}</url>",
                        DISCORD
                    )
                )
            }
        }
    })?;

    Ok(None)
}

/// Update a shell profile with the content that it's missing, and return
/// the profile, and whether it was modified.
async fn update_shell_profile(
    session: &ProtoSession,
    shell_type: ShellType,
    content: &str,
    path_content: &str,
    interactive: bool,
) -> miette::Result<Option<(PathBuf, bool)>> {
    debug!("Updating PATH in {} shell", shell_type);

    let profile_path = if interactive {
        debug!("Prompting the user to select a shell profile");

        prompt_for_shell_profile(&session.console, shell_type, &session.env.home_dir).await?
    } else {
        debug!("Attempting to find a shell profile to update");

        Some(find_setup_profile(shell_type, &session.env.home_dir))
    };

    let Some(profile) = profile_path else {
        return Ok(None);
    };

    debug!("Selected profile {}, updating", color::path(&profile));

    // Only add what's missing, so that a `PROTO_HOME` the profile
    // already sets isn't overwritten
    let modified = match detect_profile_setup(&profile) {
        ProfileSetup::Complete => {
            debug!("Profile already set up");

            false
        }
        ProfileSetup::HomeOnly => {
            update_profile(&profile, path_content, "PATH")?;

            true
        }
        ProfileSetup::None => {
            update_profile(&profile, content, SETUP_ENV_VAR)?;

            true
        }
    };

    // Update the global config so we can reference it
    session.env.store.save_preferred_profile(&profile)?;

    Ok(Some((profile, modified)))
}

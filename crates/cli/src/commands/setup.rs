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

struct UpdatedProfile {
    path: PathBuf,

    /// Whether the profile was modified, or was already set up.
    modified: bool,

    /// Another profile that a previous setup used, and that still sets up proto.
    previous_path: Option<PathBuf>,
}

#[instrument(skip(session))]
pub async fn setup(session: ProtoSession, args: SetupArgs) -> SessionResult {
    let interactive = session.can_prompt();
    let paths = envx::paths();

    // When run by hand, continue so that another profile can be chosen
    if !interactive
        && (paths.contains(&session.env.store.shims_dir)
            || paths.contains(&session.env.store.bin_dir))
    {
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
    let store_dir = &session.env.store.dir;

    // `PROTO_HOME` is set in every shell that proto is set up in, so write the
    // default locations as variables, instead of the path they expand to
    let home_value = if envx::path_var("XDG_DATA_HOME")
        .is_some_and(|data_dir| *store_dir == data_dir.join("proto"))
    {
        "$XDG_DATA_HOME/proto".into()
    } else if *store_dir == session.env.home_dir.join(".proto") {
        "$HOME/.proto".into()
    } else {
        env::var(SETUP_ENV_VAR).unwrap_or_else(|_| store_dir.to_string_lossy().into_owned())
    };

    let home_export = Export::Var(SETUP_ENV_VAR.into(), home_value);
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
    // The profile may have already been set up, but this shell may not have
    // loaded it, as proto can be on `PATH` because of another profile
    let should_launch_terminal = modified_system_env_path || profile.is_some();
    let should_print_exports = !exported_content.is_empty() && profile.is_none();

    session.console.render(element! {
        Notice(variant: Variant::Success) {
            #(if let Some(profile) = &profile {
                element! {
                    Stack {
                        StyledText(
                            content: format!(
                                "Successfully installed proto to <path>{}</path>,",
                                bin_path.display()
                            ),
                        )
                        StyledText(
                            content: if profile.modified {
                                format!(
                                    "and updated the shell profile at <path>{}</path>!",
                                    profile.path.display()
                                )
                            } else {
                                format!(
                                    "and the shell profile at <path>{}</path> is already set up!",
                                    profile.path.display()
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

            #(profile.as_ref().and_then(|profile| profile.previous_path.as_ref()).map(|previous_path| {
                element! {
                    View(margin_top: 1) {
                        StyledText(
                            content: format!(
                                "proto is also set up in <path>{}</path>. You can remove its lines from there if they're no longer needed.",
                                previous_path.display()
                            ),
                        )
                    }
                }
            }))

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

/// Update a shell profile with the content that it's missing.
async fn update_shell_profile(
    session: &ProtoSession,
    shell_type: ShellType,
    content: &str,
    path_content: &str,
    interactive: bool,
) -> miette::Result<Option<UpdatedProfile>> {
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

    // Only report the previous profile, and don't remove proto from it, as
    // it may belong to another shell that is still being used
    let previous_path =
        session.env.store.load_preferred_profile()?.filter(|path| {
            *path != profile && detect_profile_setup(path) == ProfileSetup::Complete
        });

    // Update the global config so we can reference it
    session.env.store.save_preferred_profile(&profile)?;

    Ok(Some(UpdatedProfile {
        path: profile,
        modified,
        previous_path,
    }))
}

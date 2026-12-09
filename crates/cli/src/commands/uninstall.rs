use crate::error::ProtoCliError;
use crate::session::{ProtoSession, SessionResult};
use crate::telemetry::{Metric, track_usage};
use crate::utils::tool_record::ToolRecord;
use clap::Args;
use iocraft::element;
use proto_core::flow::lock::Locker;
use proto_core::flow::manage::Manager;
use proto_core::flow::resolve::Resolver;
use proto_core::{ProtoConfigError, Tool, ToolContext, ToolSpec, UnresolvedVersionSpec};
use starbase_console::ui::*;
use starbase_utils::fs;
use tracing::{debug, instrument};

#[derive(Args, Clone, Debug)]
pub struct UninstallArgs {
    #[arg(required = true, help = "Tool to uninstall")]
    context: ToolContext,

    #[arg(help = "Version specification to uninstall")]
    spec: Option<ToolSpec>,

    #[arg(long, help = "Hide uninstall progress output excluding errors")]
    quiet: bool,
}

fn unpin_version(session: &ProtoSession, args: &UninstallArgs) -> Result<(), ProtoConfigError> {
    let manager = session.env.load_file_manager()?;

    for entry in &manager.entries {
        for file in &entry.configs {
            if !file.exists {
                continue;
            }

            session.env.update_config_document(&file.path, |doc| {
                if let Some(version) = doc
                    .get(args.context.as_str())
                    .and_then(|item| item.as_str())
                    && (args.spec.is_none()
                        || args.spec.as_ref().is_some_and(|spec| {
                            // Compare parsed, as the same requirement may be
                            // written differently, like `20` and `~20`
                            UnresolvedVersionSpec::parse(version).is_ok_and(|req| req == spec.req)
                        }))
                {
                    doc.as_table_mut().remove(args.context.as_str());
                }
            })?;
        }
    }

    Ok(())
}

pub async fn track_uninstall(tool: &Tool, spec: Option<&ToolSpec>) -> Result<(), ProtoCliError> {
    track_usage(
        &tool.proto,
        Metric::UninstallTool {
            id: tool.context.to_string(),
            plugin: tool
                .locator
                .as_ref()
                .map(|loc| loc.to_string())
                .unwrap_or_default(),
            version: match spec {
                Some(spec) => spec.get_resolved_version().to_string(),
                None => "*".into(),
            },
        },
    )
    .await
}

async fn try_uninstall_all(tool: &mut ToolRecord) -> miette::Result<()> {
    // Loop through each version and uninstall
    let mut manager = Manager::new(&mut tool.tool);

    for version in tool.installed_versions.clone() {
        manager
            .uninstall(&mut ToolSpec::new_resolved(version))
            .await?;
    }

    manager.sync_manifest().await?;

    // Delete inventory. When the plugin overrides where versions are installed
    // (like Rust's `~/.rustup/toolchains`), that directory is owned by another
    // program and holds more than proto installed, so only the versions in the
    // manifest have been removed (above), and our own directory is deleted
    fs::remove_dir_all(tool.inventory.get_original_dir())?;

    // Delete temporary files, but not those of an install that has started
    // since, as that would remove its lock and in-flight download, and then
    // the directory itself when that leaves it empty
    Manager::new(&mut tool.tool).cleanup().await?;

    let _ = std::fs::remove_dir(tool.get_temp_dir());

    // Remove from all lockfiles, as the tool is unpinned from all configs.
    // Orphan pruning can't cover this, as an unpinned tool is indistinguishable
    // from an ad-hoc install, and records for other operating systems and
    // architectures are never iterated by the uninstall above
    for file in tool.proto.load_file_manager()?.get_config_files() {
        if file.locked {
            Locker::for_config(tool, &file.path).remove_from_lockfile()?;
        }
    }

    Ok(())
}

#[instrument(skip(session))]
async fn uninstall_all(session: ProtoSession, args: UninstallArgs) -> SessionResult {
    let mut tool = session.load_tool(&args.context).await?;
    let version_count = tool.inventory.manifest.installed_versions.len();
    let skip_prompts = session.should_skip_prompts();
    let mut confirmed = false;

    // Not the inventory directory, as an overridden one may exist without
    // proto having installed anything into it
    if !tool.inventory.get_original_dir().exists() {
        if !args.quiet {
            session.console.notice(
                Variant::Caution,
                format!("{} has not been installed locally", tool.get_name()),
            )?;
        }

        return Ok(Some(1));
    }

    // Deleting the inventory would break an install in progress, which would
    // then be recorded as installed regardless (or fail), so refuse instead
    if tool.is_installing_any() {
        return Err(ProtoCliError::UninstallAllInstallInProgress {
            tool: tool.get_name().to_owned(),
        }
        .into());
    }

    if !skip_prompts {
        session
            .console
            .render_interactive(element! {
                Confirm(
                    label: format!(
                        "Uninstall all {} versions of {} at <path>{}</path>?",
                        version_count,
                        tool.get_name(),
                        tool.get_inventory_dir().display()
                    ),
                    on_confirm: &mut confirmed,
                )
            })
            .await?;
    }

    if !skip_prompts && !confirmed {
        return Ok(None);
    }

    debug!("Uninstalling all {} versions", tool.get_name());

    if args.quiet {
        try_uninstall_all(&mut tool).await?;
    } else {
        let progress = session.render_progress_loader().await;

        progress.set_message(format!("Uninstalling {}", tool.get_name()));

        let result = try_uninstall_all(&mut tool).await;

        if result.is_ok() {
            progress.set_message(format!("Uninstalled {}", tool.get_name()));
        }

        progress.stop().await?;

        result?;
    }

    // Reconcile lockfiles by removing orphaned records
    Locker::prune_orphaned_records(&session.env)?;

    unpin_version(&session, &args)?;
    track_uninstall(&tool, None).await?;

    if !args.quiet {
        session.console.notice(
            Variant::Success,
            format!("{} has been completely uninstalled!", tool.get_name()),
        )?;
    }

    Ok(None)
}

/// Uninstall a single version of a tool, by deleting its install directory,
/// removing it from the manifest and lockfiles, and unlinking (or re-pointing)
/// its bins and shims. Returns false if the version was not installed.
pub async fn uninstall_version(tool: &mut ToolRecord, spec: &mut ToolSpec) -> miette::Result<bool> {
    let mut manager = Manager::new(tool);

    if !manager.uninstall(spec).await? {
        return Ok(false);
    }

    manager.sync_manifest().await?;

    Ok(true)
}

#[instrument(skip(session))]
async fn uninstall_one(
    session: ProtoSession,
    args: UninstallArgs,
    mut spec: ToolSpec,
) -> SessionResult {
    let mut tool = session.load_tool(&args.context).await?;

    Resolver::resolve(&tool, &mut spec, false).await?;

    if !tool.is_installed(&spec) {
        if !args.quiet {
            session.console.notice(
                Variant::Caution,
                format!(
                    "{} <version>{}</version> has not been installed locally",
                    tool.get_name(),
                    spec.get_resolved_version(),
                ),
            )?;
        }

        return Ok(Some(1));
    }

    let skip_prompts = session.should_skip_prompts();
    let mut confirmed = false;

    if !skip_prompts {
        session
            .console
            .render_interactive(element! {
                Confirm(
                    label: format!(
                        "Uninstall {} version <version>{}</version> at <path>{}</path>?",
                        tool.get_name(),
                        spec.get_resolved_version(),
                        tool.get_product_dir(&spec).display()
                    ),
                    on_confirm: &mut confirmed,
                )
            })
            .await?;
    }

    if !skip_prompts && !confirmed {
        return Ok(None);
    }

    debug!("Uninstalling {} with version {}", tool.get_name(), spec);

    if args.quiet {
        uninstall_version(&mut tool, &mut spec).await?;
    } else {
        let progress = session.render_progress_loader().await;

        progress.set_message(format!(
            "Uninstalling {} <version>{}</version>",
            tool.get_name(),
            spec.get_resolved_version()
        ));

        let result = uninstall_version(&mut tool, &mut spec).await;

        if result.is_ok() {
            progress.set_message(format!("Uninstalled {}", tool.get_name()));
        }

        progress.stop().await?;

        result?;
    }

    // Reconcile lockfiles by removing orphaned records
    Locker::prune_orphaned_records(&session.env)?;

    unpin_version(&session, &args)?;
    track_uninstall(&tool, Some(&spec)).await?;

    if !args.quiet {
        session.console.notice(
            Variant::Success,
            format!(
                "{} <version>{}</version> has been uninstalled!",
                tool.get_name(),
                spec.get_resolved_version(),
            ),
        )?;
    }

    Ok(None)
}

#[instrument(skip(session))]
pub async fn uninstall(session: ProtoSession, args: UninstallArgs) -> SessionResult {
    match args.spec.clone() {
        Some(spec) => uninstall_one(session, args, spec).await,
        None => uninstall_all(session, args).await,
    }
}

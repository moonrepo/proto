use crate::error::ProtoCliError;
use crate::helpers::join_list;
use crate::session::{LoadToolOptions, ProtoSession, SessionResult};
use crate::utils::install_graph::*;
use crate::utils::open_files::is_open_files_limit_error;
use crate::utils::tool_record::{ToolRecord, sort_tools_by_dependency};
use crate::workflows::{InstallOutcome, InstallWorkflowManager, InstallWorkflowParams};
use clap::Args;
use proto_core::flow::detect::{Detector, ProtoDetectError};
use proto_core::flow::lock::Locker;
use proto_core::{
    ConfigMode, Id, PinLocation, Tool, ToolContext, ToolSpec, reporter::NoticeOutput,
};
use proto_pdk_api::{InstallStrategy, PluginFunction};
use starbase_console::ui::*;
use starbase_console::utils::formats::format_duration;
use starbase_styles::color;
use std::collections::BTreeMap;
use std::env;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::task::JoinSet;
use tokio::time::sleep;
use tracing::{debug, info, instrument, trace};

#[derive(Args, Clone, Debug, Default)]
pub struct InstallArgs {
    #[arg(help = "Single tool to install")]
    pub context: Option<ToolContext>,

    #[arg(
        help = "When installing one tool, the version specification to install",
        group = "version-type"
    )]
    pub spec: Option<ToolSpec>,

    #[arg(
        long,
        help = "Build from source instead of downloading a pre-built",
        group = "build-type"
    )]
    pub build: bool,

    #[arg(
        long,
        help = "Download a pre-built instead of building from source",
        group = "build-type"
    )]
    pub no_build: bool,

    #[arg(long, help = "Force reinstallation even if already installed")]
    pub force: bool,

    #[arg(
        long,
        env = "PROTO_IMMUTABLE_LOCKFILE",
        group = "lockfile-mode",
        conflicts_with = "pin",
        help = "Error if the lockfile is missing a record or would be modified"
    )]
    pub immutable_lockfile: bool,

    #[arg(long, help = "Pin the resolved version to .prototools")]
    pub pin: Option<Option<PinLocation>>,

    // Passthrough args (after --)
    #[arg(
        last = true,
        help = "When installing one tool, additional arguments to pass to the tool"
    )]
    pub passthrough: Vec<String>,

    #[arg(long, help = "Hide install progress output excluding errors")]
    pub quiet: bool,

    #[arg(
        long,
        group = "lockfile-mode",
        help = "Don't inherit a version from the lockfile and update the record"
    )]
    pub update_lockfile: bool,

    // Used internally by other commands to trigger conditional logic
    #[arg(hide = true, long)]
    pub internal: bool,

    // Used internally to pin to a specific config file, instead of a location
    #[arg(skip)]
    pub pin_config: Option<PathBuf>,
}

impl InstallArgs {
    async fn filter_tools(&self, tools: Vec<ToolRecord>) -> Vec<ToolRecord> {
        let mut list = vec![];

        if self.build {
            info!("Build mode enabled. Only tools that support build from source will install.");

            for tool in tools {
                if tool
                    .plugin
                    .has_func(PluginFunction::BuildInstructions)
                    .await
                {
                    list.push(tool);
                }
            }
        } else if self.no_build {
            info!("Prebuilt mode enabled. Only tools that support prebuilts will install.");

            for tool in tools {
                if tool.plugin.has_func(PluginFunction::DownloadPrebuilt).await {
                    list.push(tool);
                }
            }
        }

        list
    }

    fn get_strategy(&self) -> Option<InstallStrategy> {
        if self.build {
            Some(InstallStrategy::BuildFromSource)
        } else if self.no_build {
            Some(InstallStrategy::DownloadPrebuilt)
        } else {
            None
        }
    }

    fn get_pin_location(&self) -> Option<PinLocation> {
        self.pin.as_ref().map(|pin| pin.unwrap_or_default())
    }
}

pub fn enforce_requirements(
    tool: &Tool,
    versions: &BTreeMap<ToolContext, ToolSpec>,
) -> Result<(), ProtoCliError> {
    for require_context in tool.get_requires()? {
        // A version can also be provided through the environment, like
        // `PROTO_NODE_VERSION` when a plugin installs another tool
        let in_env = env::var(format!("PROTO_{}_VERSION", require_context.id.to_env_var()))
            .is_ok_and(|value| !value.is_empty());

        if !versions.contains_key(&require_context) && !in_env {
            return Err(ProtoCliError::InstallRequirementsNotMet {
                tool: tool.get_name().to_owned(),
                requires: require_context.to_string(),
            });
        }
    }

    Ok(())
}

#[instrument(skip(session))]
pub async fn install_one(
    session: ProtoSession,
    args: InstallArgs,
    context: ToolContext,
) -> SessionResult {
    debug!(tool = context.as_str(), "Loading tool");

    let tool = session.load_tool(&context).await?;

    // Attempt to detect a version if one was not provided,
    // otherwise fallback to "latest"
    let mut spec = if let Some(spec) = &args.spec {
        spec.to_owned()
    } else {
        match Detector::detect(&tool).await {
            Ok((spec, _)) => spec,
            Err(ProtoDetectError::FailedVersionDetect { .. }) => ToolSpec::default(),
            Err(error) => return Err(error.into()),
        }
    };

    // Don't resolve the version from the manifest
    spec.resolve_from_manifest = false;

    // Don't resolve the version from a lockfile
    spec.resolve_from_lockfile = !args.update_lockfile;
    spec.update_lockfile = !args.internal && !args.immutable_lockfile;
    spec.immutable = args.immutable_lockfile;

    // Load config including global versions,
    // so that our requirements can be satisfied
    if !args.internal {
        let config = session.load_config_with_mode(ConfigMode::UpwardsGlobal)?;

        enforce_requirements(&tool, &config.versions)?;
    }

    // Create our workflow and setup the progress reporter
    let mut workflow_manager = InstallWorkflowManager::new(session.console.clone(), args.quiet);
    let mut workflow = workflow_manager.create_workflow(tool);

    if workflow.is_build(args.get_strategy()) {
        if !args.quiet {
            session.console.notice_with(NoticeOutput {
                variant: Variant::Caution,
                messages: vec![
                    "Building from source is currently unstable. Please report general issues to <url>https://github.com/moonrepo/proto</url>".into(),
                    "and tool specific issues to <url>https://github.com/moonrepo/plugins</url>.".into(),
                ],
                ..Default::default()
            })?;
        }
    } else {
        workflow_manager.render_single_progress().await;
    }

    let result = workflow
        .install_with_logging(
            &mut spec,
            InstallWorkflowParams {
                auto_trust_pin: true,
                log_writer: None,
                pin_config: args.pin_config.clone(),
                pin_to: args.get_pin_location(),
                strategy: args.get_strategy(),
                force: args.force,
                multiple: false,
                passthrough_args: args.passthrough,
                quiet: args.quiet,
                skip_prompts: session.should_skip_prompts(),
            },
        )
        .await;

    workflow_manager.stop_rendering().await?;

    let outcome = result?;
    let tool = workflow.tool;

    // Reconcile lockfiles by removing orphaned records, unless immutable, as
    // pruning would modify the lockfile
    if !args.internal && !args.immutable_lockfile {
        Locker::prune_orphaned_records(&session.env)?;
    }

    if args.internal || args.quiet {
        session.console.err.flush()?;
        session.console.out.flush()?;

        return Ok(None);
    }

    match outcome {
        InstallOutcome::Installed(_) => {
            session.console.notice(
                Variant::Success,
                format!(
                    "{} <version>{}</version> has been installed to <path>{}</path>!",
                    tool.get_name(),
                    spec.get_resolved_version(),
                    tool.get_product_dir(&spec).display(),
                ),
            )?;
        }
        InstallOutcome::AlreadyInstalled(_) => {
            session.console.notice(
                Variant::Info,
                format!(
                    "{} <version>{}</version> has already been installed at <path>{}</path>!",
                    tool.get_name(),
                    spec.get_resolved_version(),
                    tool.get_product_dir(&spec).display(),
                ),
            )?;
        }
        _ => {}
    };

    Ok(None)
}

#[instrument(skip(session))]
async fn install_all(session: ProtoSession, args: InstallArgs) -> SessionResult {
    debug!("Loading all tools and detecting versions to install");

    let mut versions = BTreeMap::default();
    let tools = session
        .load_all_tools_with_options(LoadToolOptions {
            detect_version: true,
            ..Default::default()
        })
        .await?;

    for tool in &tools {
        if let Some(candidate) = &tool.detected_version {
            debug!("Detected version {} for {}", candidate, tool.get_name());

            versions.insert(tool.context.clone(), candidate.to_owned());
        }
    }

    // Filter down tools to only those that have a version
    let mut tools = tools
        .into_iter()
        .filter(|tool| versions.contains_key(&tool.context))
        .collect::<Vec<_>>();

    // And handle build/prebuilt modes
    if args.build || args.no_build {
        tools = args.filter_tools(tools).await;
    }

    if tools.is_empty() {
        let mut messages = vec!["No versions have been configured, nothing to install!".into()];

        if session.env.config_mode != ConfigMode::UpwardsGlobal {
            messages.push(format!(
                "Configuration has been loaded in <symbol>{}</symbol> mode. Try changing the mode with <property>--config-mode</property> to include other pinned versions.",
                session.env.config_mode
            ));
        }

        session.console.notice_with(NoticeOutput {
            variant: Variant::Caution,
            messages,
            ..Default::default()
        })?;

        return Ok(Some(1));
    }

    // Requirements must be acyclic, otherwise the install graph
    // would wait on them forever
    let tools = sort_tools_by_dependency(tools)?;

    // Then install each tool in parallel!
    let mut topo_graph = InstallGraph::new(&tools)?;
    let mut workflow_manager = InstallWorkflowManager::new(session.console.clone(), args.quiet);
    let mut set = JoinSet::new();
    let started = Instant::now();
    let force = args.force;
    let pin_to = args.get_pin_location();
    let skip_prompts = session.should_skip_prompts();
    let strategy = args.get_strategy();
    let reached_open_files_limit = Arc::new(AtomicBool::new(false));

    // Requirements can also be satisfied by global versions,
    // even when the global tools themselves aren't being installed
    let mut available_versions = session
        .load_config_with_mode(ConfigMode::UpwardsGlobal)?
        .versions
        .clone();
    available_versions.extend(versions.clone());

    for tool in tools {
        enforce_requirements(&tool, &available_versions)?;

        let Some(version) = versions.get(&tool.context) else {
            continue;
        };

        let mut spec = version.clone();
        spec.resolve_from_lockfile = !args.update_lockfile;
        spec.update_lockfile = !args.internal && !args.immutable_lockfile;
        spec.immutable = args.immutable_lockfile;

        let tool_context = tool.context.clone();
        let topo_graph = topo_graph.clone();
        let reached_open_files_limit = Arc::clone(&reached_open_files_limit);
        let mut workflow = workflow_manager.create_workflow(tool);

        let handle = set.spawn(Box::pin(async move {
            while let Some(status) = topo_graph
                .check_install_status(&workflow.tool.context)
                .await
            {
                match status {
                    InstallStatus::ReqFailed(req_context) => {
                        workflow.progress_reporter.set_message(format!(
                            "Requirement <id>{req_context}</id> failed to install"
                        ));

                        // Abort since requirement failed
                        return InstallOutcome::FailedToInstall(workflow.tool.get_id().clone());
                    }
                    InstallStatus::WaitingOnReqs(waiting_on) => {
                        workflow.progress_reporter.set_message(format!(
                            "Waiting on requirements: {}",
                            waiting_on
                                .into_iter()
                                .map(|req_context| format!("<id>{req_context}</id>"))
                                .collect::<Vec<_>>()
                                .join(", ")
                        ));
                    }
                    InstallStatus::Waiting => {
                        // Sleep
                    }
                };

                sleep(Duration::from_millis(150)).await;
            }

            match workflow
                .install_with_logging(
                    &mut spec,
                    InstallWorkflowParams {
                        auto_trust_pin: true,
                        force,
                        log_writer: None,
                        multiple: true,
                        passthrough_args: vec![],
                        pin_config: None,
                        pin_to,
                        skip_prompts,
                        strategy,
                        quiet: args.quiet,
                    },
                )
                .await
            {
                Ok(outcome) => {
                    topo_graph.mark_installed(&workflow.tool.context).await;
                    outcome
                }
                Err(error) => {
                    trace!(
                        "Failed to run {} install workflow: {error}",
                        color::id(workflow.tool.get_id())
                    );

                    if is_open_files_limit_error(&error) {
                        reached_open_files_limit.store(true, Ordering::Relaxed);
                    }

                    topo_graph.mark_not_installed(&workflow.tool.context).await;
                    InstallOutcome::FailedToInstall(workflow.tool.get_id().clone())
                }
            }
        }));

        trace!(
            task_id = handle.id().to_string(),
            "Spawning {} in background task",
            color::id(tool_context)
        );
    }

    workflow_manager.render_multiple_progress().await;
    topo_graph.proceed();

    let mut installed = vec![];
    let mut failed = vec![];

    while let Some(result) = set.join_next_with_id().await {
        match result {
            Err(error) => {
                trace!(
                    task_id = error.id().to_string(),
                    "Spawned task failed: {}", error
                );

                // What to do here?
                failed.push(Id::raw("unknown"));
            }
            Ok((task_id, outcome)) => {
                trace!(task_id = task_id.to_string(), "Spawned task successful");

                match outcome {
                    InstallOutcome::FailedToInstall(id) => {
                        failed.push(id);
                    }
                    InstallOutcome::AlreadyInstalled(id) | InstallOutcome::Installed(id) => {
                        installed.push(id);
                    }
                }
            }
        };
    }

    workflow_manager.stop_rendering().await?;

    // Reconcile lockfiles by removing orphaned records, unless immutable, as
    // pruning would modify the lockfile
    if !args.internal && !args.immutable_lockfile {
        Locker::prune_orphaned_records(&session.env)?;
    }

    let installed_count = installed.len();
    let failed_count = failed.len();

    if args.quiet && failed_count == 0 {
        return Ok(None);
    }

    let mut messages = vec![];

    if installed_count > 0 {
        messages.push(format!(
            "Installed {} in {}!",
            join_list(installed.into_iter().map(color::id).collect::<Vec<_>>()),
            format_duration(started.elapsed(), false),
        ));
    }

    if failed_count > 0 {
        messages.push(format!(
            "Failed to install {}! A log has been written to the current directory.",
            join_list(failed.into_iter().map(color::id).collect::<Vec<_>>()),
        ));

        if reached_open_files_limit.load(Ordering::Relaxed) {
            messages.push(
                "The limit for open file descriptors was reached. Raise the limit, for example with <shell>ulimit -n 10240</shell>, and try again.".into(),
            );
        }
    }

    session.console.notice_with(NoticeOutput {
        variant: if failed_count == 0 {
            Variant::Success
        } else {
            Variant::Caution
        },
        messages,
        ..Default::default()
    })?;

    Ok(Some(failed_count as u8))
}

#[instrument(skip(session))]
pub async fn install(session: ProtoSession, args: InstallArgs) -> SessionResult {
    match args.context.clone() {
        Some(context) => install_one(session, args, context).await,
        None => install_all(session, args).await,
    }
}

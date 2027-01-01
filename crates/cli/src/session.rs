use crate::app::{App as CLI, Commands, PluginCommands, StdoutOwner, is_agent_driven};
use crate::commands::clean::{CleanArgs, CleanTarget, internal_clean};
use crate::helpers::create_console_theme;
use crate::systems::*;
use crate::utils::progress_instance::{ProgressInstance, monitor_non_tty_progress};
use crate::utils::tool_record::ToolRecord;
use async_trait::async_trait;
use proto_core::flow::resolve::Resolver;
use proto_core::{
    ConfigMode, ProtoConfig, ProtoEnvironment, SCHEMA_PLUGIN_KEY, ToolContext, ToolSpec, Version,
    load_schema_plugin_with_proto, load_tool,
    reporter::{ProtoConsole, ProtoReporter, ReporterFormat},
};
use proto_core::{ProtoConfigError, ProtoLoaderError, UnresolvedVersionSpec};
use rustc_hash::FxHashSet;
use starbase::{AppResult, AppSession};
use starbase_console::Console;
use starbase_console::ui::{OwnedOrShared, Progress, ProgressDisplay, ProgressReporter};
use starbase_utils::envx;
use std::collections::VecDeque;
use std::env;
use std::io::{self, IsTerminal};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use tokio::task::JoinSet;
use tracing::{debug, info, instrument, warn};

pub type SessionResult = AppResult<miette::Report>;

#[derive(Debug, Default)]
pub struct LoadToolOptions {
    pub all: bool,
    pub contexts: FxHashSet<ToolContext>,
    pub detect_version: bool,
    pub inherit_local: bool,
    pub inherit_remote: Option<UnresolvedVersionSpec>,
}

#[derive(Clone)]
pub struct ProtoSession {
    pub cli: CLI,
    pub cli_version: Version,
    pub console: ProtoConsole,
    pub env: Arc<ProtoEnvironment>,

    // Shared across clones, as the app runs the command with its own clone
    process_replacement: Arc<Mutex<Option<Command>>>,
}

fn should_check_for_new_version(cli: &CLI) -> bool {
    // The remaining owners write a protocol payload to stdout that the notice
    // would corrupt. The tool process owner renders to stderr, so it's safe
    if !matches!(
        cli.stdout_owner(),
        StdoutOwner::Reporter | StdoutOwner::ToolProcess
    ) {
        return false;
    }

    !matches!(
        &cli.command,
        Commands::Activate(_)
            | Commands::Bin(_)
            | Commands::Clean(_)
            | Commands::Deactivate(_)
            | Commands::Exec(_)
            | Commands::Run(_)
            | Commands::Setup(_)
            | Commands::Upgrade(_)
    )
}

/// Return true if the command removes files that were left behind by other versions of
/// proto. The commands that shims and the activation hook run don't, as they run all the
/// time, while the files rarely exist, and any other command removes them.
fn should_clean_leftovers(cli: &CLI) -> bool {
    !matches!(
        &cli.command,
        Commands::Activate(_) | Commands::Bin(_) | Commands::Exec(_) | Commands::Run(_)
    )
}

impl ProtoSession {
    pub fn new(cli: CLI) -> Self {
        let mut env = ProtoEnvironment::default();
        env.otel_enabled = cli.otel;

        let mut console = Console::<ProtoReporter>::new(false);
        console.set_theme(create_console_theme());
        console.set_reporter(if env.test_only {
            ProtoReporter::new_testing()
        } else if cli.stdout_owner() == StdoutOwner::Reporter {
            ProtoReporter::new(cli.reporter_format())
        } else {
            ProtoReporter::new_stderr(cli.reporter_format())
        });

        Self {
            cli,
            cli_version: Version::parse(env!("CARGO_PKG_VERSION")).unwrap(),
            console,
            env: Arc::new(env),
            process_replacement: Arc::new(Mutex::new(None)),
        }
    }

    /// Replace this process with the provided command, once the session has
    /// completed. Commands that execute a tool must use this, instead of
    /// replacing the process themselves, as a replaced process never closes
    /// its open spans, nor drops the tracing guard that flushes telemetry.
    pub fn replace_process_with(&self, command: Command) {
        *self
            .process_replacement
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(command);
    }

    /// Take the command to replace this process with, if one was provided.
    pub fn take_process_replacement(&self) -> Option<Command> {
        self.process_replacement
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    pub fn load_config(&self) -> Result<&ProtoConfig, ProtoConfigError> {
        self.env.load_config()
    }

    pub fn load_config_with_mode(
        &self,
        mode: ConfigMode,
    ) -> Result<&ProtoConfig, ProtoConfigError> {
        self.env.load_config_with_mode(mode)
    }

    pub async fn load_tool(&self, context: &ToolContext) -> Result<ToolRecord, ProtoLoaderError> {
        self.load_tool_with_options(context, LoadToolOptions::default())
            .await
    }

    #[instrument(name = "load_tool", skip(self))]
    pub async fn load_tool_with_options(
        &self,
        context: &ToolContext,
        options: LoadToolOptions,
    ) -> Result<ToolRecord, ProtoLoaderError> {
        let mut record = ToolRecord::new(load_tool(context, &self.env).await?);

        self.report_plugin_source(&record)?;

        if let Some(spec) = &options.inherit_remote {
            record.inherit_from_remote(spec).await?;
        }

        if options.inherit_local {
            record.inherit_from_local(self.load_config()?);
        }

        if options.detect_version {
            record.detect_version_and_source().await;

            let mut spec = record
                .detected_version
                .clone()
                .unwrap_or_else(|| ToolSpec::parse("*").unwrap());

            Resolver::resolve(&record.tool, &mut spec, false).await?;

            record.spec = spec;
        }

        Ok(record)
    }

    pub async fn load_tool_dependencies(
        &self,
        parent: ToolRecord,
    ) -> Result<Vec<ToolRecord>, ProtoLoaderError> {
        let mut seen = FxHashSet::from_iter([parent.context.clone()]);
        let mut queue = VecDeque::from(parent.get_requires()?);
        let mut tools = vec![parent];

        while let Some(context) = queue.pop_front() {
            if !seen.insert(context.clone()) {
                continue;
            }

            let Ok(mut tool) = self
                .load_tool_with_options(
                    &context,
                    LoadToolOptions {
                        detect_version: true,
                        ..Default::default()
                    },
                )
                .await
            else {
                continue;
            };

            let Some(mut spec) = tool.detected_version.clone() else {
                debug!(
                    tool = context.as_str(),
                    "Could not detect a version for the required tool, not adding to the environment",
                );

                continue;
            };

            if Resolver::resolve(&tool, &mut spec, true).await.is_err() || !tool.is_installed(&spec)
            {
                debug!(
                    tool = context.as_str(),
                    "The required tool is not installed, not adding to the environment",
                );

                continue;
            }

            debug!(
                tool = context.as_str(),
                version = spec.get_resolved_version().to_string(),
                "Adding the required tool to the environment",
            );

            tool.detected_version = Some(spec);
            queue.extend(tool.get_requires()?);
            tools.push(tool);
        }

        Ok(tools)
    }

    /// Load tools that have a configured version.
    pub async fn load_tools(&self) -> Result<Vec<ToolRecord>, ProtoLoaderError> {
        self.load_tools_with_options(LoadToolOptions::default())
            .await
    }

    #[instrument(name = "load_tools", skip(self))]
    pub async fn load_tools_with_options(
        &self,
        mut options: LoadToolOptions,
    ) -> Result<Vec<ToolRecord>, ProtoLoaderError> {
        let config = self.env.load_config()?;

        // Gather the IDs of all possible tools. We can't just use the
        // `plugins` map, because some tools may not have a plugin entry,
        // for example, those using backends.
        let mut contexts = FxHashSet::default();
        contexts.extend(
            config
                .plugins
                .tools
                .keys()
                .map(|id| ToolContext::new(id.to_owned())),
        );
        contexts.extend(config.versions.keys().cloned());

        // If no filter IDs provided, inherit the IDs from the current
        // config for every tool that has a version. Otherwise, we'll
        // load all tools, even built-ins, when the user isn't using them.
        // This causes quite a performance hit.
        if options.contexts.is_empty() {
            if options.all {
                options.contexts.extend(contexts.clone());
            } else {
                options.contexts.extend(config.versions.keys().cloned());
            }
        }

        // Download the schema plugin before loading plugins.
        // We must do this here, otherwise when multiple schema
        // based tools are installed in parallel, they will
        // collide when attempting to download the schema plugin!
        if !contexts.is_empty() {
            load_schema_plugin_with_proto(&self.env).await?;
        }

        let mut set = JoinSet::<Result<ToolRecord, ProtoLoaderError>>::new();
        let mut records = vec![];

        for context in contexts {
            if !options.contexts.contains(&context) {
                continue;
            }

            // These shouldn't be treated as a "normal plugin"
            if context.id == SCHEMA_PLUGIN_KEY {
                continue;
            }

            let proto = Arc::clone(&self.env);
            let opt_inherit_remote = options.inherit_remote.clone();
            let opt_detect_version = options.detect_version;

            set.spawn(Box::pin(async move {
                let mut record = ToolRecord::new(load_tool(&context, &proto).await?);

                if let Some(spec) = &opt_inherit_remote {
                    record.inherit_from_remote(spec).await?;
                }

                if opt_detect_version {
                    record.detect_version_and_source().await;
                }

                Ok(record)
            }));
        }

        while let Some(result) = set.join_next().await {
            let result = result.map_err(|error| ProtoLoaderError::FailedJoin {
                error: Box::new(error),
            })?;

            // Skip tools whose plugin was configured in an untrusted config,
            // as the other tools can still be used. The config has already
            // been reported as untrusted.
            let mut record: ToolRecord = match result {
                Err(ProtoLoaderError::UntrustedPlugin { context, config }) => {
                    debug!(
                        tool = context.as_str(),
                        config = ?config,
                        "Skipping tool as its plugin was configured in an untrusted config",
                    );

                    continue;
                }
                other => other?,
            };

            self.report_plugin_source(&record)?;

            if options.inherit_local {
                record.inherit_from_local(config);
            }

            records.push(record);
        }

        Ok(records)
    }

    /// Load all tools, even those not configured with a version.
    pub async fn load_all_tools(&self) -> Result<Vec<ToolRecord>, ProtoLoaderError> {
        self.load_all_tools_with_options(LoadToolOptions::default())
            .await
    }

    pub async fn load_all_tools_with_options(
        &self,
        mut options: LoadToolOptions,
    ) -> Result<Vec<ToolRecord>, ProtoLoaderError> {
        options.all = true;

        self.load_tools_with_options(options).await
    }

    pub async fn render_progress_loader(&self) -> ProgressInstance {
        use iocraft::prelude::element;

        let reporter = ProgressReporter::default();
        let console = self.console.clone();

        let handle = if self.is_tty() {
            let reporter_clone = OwnedOrShared::Owned(reporter.clone());

            tokio::spawn(Box::pin(async move {
                console
                    .render_interactive(element! {
                        Progress(
                            display: ProgressDisplay::Loader,
                            reporter: reporter_clone,
                        )
                    })
                    .await
            }))
        } else {
            monitor_non_tty_progress(console, reporter.clone(), None)
        };

        // Wait a bit for the component to be rendered
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;

        ProgressInstance { reporter, handle }
    }

    pub fn is_json_format(&self) -> bool {
        self.console.is_json_format()
    }

    pub fn is_tty(&self) -> bool {
        !envx::bool_var("NO_TTY") && self.console.out.is_terminal()
    }

    /// Whether a prompt can be answered. It can't when stdin or stdout isn't a
    /// terminal, or when rendering machine readable output. A terminal that can't
    /// render a prompt (`TERM=dumb`) returns the default answer instead of asking.
    pub fn can_prompt(&self) -> bool {
        !self.should_skip_prompts()
            && !self.is_json_format()
            && self.is_tty()
            && io::stdin().is_terminal()
            && !env::var("TERM").is_ok_and(|term| term == "dumb")
    }

    pub fn should_skip_prompts(&self) -> bool {
        self.cli.yes || ci_env::is_ci() || cd_env::is_cd()
    }

    /// Report when the plugin loaded for a tool is not the one that was asked
    /// for, as the tool still runs, just with a different plugin. A tool without
    /// a built-in plugin fails with a trust error instead.
    fn report_plugin_source(&self, record: &ToolRecord) -> Result<(), ProtoConfigError> {
        // Runs on every prompt, and tracks untrusted configs itself
        if matches!(self.cli.command, Commands::Activate(_)) {
            return Ok(());
        }

        if let Some(locator) = &record.locator
            && let Some(path) = self
                .env
                .get_trusted_plugin(&record.context, record.ty, locator)?
                .debug_file
        {
            info!(
                tool = record.context.as_str(),
                path = ?path,
                "Using a locally built WASM file instead of the built-in plugin, as this is a debug build",
            );
        }

        // Renders the untrusted plugin itself
        if matches!(
            self.cli.command,
            Commands::Plugin {
                command: PluginCommands::Info(_)
            }
        ) {
            return Ok(());
        }

        if let Some(plugin) = self.env.get_untrusted_plugin(&record.context, record.ty)? {
            warn!("{}", format_untrusted_plugin_warning(&plugin));
        }

        Ok(())
    }
}

#[async_trait]
impl AppSession for ProtoSession {
    type Error = miette::Report;

    async fn startup(&mut self) -> AppResult<Self::Error> {
        // Only show when we own stdout, otherwise we pollute the output of
        // the tool process, shell code, and other stdout protocols
        if self.cli.stdout_owner() == StdoutOwner::Reporter
            && self.cli.reporter_format() == ReporterFormat::Ndjson
            && is_agent_driven()
        {
            self.console.message("Detected an AI agent environment, printing as NDJSON. Trace logs are written to stderr, while user-facing logs are written to stdout.")?;
        }

        self.env = Arc::new(detect_proto_env(&self.cli)?);

        Ok(None)
    }

    async fn analyze(&mut self) -> AppResult<Self::Error> {
        load_proto_configs(&self.env)?;

        // Activation tracks and warns about untrusted configs itself, as its
        // hook runs on every prompt, `diagnose` reports them as warnings, and
        // `status` renders them (except for JSON, which has no place for them).
        // Tool commands are executed many times by scripts and editors (through
        // shims), so they stay quiet, and only fail with a trust error, or warn
        // about an untrusted plugin, when the tool itself is affected. The
        // remaining commands don't load configs.
        let renders_trust = match self.cli.command {
            Commands::Diagnose(_) => true,
            Commands::Status(_) => !self.is_json_format(),
            _ => false,
        };

        let warns_trust = !matches!(
            self.cli.command,
            Commands::Activate(_)
                | Commands::Bin(_)
                | Commands::Completions(_)
                | Commands::Deactivate(_)
                | Commands::Exec(_)
                | Commands::Run(_)
                | Commands::Shell(_)
                | Commands::Trust(_)
                | Commands::Untrust(_)
        );

        if warns_trust && !renders_trust {
            warn_untrusted_configs(&self.env)?;
        }

        // The same commands warn about trust settings that were ignored,
        // as they're in a config that isn't owned by the user. Only
        // `diagnose` reports them itself
        if warns_trust && !matches!(self.cli.command, Commands::Diagnose(_)) {
            warn_ignored_trust_settings(&self.env)?;
        }

        Ok(None)
    }

    async fn execute(&mut self) -> AppResult<Self::Error> {
        if should_clean_leftovers(&self.cli) {
            remove_proto_shims(&self.env)?;
            clean_proto_backups(&self.env)?;
        }

        if should_check_for_new_version(&self.cli) {
            check_for_new_version(&self.env, &self.console, &self.cli_version).await?;
        }

        Ok(None)
    }

    async fn shutdown(&mut self) -> AppResult<Self::Error> {
        // Not for `activate`, as the shell hook runs it on every prompt,
        // and cleaning loads every installed tool
        if matches!(
            self.cli.command,
            Commands::Install(_) | Commands::Outdated(_) | Commands::Regen(_) | Commands::Status(_)
        ) && self.env.load_config()?.settings.auto_clean
        {
            debug!("Auto-clean enabled, starting clean");

            // Skip prompts!
            self.cli.yes = true;

            internal_clean(
                self,
                &CleanArgs {
                    target: CleanTarget::All,
                    days: 30, // Doesn't inherit clap defaults
                },
            )
            .await?;
        }

        self.console.flush_json()?;
        self.console.out.flush()?;
        self.console.err.flush()?;

        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;

    #[test]
    fn log_level_defaults_by_command() {
        let default_level = |args: &[&str]| {
            let mut cli = CLI::try_parse_from(args).unwrap();

            // May be set by the environment running the tests
            cli.log = None;
            cli.log_level().to_string()
        };

        for args in [
            &["proto", "run", "node"][..],
            &["proto", "exec", "node", "--", "node"],
            &["proto", "shell", "node"],
            &["proto", "bin", "node"],
        ] {
            assert_eq!(default_level(args), "warn", "{args:?}");
        }

        assert_eq!(default_level(&["proto", "completions"]), "off");
        assert_eq!(default_level(&["proto", "status"]), "info");
        assert_eq!(default_level(&["proto", "activate", "zsh"]), "info");
    }

    #[test]
    fn log_level_prefers_explicit_level() {
        let cli = CLI::try_parse_from(["proto", "--log", "debug", "run", "node"]).unwrap();

        assert_eq!(cli.log_level().to_string(), "debug");

        let cli = CLI::try_parse_from(["proto", "--log", "off", "status"]).unwrap();

        assert_eq!(cli.log_level().to_string(), "off");
    }

    #[test]
    fn only_cleans_leftovers_in_commands_that_arent_run_all_the_time() {
        for args in [
            &["proto", "activate", "zsh"][..],
            &["proto", "bin", "node"],
            &["proto", "exec", "node", "--", "node"],
            &["proto", "run", "node"],
        ] {
            let cli = CLI::try_parse_from(args).unwrap();

            assert!(!should_clean_leftovers(&cli), "{args:?}");
        }

        for args in [
            &["proto", "install"][..],
            &["proto", "regen"],
            &["proto", "setup"],
            &["proto", "status"],
            &["proto", "upgrade"],
        ] {
            let cli = CLI::try_parse_from(args).unwrap();

            assert!(should_clean_leftovers(&cli), "{args:?}");
        }
    }

    #[test]
    fn version_checks_never_corrupt_protocol_stdout() {
        // Renders to stderr, so the notice can't corrupt the shell session
        let shell = CLI::try_parse_from(["proto", "shell", "--shell", "bash"]).unwrap();
        assert!(should_check_for_new_version(&shell));

        let status = CLI::try_parse_from(["proto", "status"]).unwrap();
        assert!(should_check_for_new_version(&status));

        let mcp = CLI::try_parse_from(["proto", "mcp"]).unwrap();
        assert!(!should_check_for_new_version(&mcp));

        let mcp_info = CLI::try_parse_from(["proto", "mcp", "--info"]).unwrap();
        assert!(should_check_for_new_version(&mcp_info));

        // Excluded by command, as the notice is just noise when passing
        // through to another tool
        let run = CLI::try_parse_from(["proto", "run", "node"]).unwrap();
        assert!(!should_check_for_new_version(&run));

        let exec = CLI::try_parse_from(["proto", "exec", "--", "node"]).unwrap();
        assert!(!should_check_for_new_version(&exec));

        // The nu hook requests JSON, which is reporter owned, but the
        // output is still evaluated by the shell
        let deactivate =
            CLI::try_parse_from(["proto", "deactivate", "nu", "--reporter", "json"]).unwrap();
        assert!(!should_check_for_new_version(&deactivate));
    }
}

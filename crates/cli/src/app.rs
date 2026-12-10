use crate::commands::{
    ActivateArgs, AliasArgs, BinArgs, CleanArgs, CompletionsArgs, DeactivateArgs, DiagnoseArgs,
    ExecArgs, InstallArgs, LockArgs, McpArgs, MigrateArgs, OutdatedArgs, PinArgs, RegenArgs,
    RunArgs, SetupArgs, ShellArgs, StatusArgs, TrustArgs, UnaliasArgs, UninstallArgs, UnpinArgs,
    UntrustArgs, UpgradeArgs, VersionsArgs,
    debug::{DebugConfigArgs, DebugEnvArgs},
    plugin::{PluginAddArgs, PluginInfoArgs, PluginListArgs, PluginRemoveArgs, PluginSearchArgs},
};
use ai_env::AiAgent;
use clap::builder::styling::{Color, Style, Styles};
use clap::{Parser, Subcommand, ValueEnum};
use proto_core::{ConfigMode, reporter::ReporterFormat};
use starbase_styles::color::Color as ColorType;
use std::{
    env,
    fmt::{Display, Error, Formatter},
    io::{self, IsTerminal},
    path::PathBuf,
    sync::OnceLock,
};

fn is_agent_driven_with(agent: Option<AiAgent>, has_terminal: bool) -> bool {
    agent.is_some_and(|agent| !agent.is_human_possible() || !has_terminal)
}

/// Return true if an AI agent is running this process. Some environments,
/// like Cursor's integrated terminal and Replit, are detected as an agent
/// for every command, including those that a person types, so in these, an
/// agent must be evident: no terminal attached to stdout or stderr, as
/// agents capture output through pipes.
pub fn is_agent_driven() -> bool {
    static AGENT_DRIVEN: OnceLock<bool> = OnceLock::new();

    *AGENT_DRIVEN.get_or_init(|| {
        is_agent_driven_with(
            ai_env::is_ai_agent().then(ai_env::detect_agent),
            io::stdout().is_terminal() || io::stderr().is_terminal(),
        )
    })
}

fn default_reporter() -> ReporterFormat {
    if is_agent_driven() {
        ReporterFormat::Ndjson
    } else {
        ReporterFormat::Text
    }
}

#[derive(ValueEnum, Clone, Debug, Default)]
pub enum AppTheme {
    #[default]
    Dark,
    Light,
}

#[derive(ValueEnum, Clone, Debug, Default)]
pub enum LogLevel {
    Off,
    Error,
    Warn,
    #[default]
    Info,
    Debug,
    Trace,
    Verbose,
}

impl LogLevel {
    pub fn is_verbose(&self) -> bool {
        matches!(self, Self::Verbose)
    }
}

impl Display for LogLevel {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), Error> {
        write!(
            f,
            "{}",
            match self {
                LogLevel::Off => "off",
                LogLevel::Error => "error",
                LogLevel::Warn => "warn",
                LogLevel::Info => "info",
                LogLevel::Debug => "debug",
                // Must map to tracing levels
                LogLevel::Trace | LogLevel::Verbose => "trace",
            }
        )?;

        Ok(())
    }
}

fn fg(ty: ColorType) -> Style {
    Style::new().fg_color(Some(Color::from(ty as u8)))
}

fn create_styles() -> Styles {
    Styles::default()
        .error(fg(ColorType::Red))
        .header(Style::new().bold())
        .invalid(fg(ColorType::Yellow))
        .literal(fg(ColorType::Pink)) // args, options, etc
        .placeholder(fg(ColorType::GrayLight))
        .usage(fg(ColorType::Purple).bold())
        .valid(fg(ColorType::Green))
}

#[derive(Clone, Debug, Parser)]
#[command(
    name = "proto",
    version,
    about,
    long_about = None,
    disable_help_subcommand = true,
    propagate_version = true,
    next_line_help = false,
    styles = create_styles()
)]
pub struct App {
    #[arg(
        value_enum,
        long,
        short = 'c',
        global = true,
        env = "PROTO_CONFIG_MODE",
        help = "Mode in which to load configuration"
    )]
    pub config_mode: Option<ConfigMode>,

    #[arg(
        long,
        global = true,
        env = "PROTO_DUMP",
        help = "Dump a trace profile to the working directory"
    )]
    pub dump: bool,

    #[arg(
        value_enum,
        long,
        short = 'l',
        global = true,
        env = "PROTO_LOG",
        help = "Lowest log level to output (default: warn when running a tool, otherwise info)"
    )]
    pub log: Option<LogLevel>,

    #[arg(
        long,
        global = true,
        env = "PROTO_LOG_FILE",
        help = "Path to a file to write logs to"
    )]
    pub log_file: Option<PathBuf>,

    #[arg(
        long,
        global = true,
        env = "PROTO_JSON",
        help = "Print output as JSON (when applicable)"
    )]
    pub json: bool,

    #[arg(
        long,
        global = true,
        env = "PROTO_OTEL",
        help = "Export traces and metrics over OTLP using OTEL_EXPORTER_OTLP_* settings"
    )]
    pub otel: bool,

    #[arg(
        long,
        global = true,
        env = "PROTO_OTEL_LOGS",
        help = "Export tracing events as OTLP logs using OTEL_EXPORTER_OTLP_* settings"
    )]
    pub otel_logs: bool,

    #[arg(
        long,
        global = true,
        env = "PROTO_OTEL_SERVICE_NAME",
        help = "Service name to report when OTLP tracing is enabled"
    )]
    pub otel_service_name: Option<String>,

    #[arg(
        value_enum,
        long,
        short = 'r',
        global = true,
        env = "PROTO_REPORTER",
        help = "Print output in a specific format"
    )]
    pub reporter: Option<ReporterFormat>,

    #[arg(
        value_enum,
        default_value_t,
        long,
        short = 't',
        global = true,
        env = "PROTO_THEME",
        help = "Terminal theme to print with"
    )]
    pub theme: AppTheme,

    #[arg(
        long,
        short = 'y',
        global = true,
        env = "PROTO_YES",
        help = "Avoid all interactive prompts and use defaults"
    )]
    pub yes: bool,

    #[command(subcommand)]
    pub command: Commands,
}

/// Who owns the stdout stream for the current command invocation.
///
/// Reporter-owned commands write formatted output to stdout. Every other
/// owner reserves stdout for its protocol payload and routes reporter output
/// to stderr.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StdoutOwner {
    Reporter,
    ShellCode,
    CompletionCode,
    McpStdio,
    ToolProcess,
}

impl App {
    pub fn is_reporter_explicit(&self) -> bool {
        self.json || self.reporter.is_some()
    }

    pub fn stdout_owner(&self) -> StdoutOwner {
        match &self.command {
            Commands::Activate(ActivateArgs { export, .. })
            | Commands::Deactivate(DeactivateArgs { export, .. }) => {
                if self.is_reporter_explicit() && self.reporter_format().is_json() && !export {
                    StdoutOwner::Reporter
                } else {
                    StdoutOwner::ShellCode
                }
            }
            Commands::Completions(_) => StdoutOwner::CompletionCode,
            Commands::Mcp(args) => {
                if args.info {
                    StdoutOwner::Reporter
                } else {
                    StdoutOwner::McpStdio
                }
            }
            // Stdout belongs to the tool we're executing, so everything we
            // write, errors included, must go to stderr instead
            Commands::Exec(_) | Commands::Run(_) | Commands::Shell(_) => StdoutOwner::ToolProcess,
            _ => StdoutOwner::Reporter,
        }
    }

    pub fn reporter_format(&self) -> ReporterFormat {
        match self.reporter {
            Some(format) if format.is_json() => format,
            _ if self.json => ReporterFormat::Json,
            Some(format) => format,
            None => default_reporter(),
        }
    }

    /// The configured log level, otherwise the default for the current command.
    pub fn log_level(&self) -> LogLevel {
        if let Some(level) = &self.log {
            return level.clone();
        }

        match &self.command {
            // Their stderr belongs to the tool being executed, or is read by
            // scripts, so only write what the user must know about
            Commands::Bin(_) | Commands::Exec(_) | Commands::Run(_) | Commands::Shell(_) => {
                LogLevel::Warn
            }
            // The output is evaluated by the shell
            Commands::Completions(_) => LogLevel::Off,
            _ => LogLevel::Info,
        }
    }

    pub fn setup_env_vars(&self) {
        unsafe {
            // Always set, as a tool's child `proto` processes inherit it
            env::set_var("PROTO_APP_LOG", self.log_level().to_string());
            env::set_var("PROTO_VERSION", env!("CARGO_PKG_VERSION"));

            if let Ok(value) = env::var("PROTO_DEBUG_COMMAND") {
                env::set_var("WARPGATE_DEBUG_COMMAND", value);
            }

            if let Ok(value) = env::var("PROTO_GITHUB_TOKEN") {
                env::set_var("WARPGATE_GITHUB_TOKEN", value);
            }

            env::set_var(
                "STARBASE_THEME",
                match self.theme {
                    AppTheme::Dark => "dark",
                    AppTheme::Light => "light",
                },
            );

            // Disable ANSI colors in JSON output
            if self.reporter_format().is_json() {
                env::set_var("NO_COLOR", "1");
                env::remove_var("FORCE_COLOR");
            }
        }
    }
}

#[derive(Clone, Debug, Subcommand)]
pub enum Commands {
    #[command(
        name = "activate",
        about = "Activate proto for the current shell session by prepending tool directories to PATH and setting environment variables.",
        long_about = "Activate proto for the current shell session by prepending tool directories to PATH and setting environment variables.\n\nThis should be ran within your shell profile.\nLearn more: https://moonrepo.dev/docs/proto/workflows"
    )]
    Activate(ActivateArgs),

    #[command(
        alias = "a",
        name = "alias",
        about = "Add an alias to a tool.",
        long_about = "Add an alias to a tool, that maps to a specific version, or another alias."
    )]
    Alias(AliasArgs),

    #[command(
        name = "bin",
        about = "Display the absolute path to a tool's executable(s).",
        long_about = "Display the absolute path to a tool's executable(s). If no version is provided,\nit will be detected from the current environment."
    )]
    Bin(BinArgs),

    #[command(
        name = "clean",
        about = "Clean the ~/.proto directory by removing stale tools, plugins, and files."
    )]
    Clean(CleanArgs),

    #[command(
        name = "completions",
        about = "Generate command completions for your current shell."
    )]
    Completions(CompletionsArgs),

    #[command(
        name = "deactivate",
        about = "Deactivate proto for the current shell session by reverting a previous activation.",
        long_about = "Deactivate proto for the current shell session by unsetting environment variables, removing shell aliases, and restoring PATH.\n\nThis reverses what `proto activate` applied. Prefer calling the `proto_deactivate` shell function, as it also unregisters the activation hook.\nLearn more: https://moonrepo.dev/docs/proto/workflows"
    )]
    Deactivate(DeactivateArgs),

    #[command(name = "debug", about = "Debug the current proto environment.")]
    Debug {
        #[command(subcommand)]
        command: DebugCommands,
    },

    #[command(
        alias = "doctor",
        name = "diagnose",
        about = "Diagnose potential issues with your proto installation."
    )]
    Diagnose(DiagnoseArgs),

    #[command(
        alias = "x",
        name = "exec",
        about = "Initialize a list of tools into the environment and execute an arbitrary command."
    )]
    Exec(ExecArgs),

    #[command(
        aliases = ["i", "u", "use"],
        name = "install",
        about = "Download and install one or many tools.",
        long_about = "Download and install one or many tools by version into ~/.proto/tools.\n\nIf no arguments are provided, will install all tools configured in .prototools.\n\nIf a name argument is provided, will install a single tool by version."
    )]
    Install(InstallArgs),

    #[command(
        name = "lock",
        about = "Lock tool versions and checksums without installing them.",
        long_about = "Resolve the version of one or many tools, and record the checksum of their pre-built for one or many platforms in the lockfile, without installing them.\n\nIf no arguments are provided, will lock all tools configured in .prototools.\n\nIf a name argument is provided, will lock a single tool by version.\n\nBy default, tools are locked for the current platform, and every platform that already has a record for the tool. Use --platform to lock other platforms instead."
    )]
    Lock(LockArgs),

    #[command(
        name = "mcp",
        about = "Start an MCP server to handle tool, resource, and prompt requests for AI agents."
    )]
    Mcp(McpArgs),

    #[command(
        name = "migrate",
        about = "Migrate breaking changes for the proto installation."
    )]
    Migrate(MigrateArgs),

    #[command(
        alias = "o",
        name = "outdated",
        about = "Check if configured tool versions are out of date."
    )]
    Outdated(OutdatedArgs),

    #[command(
        alias = "p",
        name = "pin",
        about = "Pin a global or local version of a tool.",
        long_about = "Pin a version of a tool globally to ~/.proto/.prototools, or locally to ./.prototools."
    )]
    Pin(PinArgs),

    #[command(
        alias = "tool", // Deprecated
        name = "plugin",
        about = "Operations for managing tool plugins."
    )]
    Plugin {
        #[command(subcommand)]
        command: PluginCommands,
    },

    #[command(name = "regen", about = "Regenerate shims and optionally relink bins.")]
    Regen(RegenArgs),

    #[command(
        alias = "r",
        name = "run",
        about = "Run a tool after detecting a version from the environment.",
        long_about = "Run a tool after detecting a version from the environment. In order of priority,\na version will be resolved from a provided CLI argument, a PROTO_VERSION environment variable,\na local version file (.prototools), and lastly a global version file (~/.proto/tools).\n\nIf no version can be found, the program will exit with an error."
    )]
    Run(RunArgs),

    #[command(
        name = "setup",
        about = "Setup proto for your current shell by injecting exports and updating PATH."
    )]
    Setup(SetupArgs),

    #[command(
        aliases = ["sh", "session"],
        name = "shell",
        about = "Initialize a list of tools into the environment and start an interactive shell session."
    )]
    Shell(ShellArgs),

    #[command(
        name = "status",
        about = "List all configured tools and their current installation status."
    )]
    Status(StatusArgs),

    #[command(
        name = "trust",
        about = "Trust a config file, or the config files within a directory.",
        long_about = "Trust a config file, or the config files within a directory, so that their security-sensitive settings, like environment variables, shell aliases, and plugins, are applied. Local configs are untrusted by default, as they may come from a cloned repository.\n\nTrusting a directory also trusts its sub-directories. Trust is recorded by path, so it's not affected by changes to the configs, and a different repository cloned later at a trusted path is trusted too. Trust for paths that no longer exist is removed by this command, and by proto clean.\n\nAll configs are trusted when running in CI (when the CI environment variable is set), and within the directories listed in the PROTO_TRUSTED_PATHS environment variable, which must be absolute paths.\n\nTo trust configs without running this command, list directories in the settings.trust.paths setting, or trust every config with the settings.trust.dangerously-allow-all setting. Both are only applied from the user (~/.prototools) and global (~/.proto/.prototools) configs. The user config is only read within the home directory (with symlinks resolved), so use the global config for directories outside of it."
    )]
    Trust(TrustArgs),

    #[command(alias = "ua", name = "unalias", about = "Remove an alias from a tool.")]
    Unalias(UnaliasArgs),

    #[command(
        alias = "ui",
        name = "uninstall",
        about = "Uninstall a tool.",
        long_about = "Uninstall a tool and remove the installation from ~/.proto/tools."
    )]
    Uninstall(UninstallArgs),

    #[command(
        alias = "uv",
        name = "unpin",
        about = "Unpin a global or local version of a tool."
    )]
    Unpin(UnpinArgs),

    #[command(
        name = "untrust",
        about = "Remove trust from a config file or directory, so that the security-sensitive settings of the config files are ignored."
    )]
    Untrust(UntrustArgs),

    #[command(
        alias = "up",
        name = "upgrade",
        about = "Upgrade proto to the latest version."
    )]
    Upgrade(UpgradeArgs),

    #[command(
        alias = "vs",
        name = "versions",
        about = "List available versions for a tool.",
        long_about = "List available versions for a tool by resolving versions from the tool's remote release manifest."
    )]
    Versions(VersionsArgs),
}

#[derive(Clone, Debug, Subcommand)]
pub enum DebugCommands {
    #[command(
        name = "config",
        about = "Debug all loaded .prototools config's for the current directory."
    )]
    Config(DebugConfigArgs),

    #[command(name = "env", about = "Debug the current proto environment and store.")]
    Env(DebugEnvArgs),
}

#[derive(Clone, Debug, Subcommand)]
pub enum PluginCommands {
    #[command(
        name = "add",
        about = "Add a plugin.",
        long_about = "Add a plugin to a .prototools config file."
    )]
    Add(PluginAddArgs),

    #[command(
        name = "info",
        about = "Display information about an installed plugin and its inventory."
    )]
    Info(PluginInfoArgs),

    #[command(
        name = "list",
        about = "List all configured and built-in plugins, and optionally include inventory."
    )]
    List(PluginListArgs),

    #[command(
        name = "remove",
        about = "Remove a plugin.",
        long_about = "Remove a plugin from a .prototools config file."
    )]
    Remove(PluginRemoveArgs),

    #[command(
        name = "search",
        about = "Search for available plugins provided by the community."
    )]
    Search(PluginSearchArgs),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_an_agent() {
        assert!(!is_agent_driven_with(None, false));
        assert!(!is_agent_driven_with(None, true));
    }

    #[test]
    fn trusts_agents_with_a_terminal() {
        for agent in [
            AiAgent::Claude,
            AiAgent::Codex,
            AiAgent::CursorCli,
            AiAgent::Unknown,
        ] {
            assert!(is_agent_driven_with(Some(agent), true));
            assert!(is_agent_driven_with(Some(agent), false));
        }
    }

    #[test]
    fn requires_evidence_for_editor_environments() {
        // A person typing in the terminal
        assert!(!is_agent_driven_with(Some(AiAgent::Cursor), true));
        assert!(!is_agent_driven_with(Some(AiAgent::Replit), true));

        // An agent capturing output
        assert!(is_agent_driven_with(Some(AiAgent::Cursor), false));
        assert!(is_agent_driven_with(Some(AiAgent::Replit), false));
    }
}

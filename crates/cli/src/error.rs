#![allow(unused_assignments)]

use miette::Diagnostic;
use proto_core::flow::link::ProtoLinkError;
use proto_core::flow::lock::ProtoLockError;
use proto_core::flow::manage::ProtoManageError;
use proto_core::flow::resolve::ProtoResolveError;
use proto_core::layout::ProtoLayoutError;
use proto_core::warpgate::{WarpgateHttpClientError, WarpgatePluginError};
use proto_core::{IdError, PROTO_CONFIG_NAME, ProtoConfigError, ProtoEnvError, ProtoToolError};
use starbase_console::ConsoleError;
use starbase_shell::ShellError;
use starbase_styles::{Style, Stylize};
use starbase_utils::fs::FsError;
use std::path::PathBuf;
use thiserror::Error;

// Convention: <command><action><component>

#[derive(Error, Debug, Diagnostic)]
pub enum ProtoCliError {
    #[diagnostic(transparent)]
    #[error(transparent)]
    Config(#[from] Box<ProtoConfigError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Console(#[from] Box<ConsoleError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Env(#[from] Box<ProtoEnvError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Fs(#[from] Box<FsError>),

    #[error(transparent)]
    Http(#[from] Box<reqwest::Error>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    HttpClient(#[from] Box<WarpgateHttpClientError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Id(#[from] Box<IdError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Layout(#[from] Box<ProtoLayoutError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Link(#[from] Box<ProtoLinkError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Lock(#[from] Box<ProtoLockError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Manage(#[from] Box<ProtoManageError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Plugin(#[from] Box<WarpgatePluginError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Resolve(#[from] Box<ProtoResolveError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Shell(#[from] Box<ShellError>),

    #[diagnostic(transparent)]
    #[error(transparent)]
    Tool(#[from] Box<ProtoToolError>),

    #[diagnostic(code(proto::no_configured_tools))]
    #[error("No tools have been configured in {}.", PROTO_CONFIG_NAME.style(Style::File))]
    NoConfiguredTools,

    #[diagnostic(code(proto::missing_tools_config))]
    #[error(
        "No {} has been found in current directory. Attempted to find at {}.",
        PROTO_CONFIG_NAME.style(Style::File),
        .path.style(Style::Path),
    )]
    MissingToolsConfigInCwd { path: PathBuf },

    #[diagnostic(
        code(proto::tool_requirements_cycle),
        help = "Remove one of these tools from the requires setting of the other's [tools.*] config."
    )]
    #[error("Tool requirements form a cycle: {cycle}")]
    ToolRequirementsCycle { cycle: String },

    // ALIAS
    #[diagnostic(code(proto::commands::alias::invalid))]
    #[error(
        "Invalid alias name {}, as it's read as a version instead of an alias (like {}, {}, or {}). Use words instead, like {} or {}.",
        .alias.style(Style::Id),
        "v1".style(Style::Id),
        "x".style(Style::Id),
        "canary".style(Style::Id),
        "work".style(Style::Id),
        "lts-20".style(Style::Id),
    )]
    AliasInvalidName { alias: String },

    #[diagnostic(code(proto::commands::alias::no_mapping))]
    #[error("Cannot map an alias to itself.")]
    AliasNoMatchingToVersion,

    // EXEC
    #[diagnostic(code(proto::commands::exec::missing_command))]
    #[error(
        "A command is required for execution. The command and its arguments can be passed after {}.",
        "--".style(Style::Shell)
    )]
    ExecMissingCommand,

    // INSTALL
    #[diagnostic(
        code(proto::commands::install::requirements_not_met),
        help("Try configuring a version of the required tool in .prototools")
    )]
    #[error(
        "{} requires {} to function correctly, but it has not been installed.",
        .tool,
        .requires.style(Style::Id)
    )]
    InstallRequirementsNotMet { tool: String, requires: String },

    // LOCK
    #[diagnostic(
        code(proto::commands::lock::immutable_lockfile),
        help = "Unset the PROTO_IMMUTABLE_LOCKFILE environment variable to lock tools."
    )]
    #[error("Unable to lock tools, as the lockfile is immutable.")]
    LockImmutableLockfile,

    #[diagnostic(
        code(proto::commands::lock::missing_lockfile),
        help = "Enable a lockfile with the lockfile setting in .prototools."
    )]
    #[error("Unable to lock tools, as a lockfile has not been enabled.")]
    LockMissingLockfile,

    // MIGRATE
    #[diagnostic(code(proto::commands::migrate::unknown))]
    #[error("Unknown migration operation {}.", .op.style(Style::Symbol))]
    MigrateUnknownOperation { op: String },

    // PLUGIN
    #[diagnostic(code(proto::commands::plugin::reserved_id))]
    #[error(
        "Unable to add plugin, {} is reserved for proto's own plugin, which cannot be replaced.",
        .id.style(Style::Id),
    )]
    PluginReservedId { id: String },

    // RUN
    #[diagnostic(
        code(proto::commands::run::fallback_loop),
        help(
            "This typically means the executable resolves back to a proto shim -- for example a version manager shim on PATH, or another proto store on PATH whose HOME or PROTO_HOME differs from the current one."
        )
    )]
    #[error(
        "Unable to run {tool}, as the global executable at {} re-entered proto for the same tool, which would loop indefinitely.\nDetected via the inherited {} environment variable.",
        .path.style(Style::Path),
        "PROTO_INTERNAL_RUN_FALLBACK".style(Style::Property),
    )]
    RunFallbackLoop { tool: String, path: PathBuf },

    #[diagnostic(code(proto::commands::run::missing_alternate_binary))]
    #[error(
        "Unable to run, alternate binary {} does not exist. Attempted to find at {}.",
        .bin.style(Style::File),
        .path.style(Style::Path),
    )]
    RunMissingAltBin { bin: String, path: PathBuf },

    #[diagnostic(code(proto::commands::run::missing_tool))]
    #[error(
        "This project requires {tool} {}, but this version has not been installed. Install it with {}, or enable the {} setting to automatically install missing versions!",
        .version.style(Style::Hash),
        .command.style(Style::Shell),
        "auto-install".style(Style::Property),
    )]
    RunMissingTool {
        tool: String,
        version: String,
        command: String,
    },

    #[diagnostic(code(proto::commands::run::missing_tool))]
    #[error(
        "This project requires {tool} {} (detected from {}), but this version has not been installed. Install it with {}, or enable the {} setting to automatically install missing versions!",
        .version.style(Style::Hash),
        .path.style(Style::Path),
        .command.style(Style::Shell),
        "auto-install".style(Style::Property),
    )]
    RunMissingToolWithSource {
        tool: String,
        version: String,
        command: String,
        path: PathBuf,
    },

    #[diagnostic(code(proto::commands::run::no_self_upgrade))]
    #[error(
        "Self upgrading {} is not supported in proto, as it conflicts with proto's managed inventory.\nUse {} instead to upgrade to the latest version.",
        .tool,
        .command.style(Style::Shell)
    )]
    RunNoSelfUpgrade { command: String, tool: String },

    // SHELL
    #[diagnostic(code(proto::commands::shell::unsupported_powershell))]
    #[error(
        "PowerShell (powershell.exe) does not support interactive shells. Try using pwsh (pwsh.exe) instead by passing {}.",
        "--shell pwsh".style(Style::Shell)
    )]
    ShellPowerShellNotSupported,

    // UNINSTALL
    #[diagnostic(
        code(proto::commands::uninstall::install_in_progress),
        help = "Try again once the install has finished."
    )]
    #[error(
        "Unable to uninstall all versions of {tool}, as a version is currently being installed by another process."
    )]
    UninstallAllInstallInProgress { tool: String },

    // UPGRADE
    #[diagnostic(code(proto::commands::upgrade::failed))]
    #[error("Failed to upgrade proto, {} binary could not be located after download!", .bin.style(Style::Shell))]
    UpgradeFailed { bin: String },

    #[diagnostic(
        code(proto::commands::upgrade::unmanaged),
        help = "Upgrade it with the package manager that installed it, or reinstall proto with an install script from https://moonrepo.dev/docs/proto/install"
    )]
    #[error(
        "Unable to upgrade proto, as the running executable {} is outside of {}, where proto upgrades itself.",
        .exe.style(Style::Path),
        .bin_dir.style(Style::Path),
    )]
    UpgradeUnmanagedExe { exe: PathBuf, bin_dir: PathBuf },

    #[diagnostic(
        code(proto::commands::upgrade::verify_failed),
        help = "The current binaries were kept."
    )]
    #[error(
        "Failed to upgrade proto, as the new executable {} didn't run as version {}: {}",
        .exe.style(Style::Path),
        .version.style(Style::Hash),
        .reason
    )]
    UpgradeVerifyFailed {
        exe: PathBuf,
        version: String,
        reason: String,
    },

    #[diagnostic(code(proto::commands::upgrade::offline))]
    #[error("Upgrading proto requires an internet connection!")]
    UpgradeRequiresInternet,

    #[diagnostic(
        code(proto::commands::upgrade::fetch_version_failed),
        help = "Can you connect to github.com?"
    )]
    #[error("Failed to fetch the latest available version.")]
    FailedToFetchVersion,

    #[diagnostic(
        code(proto::commands::upgrade::invalid_version),
        help = "Is a proxy or firewall changing the responses from github.com?"
    )]
    #[error("The latest available version of proto isn't a valid version.")]
    InvalidLatestVersion,
}

impl From<ProtoConfigError> for ProtoCliError {
    fn from(e: ProtoConfigError) -> ProtoCliError {
        ProtoCliError::Config(Box::new(e))
    }
}

impl From<ConsoleError> for ProtoCliError {
    fn from(e: ConsoleError) -> ProtoCliError {
        ProtoCliError::Console(Box::new(e))
    }
}

impl From<ProtoEnvError> for ProtoCliError {
    fn from(e: ProtoEnvError) -> ProtoCliError {
        ProtoCliError::Env(Box::new(e))
    }
}

impl From<FsError> for ProtoCliError {
    fn from(e: FsError) -> ProtoCliError {
        ProtoCliError::Fs(Box::new(e))
    }
}

impl From<IdError> for ProtoCliError {
    fn from(e: IdError) -> ProtoCliError {
        ProtoCliError::Id(Box::new(e))
    }
}

impl From<reqwest::Error> for ProtoCliError {
    fn from(e: reqwest::Error) -> ProtoCliError {
        ProtoCliError::Http(Box::new(e))
    }
}

impl From<WarpgateHttpClientError> for ProtoCliError {
    fn from(e: WarpgateHttpClientError) -> ProtoCliError {
        ProtoCliError::HttpClient(Box::new(e))
    }
}

impl From<ProtoLayoutError> for ProtoCliError {
    fn from(e: ProtoLayoutError) -> ProtoCliError {
        ProtoCliError::Layout(Box::new(e))
    }
}

impl From<ProtoLinkError> for ProtoCliError {
    fn from(e: ProtoLinkError) -> ProtoCliError {
        ProtoCliError::Link(Box::new(e))
    }
}

impl From<ProtoLockError> for ProtoCliError {
    fn from(e: ProtoLockError) -> ProtoCliError {
        ProtoCliError::Lock(Box::new(e))
    }
}

impl From<WarpgatePluginError> for ProtoCliError {
    fn from(e: WarpgatePluginError) -> ProtoCliError {
        ProtoCliError::Plugin(Box::new(e))
    }
}

impl From<ProtoResolveError> for ProtoCliError {
    fn from(e: ProtoResolveError) -> ProtoCliError {
        ProtoCliError::Resolve(Box::new(e))
    }
}

impl From<ProtoManageError> for ProtoCliError {
    fn from(e: ProtoManageError) -> ProtoCliError {
        ProtoCliError::Manage(Box::new(e))
    }
}

impl From<ProtoToolError> for ProtoCliError {
    fn from(e: ProtoToolError) -> ProtoCliError {
        ProtoCliError::Tool(Box::new(e))
    }
}

impl From<ShellError> for ProtoCliError {
    fn from(e: ShellError) -> ProtoCliError {
        ProtoCliError::Shell(Box::new(e))
    }
}

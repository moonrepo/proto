use crate::app::{App as CLI, Commands};
use crate::helpers::fetch_latest_version;
use proto_core::{
    ConfigMode, PROTO_CONFIG_NAME, ProtoConfigFile, ProtoEnvironment, TrustState,
    UntrustedPluginRecord, Version, is_offline, now, reporter::ProtoConsole,
};
use proto_shim::get_exe_file_name;
use starbase_styles::color;
use starbase_utils::fs;
use std::env;
use std::time::Duration;
use tracing::{debug, instrument, warn};

// STARTUP

#[instrument]
pub fn detect_proto_env(cli: &CLI) -> miette::Result<ProtoEnvironment> {
    #[cfg(debug_assertions)]
    let mut env = if let Ok(sandbox) = env::var("PROTO_SANDBOX") {
        ProtoEnvironment::new_testing(&std::path::PathBuf::from(&sandbox))?
    } else {
        ProtoEnvironment::new()?
    };

    #[cfg(not(debug_assertions))]
    let mut env = ProtoEnvironment::new()?;

    env.otel_enabled = cli.otel;
    env.config_mode = cli.config_mode.unwrap_or(match cli.command {
        Commands::Activate(_)
        | Commands::Install(_)
        | Commands::Lock(_)
        | Commands::Outdated(_)
        | Commands::Status(_) => ConfigMode::Upwards,
        _ => ConfigMode::UpwardsGlobal,
    });

    Ok(env)
}

// Temporary!
#[instrument]
pub fn remove_proto_shims(env: &ProtoEnvironment) -> miette::Result<()> {
    for shim_name in [get_exe_file_name("proto"), get_exe_file_name("proto-shim")] {
        let shim_path = env.store.shims_dir.join(shim_name);

        if shim_path.exists() {
            let _ = fs::remove_file(shim_path);
        }
    }

    Ok(())
}

// ANALYZE

#[instrument]
pub fn load_proto_configs(env: &ProtoEnvironment) -> miette::Result<()> {
    debug!(
        working_dir = ?env.working_dir,
        "Loading configuration in {} mode",
        env.config_mode.to_string()
    );

    env.load_config()?;

    Ok(())
}

pub fn format_untrusted_config_warning(file: &ProtoConfigFile) -> String {
    format!(
        "Config {} has not been trusted, so its security-sensitive settings ({}) were ignored. Review the config, then trust it with {}",
        color::path(&file.path),
        file.sensitive
            .iter()
            .map(color::property)
            .collect::<Vec<_>>()
            .join(", "),
        color::shell(format!("proto trust {}", file.path.display())),
    )
}

pub fn format_untrusted_plugin_warning(plugin: &UntrustedPluginRecord) -> String {
    format!(
        "Override {} for {} in {} not used, as the config is not trusted. Run {} to use it.",
        color::url(plugin.get_display_locator()),
        color::id(plugin.context.as_str()),
        color::path(&plugin.config),
        color::shell(format!("proto trust {}", plugin.config.display())),
    )
}

#[instrument]
pub fn warn_untrusted_configs(env: &ProtoEnvironment) -> miette::Result<()> {
    // Only the configs that apply to the current config mode
    for file in env.load_config_files()? {
        if file.trust == TrustState::Untrusted {
            warn!("{}", format_untrusted_config_warning(file));
        }
    }

    Ok(())
}

pub fn format_ignored_trust_settings_warning(
    env: &ProtoEnvironment,
    file: &ProtoConfigFile,
) -> String {
    format!(
        "Config {} configures {}, which was ignored, as a config can't trust itself. Trust settings are only applied from the user config ({}) and the global config ({}).",
        color::path(&file.path),
        color::property("settings.trust"),
        color::path(env.home_dir.join(PROTO_CONFIG_NAME)),
        color::path(env.store.dir.join(PROTO_CONFIG_NAME)),
    )
}

#[instrument]
pub fn warn_ignored_trust_settings(env: &ProtoEnvironment) -> miette::Result<()> {
    // Only the configs that apply to the current config mode
    for file in env.load_config_files()? {
        if file.trust_settings_ignored {
            warn!("{}", format_ignored_trust_settings_warning(env, file));
        }
    }

    Ok(())
}

// EXECUTE

#[instrument]
pub fn clean_proto_backups(env: &ProtoEnvironment) -> miette::Result<()> {
    for bin_name in [get_exe_file_name("proto"), get_exe_file_name("proto-shim")] {
        let backup_path = env.store.bin_dir.join(format!("{bin_name}.backup"));

        if backup_path.exists() {
            let _ = fs::remove_file(backup_path);
        }
    }

    Ok(())
}

#[instrument(skip(console))]
pub async fn check_for_new_version(
    env: &ProtoEnvironment,
    console: &ProtoConsole,
    local_version: &Version,
) -> miette::Result<()> {
    if
    // Don't check when running tests
    env.test_only ||
        // Or when explicitly disabled
        env::var("PROTO_VERSION_CHECK").is_ok_and(|var| var == "0" || var == "false")
    {
        return Ok(());
    }

    // Only check every 12 hours instead of every invocation
    let cache_file = env.store.temp_dir.join(".last-version-check");

    if cache_file.exists()
        && let Some(last_check) = fs::read_file(&cache_file)
            .ok()
            .and_then(|cache| cache.parse::<u128>().ok())
        && (last_check + Duration::from_secs(43200).as_millis()) > now()
    {
        return Ok(());
    }

    // Detecting this connects to multiple hosts, so only do it when a check
    // is due, and before saving the time, so that being offline doesn't
    // postpone the next check
    if is_offline() {
        return Ok(());
    }

    if let Err(error) = fs::write_file(&cache_file, now().to_string()) {
        // The check is only a notice, so a store that can't be written to,
        // like a read-only one, shouldn't fail the command
        debug!("Failed to save the time of the version check: {error}");
    }

    // Otherwise fetch and compare versions
    debug!(
        current_version = local_version.to_string(),
        "Checking for a new version of proto"
    );

    let Ok(remote_version) = fetch_latest_version(env).await else {
        return Ok(());
    };

    if local_version < &remote_version {
        debug!(
            latest_version = remote_version.to_string(),
            "Found a newer version"
        );

        if !console.out.is_quiet() {
            console.message(format!(
                "✨ There's a new version of proto available, <hash>{remote_version}</hash> (currently on <mutedlight>{local_version}</mutedlight>)",
            ))?;

            console.message(
                "✨ Run <shell>proto upgrade</shell> or install from <url>https://moonrepo.dev/docs/proto/install</url>",
            )?;
        }
    }

    Ok(())
}

use crate::components::{Issue, IssuesList};
use crate::error::ProtoCliError;
use crate::helpers::fetch_latest_version;
use crate::session::{ProtoSession, SessionResult};
use crate::utils::tool_record::sort_contexts_by_dependency;
use clap::Args;
use iocraft::prelude::{FlexDirection, View, element};
use proto_core::flow::resolve::is_valid_alias_name;
use proto_core::layout::Store;
use proto_core::{
    ConfigMode, Id, PROTO_CONFIG_NAME, PluginType, ProtoConfig, ProtoConfigFile, ToolContext,
    ToolSpec, TrustState, normalize_path,
};
use rustc_hash::FxHashMap;
use serde::Serialize;
use starbase_console::ui::*;
use starbase_shell::ShellType;
use starbase_utils::envx;
use std::collections::BTreeMap;
use std::env;
use std::path::PathBuf;
use tracing::instrument;

#[derive(Args, Clone, Debug)]
pub struct DiagnoseArgs {
    #[arg(long, help = "Shell to diagnose for")]
    shell: Option<ShellType>,
}

#[derive(Serialize)]
struct DiagnoseOutput {
    shell: String,
    shell_profile: PathBuf,
    errors: Vec<Issue>,
    warnings: Vec<Issue>,
    tips: Vec<String>,
}

#[instrument(skip(session))]
pub async fn diagnose(session: ProtoSession, args: DiagnoseArgs) -> SessionResult {
    let shell_type = match args.shell {
        Some(value) => value,
        None => ShellType::try_detect()?,
    };

    let mut tips = vec![];
    let paths = envx::paths();
    let errors = gather_errors(&session, &paths, &mut tips).await?;
    let warnings = gather_warnings(&session, &paths, &mut tips).await?;

    if session.is_json_format() {
        let shell = shell_type.build();
        let shell_path = session
            .env
            .store
            .load_preferred_profile()?
            .unwrap_or_else(|| shell.get_env_path(&session.env.home_dir));

        session.console.write_json_for_format(DiagnoseOutput {
            shell: shell_type.to_string(),
            shell_profile: shell_path,
            errors,
            warnings,
            tips,
        })?;

        return Ok(None);
    }

    if errors.is_empty() && warnings.is_empty() {
        session.console.notice(
            Variant::Success,
            "No issues detected with your proto installation!",
        )?;

        return Ok(None);
    }

    let has_errors = !errors.is_empty();
    let shell = shell_type.build();
    let shell_path = session
        .env
        .store
        .load_preferred_profile()?
        .unwrap_or_else(|| shell.get_env_path(&session.env.home_dir));

    session.console.render(element! {
        Container {
            View(margin_bottom: 1, flex_direction: FlexDirection::Column) {
                Entry(
                    name: "Shell",
                    value: element! {
                        StyledText(
                            content: shell_type.to_string(),
                            style: Style::Id,
                        )
                    }.into_any()
                )
                Entry(
                    name: "Shell profile",
                    value: element! {
                        StyledText(
                            content: shell_path.to_string_lossy(),
                            style: Style::Path,
                        )
                    }.into_any()
                )
            }
            #(if errors.is_empty() {
                None
            } else {
                Some(element! {
                    Section(title: "Errors", variant: Variant::Failure) {
                        IssuesList(issues: errors)
                    }
                })
            })
            #(if warnings.is_empty() {
                None
            } else {
                Some(element! {
                    Section(title: "Warnings", variant: Variant::Caution) {
                        IssuesList(issues: warnings)
                    }
                })
            })
            #(if tips.is_empty() {
                None
            } else {
                Some(element! {
                    Section(title: "Tips", variant: Variant::Info) {
                        List {
                            #(tips.into_iter().map(|tip| {
                                element! {
                                    ListItem {
                                        StyledText(content: tip)
                                    }
                                }
                            }))
                        }
                    }
                })
            })
        }
    })?;

    Ok(if has_errors { Some(1) } else { None })
}

async fn gather_errors(
    session: &ProtoSession,
    paths: &[PathBuf],
    _tips: &mut [String],
) -> Result<Vec<Issue>, ProtoCliError> {
    let mut errors = vec![];
    let mut has_shims_before_bins = false;
    let mut found_shims = false;
    let mut found_bin = false;

    for path in paths {
        if path == &session.env.store.shims_dir {
            found_shims = true;

            if !found_bin {
                has_shims_before_bins = true;
            }
        } else if path == &session.env.store.bin_dir {
            found_bin = true;
        }
    }

    if !has_shims_before_bins && found_shims && found_bin {
        errors.push(Issue {
            issue: format!(
                "Bin directory <path>{}</path> was found BEFORE the shims directory <path>{}</path> on <property>PATH</property>",
                session.env.store.bin_dir.display(),
                session.env.store.shims_dir.display(),
            ),
            resolution: Some(
                "Ensure the shims path comes before the bin path in your shell".into(),
            ),
            comment: Some(
                "Runtime version detection will not work correctly unless shims take priority".into(),
            ),
        });
    }

    Ok(errors)
}

async fn gather_warnings(
    session: &ProtoSession,
    paths: &[PathBuf],
    tips: &mut Vec<String>,
) -> Result<Vec<Issue>, ProtoCliError> {
    let mut warnings = vec![];

    let current_version = &session.cli_version;
    let latest_version = fetch_latest_version(&session.env).await?;

    if current_version < &latest_version {
        warnings.push(Issue {
            issue: format!(
                "Current proto version <version>{current_version}</version> is outdated, latest is <version>{latest_version}</version>",
            ),
            resolution: Some("Run <shell>proto upgrade</shell> to update".into()),
            comment: None,
        });
    }

    if env::var("PROTO_HOME").is_err() {
        warnings.push(Issue {
            issue: "Missing <property>PROTO_HOME</property> environment variable".into(),
            resolution: Some(
                "Export <shell>PROTO_HOME=\"$HOME/.proto\"</shell> from your shell".into(),
            ),
            comment: Some("Will default to <file>~/.proto</file> if not defined".into()),
        });
    }

    let has_shims_on_path = paths
        .iter()
        .any(|path| path == &session.env.store.shims_dir);

    if !has_shims_on_path {
        warnings.push(Issue {
            issue: format!(
                "Shims directory <path>{}</path> not found on <property>PATH</property>",
                session.env.store.shims_dir.display(),
            ),
            resolution: Some(
                "Append <file>$PROTO_HOME/shims</file> to <property>PATH</property> in your shell"
                    .into(),
            ),
            comment: Some("If not using shims on purpose, ignore this warning".into()),
        })
    }

    let has_bins_on_path = paths.iter().any(|path| path == &session.env.store.bin_dir);

    if !has_bins_on_path {
        warnings.push(Issue {
            issue: format!(
                "Bin directory <path>{}</path> not found on <property>PATH</property>",
                session.env.store.bin_dir.display()
            ),
            resolution: Some(
                "Append <file>$PROTO_HOME/bin</file> to <property>PATH</property> in your shell"
                    .into(),
            ),
            comment: None,
        })
    }

    // Detect tools that resolve to the same executable name (e.g. the same id
    // provided by different backends). proto links one shim and bin per name,
    // so the others are silently shadowed — a collision precedence can't resolve.
    let config = session
        .env
        .load_config()
        .map_err(|error| ProtoCliError::Config(Box::new(error)))?;

    let mut contexts_by_id: FxHashMap<&Id, Vec<&ToolContext>> = FxHashMap::default();

    for context in config.versions.keys() {
        contexts_by_id.entry(&context.id).or_default().push(context);
    }

    for (id, contexts) in contexts_by_id {
        if contexts.len() < 2 {
            continue;
        }

        let mut names = contexts.iter().map(|ctx| ctx.as_str()).collect::<Vec<_>>();
        names.sort_unstable();

        warnings.push(Issue {
            issue: format!(
                "Multiple configured tools resolve to the executable name <file>{id}</file>: {}",
                names
                    .into_iter()
                    .map(|name| format!("<id>{name}</id>"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            resolution: Some(
                "Keep only one of these tools, as they cannot share the same shim and binary name. Otherwise the tool linked last wins, which is order-dependent."
                    .into(),
            ),
            comment: None,
        });
    }

    warnings.extend(gather_lockfile_warnings(session)?);

    if !warnings.is_empty() {
        tips.push("Run <shell>proto setup</shell> to resolve some of these issues!".into());
    }

    // Installs accept global versions as requirements, in every mode
    let global_config = session
        .env
        .load_config_with_mode(ConfigMode::UpwardsGlobal)
        .map_err(|error| ProtoCliError::Config(Box::new(error)))?;

    // After the tip, as these can't be resolved by `proto setup`
    warnings.extend(gather_requirement_warnings(config, &global_config.versions));
    warnings.extend(gather_alias_warnings(config));
    warnings.extend(gather_trust_warnings(session)?);

    // Other platforms use symlinks for bins
    if cfg!(windows) {
        warnings.extend(gather_bin_link_warnings(&session.env.store));
    }

    Ok(warnings)
}

fn gather_bin_link_warnings(store: &Store) -> Vec<Issue> {
    let Err(error) = store.check_bin_linking() else {
        return vec![];
    };

    vec![Issue {
        issue: format!(
            "Unable to create symlinks in bin directory <path>{}</path>: {error}",
            store.bin_dir.display(),
        ),
        resolution: Some(
            "Enable Developer Mode in the Windows settings, or run proto as an administrator"
                .into(),
        ),
        comment: Some(
            "Executables will be copied into this directory instead, which uses more disk space"
                .into(),
        ),
    }]
}

fn gather_requirement_warnings(
    config: &ProtoConfig,
    available_versions: &BTreeMap<ToolContext, ToolSpec>,
) -> Vec<Issue> {
    let mut warnings = vec![];
    let mut items = vec![];

    for (context, tool_config) in &config.tools {
        if tool_config.requires.is_empty() {
            continue;
        }

        // Self requirements are reported below, so don't report them as a cycle
        items.push((
            context.clone(),
            tool_config
                .requires
                .iter()
                .filter(|require_context| *require_context != context)
                .cloned()
                .collect(),
        ));

        // Requirements are only enforced when installing a configured version
        if !config.versions.contains_key(context) {
            continue;
        }

        for require_context in &tool_config.requires {
            if require_context == context {
                warnings.push(Issue {
                    issue: format!("<id>{context}</id> requires itself"),
                    resolution: Some(format!(
                        "Remove <id>{context}</id> from the <property>requires</property> setting of <property>[tools.\"{context}\"]</property>"
                    )),
                    comment: None,
                });
            } else if !available_versions.contains_key(require_context) {
                warnings.push(Issue {
                    issue: format!(
                        "<id>{context}</id> requires <id>{require_context}</id>, but a version of it has not been configured"
                    ),
                    resolution: Some(format!(
                        "Configure a version of <id>{require_context}</id> in <file>.prototools</file>"
                    )),
                    comment: Some(format!(
                        "Installing <id>{context}</id> will fail until it's configured"
                    )),
                });
            }
        }
    }

    if let Err(ProtoCliError::ToolRequirementsCycle { cycle }) = sort_contexts_by_dependency(&items)
    {
        warnings.push(Issue {
            issue: format!("Tool requirements form a cycle: {cycle}"),
            resolution: Some(
                "Remove one of these tools from the <property>requires</property> setting of the other's <property>[tools.*]</property> config"
                    .into(),
            ),
            comment: Some("Installing or running these tools will fail".into()),
        });
    }

    warnings
}

// Configs with these aliases still load, as they did before names were
// validated, but the aliases are never used
fn gather_alias_warnings(config: &ProtoConfig) -> Vec<Issue> {
    let mut warnings = vec![];

    for (context, tool_config) in &config.tools {
        for name in tool_config.aliases.keys() {
            if is_valid_alias_name(name) {
                continue;
            }

            warnings.push(Issue {
                issue: format!(
                    "Alias <id>{name}</id> of <id>{context}</id> is never used, as it's read as a version instead of an alias"
                ),
                resolution: Some(format!(
                    "Rename it in <property>[tools.\"{context}\".aliases]</property>, and in the versions that refer to it"
                )),
                comment: Some(
                    "Names like <id>v1</id>, <id>x</id>, or <id>canary</id> are versions, while names like <id>work</id> or <id>lts-20</id> are aliases"
                        .into(),
                ),
            });
        }
    }

    warnings
}

fn format_untrusted_plugins(file: &ProtoConfigFile) -> Option<String> {
    let plugins = file.get_untrusted_plugins();

    if plugins.is_empty() {
        return None;
    }

    Some(format!(
        "Untrusted plugin overrides: {}",
        plugins
            .iter()
            .map(|plugin| {
                format!(
                    "<id>{}</id>{} (<url>{}</url>)",
                    plugin.context,
                    if plugin.type_of == PluginType::Backend {
                        " backend"
                    } else {
                        ""
                    },
                    plugin.get_display_locator(),
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

fn gather_trust_warnings(session: &ProtoSession) -> Result<Vec<Issue>, ProtoCliError> {
    let mut warnings = vec![];

    let files = session
        .env
        .load_config_files()
        .map_err(|error| ProtoCliError::Config(Box::new(error)))?;

    for file in files {
        if file.trust_settings_ignored {
            warnings.push(Issue {
                issue: format!(
                    "Config <path>{}</path> configures <property>settings.trust</property>, which is ignored, as a config can't trust itself",
                    file.path.display(),
                ),
                resolution: Some(format!(
                    "Trust settings are only applied from the user config (<path>{}</path>) and the global config (<path>{}</path>)",
                    session.env.home_dir.join(PROTO_CONFIG_NAME).display(),
                    session.env.store.dir.join(PROTO_CONFIG_NAME).display(),
                )),
                comment: None,
            });
        }

        if file.trust != TrustState::Untrusted {
            continue;
        }

        warnings.push(Issue {
            issue: format!(
                "Config <path>{}</path> has not been trusted, so its security-sensitive settings ({}) are ignored",
                file.path.display(),
                file.sensitive
                    .iter()
                    .map(|field| format!("<property>{field}</property>"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            resolution: Some(format!(
                "Review the config, then trust it with <shell>proto trust {}</shell>",
                file.path.display()
            )),
            comment: format_untrusted_plugins(file),
        });
    }

    // CI is detected from the `CI` variable, so if it leaked into an
    // interactive shell (for example from a profile), every config is trusted
    if session.env.trust.trust_all && session.is_tty() {
        warnings.push(Issue {
            issue: "All configs are trusted, as a CI environment was detected".into(),
            resolution: Some(
                "If this is not a CI environment, remove <property>CI</property> from your shell"
                    .into(),
            ),
            comment: Some(
                "Configs in any directory, including cloned repositories, can execute code on this machine"
                    .into(),
            ),
        });
    }

    // The setting is an explicit choice, but it may have been made for the
    // user (by a setup script, for example), so make it visible
    let store = session
        .env
        .load_trust_store()
        .map_err(|error| ProtoCliError::Config(Box::new(error)))?;

    if let Some(config) = &store.allow_all_config {
        warnings.push(Issue {
            issue: format!(
                "All configs are trusted, as <property>settings.trust.dangerously-allow-all</property> is enabled in <path>{}</path>",
                config.display(),
            ),
            resolution: Some(
                "To only trust your own repositories, list their directories in <property>settings.trust.paths</property> instead"
                    .into(),
            ),
            comment: Some(
                "Configs in any directory, including cloned repositories, can execute code on this machine"
                    .into(),
            ),
        });
    }

    // Like trusting the home directory with `proto trust`, a directory that
    // contains it (like `~` or `/`) trusts nearly everything, including the
    // repositories cloned in the future. Not reported when all configs are
    // trusted, as that was reported above
    if store.allow_all_config.is_none() {
        // The trusted directories are normalized, which differs from the home
        // directory on Windows (with a `\\?\` prefix), so compare both forms
        let home_dirs = session
            .env
            .get_home_dirs()
            .into_iter()
            .flat_map(|home| [normalize_path(&home), home])
            .collect::<Vec<_>>();

        for (dir, config) in &store.config_paths {
            if !home_dirs.iter().any(|home| home.starts_with(dir)) {
                continue;
            }

            warnings.push(Issue {
                issue: format!(
                    "Every config within <path>{}</path>, which includes your home directory, is trusted by <property>settings.trust.paths</property> in <path>{}</path>",
                    dir.display(),
                    config.display(),
                ),
                resolution: Some(
                    "To only trust your own repositories, list their directories instead".into(),
                ),
                comment: Some(
                    "Configs in repositories cloned into this directory in the future can execute code on this machine"
                        .into(),
                ),
            });
        }
    }

    Ok(warnings)
}

fn gather_lockfile_warnings(session: &ProtoSession) -> Result<Vec<Issue>, ProtoCliError> {
    let mut warnings = vec![];
    let manager = session.env.load_file_manager()?;

    for file in manager.get_config_files() {
        if !file.locked {
            continue;
        }

        let Some(lock) = manager.get_lock(&file.path)? else {
            continue;
        };

        // Gather specs defined in the config that owns the lockfile, so
        // that we can detect lockfile records that no longer match it.
        // This is the same set that install/uninstall prune against, so
        // that what is reported here is what those flows remove
        let config_specs = file.get_config_specs();

        for (id, records) in &lock.tools {
            let mut seen: FxHashMap<String, usize> = FxHashMap::default();

            for record in records {
                let spec_label = record
                    .spec
                    .as_ref()
                    .map(|spec| spec.to_string())
                    .unwrap_or_else(|| "(unknown)".into());

                if record.version.is_none() {
                    warnings.push(Issue {
                        issue: format!(
                            "Record for <id>{id}</id> with spec <version>{spec_label}</version> in lockfile <path>{}</path> is missing a resolved version",
                            lock.path.display(),
                        ),
                        resolution: Some(
                            "Run <shell>proto install</shell> to re-resolve the record".into(),
                        ),
                        comment: None,
                    });
                }

                *seen
                    .entry(format!(
                        "{spec_label}|{}|{}|{}",
                        record
                            .backend
                            .as_ref()
                            .map(|backend| backend.as_str())
                            .unwrap_or_default(),
                        record.os.map(|os| os.to_string()).unwrap_or_default(),
                        record.arch.map(|arch| arch.to_string()).unwrap_or_default(),
                    ))
                    .or_insert(0) += 1;

                // Only tools defined in the owning config can be verified,
                // as records may also exist for ad-hoc installs
                let config_context = config_specs
                    .iter()
                    .find(|(context, _)| &context.id == id && context.backend == record.backend);

                if let Some((context, specs)) = config_context
                    && let Some(spec) = &record.spec
                    && !specs.contains(spec)
                {
                    warnings.push(Issue {
                        issue: format!(
                            "Record for <id>{context}</id> with spec <version>{spec_label}</version> in lockfile <path>{}</path> does not match any configured version",
                            lock.path.display(),
                        ),
                        resolution: Some(
                            "Run <shell>proto install</shell> to prune the record, or configure the version again"
                                .into(),
                        ),
                        comment: Some("The record is stale and will never be used".into()),
                    });
                }
            }

            for (key, count) in seen {
                if count > 1 {
                    let spec_label = key.split('|').next().unwrap_or_default();

                    warnings.push(Issue {
                        issue: format!(
                            "Found {count} duplicate records for <id>{id}</id> with spec <version>{spec_label}</version> in lockfile <path>{}</path>",
                            lock.path.display(),
                        ),
                        resolution: Some("Remove the duplicate records from the lockfile".into()),
                        comment: None,
                    });
                }
            }
        }
    }

    Ok(warnings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proto_core::ProtoToolConfig;

    fn ctx(value: &str) -> ToolContext {
        ToolContext::parse(value).unwrap()
    }

    fn create_config(versions: &[&str], tools: &[(&str, &[&str])]) -> ProtoConfig {
        let mut config = ProtoConfig::default();

        for version in versions {
            config
                .versions
                .insert(ctx(version), ToolSpec::parse("1.0.0").unwrap());
        }

        for (context, requires) in tools {
            let mut tool_config = ProtoToolConfig::default();
            tool_config.requires = requires.iter().map(|r| ctx(r)).collect();

            config.tools.insert(ctx(context), tool_config);
        }

        config
    }

    fn gather(config: &ProtoConfig) -> Vec<String> {
        gather_requirement_warnings(config, &config.versions)
            .into_iter()
            .map(|warning| warning.issue)
            .collect()
    }

    #[test]
    fn no_bin_link_warnings_if_links_can_be_created() {
        let sandbox = starbase_sandbox::create_empty_sandbox();
        let store = Store::new(sandbox.path());

        assert!(gather_bin_link_warnings(&store).is_empty());
    }

    #[test]
    fn warns_if_bin_links_cant_be_created() {
        let sandbox = starbase_sandbox::create_empty_sandbox();
        let store = Store::new(sandbox.path());

        // A file in place of the directory fails the check
        sandbox.create_file("bin", "");

        let warnings = gather_bin_link_warnings(&store);

        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].issue.starts_with(&format!(
            "Unable to create symlinks in bin directory <path>{}</path>: ",
            store.bin_dir.display()
        )));
    }

    #[test]
    fn no_warnings_if_reqs_configured() {
        let config = create_config(&["npm", "node"], &[("npm", &["node"])]);

        assert!(gather(&config).is_empty());
    }

    #[test]
    fn warns_if_req_not_configured() {
        let config = create_config(&["npm:typescript"], &[("npm:typescript", &["node"])]);

        assert_eq!(
            gather(&config),
            [
                "<id>npm:typescript</id> requires <id>node</id>, but a version of it has not been configured"
            ]
        );
    }

    #[test]
    fn only_warns_if_req_not_configured_globally() {
        let config = create_config(&["npm"], &[("npm", &["node", "python"])]);
        let global_config = create_config(&["npm", "node"], &[]);

        let warnings = gather_requirement_warnings(&config, &global_config.versions);

        assert_eq!(warnings.len(), 1);
        assert_eq!(
            warnings[0].issue,
            "<id>npm</id> requires <id>python</id>, but a version of it has not been configured"
        );
    }

    #[test]
    fn doesnt_warn_if_tool_not_configured() {
        let config = create_config(&[], &[("npm", &["node"])]);

        assert!(gather(&config).is_empty());
    }

    #[test]
    fn doesnt_warn_if_tool_only_configured_globally() {
        let config = create_config(&[], &[("npm", &["node"])]);
        let global_config = create_config(&["npm"], &[]);

        assert!(gather_requirement_warnings(&config, &global_config.versions).is_empty());
    }

    #[test]
    fn warns_if_tool_requires_itself() {
        let config = create_config(&["node"], &[("node", &["node"])]);

        assert_eq!(gather(&config), ["<id>node</id> requires itself"]);
    }

    #[test]
    fn warns_if_reqs_form_a_cycle() {
        let config = create_config(&["a", "b"], &[("a", &["b"]), ("b", &["a"])]);

        assert_eq!(
            gather(&config),
            ["Tool requirements form a cycle: a → b → a"]
        );
    }

    fn create_config_with_aliases(aliases: &[&str]) -> ProtoConfig {
        let mut config = ProtoConfig::default();
        let mut tool_config = ProtoToolConfig::default();

        for alias in aliases {
            tool_config
                .aliases
                .insert(alias.to_string(), ToolSpec::parse("1.2.3").unwrap());
        }

        config.tools.insert(ctx("node"), tool_config);
        config
    }

    fn gather_aliases(config: &ProtoConfig) -> Vec<String> {
        gather_alias_warnings(config)
            .into_iter()
            .map(|warning| warning.issue)
            .collect()
    }

    #[test]
    fn no_warnings_if_aliases_are_usable() {
        let config = create_config_with_aliases(&["work", "lts-20", "lts-20.1", "lts/iron"]);

        assert!(gather_aliases(&config).is_empty());
    }

    #[test]
    fn warns_if_alias_is_read_as_a_version() {
        let config = create_config_with_aliases(&["v1", "work", "x"]);

        assert_eq!(
            gather_aliases(&config),
            [
                "Alias <id>v1</id> of <id>node</id> is never used, as it's read as a version instead of an alias",
                "Alias <id>x</id> of <id>node</id> is never used, as it's read as a version instead of an alias",
            ]
        );
    }
}

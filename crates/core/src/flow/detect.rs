pub use super::detect_error::ProtoDetectError;
use crate::config::{DetectStrategy, PROTO_CONFIG_NAME};
use crate::file_manager::ProtoConfigFile;
use crate::tool::Tool;
use crate::tool_spec::ToolSpec;
use proto_pdk_api::*;
use starbase_utils::fs;
use std::env;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use tracing::{debug, instrument, trace};

/// Detects versions from the environment.
pub struct Detector<'tool> {
    tool: &'tool Tool,

    /// Source file in which the version was detected in.
    pub source: Option<PathBuf>,
}

impl<'tool> Detector<'tool> {
    pub fn new(tool: &'tool Tool) -> Self {
        Self { tool, source: None }
    }

    #[instrument]
    pub async fn detect(
        tool: &'tool Tool,
    ) -> Result<(ToolSpec, Option<PathBuf>), ProtoDetectError> {
        let mut detector = Self::new(tool);
        let version = detector.detect_version().await?;

        Ok((version, detector.source))
    }

    /// Detect a version using all available strategies.
    #[instrument(skip(self))]
    pub async fn detect_version(&mut self) -> Result<ToolSpec, ProtoDetectError> {
        // Env var takes highest priority
        let env_var = format!("{}_VERSION", self.tool.get_env_var_prefix());

        if let Ok(session_version) = env::var(&env_var)
            && !session_version.is_empty()
        {
            debug!(
                tool = self.tool.context.as_str(),
                env_var,
                version = session_version,
                "Detected version from environment variable",
            );

            return Ok(UnresolvedVersionSpec::parse(&session_version)
                .map_err(|error| ProtoDetectError::InvalidDetectedVersionSpec {
                    path: PathBuf::from(env_var),
                    version: session_version,
                    error: Box::new(error),
                })?
                .into());
        }

        // Traverse upwards and attempt to detect a version
        trace!(
            tool = self.tool.context.as_str(),
            "Attempting to find version from {} files", PROTO_CONFIG_NAME
        );

        let config_files = self.tool.proto.load_version_config_files()?;
        let config = self.tool.proto.load_config()?;

        let detected_version = match config.settings.detect_strategy {
            DetectStrategy::FirstAvailable => {
                self.detect_version_first_available(&config_files).await?
            }
            DetectStrategy::PreferPrototools => {
                self.detect_version_prefer_prototools(&config_files).await?
            }
            DetectStrategy::OnlyPrototools => {
                self.detect_version_only_prototools(&config_files).await?
            }
        };

        if let Some(version) = detected_version {
            return Ok(version.into());
        }

        // We didn't find anything!
        Err(ProtoDetectError::FailedVersionDetect {
            tool: self.tool.get_name().to_owned(),
        })
    }

    /// Attempt to detect a version from the provided directory by scanning for applicable files.
    #[instrument(skip(self))]
    pub async fn detect_version_from(
        &mut self,
        current_dir: &Path,
    ) -> Result<Option<(UnresolvedVersionSpec, PathBuf)>, ProtoDetectError> {
        if !self
            .tool
            .plugin
            .has_func(PluginFunction::DetectVersionFiles)
            .await
        {
            return Ok(None);
        }

        let has_parser = self
            .tool
            .plugin
            .has_func(PluginFunction::ParseVersionFile)
            .await;
        let output: DetectVersionOutput = self
            .tool
            .plugin
            .cache_func_with(
                PluginFunction::DetectVersionFiles,
                DetectVersionInput {
                    context: self.tool.create_plugin_unresolved_context(),
                },
            )
            .await?;

        if output
            .ignore
            .iter()
            .any(|ignore| is_dir_ignored(current_dir, ignore))
        {
            return Ok(None);
        }

        trace!(
            tool = self.tool.context.as_str(),
            dir = ?current_dir,
            "Attempting to detect a version from directory"
        );

        for file in output.files {
            let file_path = current_dir.join(&file);

            if !file_path.exists() {
                continue;
            }

            let version = if has_parser {
                // Plugins can only access directories that have been mapped into
                // their sandbox, which doesn't include every directory that's walked
                if !self
                    .tool
                    .plugin
                    .virtual_paths
                    .iter()
                    .any(|(host_path, _)| file_path.starts_with(host_path))
                {
                    trace!(
                        tool = self.tool.context.as_str(),
                        file = ?file_path,
                        "Skipping version file, as it's not accessible to the plugin"
                    );

                    continue;
                }

                let output: ParseVersionFileOutput = self
                    .tool
                    .plugin
                    .call_func_with(
                        PluginFunction::ParseVersionFile,
                        ParseVersionFileInput {
                            #[allow(deprecated)]
                            content: fs::read_file(&file_path)?,
                            context: self.tool.create_plugin_unresolved_context(),
                            file: file.clone(),
                            path: self.tool.to_virtual_path(&file_path),
                        },
                    )
                    .await?;

                match output.version {
                    Some(version) => version,
                    None if output.stop => {
                        trace!(
                            tool = self.tool.context.as_str(),
                            file = ?file_path,
                            "Plugin stopped detection in directory"
                        );

                        return Ok(None);
                    }
                    None => continue,
                }
            } else {
                let content = fs::read_file(&file_path)?;

                // The file may be empty, or only contain comments
                let Some(value) = extract_version_from_text(&content) else {
                    continue;
                };

                UnresolvedVersionSpec::parse(value).map_err(|error| {
                    ProtoDetectError::InvalidDetectedVersionSpec {
                        error: Box::new(error),
                        path: file_path.clone(),
                        version: value.to_owned(),
                    }
                })?
            };

            debug!(
                tool = self.tool.context.as_str(),
                file = ?file_path,
                version = version.to_string(),
                "Detected a version"
            );

            return Ok(Some((version, file_path)));
        }

        Ok(None)
    }

    #[instrument(skip(self))]
    pub async fn detect_version_first_available(
        &mut self,
        config_files: &[&ProtoConfigFile],
    ) -> Result<Option<UnresolvedVersionSpec>, ProtoDetectError> {
        // Check every config of a directory before its ecosystem files,
        // as an environment config comes before the base config
        for (dir, dir_files) in group_by_dir(config_files) {
            for file in dir_files {
                if let Some(version) = self.detect_from_proto_config(file)? {
                    return Ok(Some(version));
                }
            }

            if let Some(version) = self.detect_from_tool_ecosystem(dir).await? {
                return Ok(Some(version));
            }
        }

        Ok(None)
    }

    #[instrument(skip(self))]
    pub async fn detect_version_only_prototools(
        &mut self,
        config_files: &[&ProtoConfigFile],
    ) -> Result<Option<UnresolvedVersionSpec>, ProtoDetectError> {
        for file in config_files {
            if let Some(version) = self.detect_from_proto_config(file)? {
                return Ok(Some(version));
            }
        }

        Ok(None)
    }

    #[instrument(skip(self))]
    pub async fn detect_version_prefer_prototools(
        &mut self,
        config_files: &[&ProtoConfigFile],
    ) -> Result<Option<UnresolvedVersionSpec>, ProtoDetectError> {
        // Check config files first
        if let Some(version) = self.detect_version_only_prototools(config_files).await? {
            return Ok(Some(version));
        }

        // Then check the ecosystem, once per directory
        for (dir, _) in group_by_dir(config_files) {
            if let Some(version) = self.detect_from_tool_ecosystem(dir).await? {
                return Ok(Some(version));
            }
        }

        Ok(None)
    }

    #[instrument(skip(self))]
    fn detect_from_proto_config(
        &mut self,
        file: &ProtoConfigFile,
    ) -> Result<Option<UnresolvedVersionSpec>, ProtoDetectError> {
        if let Some(versions) = &file.config.versions
            && let Some(version) = versions.get(&self.tool.context)
        {
            debug!(
                tool = self.tool.context.as_str(),
                version = version.to_string(),
                file = ?file.path,
                "Detected version from {} file", PROTO_CONFIG_NAME
            );

            self.source = Some(file.path.clone());

            return Ok(Some(version.req.to_owned()));
        }

        Ok(None)
    }

    #[instrument(skip(self))]
    async fn detect_from_tool_ecosystem(
        &mut self,
        dir: &Path,
    ) -> Result<Option<UnresolvedVersionSpec>, ProtoDetectError> {
        if let Some((version, file)) = self.detect_version_from(dir).await? {
            debug!(
                tool = self.tool.context.as_str(),
                version = version.to_string(),
                file = ?file,
                "Detected version from tool's ecosystem"
            );

            self.source = Some(file);

            return Ok(Some(version));
        }

        Ok(None)
    }
}

/// Group config files by their directory, keeping their order of precedence.
/// With an environment, a directory has an entry for its environment config
/// and its base config, whether they exist or not.
fn group_by_dir<'files, 'file>(
    config_files: &'files [&'file ProtoConfigFile],
) -> impl Iterator<Item = (&'files Path, &'files [&'file ProtoConfigFile])> {
    config_files
        .chunk_by(|a, b| a.path.parent() == b.path.parent())
        .map(|files| (files[0].path.parent().unwrap(), files))
}

/// Return true if the directory is, or is within, a directory that the ignore
/// entry (like `node_modules`) names. Whole components are matched, so that a
/// directory like `node_modules_backup` isn't ignored, and an entry with
/// separators (like `vendor/bundle`) matches consecutive components.
fn is_dir_ignored(dir: &Path, ignore: &str) -> bool {
    let ignore = ignore
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .map(OsStr::new)
        .collect::<Vec<_>>();

    if ignore.is_empty() {
        return false;
    }

    let components = dir
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect::<Vec<_>>();

    components
        .windows(ignore.len())
        .any(|window| window == ignore.as_slice())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_dirs_by_component() {
        for (dir, ignore) in [
            ("/repo/node_modules", "node_modules"),
            ("/repo/node_modules/pkg", "node_modules"),
            ("/repo/node_modules/.bin", "node_modules"),
            ("/repo/vendor/bundle/ruby", "vendor/bundle"),
            ("/repo/vendor/bundle", "/vendor/bundle/"),
        ] {
            assert!(is_dir_ignored(Path::new(dir), ignore), "{dir} {ignore}");
        }
    }

    #[test]
    fn doesnt_ignore_partial_components() {
        for (dir, ignore) in [
            ("/repo/node_modules_backup", "node_modules"),
            ("/repo/my_node_modules/pkg", "node_modules"),
            ("/home/me/vendors-app", "vendor"),
            ("/repo/.buildkite/scripts", ".build"),
            ("/repo/vendor/other", "vendor/bundle"),
            ("/repo/bundle/vendor", "vendor/bundle"),
            ("/repo/node_modules", ""),
            ("/repo/node_modules", "/"),
        ] {
            assert!(!is_dir_ignored(Path::new(dir), ignore), "{dir} {ignore}");
        }
    }
}

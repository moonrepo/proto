use super::build::*;
pub use super::build_error::ProtoBuildError;
pub use super::install_error::ProtoInstallError;
use crate::config::ProtoConfig;
use crate::flow::locate::{Locator, ProtoLocateError};
use crate::flow::lock::{LockOutcome, LockSkipReason, Locker, ProtoLockError, compare_checksums};
use crate::helpers::{is_archive_file, is_offline};
use crate::lockfile::*;
use crate::reporter::ProtoConsole;
use crate::tool::Tool;
use crate::tool_spec::ToolSpec;
use crate::utils::log::LogWriter;
use crate::utils::{archive, process};
use crate::verify::{
    LegacyChecksum, Material, ProtoVerifyError, ResolvedVerifier, Subject, SubjectData,
    collect_sources, create_legacy_verifier, resolve_material_path, resolve_verifiers,
    verify_subject,
};
use proto_pdk_api::*;
use starbase_archive::get_compression_extensions;
use starbase_styles::color;
use starbase_utils::fs::FsError;
use starbase_utils::net::DownloadOptions;
use starbase_utils::{fs, hash, net, path};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use system_env::{System, SystemPlatform};
use tokio::task::spawn_blocking;
use tracing::{Span, debug, instrument, warn};
use warpgate::{extract_file_name_from_url, is_insecure_url};

pub use starbase_utils::net::OnChunkFn;
pub type OnPhaseFn = Arc<dyn Fn(InstallPhase) + Send + Sync>;

// Prebuilt: Download -> Verify -> Unpack
// Build: InstallDeps -> CheckRequirements -> ExecuteInstructions -> ...
#[derive(Clone, Debug)]
pub enum InstallPhase {
    Native,
    Download { url: String, file: String },
    Verify { url: String, file: String },
    Unpack { file: String },
    InstallDeps,
    CheckRequirements,
    ExecuteInstructions,
    CloneRepository { url: String },
}

#[derive(Clone, Default)]
pub struct InstallOptions {
    pub console: Option<ProtoConsole>,
    pub force: bool,
    pub log_writer: Option<LogWriter>,
    pub on_download_chunk: Option<OnChunkFn>,
    pub on_phase_change: Option<OnPhaseFn>,
    pub skip_prompts: bool,
    pub skip_ui: bool,
    pub strategy: InstallStrategy,
}

/// A pre-built that has been downloaded and verified, but not unpacked.
pub struct PreparedPrebuilt {
    /// Absolute path to the downloaded file, within the temp directory.
    pub download_file: PathBuf,

    /// File name of the downloaded file.
    pub download_name: String,

    /// Output returned by the plugin's `download_prebuilt` function.
    pub output: DownloadPrebuiltOutput,

    /// Lock record with the checksum and source of the download.
    pub record: LockRecord,
}

/// Installs a tool into proto's store.
pub struct Installer<'tool> {
    tool: &'tool Tool,
    spec: &'tool ToolSpec,

    pub product_dir: PathBuf,
    pub temp_dir: PathBuf,
}

impl<'tool> Installer<'tool> {
    pub fn new(tool: &'tool Tool, spec: &'tool ToolSpec) -> Self {
        Self {
            product_dir: tool.get_product_dir(spec),
            temp_dir: tool.get_version_temp_dir(spec),
            tool,
            spec,
        }
    }

    /// Install a tool into proto, either by downloading and unpacking
    /// a pre-built archive, or by using a native installation method.
    ///
    /// This method does not guard against concurrent installs, and does not
    /// clean up partial state when erroring. Cross-process mutual exclusion,
    /// completion bookkeeping, and cleanup are provided by
    /// [`Manager::install`](crate::flow::manage::Manager), which wraps this
    /// call in a lock on [`Installer::temp_dir`].
    #[instrument(skip(self, options))]
    pub async fn install(
        &self,
        options: InstallOptions,
    ) -> Result<Option<LockRecord>, ProtoInstallError> {
        if self.tool.is_installed_while_locked(self.spec) && !options.force {
            debug!(
                tool = self.tool.context.as_str(),
                "Tool already installed, continuing"
            );

            return Ok(None);
        }

        if is_offline() {
            return Err(ProtoInstallError::RequiredInternetConnection);
        }

        // Downloads (and the lock file managed by the caller) live here
        fs::create_dir_all(&self.temp_dir)?;

        // If this function is defined, it acts like an escape hatch and
        // takes precedence over all other install strategies
        if self
            .tool
            .plugin
            .has_func(PluginFunction::NativeInstall)
            .await
        {
            debug!(
                tool = self.tool.context.as_str(),
                "Installing tool natively"
            );

            options.on_phase_change.as_ref().inspect(|func| {
                func(InstallPhase::Native);
            });

            fs::create_dir_all(&self.product_dir)?;

            let output: NativeInstallOutput =
                self.tool.proto.create_metric().record_tool_install_step(
                    &self.tool.context,
                    "native_install",
                    self.tool
                        .plugin
                        .call_func_with(
                            PluginFunction::NativeInstall,
                            NativeInstallInput {
                                context: self.tool.create_plugin_context(self.spec),
                                install_dir: self.tool.to_virtual_path(&self.product_dir),
                                force: options.force,
                                temp_dir: self.tool.to_virtual_path(&self.temp_dir),
                            },
                        )
                        .await,
                )?;

            if output.installed {
                let mut record = self.tool.create_locked_record();
                record.checksum = output.checksum;

                // Verify against lockfile
                Locker::new(self.tool).verify_locked_record(self.spec, &record)?;

                // A public key says nothing about what was installed, so don't record
                // it. This must come after verifying, as an immutable lockfile requires
                // a locked checksum only when the install has one
                record.checksum = record.checksum.filter(|checksum| !checksum.algo.is_key());

                return Ok(Some(record));
            }

            if !output.skip_install {
                return Err(ProtoInstallError::FailedInstall {
                    tool: self.tool.get_name().to_owned(),
                    error: output.error.unwrap_or_default(),
                });
            }
        }

        // Build the tool from source
        let result = if matches!(options.strategy, InstallStrategy::BuildFromSource) {
            self.build_from_source(options).await
        }
        // Install from a prebuilt archive
        else {
            self.install_from_prebuilt(options).await
        };

        // Ensure that we installed something
        let record = match result {
            Ok(record) => {
                if !self.product_dir.exists() || fs::read_dir(&self.product_dir)?.is_empty() {
                    return Err(ProtoInstallError::FailedInstallNoFiles {
                        tool: self.tool.get_name().to_owned(),
                        dir: self.product_dir.clone(),
                    });
                }

                record
            }
            Err(error) => {
                return Err(error);
            }
        };

        debug!(
            tool = self.tool.context.as_str(),
            install_dir = ?self.product_dir,
            "Successfully installed tool",
        );

        Ok(Some(record))
    }

    /// Lock the tool without installing it, by downloading and verifying the
    /// pre-built for the tool's platform, and writing its record to the lockfile.
    /// Tools that can only be verified by installing them (native installs and
    /// builds from source) are skipped.
    ///
    /// When a record with a checksum already exists for the version and
    /// platform, nothing is downloaded, unless `force` is enabled, in which
    /// case the download must match the record's checksum.
    ///
    /// This *requires* the spec to have been resolved before hand.
    #[instrument(skip(self, options))]
    pub async fn lock(&self, options: InstallOptions) -> Result<LockOutcome, ProtoInstallError> {
        debug_assert!(self.spec.is_resolved(), "Spec must be resolved to lock!");

        let locker = Locker::new(self.tool);
        let plugin = &self.tool.plugin;

        let skip_reason = if self.tool.metadata.lock_options.no_record {
            Some(LockSkipReason::NoRecord)
        } else if !locker.has_lockfile()? {
            Some(LockSkipReason::NoLockfile)
        } else if plugin.has_func(PluginFunction::NativeInstall).await {
            Some(LockSkipReason::NativeInstall)
        } else if matches!(options.strategy, InstallStrategy::BuildFromSource) {
            Some(LockSkipReason::BuildFromSource)
        } else if !plugin.has_func(PluginFunction::DownloadPrebuilt).await {
            Some(LockSkipReason::NoPrebuilt)
        } else {
            None
        };

        if let Some(reason) = skip_reason {
            debug!(
                tool = self.tool.context.as_str(),
                reason = ?reason,
                "Unable to lock tool without installing it, skipping",
            );

            return Ok(LockOutcome::Skipped(reason));
        }

        let version = self.spec.get_resolved_version();
        let platform = self.tool.get_platform();

        // The version's temp directory is owned by installs, which remove it
        // when they finish, so stage downloads in a directory unique to the
        // platform and this process instead
        let lock_dir = self.tool.get_temp_dir().join("lock");
        let temp_dir = lock_dir.join(hash::base64::from_bytes(format!(
            "{platform}-{version}-{}",
            std::process::id()
        )));

        let result = self
            .lock_with_temp_dir(&temp_dir, options, &locker, platform, version)
            .await;

        let _ = fs::remove_dir_all(&temp_dir);

        // Only removed once empty, as other platforms may still be locking
        let _ = std::fs::remove_dir(&lock_dir);

        result
    }

    async fn lock_with_temp_dir(
        &self,
        temp_dir: &Path,
        options: InstallOptions,
        locker: &Locker<'_>,
        platform: &SystemPlatform,
        version: VersionSpec,
    ) -> Result<LockOutcome, ProtoInstallError> {
        // The plugin chooses the build (variant) to download, so ask it first,
        // even when already locked. Its output is cached (unless caching is
        // disabled), so preparing the download doesn't call the plugin again
        let output = self.load_prebuilt_output(temp_dir).await?;

        let mut record = self.tool.create_locked_record();
        record.version = Some(version);
        record.spec = Some(self.spec.req.clone());
        record.variant = output.variant;
        record.metadata = self.tool.metadata.lock_options.metadata.clone();

        // Only a record for the same platform and build can verify the download,
        // as others download different artifacts. The record that the spec was
        // resolved with can't be used, as it's for the host machine
        let existing = locker
            .find_platform_record(&record)?
            .filter(|existing| existing.version == record.version && existing.checksum.is_some());

        if let Some(existing) = &existing
            && !options.force
        {
            debug!(
                tool = self.tool.context.as_str(),
                platform = platform.to_string(),
                variant = record.variant.as_deref(),
                "Tool has already been locked for this version and platform, skipping",
            );

            return Ok(LockOutcome::AlreadyLocked(existing.to_owned()));
        }

        if is_offline() {
            return Err(ProtoInstallError::RequiredInternetConnection);
        }

        debug!(
            tool = self.tool.context.as_str(),
            platform = platform.to_string(),
            variant = record.variant.as_deref(),
            "Locking tool by downloading a pre-built archive",
        );

        let prepared = self.prepare_prebuilt(temp_dir, &options).await?;

        record.checksum = prepared.record.checksum;
        record.source = prepared.record.source;

        if let Some(existing) = existing
            && let (Some(checksum), Some(locked_checksum)) = (&record.checksum, &existing.checksum)
            && let Some(rehashed_checksum) = compare_checksums(
                checksum,
                locked_checksum,
                Some(&|algorithm| rehash_download(&prepared.download_file, algorithm)),
                |actual, expected| {
                    ProtoLockError::mismatched_checksum(record.source.as_ref(), actual, expected)
                },
            )?
        {
            // Keep the algorithm that was locked
            record.checksum = Some(rehashed_checksum);
        }

        locker.replace_record_in_lockfile(&record)?;

        Ok(LockOutcome::Locked(record))
    }

    /// Build the tool from source using a set of requirements and instructions
    /// into the `~/.proto/tools/<version>` folder.
    #[instrument(skip(self, options))]
    async fn build_from_source(
        &self,
        options: InstallOptions,
    ) -> Result<LockRecord, ProtoInstallError> {
        debug!(
            tool = self.tool.context.as_str(),
            "Installing tool by building from source"
        );

        if !self
            .tool
            .plugin
            .has_func(PluginFunction::BuildInstructions)
            .await
        {
            return Err(ProtoInstallError::UnsupportedBuildFromSource {
                tool: self.tool.get_name().to_owned(),
            });
        }

        let proto = &self.tool.proto;

        let output: BuildInstructionsOutput = proto.create_metric().record_tool_install_step(
            &self.tool.context,
            "prepare_build_instructions",
            self.tool
                .plugin
                .cache_func_with(
                    PluginFunction::BuildInstructions,
                    BuildInstructionsInput {
                        context: self.tool.create_plugin_context(self.spec),
                        install_dir: self.tool.to_virtual_path(&self.product_dir),
                        temp_dir: self.tool.to_virtual_path(&self.temp_dir),
                    },
                )
                .await,
        )?;

        let mut system = System::default();
        let config = proto.load_config()?;

        if let Some(pm) = config.settings.build.system_package_manager.get(&system.os) {
            if let Some(pm) = pm {
                system.manager = Some(*pm);

                debug!(
                    tool = self.tool.context.as_str(),
                    "Overwriting system package manager to {} for {}", pm, system.os
                );
            } else {
                system.manager = None;

                debug!(
                    tool = self.tool.context.as_str(),
                    "Disabling system package manager because {} was disabled for {}",
                    color::property("settings.build.system-package-manager"),
                    system.os
                );
            }
        }

        let record = Builder::new(
            self.tool,
            BuilderOptions {
                config,
                console: options.console.as_ref(),
                install_dir: &self.product_dir,
                http_client: proto.get_plugin_loader()?.get_http_client()?,
                log_writer: options
                    .log_writer
                    .as_ref()
                    .expect("Logger required for builder!"),
                on_phase_change: options.on_phase_change.clone(),
                skip_prompts: options.skip_prompts,
                skip_ui: options.skip_ui,
                system,
                temp_dir: &self.temp_dir,
                version: self.spec.get_resolved_version(),
            },
        )
        .build(output)
        .await?;

        // Verify against lockfile
        Locker::new(self.tool).verify_locked_record(self.spec, &record)?;

        Ok(record)
    }

    /// Call the plugin's `download_prebuilt` function for the provided temp
    /// directory. The output is cached (unless caching is disabled), so calling
    /// again with the same temp directory doesn't call the plugin.
    async fn load_prebuilt_output(
        &self,
        temp_dir: &Path,
    ) -> Result<DownloadPrebuiltOutput, ProtoInstallError> {
        let proto = &self.tool.proto;

        // Already created when installing, but not when locking,
        // and the plugin may write to it
        fs::create_dir_all(temp_dir)?;

        let output = proto.create_metric().record_tool_install_step(
            &self.tool.context,
            "prepare_download_prebuilt",
            self.tool
                .plugin
                .cache_func_with(
                    PluginFunction::DownloadPrebuilt,
                    DownloadPrebuiltInput {
                        context: self.tool.create_plugin_context(self.spec),
                        install_dir: self.tool.to_virtual_path(&self.product_dir),
                        temp_dir: self.tool.to_virtual_path(temp_dir),
                    },
                )
                .await,
        )?;

        Ok(output)
    }

    /// Download the tool (as an archive) from its distribution registry into
    /// the provided temp directory, and verify it with every verifier that the
    /// plugin provides. The download is not unpacked, so the returned lock record,
    /// which contains a digest of the download, can be created without installing
    /// the tool.
    #[instrument(skip(self, options))]
    pub async fn prepare_prebuilt(
        &self,
        temp_dir: &Path,
        options: &InstallOptions,
    ) -> Result<PreparedPrebuilt, ProtoInstallError> {
        if !self
            .tool
            .plugin
            .has_func(PluginFunction::DownloadPrebuilt)
            .await
        {
            return Err(ProtoInstallError::UnsupportedDownloadPrebuilt {
                tool: self.tool.get_name().to_owned(),
            });
        }

        let proto = &self.tool.proto;
        let client = proto.get_plugin_loader()?.get_http_client()?;
        let config = proto.load_config()?;
        let output = self.load_prebuilt_output(temp_dir).await?;

        let mut record = self.tool.create_locked_record();
        record.variant = output.variant.clone();

        let create_downloader =
            || client.create_downloader_with_headers(output.http_headers.clone());

        // The deprecated fields only apply when there are no verifiers
        let is_legacy = output.verify.is_empty();
        let verifiers = if is_legacy {
            create_legacy_verifier(&output).into_iter().collect()
        } else {
            output.verify.clone()
        };

        // Validate every verifier and URL, including nested ones, before anything is
        // downloaded, so that an install never gets further than what we can verify
        let download_url = self.resolve_secure_url(config, &output.download_url)?;
        let sources = collect_sources(&verifiers)?;
        let source_downloads = sources
            .iter()
            .map(|source| {
                let Some(url) = source.url else {
                    return Ok(None);
                };

                let url = self.resolve_secure_url(config, url)?;
                let name = self.resolve_file_name(source.name.map(String::from).as_ref(), &url)?;

                Ok(Some((url, name)))
            })
            .collect::<Result<Vec<_>, ProtoInstallError>>()?;

        let download_name = self.resolve_file_name(output.download_name.as_ref(), &download_url)?;
        let download_file = temp_dir.join(&download_name);

        record.source = Some(download_url.clone());
        options.on_phase_change.as_ref().inspect(|func| {
            func(InstallPhase::Download {
                url: download_url.clone(),
                file: download_name.clone(),
            });
        });

        debug!(
            tool = self.tool.context.as_str(),
            "Downloading tool archive"
        );

        proto.create_metric().record_tool_install_step(
            &self.tool.context,
            "download_archive",
            net::download_from_url_with_options(
                &download_url,
                &download_file,
                DownloadOptions {
                    downloader: Some(Box::new(create_downloader())),
                    on_chunk: options.on_download_chunk.clone(),
                    ..Default::default()
                },
            )
            .await,
        )?;

        // Resolve everything that the verifiers require, in the same order as the sources
        let mut materials = vec![];
        let mut checksum_file = None;

        for (index, (source, source_download)) in sources.iter().zip(source_downloads).enumerate() {
            let Some((url, name)) = source_download else {
                materials.push(Material {
                    role: source.role,
                    name: source.name.unwrap_or(source.role).to_owned(),
                    bytes: source.inline.unwrap_or_default().into(),
                });

                continue;
            };

            let file = resolve_material_path(temp_dir, &name, index);

            options.on_phase_change.as_ref().inspect(|func| {
                func(InstallPhase::Verify {
                    url: url.clone(),
                    file: name.clone(),
                });
            });

            debug!(
                tool = self.tool.context.as_str(),
                role = source.role,
                file = ?file,
                "Downloading file to verify the tool with"
            );

            proto.create_metric().record_tool_install_step(
                &self.tool.context,
                "download_checksum",
                net::download_from_url_with_options(
                    &url,
                    &file,
                    DownloadOptions::new(create_downloader()),
                )
                .await,
            )?;

            materials.push(Material {
                role: source.role,
                name,
                bytes: fs::read_file_bytes(&file)?,
            });
            checksum_file.get_or_insert(file);
        }

        let mut resolved_verifiers = resolve_verifiers(&verifiers, &mut materials.into_iter());
        let subject = Subject::new(&download_name, SubjectData::File(download_file.clone()));

        record.checksum = Some(if verifiers.is_empty() {
            self.hash_unverified(subject).await?
        } else if is_legacy
            && self
                .tool
                .plugin
                .has_func(PluginFunction::VerifyChecksum)
                .await
            && let Some(verifier) = resolved_verifiers.pop()
        {
            self.verify_with_plugin(temp_dir, &download_file, subject, verifier, checksum_file)
                .await?
        } else {
            self.verify_download(subject, resolved_verifiers).await?
        });

        Ok(PreparedPrebuilt {
            download_file,
            download_name,
            output,
            record,
        })
    }

    /// Download and verify the tool (as an archive) with [`Installer::prepare_prebuilt`],
    /// then unpack it into the `~/.proto/tools/<version>` folder.
    #[instrument(skip(self, options))]
    async fn install_from_prebuilt(
        &self,
        options: InstallOptions,
    ) -> Result<LockRecord, ProtoInstallError> {
        debug!(
            tool = self.tool.context.as_str(),
            "Installing tool by downloading a pre-built archive"
        );

        // Unpack into a staging directory within the (locked) temp directory,
        // and move it into place once complete, so that the install directory
        // never contains a partial tree (from a killed unpack), or stale files
        // from a previous install (when forced)
        let download_dir = self.temp_dir.join("in");
        let staging_dir = self.temp_dir.join("out");
        let previous_dir = self.temp_dir.join("old");

        let PreparedPrebuilt {
            download_file,
            download_name,
            output,
            mut record,
        } = self.prepare_prebuilt(&download_dir, &options).await?;

        // Verify against the lockfile before anything is unpacked or executed,
        // as a download that matches its own (upstream) checksum may still
        // differ from the one that was locked
        if let Some(rehashed_checksum) = Locker::new(self.tool).verify_locked_record_with(
            self.spec,
            &record,
            Some(&|algorithm| rehash_download(&download_file, algorithm)),
        )? {
            // Keep the algorithm that was locked
            record.checksum = Some(rehashed_checksum);
        }

        let proto = &self.tool.proto;

        fs::remove_dir_all(&staging_dir)?;
        fs::remove_dir_all(&previous_dir)?;
        fs::create_dir_all(&staging_dir)?;

        // Attempt to unpack the archive
        debug!(
            tool = self.tool.context.as_str(),
            download_file = ?download_file,
            install_dir = ?self.product_dir,
            staging_dir = ?staging_dir,
            "Attempting to unpack archive",
        );

        if self
            .tool
            .plugin
            .has_func(PluginFunction::UnpackArchive)
            .await
        {
            options.on_phase_change.as_ref().inspect(|func| {
                func(InstallPhase::Unpack {
                    file: download_name.clone(),
                });
            });

            proto.create_metric().record_tool_install_step(
                &self.tool.context,
                "unpack_archive",
                self.tool
                    .plugin
                    .call_func_without_output(
                        PluginFunction::UnpackArchive,
                        UnpackArchiveInput {
                            input_file: self.tool.to_virtual_path(&download_file),
                            output_dir: self.tool.to_virtual_path(&staging_dir),
                            context: self.tool.create_plugin_context(self.spec),
                        },
                    )
                    .await,
            )?;
        }
        // Is an archive, unpack it
        else if is_archive_file(&download_file) {
            options.on_phase_change.as_ref().inspect(|func| {
                func(InstallPhase::Unpack {
                    file: download_name.clone(),
                });
            });

            let (ext, unpacked_path) = proto.create_metric().record_tool_install_step(
                &self.tool.context,
                "unpack_archive",
                archive::unpack(
                    &staging_dir,
                    &self.temp_dir,
                    &download_file,
                    output.archive_prefix.as_deref(),
                )
                .await,
            )?;

            // If the archive was compressed without tar or other formats,
            // it's a single file, so assume a file and update perms
            if get_compression_extensions().contains(&ext) && unpacked_path.is_file() {
                fs::update_perms(unpacked_path, None)?;
            }
        }
        // Not an archive, assume a file and copy
        else {
            let install_path = staging_dir.join(path::exe_name(path::encode_component(
                self.tool.get_file_name(),
            )));

            proto.create_metric().record_tool_install_step(
                &self.tool.context,
                "copy_executable",
                fs::rename(&download_file, &install_path)
                    .and_then(|_| fs::update_perms(install_path, None)),
            )?;
        }

        // Keep the existing install (when forced) until the new one is set up,
        // so that it can be restored if the post-install script or verification fails
        let has_previous = self
            .replace_product_dir(&staging_dir, &previous_dir)
            .await?;

        if let Err(error) = self.finish_prebuilt(&output).await {
            if has_previous && let Some(previous_dir) = Some(previous_dir) {
                self.restore_product_dir(&previous_dir).await;
            }

            return Err(error);
        }

        fs::remove_dir_all(&staging_dir)?;
        fs::remove_dir_all(&previous_dir)?;

        Ok(record)
    }

    /// Move the staged install into the install directory, and move the existing
    /// install directory (if any) aside first. Returns true if one was moved.
    async fn replace_product_dir(
        &self,
        staging_dir: &Path,
        previous_dir: &Path,
    ) -> Result<bool, ProtoInstallError> {
        let has_previous = self.product_dir.exists();

        if has_previous {
            debug!(
                tool = self.tool.context.as_str(),
                install_dir = ?self.product_dir,
                "Moving the existing install aside",
            );

            move_dir(&self.product_dir, previous_dir).await?;
        } else if let Some(parent) = self.product_dir.parent() {
            fs::create_dir_all(parent)?;
        }

        if let Err(error) = move_dir(staging_dir, &self.product_dir).await {
            if has_previous && let Some(previous_dir) = Some(previous_dir) {
                self.restore_product_dir(previous_dir).await;
            }

            return Err(error.into());
        }

        Ok(has_previous)
    }

    /// Remove the new install directory, and move the previous install back.
    async fn restore_product_dir(&self, previous_dir: &Path) {
        let _ = fs::remove_dir_all(&self.product_dir);

        debug!(
            tool = self.tool.context.as_str(),
            install_dir = ?self.product_dir,
            "Restoring the previous install",
        );

        if let Err(error) = move_dir(previous_dir, &self.product_dir).await {
            warn!(
                tool = self.tool.context.as_str(),
                install_dir = ?self.product_dir,
                "Failed to restore the previous install: {error}",
            );
        }
    }

    /// Run the post-install script, and verify that the primary executable
    /// exists, once the pre-built has been moved into the install directory.
    async fn finish_prebuilt(
        &self,
        output: &DownloadPrebuiltOutput,
    ) -> Result<(), ProtoInstallError> {
        let proto = &self.tool.proto;

        // Execute post install script
        if let Some(rel_script) = &output.post_script {
            let abs_script = self.product_dir.join(rel_script);

            if !abs_script.exists() {
                warn!(
                    tool = self.tool.context.as_str(),
                    script = ?abs_script,
                    "Post-install script does not exist",
                );
            } else {
                // The shell still requires the script to be executable on Unix,
                // which archives (and plugins) don't always preserve
                if cfg!(unix) && !fs::is_executable(&abs_script) {
                    fs::update_perms(&abs_script, None)?;
                }

                debug!(
                    tool = self.tool.context.as_str(),
                    script = ?abs_script,
                    "Executing post-install script",
                );

                // Run through a shell, as the script may not be
                // directly executable on its own
                let mut command = process::new_shell_command(&abs_script);
                command.args(&output.post_script_args);
                command.cwd(&self.product_dir);

                proto.create_metric().record_tool_install_step(
                    &self.tool.context,
                    "post_install_script",
                    process::exec_command(&mut command).await,
                )?;
            }
        }

        // Verify the primary executable exists before the install is recorded,
        // as it may be missing when the archive's prefix didn't match
        if self
            .tool
            .plugin
            .has_func(PluginFunction::LocateExecutables)
            .await
        {
            match Locator::new(self.tool, self.spec)
                .try_locate_exe_file()
                .await
            {
                Ok(_) => {}
                Err(ProtoLocateError::MissingToolExecutable { tool, path }) => {
                    return Err(match &output.archive_prefix {
                        Some(prefix) => ProtoInstallError::MissingExecutableWithPrefix {
                            tool,
                            path,
                            prefix: prefix.to_owned(),
                        },
                        None => ProtoLocateError::MissingToolExecutable { tool, path }.into(),
                    });
                }
                Err(error) => return Err(error.into()),
            };
        }

        Ok(())
    }

    /// Uninstall the tool by deleting the current install directory.
    #[instrument(skip(self))]
    pub async fn uninstall(&self) -> Result<bool, ProtoInstallError> {
        if !self.product_dir.exists() {
            debug!(
                tool = self.tool.context.as_str(),
                "Tool has not been installed, aborting"
            );

            return Ok(false);
        }

        if self
            .tool
            .plugin
            .has_func(PluginFunction::NativeUninstall)
            .await
        {
            debug!(
                tool = self.tool.context.as_str(),
                "Uninstalling tool natively"
            );

            let output: NativeUninstallOutput = self
                .tool
                .plugin
                .call_func_with(
                    PluginFunction::NativeUninstall,
                    NativeUninstallInput {
                        context: self.tool.create_plugin_context(self.spec),
                        uninstall_dir: self.tool.to_virtual_path(&self.product_dir),
                    },
                )
                .await?;

            if !output.uninstalled && !output.skip_uninstall {
                return Err(ProtoInstallError::FailedUninstall {
                    tool: self.tool.get_name().to_owned(),
                    error: output.error.unwrap_or_default(),
                });
            }
        }

        debug!(
            tool = self.tool.context.as_str(),
            install_dir = ?self.product_dir,
            "Deleting install directory"
        );

        fs::remove_dir_all(&self.product_dir)?;

        debug!(
            tool = self.tool.context.as_str(),
            "Successfully uninstalled tool"
        );

        Ok(true)
    }

    /// Hash a download that has no verifiers, so that it can still be locked.
    async fn hash_unverified(&self, mut subject: Subject) -> Result<Checksum, ProtoInstallError> {
        debug!(
            tool = self.tool.context.as_str(),
            file = subject.name,
            "Download has not been verified, as the plugin doesn't provide a way to",
        );

        self.tool.proto.create_metric().record_tool_install_step(
            &self.tool.context,
            "generate_checksum",
            run_in_background(move || subject.digest(ChecksumAlgorithm::Sha256)).await,
        )
    }

    /// Verify the download, and return the digest to lock.
    async fn verify_download(
        &self,
        subject: Subject,
        verifiers: Vec<ResolvedVerifier>,
    ) -> Result<Checksum, ProtoInstallError> {
        debug!(
            tool = self.tool.context.as_str(),
            file = subject.name,
            "Verifying downloaded file",
        );

        let (checksum, signers) = self.tool.proto.create_metric().record_tool_install_step(
            &self.tool.context,
            "verify_checksum",
            run_in_background(move || {
                let mut verified = verify_subject(subject, &verifiers)?;
                let checksum = verified.subject.digest(verified.lock_algorithm)?;

                Ok((checksum, verified.signers))
            })
            .await,
        )?;

        debug!(
            tool = self.tool.context.as_str(),
            checksum = checksum.to_string(),
            signers = ?signers,
            "Successfully verified downloaded file"
        );

        Ok(checksum)
    }

    /// Verify the download with the plugin's `verify_checksum` function, and return
    /// the digest to lock. Only supported for the deprecated `checksum*` fields.
    async fn verify_with_plugin(
        &self,
        temp_dir: &Path,
        download_file: &Path,
        mut subject: Subject,
        verifier: ResolvedVerifier,
        checksum_file: Option<PathBuf>,
    ) -> Result<Checksum, ProtoInstallError> {
        let proto = &self.tool.proto;
        let temp_dir = temp_dir.to_path_buf();

        let LegacyChecksum {
            checksum_file,
            download_checksum,
            lock_checksum,
        } = proto.create_metric().record_tool_install_step(
            &self.tool.context,
            "generate_checksum",
            run_in_background(move || {
                LegacyChecksum::resolve(&mut subject, &verifier, checksum_file, &temp_dir)
            })
            .await,
        )?;

        debug!(
            tool = self.tool.context.as_str(),
            download_file = ?download_file,
            checksum_file = ?checksum_file,
            "Verifying downloaded file with the plugin",
        );

        let output: VerifyChecksumOutput = proto.create_metric().record_tool_install_step(
            &self.tool.context,
            "verify_checksum",
            self.tool
                .plugin
                .call_func_with(
                    PluginFunction::VerifyChecksum,
                    VerifyChecksumInput {
                        checksum_file: self.tool.to_virtual_path(&checksum_file),
                        download_file: self.tool.to_virtual_path(download_file),
                        download_checksum: Some(download_checksum.clone()),
                        context: self.tool.create_plugin_context(self.spec),
                    },
                )
                .await,
        )?;

        if !output.verified {
            return Err(ProtoInstallError::InvalidChecksum {
                hash: download_checksum.to_string(),
                checksum: checksum_file,
                download: download_file.to_path_buf(),
            });
        }

        debug!(
            tool = self.tool.context.as_str(),
            "Successfully verified downloaded file"
        );

        Ok(lock_checksum)
    }

    /// Rewrite the URL with the configured rules, and return an error if it's insecure.
    fn resolve_secure_url(
        &self,
        config: &ProtoConfig,
        url: &str,
    ) -> Result<String, ProtoInstallError> {
        let url = config.rewrite_url(url);

        if !config.settings.http.allow_insecure_urls && is_insecure_url(&url) {
            return Err(ProtoInstallError::InsecureUrl {
                tool: self.tool.get_name().to_owned(),
                url,
            });
        }

        Ok(url)
    }

    pub fn resolve_file_name(
        &self,
        name: Option<&String>,
        url: &str,
    ) -> Result<String, ProtoInstallError> {
        let name = name
            .cloned()
            .unwrap_or_else(|| extract_file_name_from_url(url));

        Path::new(&name)
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name.to_string())
            .ok_or_else(|| ProtoInstallError::InvalidFileName {
                tool: self.tool.get_name().to_owned(),
                name,
            })
    }
}

/// Hash or verify files on a thread where blocking is acceptable, as downloads
/// can be large, and would otherwise stall other tasks, like parallel installs.
async fn run_in_background<T: Send + 'static>(
    func: impl FnOnce() -> Result<T, ProtoVerifyError> + Send + 'static,
) -> Result<T, ProtoInstallError> {
    let span = Span::current();

    Ok(spawn_blocking(move || span.in_scope(func))
        .await
        .map_err(|error| ProtoInstallError::FailedJoin {
            error: Box::new(error),
        })??)
}

/// Hash the downloaded file with the algorithm of its locked checksum.
fn rehash_download(file: &Path, algorithm: ChecksumAlgorithm) -> Result<Checksum, ProtoLockError> {
    Subject::new(fs::file_name(file), SubjectData::File(file.to_path_buf()))
        .digest(algorithm)
        .map_err(|error| ProtoLockError::FailedRehash {
            path: file.to_path_buf(),
            error: Box::new(error),
        })
}

/// Move a directory, retrying for a few seconds on Windows, where an antivirus
/// scanning newly unpacked files briefly denies access to them. When the
/// directories are on different devices, copy it instead.
async fn move_dir(from: &Path, to: &Path) -> Result<(), FsError> {
    use std::fs;
    use std::io;

    let mut attempt = 0;

    loop {
        let error = match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(error) => error,
        };

        if error.kind() == io::ErrorKind::CrossesDevices {
            return copy_dir_with_links(from, to)
                .and_then(|_| fs::remove_dir_all(from))
                .map_err(|error| FsError::Rename {
                    from: from.to_path_buf(),
                    to: to.to_path_buf(),
                    error: Box::new(error),
                });
        }

        if cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied && attempt < 10 {
            attempt += 1;

            tokio::time::sleep(Duration::from_millis((50 << attempt).min(1000))).await;

            continue;
        }

        return Err(FsError::Rename {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
            error: Box::new(error),
        });
    }
}

/// Copy a directory recursively, recreating symlinks instead of following them.
fn copy_dir_with_links(from: &Path, to: &Path) -> std::io::Result<()> {
    use std::fs;

    fs::create_dir_all(to)?;

    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let from_path = entry.path();
        let to_path = to.join(entry.file_name());
        let file_type = entry.file_type()?;

        if file_type.is_symlink() {
            let target = fs::read_link(&from_path)?;

            #[cfg(unix)]
            std::os::unix::fs::symlink(&target, &to_path)?;

            #[cfg(windows)]
            if from_path.is_dir() {
                std::os::windows::fs::symlink_dir(&target, &to_path)?;
            } else {
                std::os::windows::fs::symlink_file(&target, &to_path)?;
            }
        } else if file_type.is_dir() {
            copy_dir_with_links(&from_path, &to_path)?;
        } else {
            fs::copy(&from_path, &to_path)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rehash_errors_when_the_download_cant_be_read() {
        let sandbox = starbase_sandbox::create_empty_sandbox();
        let file = sandbox.path().join("missing.tar.gz");

        assert!(matches!(
            rehash_download(&file, ChecksumAlgorithm::Sha512),
            Err(ProtoLockError::FailedRehash { path, .. }) if path == file
        ));
    }
}

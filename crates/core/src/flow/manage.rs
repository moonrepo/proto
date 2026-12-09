pub use super::manage_error::ProtoManageError;
use crate::flow::install::{InstallOptions, Installer};
use crate::flow::link::Linker;
use crate::flow::lock::Locker;
use crate::flow::resolve::Resolver;
use crate::lockfile::LockRecord;
use crate::telemetry::cache_status;
use crate::tool::Tool;
use crate::tool_manifest::ToolManifestVersion;
use crate::tool_spec::ToolSpec;
use proto_pdk_api::{InstallStrategy, PluginFunction, SyncManifestInput, SyncManifestOutput};
use starbase_styles::color;
use starbase_utils::fs::{self, FsError};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};
use tracing::{debug, instrument, warn};

/// How long to wait between attempts to lock an install's temporary
/// directory, while another process is removing it.
const LOCK_RETRY_INTERVAL: Duration = Duration::from_millis(10);

/// How long to keep retrying to lock an install's temporary directory,
/// before failing with the last error.
const LOCK_RETRY_TIMEOUT: Duration = Duration::from_secs(5);

#[allow(clippy::large_enum_variant)]
enum InstallOutcome {
    AlreadyInstalled,
    InstalledConcurrently,
    Installed(LockRecord),
}

/// Set up and tears down tools.
pub struct Manager<'tool> {
    tool: &'tool mut Tool,
}

impl<'tool> Manager<'tool> {
    pub fn new(tool: &'tool mut Tool) -> Self {
        Self { tool }
    }

    /// Setup the tool by resolving a semantic version, installing the tool,
    /// locating binaries, creating shims, and more.
    ///
    /// Concurrent installs of the same version, from any process, are
    /// serialized through a lock on the version-keyed temp directory, and
    /// only the first will do the actual work.
    #[instrument(skip(self, options))]
    pub async fn install(
        &mut self,
        spec: &mut ToolSpec,
        options: InstallOptions,
    ) -> Result<Option<LockRecord>, ProtoManageError> {
        let timer = self.tool.proto.create_metric();
        let strategy = install_strategy_name(&options.strategy);
        let mut cache = "unknown";

        // Lock the version-keyed temporary directory instead of the
        // install directory, because the latter needs to be clean for
        // "build from source", and the `.lock` file breaks that contract
        let temp_dir = self.tool.get_version_temp_dir(spec);

        // The temp directory is removed once an install finishes (below), and
        // a process waiting on the lock responds by re-creating the `.lock`
        // file. The re-creation can interleave with a directory removal (from
        // the tail end of this method, or from `cleanup`), failing as
        // `NotFound` or `InvalidArgument` (macOS) when the removal wins the
        // open, or as `RequireDir` when it wins the directory probe, so retry
        // until the lock file sticks. Waiting for the lock itself isn't an
        // error, so the time limit only applies to these failures, which
        // otherwise repeat forever when the directory can never be created.
        let lock_started = Instant::now();

        let mut install_lock = loop {
            let error = match fs::lock_directory(&temp_dir) {
                Ok(lock) => break lock,
                Err(error) => error,
            };

            let retry = match &error {
                FsError::Create { error, .. } => matches!(
                    error.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidInput
                ),
                FsError::RequireDir { .. } => true,
                _ => false,
            };

            if !retry || lock_started.elapsed() >= LOCK_RETRY_TIMEOUT {
                return Err(error.into());
            }

            tokio::time::sleep(LOCK_RETRY_INTERVAL).await;
        };

        let result = async {
            match self.do_install(spec, options).await? {
                InstallOutcome::AlreadyInstalled | InstallOutcome::InstalledConcurrently => {
                    cache = "hit";
                    self.post_install(spec, None).await?;

                    Ok(None)
                }
                InstallOutcome::Installed(record) => {
                    cache = "miss";
                    self.post_install(spec, Some(&record)).await?;

                    Ok(Some(record))
                }
            }
        }
        .await;

        // Clean up staged downloads while still holding the lock, but keep the
        // directory and the `.lock` file itself: a process waiting on the lock
        // responds to the file's removal (performed by unlock) by re-creating
        // it, and deleting the directory out from under that re-creation is
        // a race.
        let _ = fs::remove_dir_all_except(&temp_dir, vec![fs::LOCK_FILE.into()]);

        install_lock.unlock()?;

        // The handle must be closed before the directory can be removed, as
        // Windows may keep the deleted `.lock` file's name alive until then
        drop(install_lock);

        // Then remove the directory itself, but only when empty and never
        // recursively, as a waiting process may have already re-created the
        // `.lock` file, which must not be deleted from under it. When the
        // removal loses that race, the empty directory is left behind for
        // `cleanup` to remove once it's no longer locked.
        let _ = std::fs::remove_dir(&temp_dir);

        timer.record_tool_install(&self.tool.context, strategy, cache, result)
    }

    async fn do_install(
        &mut self,
        spec: &mut ToolSpec,
        options: InstallOptions,
    ) -> Result<InstallOutcome, ProtoManageError> {
        let version = Resolver::resolve(self.tool, spec, false).await?;

        if self.tool.is_installed_while_locked(spec) && !options.force {
            return Ok(InstallOutcome::AlreadyInstalled);
        }

        // While we were waiting on the lock, another process may have
        // installed this version, so reload the latest manifest from
        // disk and check again
        if self.was_installed_concurrently(spec, &options).await? {
            return Ok(InstallOutcome::InstalledConcurrently);
        }

        // An existing directory may be a live install of this version (when
        // forced), or of another version that shares its directory (one that
        // only differs by case on a case-insensitive file system)
        let product_dir = self.tool.get_product_dir(spec);
        let product_dir_existed = product_dir.exists();

        let record = match Installer::new(self.tool, spec).install(options).await {
            // Update lock record with resolved spec information
            Ok(Some(mut record)) => {
                record.version = Some(version.clone());
                record.spec = Some(spec.req.clone());
                record.metadata = self.tool.metadata.lock_options.metadata.clone();
                record
            }
            // Return an existing lock record if already installed
            Ok(None) => {
                return Ok(InstallOutcome::AlreadyInstalled);
            }
            // Clean up our partial install if it failed, but only when this
            // install created the directory, so that a live install is kept
            Err(error) => {
                if !product_dir_existed {
                    debug!(
                        tool = self.tool.context.as_str(),
                        install_dir = ?product_dir,
                        "Failed to install tool, cleaning up",
                    );

                    let _ = fs::remove_dir_all(&product_dir);
                }

                return Err(error.into());
            }
        };

        Ok(InstallOutcome::Installed(record))
    }

    #[instrument(skip(self))]
    async fn post_install(
        &mut self,
        spec: &mut ToolSpec,
        record: Option<&LockRecord>,
    ) -> Result<(), ProtoManageError> {
        if let Some(record) = record {
            // Add record to lockfile
            if spec.update_lockfile {
                Locker::new(self.tool).insert_install_record(spec, record)?;
            }

            // Add version to manifest and persist it *before* releasing the
            // lock, so that other processes waiting on the lock immediately
            // see the completed install once they acquire it
            let version = record.version.as_ref().unwrap();
            let entry = ToolManifestVersion {
                lock: Some(record.for_manifest()),
                suffix: self.tool.inventory.config.version_suffix.clone(),
                ..Default::default()
            };

            self.tool
                .inventory
                .manifest
                .update(|manifest| manifest.add_version(version, entry))?;
        }
        // Already installed (before the lockfile was enabled, or by another
        // project), so record it, as installing it would have
        else if spec.update_lockfile {
            Locker::new(self.tool).insert_record_for_existing_install(spec)?;
        }

        // Link all the things
        Linker::link(self.tool, spec, record.is_some()).await?;

        Ok(())
    }

    /// Teardown the tool by uninstalling the current version, removing the version
    /// from the manifest, and cleaning up temporary files. Return true if the teardown occurred.
    #[instrument(skip(self))]
    pub async fn uninstall(&mut self, spec: &mut ToolSpec) -> Result<bool, ProtoManageError> {
        let timer = self.tool.proto.create_metric();
        let mut cache = "unknown";

        let result = async {
            self.cleanup().await?;

            let version = Resolver::resolve(self.tool, spec, false).await?;
            cache = cache_status(self.tool.is_installed(spec));

            // Removing the install directory while another process is
            // (re)installing the version would break that install, and
            // it would then be recorded as installed regardless
            if self.tool.is_installing(spec) {
                debug!(
                    tool = self.tool.context.as_str(),
                    version = %version,
                    "Version is currently being installed by another process, skipping uninstall"
                );

                return Ok(false);
            }

            // Locate bins and shims before the install directory is removed,
            // as plugins may scan it to find their executables. If no more
            // versions in general, delete everything. Otherwise, reconcile the
            // bins for just this version: orphaned bins are removed and shared
            // bins are re-pointed to the next highest version.
            let linker = Linker::new(self.tool, spec)?;
            let mut unlinks = None;

            if self.tool.is_installed(spec) {
                let manifest = &self.tool.inventory.manifest;
                let last_version = manifest.installed_versions.is_empty()
                    || manifest.is_only_version(&version);

                match linker.locate_unlinks(&version, last_version).await {
                    Ok(result) => {
                        unlinks = Some(result);
                    }
                    // Don't block the uninstall of a broken install
                    Err(error) => {
                        warn!(
                            tool = self.tool.context.as_str(),
                            version = %version,
                            "Failed to locate the shims and binaries of {} {}, they will not be removed. Run {} to remove them. {error}",
                            self.tool.get_name(),
                            version,
                            color::shell("proto regen --bin"),
                        );
                    }
                }
            }

            if !Installer::new(self.tool, spec).uninstall().await? {
                return Ok(false);
            }

            // Remove records from all lockfiles, as the version
            // may be tracked by multiple configs
            if spec.update_lockfile {
                for file in self.tool.proto.load_file_manager()?.get_config_files() {
                    if file.locked {
                        Locker::for_config(self.tool, &file.path)
                            .remove_version_from_lockfile(&version)?;
                    }
                }
            }

            // Delete bins and shims
            if let Some(unlinks) = unlinks {
                linker.unlink(unlinks)?;
            }

            // We must do this last because the location resolves above
            // require `installed_versions` to have values!
            self.tool
                .inventory
                .manifest
                .update(|manifest| manifest.remove_version(&version))?;

            Ok(true)
        }
        .await;

        timer.record_tool_uninstall(&self.tool.context, "version", cache, result)
    }

    /// Delete temporary files and downloads for this tool. Directories that
    /// are locked by another process (an install currently in progress) are
    /// skipped, so that we don't delete its lock file or in-flight downloads.
    #[instrument(skip(self))]
    pub async fn cleanup(&self) -> Result<(), ProtoManageError> {
        debug!(
            tool = self.tool.context.as_str(),
            "Cleaning up temporary files and downloads"
        );

        let temp_dir = self.tool.get_temp_dir();

        if !temp_dir.exists() {
            return Ok(());
        }

        for entry in fs::read_dir(temp_dir)? {
            let path = entry.path();

            if path.is_dir() {
                if fs::is_dir_locked(&path) {
                    debug!(
                        tool = self.tool.context.as_str(),
                        dir = ?path,
                        "Skipping temporary directory, an install is currently in progress"
                    );

                    continue;
                }

                fs::remove_dir_all(&path)?;
            } else {
                fs::remove_file(&path)?;
            }
        }

        Ok(())
    }

    /// Sync the local tool manifest with changes from the plugin. Changes made
    /// by proto itself (installs and uninstalls) are persisted as they happen.
    #[instrument(skip(self))]
    pub async fn sync_manifest(self) -> Result<(), ProtoManageError> {
        if !self
            .tool
            .plugin
            .has_func(PluginFunction::SyncManifest)
            .await
        {
            return Ok(());
        }

        debug!(
            tool = self.tool.context.as_str(),
            "Syncing manifest with changes"
        );

        let output: SyncManifestOutput = self
            .tool
            .plugin
            .call_func_with(
                PluginFunction::SyncManifest,
                SyncManifestInput {
                    context: self.tool.create_plugin_unresolved_context(),
                },
            )
            .await?;

        if !output.skip_sync
            && let Some(versions) = output.versions
        {
            // The plugin's versions replace the manifest's, while keeping the
            // metadata of versions that are still installed
            self.tool.inventory.manifest.update(|manifest| {
                let mut entries = BTreeMap::default();
                let mut installed = BTreeSet::default();

                for key in versions {
                    let value = manifest.versions.get(&key).cloned().unwrap_or_default();

                    installed.insert(key.clone());
                    entries.insert(key, value);
                }

                manifest.versions = entries;
                manifest.installed_versions = installed;
            })?;
        }

        Ok(())
    }

    async fn was_installed_concurrently(
        &mut self,
        spec: &ToolSpec,
        options: &InstallOptions,
    ) -> Result<bool, ProtoManageError> {
        self.tool.inventory.manifest.reload_from_disk()?;

        if self.tool.is_installed_while_locked(spec) && !options.force {
            debug!(
                tool = self.tool.context.as_str(),
                "Tool was installed by another process while waiting on the install lock, continuing"
            );

            return Ok(true);
        }

        Ok(false)
    }
}

fn install_strategy_name(strategy: &InstallStrategy) -> &'static str {
    match strategy {
        InstallStrategy::BuildFromSource => "build-from-source",
        InstallStrategy::DownloadPrebuilt => "download-prebuilt",
    }
}

pub use super::lock_error::ProtoLockError;
use crate::ProtoEnvironment;
use crate::lockfile::{LockRecord, ProtoLock, get_lockable_libc};
use crate::tool::Tool;
use crate::tool_spec::ToolSpec;
use proto_pdk_api::{Checksum, ChecksumAlgorithm};
use serde::Serialize;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::{RwLockReadGuard, RwLockWriteGuard};
use system_env::SystemPlatform;
use tracing::{debug, instrument};
use version_spec::{UnresolvedVersionSpec, VersionSpec};

// [x] install many
//      [x] resolve version from lockfile
//      [x] validate lock record
//      [x] create lockfile if it does not exist
//      [x] error if spec/req is not found in lockfile
//      [x] immutable lockfiles
//      [x] orphan pruning
// [x] install one
//      [x] resolve version from lockfile
//      [x] validate lock record
//      [x] immutable lockfiles
//      [x] orphan pruning
// [x] install one version
//      [x] don't resolve version from lockfile
//      [x] validate lock record
//      [x] immutable lockfiles
//      [x] orphan pruning
// [x] uninstall
//      [x] remove from lockfile
//      [x] orphan pruning
// [x] outdated
//      [x] add locked label to table
//      [x] integrate with --update
// [x] run
//      [x] resolve version from lockfile
// [x] status
//      [x] add locked label to table

/// The reason a tool was not locked, see [`LockOutcome::Skipped`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LockSkipReason {
    /// The tool is built from source, which can only be verified by installing.
    BuildFromSource,
    /// The config that owns the tool's records has not enabled a lockfile.
    NoLockfile,
    /// The plugin does not support downloading a pre-built.
    NoPrebuilt,
    /// The plugin has opted out of lockfile records.
    NoRecord,
    /// The plugin installs natively, which can only be verified by installing.
    NativeInstall,
}

/// The result of locking a tool without installing it.
#[derive(Clone, Debug, PartialEq)]
pub enum LockOutcome {
    /// A record for the version and platform already exists with a checksum.
    AlreadyLocked(LockRecord),
    /// The pre-built was downloaded and verified, and its record was written.
    Locked(LockRecord),
    /// The tool can't be locked without installing it, or is not recorded.
    Skipped(LockSkipReason),
}

/// Hashes the download with the provided algorithm.
pub type RehashFn<'a> = &'a dyn Fn(ChecksumAlgorithm) -> Result<Checksum, ProtoLockError>;

/// Compare the checksum of an install with the locked one, and return an error
/// when they differ. A lockfile may have been written with another algorithm
/// than the one the plugin uses now, so if they differ in algorithm, the
/// download is hashed again with the locked one.
///
/// When that matches, the locked checksum is returned, which must be recorded
/// instead of the install's. Nothing is returned when the locked algorithm is
/// weak (md5 or sha1), so that the install's checksum replaces it.
pub(super) fn compare_checksums(
    install: &Checksum,
    locked: &Checksum,
    rehash: Option<RehashFn<'_>>,
    make_error: impl FnOnce(String, String) -> ProtoLockError,
) -> Result<Option<Checksum>, ProtoLockError> {
    if install == locked {
        return Ok(None);
    }

    // Public keys aren't hashes, and can only be compared
    if install.algo != locked.algo
        && !locked.algo.is_key()
        && let Some(rehash) = rehash
    {
        debug!(
            algorithm = %locked.algo,
            "Checksum algorithm differs from the locked one, hashing the download again",
        );

        let actual = rehash(locked.algo)?;

        if actual != *locked {
            return Err(make_error(actual.to_string(), locked.to_string()));
        }

        // Even a weak hash is better than a key, which says nothing about the download
        let is_replaceable = locked.algo.is_weak() && !install.algo.is_key();

        return Ok((!is_replaceable).then_some(actual));
    }

    Err(make_error(install.to_string(), locked.to_string()))
}

/// Manages records in a lockfile.
pub struct Locker<'tool> {
    tool: &'tool Tool,
    config_path: Option<PathBuf>,
}

impl<'tool> Locker<'tool> {
    /// Create a locker for the lockfile that applies to the tool, which is
    /// owned by the closest config that defines a version for it.
    pub fn new(tool: &'tool Tool) -> Self {
        Self {
            tool,
            config_path: None,
        }
    }

    /// Create a locker for the lockfile owned by the config at the provided
    /// path, regardless of which config defines a version for the tool.
    /// Useful when a config has been modified and its lockfile must be kept
    /// in sync. Does nothing if the config has not enabled a lockfile.
    pub fn for_config(tool: &'tool Tool, config_path: impl AsRef<Path>) -> Self {
        Self {
            tool,
            config_path: Some(config_path.as_ref().to_path_buf()),
        }
    }

    fn load_lock(&self) -> Result<Option<RwLockReadGuard<'_, ProtoLock>>, ProtoLockError> {
        let proto = &self.tool.proto;

        Ok(match &self.config_path {
            Some(config_path) => proto.load_file_manager()?.get_lock(config_path)?,
            None => proto.load_lock(&self.tool.context)?,
        })
    }

    fn load_lock_mut(&self) -> Result<Option<RwLockWriteGuard<'_, ProtoLock>>, ProtoLockError> {
        let proto = &self.tool.proto;

        Ok(match &self.config_path {
            Some(config_path) => proto.load_file_manager()?.get_lock_mut(config_path)?,
            None => proto.load_lock_mut(&self.tool.context)?,
        })
    }

    /// Get all resolved versions that have a record in the lockfile. Records
    /// for other operating systems and architectures are included, as a
    /// resolved version applies to every machine, and is inherited when this
    /// platform has no record of its own.
    pub fn get_locked_versions(&self) -> Result<BTreeSet<VersionSpec>, ProtoLockError> {
        let mut versions = BTreeSet::default();

        let Some(lock) = self.load_lock()? else {
            return Ok(versions);
        };

        if let Some(records) = lock.tools.get(self.tool.get_id()) {
            for record in records {
                if record.backend.as_ref() == self.tool.context.backend.as_ref()
                    && let Some(version) = &record.version
                {
                    versions.insert(version.to_owned());
                }
            }
        }

        Ok(versions)
    }

    pub fn get_resolved_locked_record<'a>(&'a self, spec: &'a ToolSpec) -> Option<&'a LockRecord> {
        // From lockfile (after being resolved)
        if let Some(record) = &spec.version_locked {
            return Some(record);
        }

        // From manifest
        if let Some(version) = &spec.version {
            return self.tool.inventory.get_locked_record(version);
        }

        None
    }

    #[instrument(skip(self))]
    pub fn insert_record_into_lockfile(&self, record: &LockRecord) -> Result<(), ProtoLockError> {
        if self.tool.metadata.lock_options.no_record {
            return Ok(());
        }

        let Some(mut lock) = self.load_lock_mut()? else {
            return Ok(());
        };

        let record = record.for_lockfile();

        lock.update(|lockfile| {
            let records = lockfile
                .tools
                .entry(self.tool.get_id().to_owned())
                .or_default();

            // Find an existing record with the same spec
            match records
                .iter_mut()
                .find(|existing| existing.is_match(&record, &self.tool.metadata.lock_options))
            {
                Some(existing) => {
                    // If the new record has a higher version,
                    // we should replace the existing record with it
                    if let (Some(record_version), Some(existing_version)) =
                        (&record.version, &existing.version)
                        && record_version >= existing_version
                    {
                        *existing = record.clone();
                    }

                    // Backwards compatibility for records without an os/arch/libc
                    if self.tool.metadata.lock_options.ignore_os_arch {
                        existing.os = None;
                        existing.arch = None;
                        existing.libc = None;
                    } else {
                        let platform = self.tool.get_platform();

                        existing.os.get_or_insert(platform.os);
                        existing.arch.get_or_insert(platform.arch);
                        existing.libc = existing.libc.or(get_lockable_libc(platform));
                    }
                }
                None => {
                    records.push(record.clone());
                }
            };

            lockfile.sort_records();

            true
        })?;

        Ok(())
    }

    /// Insert the record of an install of the provided specification. When the
    /// version was resolved without the lockfile (with `--update-lockfile`), the
    /// record replaces the existing one, even when it has a higher version, as
    /// the lockfile is being updated to the resolved version. Otherwise, a
    /// higher version (written by another process in the meantime) is kept.
    pub fn insert_install_record(
        &self,
        spec: &ToolSpec,
        record: &LockRecord,
    ) -> Result<(), ProtoLockError> {
        if spec.resolve_from_lockfile {
            self.insert_record_into_lockfile(record)
        } else {
            self.replace_record_in_lockfile(record)
        }
    }

    /// Insert a record for the resolved version of the provided specification,
    /// which was already installed, when the lockfile has no record for it.
    /// This happens when the version was installed before the lockfile was
    /// enabled, or by another project. When the version was resolved without
    /// the lockfile (with `--update-lockfile`), a record for another version is
    /// replaced as well.
    ///
    /// The record is the one that the install saved in the manifest, so that
    /// nothing has to be downloaded, or one without a checksum when the install
    /// didn't save one (installed by an older proto, or for another backend or
    /// platform). A record for the same version is never replaced, as its
    /// checksum may have been created by another machine, and it was not
    /// verified against the install.
    #[instrument(skip(self))]
    pub fn insert_record_for_existing_install(
        &self,
        spec: &ToolSpec,
    ) -> Result<(), ProtoLockError> {
        let options = &self.tool.metadata.lock_options;

        let Some(version) = &spec.version else {
            return Ok(());
        };

        if options.no_record {
            return Ok(());
        }

        let Some(mut lock) = self.load_lock_mut()? else {
            return Ok(());
        };

        let record = self.create_record_for_existing_install(spec, version);
        let replace = !spec.resolve_from_lockfile;
        let id = self.tool.get_id();

        lock.update(|lockfile| {
            if let Some(existing) = lockfile.tools.get(id).and_then(|records| {
                records
                    .iter()
                    .find(|existing| existing.is_match(&record, options))
            }) && (!replace || existing.version == record.version)
            {
                return false;
            }

            let records = lockfile.tools.entry(id.to_owned()).or_default();

            records.retain(|existing| !existing.is_match(&record, options));
            records.push(record.clone());

            lockfile.sort_records();

            true
        })?;

        Ok(())
    }

    fn create_record_for_existing_install(
        &self,
        spec: &ToolSpec,
        version: &VersionSpec,
    ) -> LockRecord {
        let mut record = self.tool.create_locked_record();

        match self.tool.inventory.get_locked_record(version) {
            // Versions of a tool from different backends may share an inventory,
            // and the platform may have changed since (when emulated), in which
            // case the saved checksum is for another download
            Some(installed)
                if installed.backend == record.backend
                    && installed.os == record.os
                    && installed.arch == record.arch
                    && installed.libc == record.libc =>
            {
                record = installed.for_lockfile();
            }
            _ => {
                record.metadata = self.tool.metadata.lock_options.metadata.clone();
            }
        };

        record.spec = Some(spec.req.clone());
        record.version = Some(version.to_owned());
        record
    }

    /// Return the platforms that have a record for the tool in the lockfile,
    /// across all specifications. Records without a platform are ignored.
    pub fn get_locked_platforms(&self) -> Result<BTreeSet<SystemPlatform>, ProtoLockError> {
        let mut platforms = BTreeSet::default();

        let Some(lock) = self.load_lock()? else {
            return Ok(platforms);
        };

        if let Some(records) = lock.tools.get(self.tool.get_id()) {
            for record in records {
                if record.backend.as_ref() == self.tool.context.backend.as_ref()
                    && let Some(platform) = record.get_platform()
                {
                    platforms.insert(platform);
                }
            }
        }

        Ok(platforms)
    }

    /// Return true if a lockfile has been enabled for the tool.
    pub fn has_lockfile(&self) -> Result<bool, ProtoLockError> {
        Ok(self.load_lock()?.is_some())
    }

    /// Find the record in the lockfile with the same backend, spec, platform
    /// (operating system, architecture, and libc), and variant as the provided
    /// record. Unlike [`LockRecord::is_match`], records without a platform
    /// (created before platforms were recorded) don't match every platform.
    pub fn find_platform_record(
        &self,
        record: &LockRecord,
    ) -> Result<Option<LockRecord>, ProtoLockError> {
        let Some(lock) = self.load_lock()? else {
            return Ok(None);
        };

        Ok(lock.tools.get(self.tool.get_id()).and_then(|records| {
            records
                .iter()
                .find(|existing| {
                    existing.backend == record.backend
                        && existing.spec == record.spec
                        && existing.os == record.os
                        && existing.arch == record.arch
                        && existing.libc == record.libc
                        && existing.variant == record.variant
                })
                .cloned()
        }))
    }

    /// Insert the record into the lockfile, replacing every record that it
    /// matches, regardless of their version. Records without a platform (created
    /// before platforms were recorded) match every platform, so are replaced as
    /// well, like they are by [`Locker::insert_record_into_lockfile`].
    ///
    /// Unlike the insert, the replaced records may have a higher version, so
    /// that every platform can be locked to the same version.
    #[instrument(skip(self))]
    pub fn replace_record_in_lockfile(&self, record: &LockRecord) -> Result<(), ProtoLockError> {
        let options = &self.tool.metadata.lock_options;

        if options.no_record {
            return Ok(());
        }

        let Some(mut lock) = self.load_lock_mut()? else {
            return Ok(());
        };

        let record = record.for_lockfile();

        lock.update(|lockfile| {
            let records = lockfile
                .tools
                .entry(self.tool.get_id().to_owned())
                .or_default();

            records.retain(|existing| !existing.is_match(&record, options));
            records.push(record.clone());

            lockfile.sort_records();

            true
        })?;

        Ok(())
    }

    /// Remove all records for the tool, across all specifications and
    /// platforms. Records for the same tool from another backend (for
    /// example, `asdf:node` for `node`) are kept.
    pub fn remove_from_lockfile(&self) -> Result<(), ProtoLockError> {
        let Some(mut lock) = self.load_lock_mut()? else {
            return Ok(());
        };

        let backend = self.tool.context.backend.as_ref();

        lock.update(|lockfile| {
            let Some(records) = lockfile.tools.get_mut(self.tool.get_id()) else {
                return false;
            };

            let count = records.len();

            records.retain(|record| record.backend.as_ref() != backend);

            // Nothing was removed, so avoid saving
            if records.len() == count {
                return false;
            }

            if records.is_empty() {
                lockfile.tools.remove(self.tool.get_id());
            }

            true
        })?;

        Ok(())
    }

    pub fn remove_version_from_lockfile(
        &self,
        version: &VersionSpec,
    ) -> Result<(), ProtoLockError> {
        let platform = self.tool.get_platform();

        let Some(mut lock) = self.load_lock_mut()? else {
            return Ok(());
        };

        let spec = version.to_unresolved_spec();

        lock.update(|lockfile| {
            let Some(records) = lockfile.tools.get_mut(self.tool.get_id()) else {
                return false;
            };

            let count = records.len();

            records.retain(|record| {
                let matched = record.is_match_with(
                    self.tool.context.backend.as_ref(),
                    Some(&spec),
                    platform,
                    &self.tool.metadata.lock_options,
                );

                !(matched && record.version.as_ref().is_some_and(|ver| ver == version))
            });

            // Nothing was removed, so avoid saving
            if records.len() == count && !records.is_empty() {
                return false;
            }

            if records.is_empty() {
                lockfile.tools.remove(self.tool.get_id());
            }

            lockfile.sort_records();

            true
        })?;

        Ok(())
    }

    /// Migrate records that match the old requirement (typically from a
    /// configuration file) to the new requirement and resolved version.
    /// Records are migrated across all operating systems and architectures,
    /// as a change in configuration applies to every machine.
    ///
    /// If the resolved version of a migrated record changes, remove the
    /// checksum and source, as they are only valid for the version they
    /// were installed with, and will be re-populated on the next install.
    #[instrument(skip(self))]
    pub fn update_spec_in_lockfile(
        &self,
        old_spec: &UnresolvedVersionSpec,
        new_spec: &UnresolvedVersionSpec,
        new_version: &VersionSpec,
    ) -> Result<(), ProtoLockError> {
        if self.tool.metadata.lock_options.no_record || old_spec == new_spec {
            return Ok(());
        }

        let Some(mut lock) = self.load_lock_mut()? else {
            return Ok(());
        };

        let backend = self.tool.context.backend.as_ref();

        lock.update(|lockfile| {
            let Some(records) = lockfile.tools.get_mut(self.tool.get_id()) else {
                return false;
            };

            let mut kept = vec![];
            let mut migrated = vec![];

            for record in std::mem::take(records) {
                if record.backend.as_ref() == backend && record.spec.as_ref() == Some(old_spec) {
                    migrated.push(record);
                } else {
                    kept.push(record);
                }
            }

            if migrated.is_empty() {
                *records = kept;

                return false;
            }

            debug!(
                tool = self.tool.context.as_str(),
                old_spec = old_spec.to_string(),
                new_spec = new_spec.to_string(),
                "Updating spec for records in lockfile",
            );

            for mut record in migrated {
                // The checksum and source are only valid for the version they
                // were installed with, so remove them when the version changes
                if record.version.as_ref() != Some(new_version) {
                    record.checksum = None;
                    record.source = None;
                }

                record.spec = Some(new_spec.to_owned());
                record.version = Some(new_version.to_owned());

                // If a record already exists for the new spec, for example from
                // an ad-hoc install, keep the existing record instead, as it may
                // contain a checksum from a real install. Records without a libc
                // (created before libcs were recorded) match every libc, so
                // compare in both directions, otherwise a migrated record without
                // a libc would duplicate an existing record for the same platform
                let options = &self.tool.metadata.lock_options;

                if !kept.iter().any(|existing| {
                    existing.is_match(&record, options) || record.is_match(existing, options)
                }) {
                    kept.push(record);
                }
            }

            *records = kept;

            lockfile.sort_records();

            true
        })?;

        Ok(())
    }

    /// Remove records that match the requirement (typically from a
    /// configuration file) from the lockfile. Records are removed across
    /// all operating systems and architectures, as a change in
    /// configuration applies to every machine.
    #[instrument(skip(self))]
    pub fn remove_spec_from_lockfile(
        &self,
        spec: &UnresolvedVersionSpec,
    ) -> Result<(), ProtoLockError> {
        let Some(mut lock) = self.load_lock_mut()? else {
            return Ok(());
        };

        let backend = self.tool.context.backend.as_ref();

        lock.update(|lockfile| {
            let Some(records) = lockfile.tools.get_mut(self.tool.get_id()) else {
                return false;
            };

            let count = records.len();

            records.retain(|record| {
                !(record.backend.as_ref() == backend && record.spec.as_ref() == Some(spec))
            });

            // Nothing was removed, so avoid saving
            if records.len() == count {
                return false;
            }

            debug!(
                tool = self.tool.context.as_str(),
                spec = spec.to_string(),
                "Removing records for spec from lockfile",
            );

            if records.is_empty() {
                lockfile.tools.remove(self.tool.get_id());
            }

            lockfile.sort_records();

            true
        })?;

        Ok(())
    }

    /// Find the record in the lockfile that locks the version for the provided
    /// specification, preferring a record for the current operating system
    /// and architecture.
    ///
    /// When no record exists for the current platform, fall back to a record
    /// created by another platform, as a resolved version applies to every
    /// machine. Only the version is inherited, as the platform specific data
    /// of that record, like the checksum, is not valid here, and is
    /// repopulated when this platform installs. However, when the lockfile is
    /// immutable, error instead, as the download could not be verified.
    #[instrument(skip(self))]
    pub fn resolve_locked_record(
        &self,
        spec: &ToolSpec,
    ) -> Result<Option<LockRecord>, ProtoLockError> {
        let Some(lock) = self.load_lock()? else {
            return Ok(None);
        };

        let Some(records) = lock.tools.get(self.tool.get_id()) else {
            return Ok(None);
        };

        let platform = self.tool.get_platform();
        let libc = get_lockable_libc(platform);
        let mut exact_libc: Option<&LockRecord> = None;
        let mut any_libc: Option<&LockRecord> = None;
        let mut other_platform: Option<&LockRecord> = None;

        for record in records {
            if record.version.is_none() {
                continue;
            }

            if record.is_match_with(
                self.tool.context.backend.as_ref(),
                Some(&spec.req),
                platform,
                &self.tool.metadata.lock_options,
            ) {
                // Records without a libc (created before libcs were recorded)
                // match every libc, so prefer a record for the current libc.
                // Each build (variant) for the platform has its own record, but
                // which is downloaded is unknown until the plugin is called, so
                // prefer the highest version, which other builds update to
                let best = if record.libc == libc {
                    &mut exact_libc
                } else {
                    &mut any_libc
                };

                if best.is_none_or(|current| record.version > current.version) {
                    *best = Some(record);
                }

                continue;
            }

            if record.backend.as_ref() != self.tool.context.backend.as_ref()
                || record.spec.as_ref() != Some(&spec.req)
            {
                continue;
            }

            // Multiple platforms may have locked different versions for the
            // same specification, so inherit the highest, which is the same
            // version that an install would persist back to the lockfile
            if other_platform.is_none_or(|current| record.version > current.version) {
                other_platform = Some(record);
            }
        }

        if let Some(record) = exact_libc.or(any_libc) {
            return Ok(Some(record.clone()));
        }

        if let Some(record) = other_platform {
            // When immutable, every download must be verified against a
            // checksum in the lockfile, but the checksum of another platform's
            // record is not valid here, so inheriting would skip verification
            if spec.immutable {
                return Err(ProtoLockError::ImmutableMissingPlatformRecord {
                    tool: self.tool.get_name().to_owned(),
                    spec: spec.req.to_string(),
                    platform: platform.to_string(),
                });
            }

            debug!(
                tool = self.tool.context.as_str(),
                spec = spec.req.to_string(),
                os = record.os.map(|os| os.to_string()),
                arch = record.arch.map(|arch| arch.to_string()),
                libc = record.libc.map(|libc| libc.to_string()),
                "No record in lock file for the current platform, inheriting the version locked by another platform",
            );

            return Ok(Some(record.for_other_platform()));
        }

        Ok(None)
    }

    /// Find the record in the lockfile for the resolved version of the provided
    /// specification, with the same spec as the record that the version was
    /// resolved with, and the same platform and variant as the install record.
    fn find_variant_record(
        &self,
        spec: &ToolSpec,
        resolved_record: &LockRecord,
        install_record: &LockRecord,
    ) -> Result<Option<LockRecord>, ProtoLockError> {
        let Some(version) = &spec.version else {
            return Ok(None);
        };

        let Some(lock) = self.load_lock()? else {
            return Ok(None);
        };

        let Some(records) = lock.tools.get(self.tool.get_id()) else {
            return Ok(None);
        };

        // Records are keyed by the spec that the version was resolved with,
        // which isn't always the requested spec, as an auto-install requests
        // the version that was already resolved. Records from the manifest
        // don't have a spec, so fall back to the requested spec
        let mut other = self.tool.create_locked_record();
        other.spec = resolved_record
            .spec
            .clone()
            .or_else(|| Some(spec.req.clone()));
        other.variant = install_record.variant.clone();

        let matches = records
            .iter()
            .filter(|record| {
                record.version.as_ref() == Some(version)
                    && record.is_match(&other, &self.tool.metadata.lock_options)
            })
            .collect::<Vec<_>>();

        // Records without a libc match every libc, so prefer the current libc
        Ok(matches
            .iter()
            .find(|record| record.libc == other.libc)
            .or(matches.first())
            .map(|record| (*record).to_owned()))
    }

    /// Verify the installation is legitimate by comparing it to the internal lockfile record.
    pub fn verify_locked_record(
        &self,
        spec: &ToolSpec,
        install_record: &LockRecord,
    ) -> Result<(), ProtoLockError> {
        self.verify_locked_record_with(spec, install_record, None)
            .map(|_| ())
    }

    /// Verify the installation like [`Locker::verify_locked_record`], but when the
    /// locked checksum uses another algorithm, hash the download again with that
    /// algorithm, using the provided function. When a checksum is returned, it must
    /// replace the one in the install record, so that the locked one is kept.
    #[instrument(skip(self, rehash))]
    pub fn verify_locked_record_with(
        &self,
        spec: &ToolSpec,
        install_record: &LockRecord,
        rehash: Option<RehashFn<'_>>,
    ) -> Result<Option<Checksum>, ProtoLockError> {
        let mut rehashed_checksum = None;

        // Extract the lock record from the lockfile first,
        // otherwise try the internal manifest
        let Some(resolved_record) = self.get_resolved_locked_record(spec) else {
            return Ok(None);
        };

        // If we have different backends, then the installation strategy
        // and content/files which are hashed may differ, so avoid verify
        if install_record.backend != resolved_record.backend {
            return Ok(None);
        }

        // The version may have been resolved with the record of another build
        // (variant) for this platform, as the variant is only known once the
        // plugin is called, so verify against the record of the downloaded build.
        // If it hasn't been locked, there's nothing to verify against, and a
        // record is added for it after installing
        let variant_record;
        let locked_record = if resolved_record.variant == install_record.variant {
            resolved_record
        } else if let Some(record) =
            self.find_variant_record(spec, resolved_record, install_record)?
        {
            variant_record = record;
            &variant_record
        } else if spec.immutable {
            return Err(ProtoLockError::ImmutableMissingVariantRecord {
                tool: self.tool.get_name().to_owned(),
                spec: spec.req.to_string(),
                platform: self.tool.get_platform().to_string(),
                variant: install_record
                    .variant
                    .clone()
                    .unwrap_or_else(|| "default".into()),
            });
        } else {
            debug!(
                tool = self.tool.context.as_str(),
                variant = install_record.variant.as_deref(),
                locked_variant = resolved_record.variant.as_deref(),
                "No record in lockfile for the downloaded build, skipping verification",
            );

            return Ok(None);
        };

        let make_error = |actual: String, expected: String| {
            ProtoLockError::mismatched_checksum(install_record.source.as_ref(), actual, expected)
        };

        match (&install_record.checksum, &locked_record.checksum) {
            (Some(ir), Some(lr)) => {
                debug!(
                    tool = self.tool.context.as_str(),
                    checksum = ir.to_string(),
                    locked_checksum = lr.to_string(),
                    "Verifying checksum against lockfile",
                );

                rehashed_checksum = compare_checksums(ir, lr, rehash, make_error)?;
            }
            // Only the lockfile has a checksum, so compare the sources.
            // If the sources are the same, something wrong is happening,
            // but if they are different, then it may be a different install
            // strategy, so let it happen
            (None, Some(lr)) if install_record.source == locked_record.source => {
                return Err(make_error("(missing)".into(), lr.to_string()));
            }
            // Only the install has a checksum, as the record was created without
            // one (like when repinning). It's added to the record after installing,
            // unless the lockfile is immutable, in which case the download must
            // be verified against a checksum that was already locked
            (Some(_), None) if spec.immutable => {
                return Err(ProtoLockError::ImmutableMissingChecksum {
                    tool: self.tool.get_name().to_owned(),
                    spec: spec.req.to_string(),
                    platform: self.tool.get_platform().to_string(),
                });
            }
            _ => {}
        };

        if let Some(l_os) = install_record.os
            && let Some(r_os) = locked_record.os
            && l_os != r_os
        {
            return Err(ProtoLockError::MismatchedOs {
                os: l_os.to_string(),
                lockfile_os: r_os.to_string(),
            });
        }

        if let Some(l_arch) = install_record.arch
            && let Some(r_arch) = locked_record.arch
            && l_arch != r_arch
        {
            return Err(ProtoLockError::MismatchedArch {
                arch: l_arch.to_string(),
                lockfile_arch: r_arch.to_string(),
            });
        }

        if let Some(l_libc) = install_record.libc
            && let Some(r_libc) = locked_record.libc
            && l_libc != r_libc
        {
            return Err(ProtoLockError::MismatchedLibc {
                libc: l_libc.to_string(),
                lockfile_libc: r_libc.to_string(),
            });
        }

        Ok(rehashed_checksum)
    }

    /// Remove the lockfiles that their config doesn't enable, after reloading
    /// the configs (see [`crate::ProtoFileManager::remove_disabled_lockfiles`]).
    ///
    /// This should only be triggered from explicit flows that modify a config
    /// or lockfile, like pinning, and never from loading.
    #[instrument(skip(proto))]
    pub fn remove_disabled_lockfiles(proto: &ProtoEnvironment) -> Result<usize, ProtoLockError> {
        Ok(proto
            .reload()
            .load_file_manager()?
            .remove_disabled_lockfiles())
    }

    /// Remove orphaned records from every lockfile that has been loaded. A record
    /// is orphaned when its tool has a version defined in the config that owns the
    /// lockfile, but the record's spec no longer matches any of that config's
    /// specs, which is typically caused by a config being modified outside of
    /// proto. Records for tools that the owning config does not define are ad-hoc
    /// installs, and are never pruned.
    ///
    /// Lockfiles that their config doesn't enable are also removed (see
    /// [`crate::ProtoFileManager::remove_disabled_lockfiles`]).
    ///
    /// This should only be triggered from explicit install, lock, and uninstall
    /// flows, as all other flows should not modify the lockfile.
    ///
    /// Returns the number of records that were removed.
    #[instrument(skip(proto))]
    pub fn prune_orphaned_records(proto: &ProtoEnvironment) -> Result<usize, ProtoLockError> {
        // Reload the file manager state as config files have been modified by
        // an install or uninstall, and we need to re-load them to get the latest specs
        let proto = proto.reload();
        let manager = proto.load_file_manager()?;
        let mut pruned = 0;

        manager.remove_disabled_lockfiles();

        for file in manager.get_config_files() {
            if !file.locked {
                continue;
            }

            let config_specs = file.get_config_specs();

            // If nothing is configured, then every record is an ad-hoc install
            if config_specs.is_empty() {
                continue;
            }

            let Some(mut lock) = manager.get_lock_mut(&file.path)? else {
                continue;
            };

            let mut count = 0;

            lock.update(|lockfile| {
                count = lockfile.prune_orphaned_records(&config_specs);
                count > 0
            })?;

            if count > 0 {
                debug!(
                    file = ?lock.path,
                    "Pruned {count} orphaned record(s) from lock file",
                );

                pruned += count;
            }
        }

        Ok(pruned)
    }
}

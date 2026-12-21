use crate::helpers::{is_missing_file, now};
use crate::lockfile::LockRecord;
use serde::{Deserialize, Serialize};
use starbase_utils::json::{self, JsonError};
use starbase_utils::{envx, fs};
use std::collections::{BTreeMap, BTreeSet};
use std::{
    fmt::Debug,
    path::{Path, PathBuf},
};
use tracing::{debug, instrument};
use version_spec::*;

pub const MANIFEST_NAME: &str = "manifest.json";
pub const MANIFEST_LOCK_NAME: &str = "manifest.lock";

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct ToolManifestVersion {
    pub no_clean: bool,

    pub installed_at: u128,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock: Option<LockRecord>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub suffix: Option<String>,
}

impl Default for ToolManifestVersion {
    fn default() -> Self {
        Self {
            no_clean: envx::bool_var("PROTO_NO_CLEAN"),
            installed_at: now(),
            lock: None,
            suffix: None,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ToolManifest {
    pub installed_versions: BTreeSet<VersionSpec>,
    pub shim_version: u8,
    pub versions: BTreeMap<VersionSpec, ToolManifestVersion>,

    #[serde(skip)]
    pub path: PathBuf,
}

impl ToolManifest {
    pub fn load_from<P: AsRef<Path>>(dir: P) -> Result<Self, JsonError> {
        Self::load(dir.as_ref().join(MANIFEST_NAME))
    }

    #[instrument(name = "load_tool_manifest")]
    pub fn load<P: AsRef<Path> + Debug>(path: P) -> Result<Self, JsonError> {
        let path = path.as_ref();

        debug!(file = ?path, "Loading {}", MANIFEST_NAME);

        let mut manifest = read_manifest(path)?;

        path.clone_into(&mut manifest.path);

        Ok(manifest)
    }

    /// Apply a change to the manifest on disk, and replace this instance
    /// with the result. See [`ToolManifest::update_at`] for more information.
    pub fn update<F: FnOnce(&mut ToolManifest)>(&mut self, op: F) -> Result<(), JsonError> {
        *self = Self::update_at(&self.path, op)?;

        Ok(())
    }

    /// Apply a change to the manifest at the provided path, and return the
    /// updated manifest. The change is applied to a fresh read of the file,
    /// within an exclusive lock, so that changes from other processes made
    /// since this process loaded the manifest are kept. The file is then
    /// replaced atomically, so it's never observed (or left) partially written.
    #[instrument(name = "update_tool_manifest", skip(op))]
    pub fn update_at<P: AsRef<Path> + Debug, F: FnOnce(&mut ToolManifest)>(
        path: P,
        op: F,
    ) -> Result<Self, JsonError> {
        let path = path.as_ref();

        debug!(file = ?path, "Updating {}", MANIFEST_NAME);

        // Installs of different versions (and uninstalls) run concurrently, and
        // each changes the manifest, so the read-modify-write cycle must be
        // serialized. The lock is a separate file, as the manifest itself is
        // replaced on write, which would discard a lock held on it.
        let mut lock = fs::lock_file(path.with_file_name(MANIFEST_LOCK_NAME))?;
        lock.remove_on_unlock();

        let mut manifest = read_manifest(path)?;

        op(&mut manifest);

        fs::write_file_atomic(path, json::format(&manifest, true)?)?;

        path.clone_into(&mut manifest.path);

        Ok(manifest)
    }

    /// Reload the manifest from disk and replace this instance with it, to
    /// observe changes made by other processes since it was loaded, like
    /// an install completed while waiting on an install lock.
    #[instrument(skip(self))]
    pub fn reload_from_disk(&mut self) -> Result<(), JsonError> {
        debug!(file = ?self.path, "Reloading latest {} from disk", MANIFEST_NAME);

        *self = Self::load(&self.path)?;

        Ok(())
    }

    pub fn add_version(&mut self, version: &VersionSpec, meta: ToolManifestVersion) {
        self.installed_versions.insert(version.to_owned());
        self.versions.insert(version.to_owned(), meta);
    }

    pub fn remove_version(&mut self, version: &VersionSpec) {
        self.installed_versions.remove(version);
        self.versions.remove(version);
    }

    pub fn is_only_version(&self, version: &VersionSpec) -> bool {
        self.installed_versions.len() == 1 && self.installed_versions.contains(version)
    }
}

/// Read the manifest at the provided path, or return an empty manifest if it
/// doesn't exist. The shared lock taken here doesn't guard the read-modify-write
/// cycle (see [`ToolManifest::update_at`] for that), it only serializes against
/// older proto binaries that still truncate the file in place while holding an
/// exclusive lock on it.
fn read_manifest(path: &Path) -> Result<ToolManifest, JsonError> {
    let content = match fs::read_file_with_lock(path) {
        Ok(content) => content,
        Err(error) if is_missing_file(path, &error) => return Ok(ToolManifest::default()),
        Err(error) => return Err(error.into()),
    };

    // An empty file can be left behind when a process is killed mid-write
    // by an older proto binary (truncate-then-write)
    if content.is_empty() {
        return Ok(ToolManifest::default());
    }

    json::serde_json::from_str(&content).map_err(|error| JsonError::ReadFile {
        path: path.to_path_buf(),
        error: Box::new(error),
    })
}

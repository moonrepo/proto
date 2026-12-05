use super::layout_error::ProtoLayoutError;
use super::product::Product;
use crate::helpers::{is_cache_enabled, is_offline};
use crate::lockfile::LockRecord;
use crate::tool_manifest::ToolManifest;
use proto_pdk_api::{LoadVersionsOutput, ToolInventoryOptions};
use starbase_utils::json::JsonError;
use starbase_utils::path::encode_component;
use starbase_utils::{fs, json};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tracing::{debug, instrument};
use version_spec::VersionSpec;

#[derive(Clone, Debug, Default)]
pub struct Inventory {
    pub config: ToolInventoryOptions,
    pub dir: PathBuf,
    pub dir_original: Option<PathBuf>,
    pub manifest: ToolManifest,
    pub temp_dir: PathBuf,
}

impl Inventory {
    pub fn create_product(&self, version: &VersionSpec) -> Product {
        Product {
            dir: self.get_product_dir(version),
            version: version.to_owned(),
        }
    }

    pub fn get_locked_record(&self, version: &VersionSpec) -> Option<&LockRecord> {
        self.manifest
            .versions
            .get(version)
            .and_then(|man| man.lock.as_ref())
    }

    pub fn get_product_dir(&self, version: &VersionSpec) -> PathBuf {
        let mut name = version.to_string();

        if let Some(suffix) = &self.config.version_suffix {
            name = format!("{name}{suffix}");
        }

        self.dir.join(encode_product_dir_name(&name))
    }

    #[instrument(skip(self))]
    pub fn load_remote_versions(
        &self,
        disable_cache: bool,
        scope: Option<&str>,
    ) -> Result<Option<LoadVersionsOutput>, ProtoLayoutError> {
        let cache_path = self.get_remote_versions_cache_path(scope);

        // Attempt to read from the cache first
        if cache_path.exists() {
            let mut read_cache =
                // Check if cache is enabled here, so that we can handle offline below
                if disable_cache || !is_cache_enabled() {
                    false
                // Otherwise, only read the cache every 12 hours
                } else {
                    is_remote_versions_cache_fresh(&cache_path)
                };

            // If offline, always read the cache
            if !read_cache && is_offline() {
                read_cache = true;
            }

            if read_cache {
                return Ok(read_remote_versions_cache(&cache_path));
            }
        }

        Ok(None)
    }

    /// Load the remote versions cache while ignoring its expiration time.
    /// Used as a last resort when the remote versions can't be loaded.
    #[instrument(skip(self))]
    pub fn load_expired_remote_versions(
        &self,
        scope: Option<&str>,
    ) -> Result<Option<LoadVersionsOutput>, ProtoLayoutError> {
        let cache_path = self.get_remote_versions_cache_path(scope);

        if cache_path.exists() && is_cache_enabled() {
            return Ok(read_remote_versions_cache(&cache_path));
        }

        Ok(None)
    }

    /// Save the remote versions cache. The file is replaced atomically, so
    /// that other processes never read it partially written.
    #[instrument(skip_all)]
    pub fn save_remote_versions(
        &self,
        data: &LoadVersionsOutput,
        scope: Option<&str>,
    ) -> Result<(), ProtoLayoutError> {
        fs::write_file_atomic(
            self.get_remote_versions_cache_path(scope),
            json::format(data, false).map_err(Box::new)?,
        )?;

        Ok(())
    }

    /// Return the inventory directory within proto's store, which holds the
    /// manifest and caches. This is the product directory's parent, unless
    /// the plugin overrides where versions are installed.
    pub fn get_original_dir(&self) -> &Path {
        self.dir_original.as_deref().unwrap_or(&self.dir)
    }

    fn get_remote_versions_cache_path(&self, scope: Option<&str>) -> PathBuf {
        self.get_original_dir().join(match scope {
            Some(scope) => format!("remote-versions-{}.json", encode_component(scope)),
            None => "remote-versions.json".to_string(),
        })
    }
}

/// The remote versions cache is only read for 12 hours. A modified time in
/// the future (when the clock has been changed since it was written) would
/// never expire, so it's treated as expired.
fn is_remote_versions_cache_fresh(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };

    let Ok(modified) = metadata.modified().or_else(|_| metadata.created()) else {
        return false;
    };

    SystemTime::now()
        .duration_since(modified)
        .is_ok_and(|age| age < Duration::from_secs(60 * 60 * 12))
}

/// Read the remote versions cache, which is best-effort, so a file that can't
/// be read is a cache miss, instead of failing every version resolution of the
/// tool. A file that can't be parsed (like one partially written by an older
/// proto that was killed) is also removed, so that it's written again.
fn read_remote_versions_cache(path: &Path) -> Option<LoadVersionsOutput> {
    match json::read_file(path) {
        Ok(data) => Some(data),
        Err(error) => {
            let invalid = matches!(
                error,
                JsonError::ReadFile { .. } | JsonError::CleanFile { .. }
            );

            debug!(
                file = ?path,
                "Unable to read the remote versions cache, ignoring it: {error}"
            );

            if invalid {
                let _ = fs::remove_file(path);
            }

            None
        }
    }
}

/// Encode a version (with its suffix) into the name of its product directory.
///
/// Unlike [`encode_component`], which drops and replaces characters,
/// and trims a leading and trailing `-` and `.`, this encoding is reversible,
/// so different versions never share a directory (like `1.0.0--` and `1.0.0`).
///
/// The characters of a version (`A-Z`, `a-z`, `0-9`, `.`, `-`, `_` and `+`)
/// are kept, so the name is the version itself. Every other byte, including
/// `%`, is encoded as `%` followed by 2 uppercase hex digits. A trailing `.`
/// is encoded too, as Windows removes it from file names (so `1.0.0-a.` would
/// share the directory of `1.0.0-a`), and an empty value is encoded as a lone
/// `%`, so that the name is never empty, `.` or `..`, and never contains a
/// path separator.
pub fn encode_product_dir_name(value: &str) -> String {
    if value.is_empty() {
        return "%".into();
    }

    let last = value.len() - 1;
    let mut name = String::with_capacity(value.len());

    for (index, byte) in value.bytes().enumerate() {
        let keep = match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'+' => true,
            b'.' => index != last,
            _ => false,
        };

        if keep {
            name.push(byte as char);
        } else {
            name.push_str(&format!("%{byte:02X}"));
        }
    }

    name
}

/// Decode the name of a product directory into its version (with its suffix),
/// reversing [`encode_product_dir_name`]. Returns `None` for a name that the
/// encoder doesn't produce, so every name maps to at most one version.
pub fn decode_product_dir_name(name: &str) -> Option<String> {
    if name == "%" {
        return Some(String::new());
    }

    let mut bytes = vec![];
    let mut rest = name;

    while let Some(index) = rest.find('%') {
        bytes.extend_from_slice(&rest.as_bytes()[..index]);

        let hex = rest.get(index + 1..index + 3)?;

        bytes.push(u8::from_str_radix(hex, 16).ok()?);
        rest = &rest[index + 3..];
    }

    bytes.extend_from_slice(rest.as_bytes());

    let value = String::from_utf8(bytes).ok()?;

    (encode_product_dir_name(&value) == name).then_some(value)
}

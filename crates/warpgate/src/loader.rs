use crate::clients::*;
use crate::helpers::{
    download_from_url_to_file, extract_file_name_from_url, is_insecure_url, is_wasm_file,
    move_or_unpack_file,
};
use crate::loader_error::WarpgateLoaderError;
use crate::protocols::{
    DataLoader, FileLoader, GitHubLoader, HttpLoader, LoadFrom, LoaderProtocol, OciLoader,
};
use crate::registry::RegistryConfig;
use once_cell::sync::OnceCell;
use starbase_styles::color;
use starbase_utils::fs::{self, FileLock};
use starbase_utils::net::DownloadOptions;
use starbase_utils::{hash, path};
use std::fmt::{Debug, Display};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::sync::Mutex;
use tracing::{debug, instrument, trace, warn};
use warpgate_api::{Id, PluginLocator};

/// A function that checks whether the host has no internet connection (is offline).
pub type OfflineChecker = Arc<fn() -> bool>;

/// A plugin that has been loaded with [`PluginLoader`].
#[derive(Debug)]
pub struct LoadedPlugin {
    /// Whether the plugin was loaded from the cache or not.
    pub cached: bool,

    /// Absolute path to the plugin file on the host machine.
    pub path: PathBuf,
}

/// A system for loading plugins from a locator strategy,
/// and caching the plugin file (`.wasm`) to the host's file system.
pub struct PluginLoader {
    /// Duration in seconds in which to cache downloaded plugins.
    cache_duration: Duration,

    /// Loader for referencing local plugins using byte streams.
    data_loader: OnceCell<DataLoader>,

    /// List of supported plugin file extensions, used for caching and validation.
    extensions: Vec<String>,

    /// Loader for referencing local plugins using file paths.
    file_loader: OnceCell<FileLoader>,

    /// Loader for downloading plugins from GitHub releases.
    github_loader: OnceCell<GitHubLoader>,

    /// Instance of our HTTP client.
    http_client: OnceCell<Arc<HttpClient>>,

    /// Loader for acquiring plugins from URLs.
    http_loader: OnceCell<HttpLoader>,

    /// Options to pass to the HTTP client.
    http_options: HttpOptions,

    /// In-process locks for plugins currently being downloaded,
    /// to prevent multiple simultaneous downloads of the same plugin.
    locks: scc::HashMap<String, Arc<Mutex<()>>>,

    /// Checks whether there's an internet connection or not.
    offline_checker: Option<OfflineChecker>,

    /// Location where acquired plugins are stored.
    plugins_dir: PathBuf,

    /// Location where temporary files (like archives) are stored.
    temp_dir: PathBuf,

    /// Plugin registry locations.
    registries: Vec<RegistryConfig>,

    /// OCI client instance.
    oci_client: OnceCell<Arc<OciClient>>,

    /// Loader from downloading plugins from OCI registries.
    oci_loader: OnceCell<OciLoader>,
}

impl PluginLoader {
    /// Create a new loader that stores plugins and downloads in the provided directories.
    pub fn new<P: AsRef<Path>, T: AsRef<Path>>(plugins_dir: P, temp_dir: T) -> Self {
        let plugins_dir = plugins_dir.as_ref();

        trace!(cache_dir = ?plugins_dir, "Creating plugin loader");

        Self {
            cache_duration: Duration::from_secs(86400 * 180), // 180 days (6 months)
            data_loader: OnceCell::new(),
            extensions: vec!["wasm".into()],
            file_loader: OnceCell::new(),
            github_loader: OnceCell::new(),
            http_client: OnceCell::new(),
            http_loader: OnceCell::new(),
            http_options: HttpOptions::default(),
            locks: scc::HashMap::new(),
            oci_client: OnceCell::new(),
            oci_loader: OnceCell::new(),
            offline_checker: None,
            plugins_dir: plugins_dir.to_owned(),
            registries: vec![],
            temp_dir: temp_dir.as_ref().to_owned(),
        }
    }

    /// Add multiple supported plugin file extensions.
    pub fn add_extensions(&mut self, extensions: Vec<String>) {
        self.extensions.extend(extensions);
    }

    /// Add multiple OCI registries as a backend.
    pub fn add_registries(&mut self, registries: Vec<RegistryConfig>) {
        self.registries.extend(registries);
    }

    /// Return a data loader for use with [`DataLocator`](crate::DataLocator)s.
    pub fn get_data_loader(&self) -> Result<&DataLoader, WarpgateLoaderError> {
        self.data_loader.get_or_try_init(|| Ok(DataLoader {}))
    }

    /// Return a file loader for use with [`FileLocator`](crate::FileLocator)s.
    pub fn get_file_loader(&self) -> Result<&FileLoader, WarpgateLoaderError> {
        self.file_loader.get_or_try_init(|| Ok(FileLoader {}))
    }

    /// Return a GitHub loader for use with [`GitHubLocator`](crate::GitHubLocator)s.
    pub fn get_github_loader(&self) -> Result<&GitHubLoader, WarpgateLoaderError> {
        self.github_loader.get_or_try_init(|| {
            Ok(GitHubLoader {
                client: Arc::clone(self.get_http_client()?),
            })
        })
    }

    /// Return an HTTP loader for use with [`UrlLocator`](crate::UrlLocator)s.
    pub fn get_http_loader(&self) -> Result<&HttpLoader, WarpgateLoaderError> {
        self.http_loader.get_or_try_init(|| Ok(HttpLoader {}))
    }

    /// Return an OCI loader for use with [`RegistryLocator`](crate::RegistryLocator)s.
    pub fn get_oci_loader(&self) -> Result<&OciLoader, WarpgateLoaderError> {
        self.oci_loader.get_or_try_init(|| {
            Ok(OciLoader {
                client: Arc::clone(self.get_oci_client()?),
                registries: self.registries.clone(),
            })
        })
    }

    /// Return the HTTP client, or create it if it does not exist.
    pub fn get_http_client(&self) -> Result<&Arc<HttpClient>, WarpgateHttpClientError> {
        self.http_client
            .get_or_try_init(|| create_http_client_with_options(&self.http_options).map(Arc::new))
    }

    /// Return an OCI client, or create it if it does not exist.
    pub fn get_oci_client(&self) -> Result<&Arc<OciClient>, WarpgateHttpClientError> {
        self.oci_client
            .get_or_try_init(|| create_oci_client_with_options(&self.http_options).map(Arc::new))
    }

    /// Load a plugin using the provided locator. File system plugins are loaded directly,
    /// while remote/URL plugins are downloaded and cached.
    #[instrument(skip(self))]
    pub async fn load_plugin<I: AsRef<Id> + Debug, L: AsRef<PluginLocator> + Debug>(
        &self,
        id: I,
        locator: L,
    ) -> Result<PathBuf, WarpgateLoaderError> {
        Ok(self.load_plugin_with_metadata(id, locator).await?.path)
    }

    /// Load a plugin using the provided locator and return cache metadata.
    #[instrument(skip(self))]
    pub async fn load_plugin_with_metadata<
        I: AsRef<Id> + Debug,
        L: AsRef<PluginLocator> + Debug,
    >(
        &self,
        id: I,
        locator: L,
    ) -> Result<LoadedPlugin, WarpgateLoaderError> {
        let id = id.as_ref();
        let locator = locator.as_ref();

        trace!(
            id = id.as_str(),
            locator = locator.to_string(),
            "Loading plugin {}",
            color::id(id.as_str())
        );

        match locator {
            PluginLocator::Data(data) => {
                self.check_cache_or_save(
                    id,
                    &**data,
                    hash::sha256::from_bytes(data.bytes.as_deref().unwrap_or(data.data.as_bytes())),
                    || self.get_data_loader(),
                )
                .await
            }
            PluginLocator::File(file) => {
                let loader = self.get_file_loader()?;

                // File paths are used as-is and completely ignore the locking and caching system,
                // as it's assumed the user is managing these themselves
                let LoadFrom::File(path) = loader.load(id, file).await? else {
                    unreachable!();
                };

                // Downloaded plugins are checked when they're saved to the cache, but a file
                // isn't, so check that it's a supported plugin file, which hosts rely on
                if !path.is_file() || !self.is_supported_extension(&path) {
                    return Err(WarpgateLoaderError::UnsupportedSourceFile {
                        id: id.to_owned(),
                        path,
                        extensions: self
                            .extensions
                            .iter()
                            .map(|ext| format!(".{ext}"))
                            .collect::<Vec<_>>()
                            .join(", "),
                    });
                }

                Ok(LoadedPlugin {
                    cached: false,
                    path,
                })
            }
            PluginLocator::GitHub(github) => {
                self.check_cache_or_save(
                    id,
                    &**github,
                    hash::sha256::from_bytes(locator.to_string()),
                    || self.get_github_loader(),
                )
                .await
            }
            PluginLocator::Url(url) => {
                // Locators only accept https:// URLs, but URL rewrites may change them
                if !self.http_options.allow_insecure_urls && is_insecure_url(&url.url) {
                    return Err(WarpgateLoaderError::InsecureUrl {
                        id: id.to_owned(),
                        url: url.url.clone(),
                    });
                }

                self.check_cache_or_save(id, &**url, hash::sha256::from_bytes(&url.url), || {
                    self.get_http_loader()
                })
                .await
            }
            PluginLocator::Registry(registry) => {
                self.check_cache_or_save(
                    id,
                    &**registry,
                    hash::sha256::from_bytes(locator.to_string()),
                    || self.get_oci_loader(),
                )
                .await
            }
        }
    }

    /// Create an absolute path to the plugin's destination file,
    /// located in the cached plugins directory.
    pub fn create_cache_path(&self, id: &Id, hash: &str, ext: &str, is_latest: bool) -> PathBuf {
        self.plugins_dir.join(format!(
            "{}-{}{}.{ext}",
            path::encode_component(id.as_str()),
            if is_latest { "latest-" } else { "" },
            hash,
        ))
    }

    /// Create an absolute path to a temporary file for the plugin,
    /// which will be used for locking and downloading to.
    pub fn create_temp_path(&self, id: &Id, hash: &str, is_lock: bool) -> PathBuf {
        self.temp_dir.join(format!(
            "{}-{hash}{}",
            path::encode_component(id.as_str()),
            if is_lock { ".lock" } else { "" },
        ))
    }

    /// Check if the plugin file has been acquired and is cached, and has not
    /// expired (is older than the cache duration). When offline, an expired file
    /// is still cached. The locator isn't known here, so a plugin with an explicit
    /// version or tag, whose cached file never expires when loaded, may be reported
    /// as not cached.
    pub fn is_cached(&self, id: &Id, path: &Path) -> Result<bool, WarpgateLoaderError> {
        let cached = path.exists() && (!self.is_expired(path, true) || self.is_offline());

        if cached {
            trace!(id = id.as_str(), path = ?path, "Plugin already acquired and cached");
        }

        Ok(cached)
    }

    /// Return true if the cached plugin file has expired, and should be acquired
    /// again. When caching is disabled (a zero duration), every file has expired,
    /// otherwise only the file of a plugin with a latest strategy (no explicit
    /// version or tag) expires, once it's older than the cache duration.
    pub fn is_expired(&self, path: &Path, is_latest: bool) -> bool {
        if self.cache_duration.is_zero() {
            return true;
        }

        is_latest && fs::is_stale(path, false, self.cache_duration).unwrap_or_default()
    }

    /// Check whether the host has no internet connection (is offline),
    /// using the configured offline checker.
    pub fn is_offline(&self) -> bool {
        self.offline_checker
            .as_ref()
            .map(|op| op())
            .unwrap_or_default()
    }

    /// Set the cache duration.
    pub fn set_cache_duration(&mut self, duration: Duration) {
        self.cache_duration = duration;
    }

    /// Set the options to pass to the HTTP client.
    pub fn set_http_client_options(&mut self, options: &HttpOptions) {
        options.clone_into(&mut self.http_options);
    }

    /// Set the function that checks for offline state.
    pub fn set_offline_checker(&mut self, op: fn() -> bool) {
        self.offline_checker = Some(Arc::new(op));
    }

    async fn check_cache_or_save<'a, T: Display, L, F>(
        &self,
        id: &'a Id,
        locator: &'a T,
        hash: String,
        get_loader: F,
    ) -> Result<LoadedPlugin, WarpgateLoaderError>
    where
        L: LoaderProtocol<T> + 'a,
        F: FnOnce() -> Result<&'a L, WarpgateLoaderError>,
    {
        // Create a lock before checking the cache, so that subsequent requests for
        // the same plugin will wait for the first one to finish loading, and will
        // then hit the cache instead of loading again. The mutex is cloned out so that
        // the map entry (and its bucket lock) isn't held for the entire load
        let mutex = self
            .locks
            .entry_async(hash.clone())
            .await
            .or_default()
            .get()
            .clone();
        let _lock = mutex.lock().await;

        // Find a cache file with the provided hash. We need to check all possible
        // file extensions, because certain loaders and archives may produce a different
        // extension than "wasm" (e.g. "toml" or "yaml")
        trace!(id = id.as_str(), "Checking if plugin has been cached");

        let is_latest = L::is_latest(locator);
        let mut expired_path = None;

        for ext in &self.extensions {
            let cache_path = self.create_cache_path(id, &hash, ext, is_latest);

            if cache_path.exists() {
                let lock_path = self.create_temp_path(id, &hash, true);

                // Although the cache file exists, another process may be in the middle of
                // downloading and saving it, so we need to acquire an exclusive lock on the
                // lock file to ensure it's fully written before we return the path
                if lock_path.exists()
                    && let Ok(lock_file) = fs::open_file(&lock_path)
                {
                    fs::acquire_exclusive_lock(lock_path, &lock_file)?;
                }

                // Downloads are checked before they're cached, but one cached by an
                // older version (like a proxy page) would otherwise be used until it's
                // stale, so remove it and acquire the plugin again
                if ext == "wasm" && !is_wasm_file(&cache_path) {
                    debug!(
                        id = id.as_str(),
                        path = ?cache_path,
                        "Cached plugin is not a WASM file, removing and re-acquiring"
                    );

                    fs::remove_file(&cache_path)?;

                    break;
                }

                // An expired file is kept until it has been replaced, so that it
                // can still be used if acquiring the plugin again fails
                if self.is_expired(&cache_path, is_latest) {
                    if self.is_offline() {
                        trace!(
                            id = id.as_str(),
                            path = ?cache_path,
                            "Plugin cached but expired, using it as offline",
                        );
                    } else {
                        trace!(
                            id = id.as_str(),
                            path = ?cache_path,
                            "Plugin cached but expired, re-acquiring",
                        );

                        expired_path = Some(cache_path);

                        break;
                    }
                } else {
                    trace!(
                        id = id.as_str(),
                        path = ?cache_path,
                        "Plugin already acquired and cached",
                    );
                }

                mark_cache_file_used(&cache_path);

                return Ok(LoadedPlugin {
                    cached: true,
                    path: cache_path,
                });
            }
        }

        trace!(id = id.as_str(), "Plugin not cached, acquiring");

        // Only create the loader when acquiring, and not for cached plugins, as some
        // create HTTP clients, which read the system's certificates on Linux
        let loader = get_loader()?;

        let result = match loader.load(id, locator).await {
            Ok(source) => self
                .save_to_cache(id, hash, is_latest, source)
                .await
                .map_err(|error| match error {
                    WarpgateLoaderError::NotWasmFile { .. } => WarpgateLoaderError::NotWasmPlugin {
                        id: id.to_owned(),
                        locator: locator.to_string(),
                    },
                    error => error,
                }),
            Err(error) => Err(error),
        };

        match result {
            Ok(cache_path) => {
                // An expired file with another extension would be found
                // before the new file on the next load, so remove it
                if let Some(expired_path) = expired_path
                    && expired_path != cache_path
                {
                    let _ = fs::remove_file(expired_path);
                }

                Ok(LoadedPlugin {
                    cached: false,
                    path: cache_path,
                })
            }
            Err(error) => {
                // Acquiring the plugin again failed (like when its source is down),
                // so use the expired file instead of failing
                if let Some(expired_path) = expired_path
                    && expired_path.exists()
                {
                    warn!(
                        id = id.as_str(),
                        path = ?expired_path,
                        "Unable to refresh the {} plugin, so using the copy downloaded before: {error}",
                        id.as_str(),
                    );

                    mark_cache_file_used(&expired_path);

                    return Ok(LoadedPlugin {
                        cached: true,
                        path: expired_path,
                    });
                }

                // The offline check probes hosts that are not the plugin's source,
                // and those hosts may be blocked or slow while the source is reachable,
                // so only use it to explain a failure, instead of skipping the download
                if loader.requires_online() && self.is_offline() {
                    return Err(WarpgateLoaderError::RequiredInternetConnection {
                        message: "Unable to download plugin.".into(),
                        locator: locator.to_string(),
                        error: Box::new(error),
                    });
                }

                Err(error)
            }
        }
    }

    fn is_supported_extension(&self, path: &Path) -> bool {
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| self.extensions.iter().any(|e| e == ext))
    }

    fn determine_cache_extension(&self, value: &str) -> Option<&str> {
        self.extensions
            .iter()
            .find(|ext| value.ends_with(&format!(".{ext}")))
            .map(|ext| ext.as_str())
    }

    #[instrument(skip(self, source))]
    async fn save_to_cache(
        &self,
        id: &Id,
        hash: String,
        is_latest: bool,
        source: LoadFrom<'_>,
    ) -> Result<PathBuf, WarpgateLoaderError> {
        let mut dest_file = self.create_cache_path(id, &hash, "wasm", is_latest);
        let mut temp_file = self.create_temp_path(id, &hash, false);
        let mut is_archive = false;

        if let Some(ext) = source.is_archive() {
            // Append instead of replacing the extension, which would replace the part of
            // the file name after a dot in the ID (like `my.tool`), including the hash
            temp_file.add_extension(ext);
            is_archive = true;
        }

        // Do not truncate the file as another process may be writing to it,
        // instead create if missing and then acquire an exclusive lock.
        // Hold until after archive extraction and the temp file is moved/copied
        // to the destination.
        let mut lock = FileLock::new_async(self.create_temp_path(id, &hash, true)).await?;

        // Remove the temp file when unlocking or dropping the reference,
        // which happens on success or failure!
        lock.remove_on_unlock();

        // Save the plugin to a temporary file first, then move it to the destination, to ensure
        // atomicity and prevent partially written files in case of failure or multiple processes
        // trying to acquire the same plugin at the same time.
        match source {
            LoadFrom::Blob { data, ext, .. } => {
                trace!(
                    id = id.as_str(),
                    to = ?temp_file,
                    "Saving plugin from bytes"
                );

                // We know the final file extension ahead of time as it is
                // explicitly provided by the loader (from an OCI layer)
                dest_file.set_extension(&ext);

                if !is_archive && dest_file.exists() && !self.is_expired(&dest_file, is_latest) {
                    trace!(
                        id = id.as_str(),
                        path = ?dest_file,
                        "Plugin saved by another process while waiting for lock, skipping save",
                    );

                    return Ok(dest_file);
                }

                fs::write_file(&temp_file, data)?;
            }
            LoadFrom::Url(url) => {
                // Attempt to extract the final file extension from the URL,
                // so that we can update the destination similar to the blob case
                let file_name = extract_file_name_from_url(&url);

                if let Some(ext) = self.determine_cache_extension(&file_name) {
                    dest_file.set_extension(ext);
                }

                if !is_archive && dest_file.exists() && !self.is_expired(&dest_file, is_latest) {
                    trace!(
                        id = id.as_str(),
                        path = ?dest_file,
                        "Plugin downloaded by another process while waiting for lock, skipping download",
                    );

                    return Ok(dest_file);
                }

                trace!(
                    id = id.as_str(),
                    from = ?url,
                    to = ?temp_file,
                    "Downloading plugin from URL"
                );

                // Now download the file to the temporary location
                download_from_url_to_file(
                    &url,
                    &temp_file,
                    DownloadOptions {
                        downloader: Some(Box::new(self.get_http_client()?.create_downloader())),
                        ..Default::default()
                    },
                )
                .await?;
            }
            // File plugins are used in place, and never saved to the cache
            LoadFrom::File(_) => {
                unreachable!();
            }
        };

        // If the file is an archive, unpack it, otherwise move it to the destination!
        let result = move_or_unpack_file(&temp_file, &mut dest_file, &self.extensions);

        // Remove the temp file if it was not moved, like when it's not a plugin
        if temp_file.exists() {
            let _ = fs::remove_file(temp_file);
        }

        result.map(|_| dest_file)
    }
}

/// Mark a cached plugin file as used, by setting its access time to now, so that
/// `clean` (which removes plugins that haven't been accessed recently) keeps it.
/// Reading the file doesn't reliably update it, as APFS only does when it's older
/// than the modified time, and `noatime` mounts never do. The modified time is
/// left as is, as it determines when the cache expires. To avoid a write on every
/// load, it's only set when more than a day old, and failing (like in a read-only
/// store) is ignored.
fn mark_cache_file_used(path: &Path) {
    let now = SystemTime::now();

    let used_recently = std::fs::metadata(path)
        .and_then(|metadata| metadata.accessed())
        .is_ok_and(|accessed| {
            now.duration_since(accessed)
                .is_ok_and(|age| age < Duration::from_secs(86400))
        });

    if used_recently {
        return;
    }

    if let Err(error) = std::fs::File::options()
        .write(true)
        .open(path)
        .and_then(|file| file.set_times(std::fs::FileTimes::new().set_accessed(now)))
    {
        trace!(path = ?path, "Unable to mark the cached plugin as used: {error}");
    }
}

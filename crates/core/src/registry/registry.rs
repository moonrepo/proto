use crate::helpers::{fetch_from_github, is_offline};
use crate::id::Id;
use crate::layout::Store;
use crate::registry::data::{PluginEntry, PluginRegistryDocument};
use crate::registry::registry_error::ProtoRegistryError;
use starbase_utils::{fs, json};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::OnceCell;
use tracing::{debug, instrument, warn};
use warpgate::HttpClient;

pub struct ProtoRegistry {
    http_client: Arc<HttpClient>,
    store: Store,
    community: OnceCell<Vec<PluginEntry>>,
    internal: OnceCell<Vec<PluginEntry>>,
    external: OnceCell<Vec<PluginEntry>>,
}

impl ProtoRegistry {
    pub(crate) fn new(store: Store, http_client: Arc<HttpClient>) -> Self {
        debug!("Creating plugin registry");

        Self {
            http_client,
            store,
            community: OnceCell::new(),
            internal: OnceCell::new(),
            external: OnceCell::new(),
        }
    }

    #[instrument(skip(self))]
    pub async fn load_community_plugin(
        &self,
        id: &Id,
    ) -> Result<Option<&PluginEntry>, ProtoRegistryError> {
        Ok(self
            .load_community_plugins()
            .await?
            .into_iter()
            .find(|plugin| &plugin.id == id))
    }

    #[instrument(skip(self))]
    pub async fn load_community_plugins(&self) -> Result<Vec<&PluginEntry>, ProtoRegistryError> {
        let plugins = self
            .community
            .get_or_try_init(|| async {
                debug!("Loading community plugins registry data");

                self.load_plugins_from_registry(
                    "community",
                    self.store
                        .cache_dir
                        .join("registry/community-plugins.json"),
                    "https://raw.githubusercontent.com/moonrepo/proto/master/registry/data/community.json"
                        .into(),
                )
                .await
            })
            .await?;

        Ok(plugins.iter().collect())
    }

    pub async fn load_plugins(&self) -> Result<Vec<&PluginEntry>, ProtoRegistryError> {
        let mut plugins = self.load_internal_plugins().await?;
        plugins.extend(self.load_external_plugins().await?);

        Ok(plugins)
    }

    #[instrument(skip(self))]
    pub async fn load_internal_plugins(&self) -> Result<Vec<&PluginEntry>, ProtoRegistryError> {
        let plugins = self
            .internal
            .get_or_try_init(|| async {
                debug!("Loading built-in plugins registry data");

                self.load_plugins_from_registry(
                    "built-in",
                    self.store
                        .cache_dir
                        .join("registry/internal-plugins.json"),
                    "https://raw.githubusercontent.com/moonrepo/proto/master/registry/data/built-in.json"
                        .into(),
                )
                .await
            })
            .await?;

        Ok(plugins.iter().collect())
    }

    #[instrument(skip(self))]
    pub async fn load_external_plugins(&self) -> Result<Vec<&PluginEntry>, ProtoRegistryError> {
        let plugins = self
            .external
            .get_or_try_init(|| async {
                debug!("Loading third-party plugins registry data");

                self.load_plugins_from_registry(
                    "third-party",
                    self.store
                        .cache_dir
                        .join("registry/external-plugins.json"),
                    "https://raw.githubusercontent.com/moonrepo/proto/master/registry/data/third-party.json"
                        .into(),
                )
                .await
            })
            .await?;

        Ok(plugins.iter().collect())
    }

    async fn load_plugins_from_registry(
        &self,
        name: &str,
        temp_file: PathBuf,
        data_url: String,
    ) -> Result<Vec<PluginEntry>, ProtoRegistryError> {
        // Cache should refresh every 24 hours
        let duration = Duration::from_secs(86400);

        if temp_file.exists() {
            if !fs::is_stale(&temp_file, false, duration)? {
                debug!(file = ?temp_file, "Reading plugins data from local cache");

                return Ok(json::read_file(&temp_file)?);
            }

            // The expired cache can't be refreshed, but it's better than no data
            if is_offline() {
                debug!(
                    file = ?temp_file,
                    "Reading expired plugins data from local cache, as offline"
                );

                return Ok(json::read_file(&temp_file)?);
            }
        }

        match self.fetch_plugins_from_registry(&data_url).await {
            Ok(plugins) => {
                // Cache the result for future requests
                json::write_file(temp_file, &plugins, false)?;

                Ok(plugins)
            }
            Err(error) => {
                // The request failed (like when its host is unreachable or blocked),
                // so use the expired cache, if any, instead of no data
                if temp_file.exists()
                    && let Ok(plugins) = json::read_file::<Vec<PluginEntry>>(&temp_file)
                {
                    warn!(
                        file = ?temp_file,
                        "Unable to refresh the {name} plugins registry, so using the copy downloaded before: {error}"
                    );

                    return Ok(plugins);
                }

                Err(error)
            }
        }
    }

    async fn fetch_plugins_from_registry(
        &self,
        data_url: &str,
    ) -> Result<Vec<PluginEntry>, ProtoRegistryError> {
        debug!(url = data_url, "Loading plugins data from remote URL");

        let response = fetch_from_github(&self.http_client, data_url)
            .await?
            .error_for_status()
            .map_err(|error| ProtoRegistryError::FailedRequest {
                url: data_url.to_owned(),
                error: Box::new(error),
            })?;

        let data: PluginRegistryDocument =
            response
                .json()
                .await
                .map_err(|error| ProtoRegistryError::FailedParse {
                    error: Box::new(error),
                })?;

        Ok(data.plugins)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use starbase_sandbox::create_empty_sandbox;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::SystemTime;
    use warpgate::{HttpOptions, create_http_client_with_options};

    const CACHED: &str = r#"[{"id":"cached","locator":"https://example.com/cached.toml","format":"toml","name":"Cached","description":"","author":"moonrepo","bins":[]}]"#;

    const FETCHED: &str = r#"{"$schema":"","version":1,"plugins":[{"id":"fetched","locator":"https://example.com/fetched.toml","format":"toml","name":"Fetched","description":"","author":"moonrepo","bins":[]}]}"#;

    fn response(status: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    }

    // Serve the response to every request, and count the requests.
    fn spawn_server(response: String) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/plugins.json", listener.local_addr().unwrap());
        let count = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&count);

        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    break;
                };

                let mut request = [0; 1024];
                let _ = stream.read(&mut request);

                counter.fetch_add(1, Ordering::SeqCst);

                let _ = stream.write_all(response.as_bytes());
            }
        });

        (url, count)
    }

    // Offline detection caches its result for the process, so this must be set before
    // the registry checks it, which works as nextest runs every test in its own process.
    fn create_registry(dir: &Path, offline: bool) -> ProtoRegistry {
        unsafe { std::env::set_var("PROTO_OFFLINE", if offline { "1" } else { "0" }) };

        let client = create_http_client_with_options(&HttpOptions {
            retry_count: Some(0),
            ..Default::default()
        })
        .unwrap();

        ProtoRegistry::new(Store::new(dir), Arc::new(client))
    }

    // Write a cached registry that has expired (is older than 24 hours).
    fn write_expired_cache(path: &Path) {
        fs::write_file(path, CACHED).unwrap();

        std::fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(86400 * 2))
            .unwrap();
    }

    fn get_ids(plugins: &[PluginEntry]) -> Vec<String> {
        plugins.iter().map(|plugin| plugin.id.to_string()).collect()
    }

    #[tokio::test]
    async fn refreshes_an_expired_cache() {
        let sandbox = create_empty_sandbox();
        let (url, count) = spawn_server(response("200 OK", FETCHED));
        let path = sandbox.path().join("plugins.json");

        write_expired_cache(&path);

        let plugins = create_registry(sandbox.path(), false)
            .load_plugins_from_registry("test", path.clone(), url)
            .await
            .unwrap();

        assert_eq!(get_ids(&plugins), ["fetched"]);
        assert_eq!(count.load(Ordering::SeqCst), 1);
        assert!(fs::read_file(&path).unwrap().contains("fetched"));
        assert!(!fs::is_stale(&path, false, Duration::from_secs(3600)).unwrap());
    }

    #[tokio::test]
    async fn uses_an_expired_cache_when_the_request_fails() {
        let sandbox = create_empty_sandbox();
        let (url, count) = spawn_server(response("500 Internal Server Error", ""));
        let path = sandbox.path().join("plugins.json");

        write_expired_cache(&path);

        let plugins = create_registry(sandbox.path(), false)
            .load_plugins_from_registry("test", path.clone(), url)
            .await
            .unwrap();

        assert_eq!(get_ids(&plugins), ["cached"]);
        assert_eq!(count.load(Ordering::SeqCst), 1);
    }

    // Like a page from a proxy or firewall
    #[tokio::test]
    async fn uses_an_expired_cache_when_the_response_is_not_json() {
        let sandbox = create_empty_sandbox();
        let (url, _) = spawn_server(response("200 OK", "<html>Blocked</html>"));
        let path = sandbox.path().join("plugins.json");

        write_expired_cache(&path);

        let plugins = create_registry(sandbox.path(), false)
            .load_plugins_from_registry("test", path.clone(), url)
            .await
            .unwrap();

        assert_eq!(get_ids(&plugins), ["cached"]);
        assert_eq!(fs::read_file(&path).unwrap(), CACHED);
    }

    #[tokio::test]
    async fn uses_an_expired_cache_when_the_host_is_unreachable() {
        let sandbox = create_empty_sandbox();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let path = sandbox.path().join("plugins.json");

        write_expired_cache(&path);

        let plugins = create_registry(sandbox.path(), false)
            .load_plugins_from_registry(
                "test",
                path.clone(),
                format!("http://127.0.0.1:{port}/plugins.json"),
            )
            .await
            .unwrap();

        assert_eq!(get_ids(&plugins), ["cached"]);
    }

    #[tokio::test]
    async fn uses_an_expired_cache_without_a_request_when_offline() {
        let sandbox = create_empty_sandbox();
        let (url, count) = spawn_server(response("200 OK", FETCHED));
        let path = sandbox.path().join("plugins.json");

        write_expired_cache(&path);

        let plugins = create_registry(sandbox.path(), true)
            .load_plugins_from_registry("test", path.clone(), url)
            .await
            .unwrap();

        assert_eq!(get_ids(&plugins), ["cached"]);
        assert_eq!(count.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn errors_when_the_request_fails_without_a_cache() {
        let sandbox = create_empty_sandbox();
        let (url, _) = spawn_server(response("500 Internal Server Error", ""));
        let path = sandbox.path().join("plugins.json");

        let error = create_registry(sandbox.path(), false)
            .load_plugins_from_registry("test", path.clone(), url)
            .await
            .unwrap_err();

        assert!(
            matches!(error, ProtoRegistryError::FailedRequest { .. }),
            "{error:?}"
        );
        assert!(!path.exists());
    }
}

use ai_env::AiNetworkPolicy;
use regex::Regex;
use starbase_archive::is_supported_archive_extension;
use starbase_utils::{
    envx::{self, bool_var},
    fs::FsError,
    net,
};
use std::env;
use std::io;
use std::path::Path;
use std::sync::{LazyLock, OnceLock};
use std::time::SystemTime;
use tracing::{debug, warn};
use version_spec::Version;
use warpgate::{HttpClient, RegistryConfig, WarpgateHttpClientError};

pub static ENV_VAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$(?<name>[A-Za-z0-9_]+)").unwrap());

pub static ENV_VAR_SUB: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\$\{(?<name>[A-Z0-9_]+)\}").unwrap());

pub fn get_proto_version() -> &'static Version {
    static VERSION_CACHE: OnceLock<Version> = OnceLock::new();

    VERSION_CACHE.get_or_init(|| {
        Version::parse(
            env::var("PROTO_VERSION")
                .ok()
                .as_deref()
                .unwrap_or(env!("CARGO_PKG_VERSION")),
        )
        .unwrap()
    })
}

pub fn get_builtin_registry() -> &'static RegistryConfig {
    static PROTO_BUILTIN_REGISTRY: OnceLock<RegistryConfig> = OnceLock::new();

    PROTO_BUILTIN_REGISTRY.get_or_init(|| {
        let registry = env::var("PROTO_BUILTIN_REGISTRY_HOST")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "ghcr.io".to_string());

        let namespace = env::var("PROTO_BUILTIN_REGISTRY_NAMESPACE")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "moonrepo".to_string());

        let auth = bool_var("PROTO_BUILTIN_REGISTRY_AUTH");

        let default = bool_var("PROTO_BUILTIN_REGISTRY_DEFAULT");

        RegistryConfig {
            auth,
            default,
            registry,
            namespace: Some(namespace),
        }
    })
}

/// Send a GET request to a GitHub URL with the provided HTTP client, so that the
/// request respects the user's HTTP settings and retries transient failures.
/// An applicable GitHub token is passed if one has been set.
pub async fn fetch_from_github(
    client: &HttpClient,
    url: &str,
) -> Result<reqwest::Response, WarpgateHttpClientError> {
    let mut request = client.get(url);

    if let Ok(token) = env::var("PROTO_GITHUB_TOKEN")
        .or_else(|_| env::var("WARPGATE_GITHUB_TOKEN"))
        .or_else(|_| env::var("GITHUB_TOKEN"))
        .or_else(|_| env::var("GH_TOKEN"))
    {
        request = request.bearer_auth(token);
    }

    request
        .send()
        .await
        .map_err(|error| HttpClient::map_error(url.to_owned(), error))
}

/// Parse the `PROTO_OFFLINE_TIMEOUT` value (in milliseconds), falling back
/// to the default when it's not set, or not a number.
pub fn parse_offline_timeout(value: Option<&str>) -> u64 {
    const DEFAULT: u64 = 750;

    match value.map(|value| value.trim()) {
        None | Some("") => DEFAULT,
        Some(value) => value.parse().unwrap_or_else(|_| {
            warn!(
                "Invalid PROTO_OFFLINE_TIMEOUT value {value:?}, expected a number of milliseconds, using the default of {DEFAULT}"
            );

            DEFAULT
        }),
    }
}

pub fn is_offline() -> bool {
    static OFFLINE_CACHE: OnceLock<bool> = OnceLock::new();

    *OFFLINE_CACHE.get_or_init(|| {
        if let Ok(value) = env::var("PROTO_OFFLINE") {
            match value.as_ref() {
                "1" | "true" => return true,
                "0" | "false" => return false,
                _ => {}
            };
        }

        if let Some(agent_env) = ai_env::get_environment() {
            match agent_env.network {
                AiNetworkPolicy::Disabled => return true,
                AiNetworkPolicy::Open | AiNetworkPolicy::Filtered => return false,
                _ => {}
            };
        }

        let override_default = envx::bool_var("PROTO_OFFLINE_OVERRIDE_HOSTS");

        let timeout = parse_offline_timeout(env::var("PROTO_OFFLINE_TIMEOUT").ok().as_deref());

        let custom_hosts: Vec<String> = env::var("PROTO_OFFLINE_HOSTS")
            .map(|value| {
                value
                    .split(',')
                    .map(|host| host.trim())
                    .filter(|host| !host.is_empty())
                    .map(|host| host.to_owned())
                    .collect()
            })
            .unwrap_or_default();

        // Without the default hosts, there's nothing to check, which
        // would be reported as offline, so assume we're online instead
        if override_default && custom_hosts.is_empty() {
            debug!(
                "Default offline hosts are overridden without custom hosts, skipping offline detection"
            );

            return false;
        }

        let ip_version = env::var("PROTO_OFFLINE_IP_VERSION").unwrap_or_default();

        net::is_offline_with_options(net::OfflineOptions {
            check_default_hosts: !override_default,
            check_default_ips: !override_default,
            custom_hosts,
            custom_ips: vec![],
            ip_v4: ip_version.is_empty() || ip_version == "4",
            ip_v6: ip_version.is_empty() || ip_version == "6",
            timeout,
        })
    })
}

pub fn is_cache_enabled() -> bool {
    match env::var("PROTO_CACHE") {
        Ok(value) => value != "0" && value != "false" && value != "no" && value != "off",
        Err(_) => true,
    }
}

/// Return true if reading a file failed because it doesn't exist. This avoids checking
/// whether the file exists before reading it. Like [`Path::exists`], a file that can't be
/// accessed (a parent directory denies it) also doesn't exist.
pub(crate) fn is_missing_file(path: &Path, error: &FsError) -> bool {
    matches!(error, FsError::Read { error, .. } if error.kind() == io::ErrorKind::NotFound)
        || !path.exists()
}

pub fn is_archive_file<P: AsRef<Path>>(path: P) -> bool {
    is_supported_archive_extension(path.as_ref())
}

pub fn now() -> u128 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}

/// Cloning an entire map, like `IndexMap`, is very costly as it clones the entire structure.
/// This helper allows you to clone just the keys and values, which is much faster if you
/// don't need the map features.
pub fn fast_map_clone<'map, I, K, V>(items: I) -> Vec<(K, V)>
where
    I: IntoIterator<Item = (&'map K, &'map V)>,
    K: Clone + 'map,
    V: Clone + 'map,
{
    items
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

/// Cloning an entire list, like `Vec`, is very costly as it clones the entire structure.
/// This helper allows you to clone just the values, which is much faster if you don't
/// need the list features.
pub fn fast_list_clone<'map, I, V>(items: I) -> Vec<V>
where
    I: IntoIterator<Item = &'map V>,
    V: Clone + 'map,
{
    items.into_iter().map(|v| v.to_owned()).collect()
}

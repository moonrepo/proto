use miette::IntoDiagnostic;
use proto_core::{PluginLocator, ProtoEnvironment, is_offline};
use rustc_hash::FxHashMap;
use std::env::{self, consts};
use std::ffi::OsStr;
use std::time::Duration;
use tracing::{debug, instrument};

// Long enough for a slow connection, but short enough that a firewall
// dropping the request doesn't stall the command that sends it
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug)]
pub enum Metric {
    InstallTool {
        id: String,
        pinned: bool,
        plugin: String,
        version: String,
        version_candidate: String,
    },
    UninstallTool {
        id: String,
        plugin: String,
        version: String,
    },
    UpgradeProto {
        old_version: String,
        new_version: String,
    },
}

impl Metric {
    pub fn into_headers(self) -> FxHashMap<String, String> {
        match self {
            Metric::InstallTool {
                id,
                version,
                version_candidate,
                pinned,
                plugin,
            } => FxHashMap::from_iter([
                ("ToolId".into(), id),
                ("ToolPinned".into(), pinned.to_string()),
                ("ToolPlugin".into(), plugin),
                ("ToolVersion".into(), version),
                ("ToolVersionCandidate".into(), version_candidate),
            ]),
            Metric::UninstallTool {
                id,
                plugin,
                version,
            } => FxHashMap::from_iter([
                ("ToolId".into(), id),
                ("ToolPlugin".into(), plugin),
                ("ToolVersion".into(), version),
            ]),
            Metric::UpgradeProto {
                old_version,
                new_version,
            } => FxHashMap::from_iter([
                ("OldVersion".into(), old_version),
                ("NewVersion".into(), new_version),
            ]),
        }
    }

    pub fn get_url(&self) -> String {
        format!(
            "https://launch.moonrepo.app/{}",
            // "http://0.0.0.0:8081/{}",
            match self {
                Metric::InstallTool { .. } => "proto/install_tool",
                Metric::UninstallTool { .. } => "proto/uninstall_tool",
                Metric::UpgradeProto { .. } => "proto/upgrade_proto",
            }
        )
    }
}

/// Return the plugin locator to report. A file's path is specific to this
/// machine, and can contain the user's name, so only its file name is
/// reported, while data is the plugin itself, so only its kind is.
pub fn get_reported_locator(locator: Option<&PluginLocator>) -> String {
    match locator {
        Some(PluginLocator::File(file)) => {
            let path = file.file.strip_prefix("file://").unwrap_or(&file.file);
            let name = path.rsplit(['/', '\\']).next().unwrap_or(path);

            format!("file://{name}")
        }
        Some(PluginLocator::Data(_)) => "data://".into(),
        Some(locator) => locator.to_string(),
        None => String::new(),
    }
}

/// Send the usage metric, unless telemetry is disabled. Tracking must never
/// fail (or delay) the command that it tracks, so failures are only logged.
#[instrument(skip(proto))]
pub async fn track_usage(proto: &ProtoEnvironment, metric: Metric) {
    if let Err(error) = send_usage(proto, metric).await {
        debug!("Failed to track usage metric: {error}");
    }
}

async fn send_usage(proto: &ProtoEnvironment, metric: Metric) -> miette::Result<()> {
    let config = proto.load_config()?;

    if !config.settings.telemetry
        || is_do_not_track(env::var_os("DO_NOT_TRACK").as_deref())
        || is_offline()
        || proto.test_only
    {
        return Ok(());
    }

    let url = metric.get_url();
    let mut headers = metric.into_headers();
    headers.insert("UID".into(), proto.store.load_uuid()?);
    headers.insert("CLI".into(), env!("CARGO_PKG_VERSION").to_owned());
    headers.insert("OS".into(), consts::OS.to_owned());
    headers.insert("Arch".into(), consts::ARCH.to_owned());
    headers.insert("AI".into(), ai_env::is_ai_agent().to_string());
    headers.insert("AI-Agent".into(), ai_env::detect_agent().to_string());
    headers.insert("CD".into(), cd_env::is_cd().to_string());
    headers.insert("CD-Provider".into(), cd_env::detect_provider().to_string());
    headers.insert("CI".into(), ci_env::is_ci().to_string());
    headers.insert("CI-Provider".into(), ci_env::detect_provider().to_string());

    // The shared client applies the `http` settings, like proxies and certificates
    send_request(proto.get_http_client()?.as_inner(), &url, headers).await
}

/// Return true if `DO_NOT_TRACK` opts out of tracking, which it does when
/// set to anything but an empty value, `0` or `false`.
/// @see https://consoledonottrack.com
fn is_do_not_track(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| {
        let value = value.to_string_lossy();
        let value = value.trim();

        !(value.is_empty() || value == "0" || value.eq_ignore_ascii_case("false"))
    })
}

async fn send_request(
    client: &reqwest::Client,
    url: &str,
    headers: FxHashMap<String, String>,
) -> miette::Result<()> {
    let mut request = client.post(url).timeout(REQUEST_TIMEOUT);

    for (key, value) in headers {
        request = request.header(format!("X-Proto-{key}"), value);
    }

    request.send().await.into_diagnostic()?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;
    use tokio::net::TcpListener;

    fn reported_locator(locator: &str) -> String {
        get_reported_locator(Some(&PluginLocator::try_from(locator.to_owned()).unwrap()))
    }

    #[test]
    fn reports_only_the_file_name_of_a_file() {
        assert_eq!(
            reported_locator("file:///Users/name/plugins/tool.wasm"),
            "file://tool.wasm"
        );
        assert_eq!(
            reported_locator("file://../plugins/tool.toml"),
            "file://tool.toml"
        );
        assert_eq!(
            reported_locator(r"file://C:\Users\name\plugins\tool.wasm"),
            "file://tool.wasm"
        );
        assert_eq!(reported_locator("file://tool.wasm"), "file://tool.wasm");
    }

    #[test]
    fn reports_only_the_kind_of_data() {
        assert_eq!(reported_locator("data://AGFzbQEAAAA"), "data://");
    }

    #[test]
    fn reports_other_locators_in_full() {
        for locator in [
            "https://github.com/moonrepo/plugins/releases/download/node_tool-v0.17.0/node_tool.wasm",
            "github://moonrepo/plugins/node_tool@v0.17.0",
            "registry://ghcr.io/moonrepo/node_tool:0.17.0",
        ] {
            assert_eq!(reported_locator(locator), locator);
        }

        assert_eq!(get_reported_locator(None), "");
    }

    #[test]
    fn opts_out_with_do_not_track() {
        for value in ["1", "true", "TRUE", "yes", " 1 "] {
            assert!(is_do_not_track(Some(OsStr::new(value))), "{value}");
        }

        assert!(!is_do_not_track(None));

        for value in ["", " ", "0", "false", "False"] {
            assert!(!is_do_not_track(Some(OsStr::new(value))), "{value}");
        }
    }

    #[tokio::test]
    async fn times_out_when_the_server_never_responds() {
        // Accepts the connection, but never responds, like a firewall that drops packets
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!(
            "http://{}/proto/install_tool",
            listener.local_addr().unwrap()
        );

        tokio::spawn(async move {
            let mut connections = vec![];

            while let Ok((stream, _)) = listener.accept().await {
                connections.push(stream);
            }
        });

        let instant = Instant::now();
        let result = send_request(&reqwest::Client::new(), &url, FxHashMap::default()).await;

        assert!(result.is_err());
        assert!(instant.elapsed() < REQUEST_TIMEOUT * 3);
    }
}

use super::{LoadFrom, LoaderProtocol};
use crate::clients::OciClient;
use crate::loader_error::WarpgateLoaderError;
use crate::registry::*;
use oci_client::{Reference, errors::OciDistributionError};
use starbase_styles::color;
use std::borrow::Cow;
use std::sync::Arc;
use tracing::{instrument, trace};
use warpgate_api::{Id, RegistryLocator};

/// A loader for downloading plugins from OCI registries,
/// using [`RegistryLocator`].
#[derive(Clone)]
pub struct OciLoader {
    /// Instance of our OCI client, used for pulling images.
    pub client: Arc<OciClient>,

    /// Registries to search through when pulling images.
    pub registries: Vec<RegistryConfig>,
}

impl OciLoader {
    #[instrument(skip(self))]
    async fn pull_image<'a>(
        &self,
        id: &'a str,
        locator: &'a RegistryLocator,
        config: &RegistryConfig,
        fallthrough: bool,
    ) -> Result<Option<LoadFrom<'a>>, WarpgateLoaderError> {
        let image = locator.image.as_ref();
        let tag = locator.tag.as_deref().unwrap_or("latest");

        // The locator's namespace takes precedence over the config's
        let config = match &locator.namespace {
            Some(namespace) if config.namespace.as_ref() != Some(namespace) => {
                Cow::Owned(RegistryConfig {
                    namespace: Some(namespace.into()),
                    ..config.clone()
                })
            }
            _ => Cow::Borrowed(config),
        };

        let auth = config.get_credential();
        let reference = Reference::try_from(config.get_reference_with_tag(image, tag).as_str())
            .map_err(|error| WarpgateLoaderError::OCIReferenceError {
                message: error.to_string(),
            })?;

        trace!(
            id,
            "Searching OCI registry for {}",
            color::url(reference.to_string())
        );

        // Pull the image data and handle the error accordingly
        let image_data = match self
            .client
            .get_client(&auth)
            .pull(
                &reference,
                &auth,
                vec![
                    WASM_LAYER_MEDIA_TYPE_WASM,
                    WASM_LAYER_MEDIA_TYPE_TOML,
                    WASM_LAYER_MEDIA_TYPE_YAML,
                    WASM_LAYER_MEDIA_TYPE_JSON,
                    WASM_LAYER_MEDIA_TYPE_MARKDOWN,
                    WASM_LAYER_MEDIA_TYPE_TAR,
                    WASM_LAYER_MEDIA_TYPE_TAR_GZIP,
                    WASM_LAYER_MEDIA_TYPE_TAR_ZSTD,
                ],
            )
            .await
        {
            Ok(data) => data,
            Err(error) => {
                return if fallthrough
                    && matches!(
                        error,
                        // Image does not exist in this registry!
                        OciDistributionError::ImageManifestNotFoundError(_)
                    ) {
                    Ok(None)
                } else {
                    Err(WarpgateLoaderError::OciDistributionError {
                        error: Box::new(error),
                        reference: Box::new(reference),
                    })
                };
            }
        };

        // Find the WASM layer first
        let layer = image_data
            .layers
            .iter()
            .find(|layer| layer.media_type == WASM_LAYER_MEDIA_TYPE_WASM)
            // Otherwise fallback to a non-WASM layer
            .or_else(|| {
                image_data.layers.iter().find(|layer| {
                    layer.media_type == WASM_LAYER_MEDIA_TYPE_TOML
                        || layer.media_type == WASM_LAYER_MEDIA_TYPE_JSON
                        || layer.media_type == WASM_LAYER_MEDIA_TYPE_YAML
                })
            })
            // If still nothing, maybe an archive is being used
            // This happens for certain registries, like GHCR
            .or_else(|| {
                image_data.layers.iter().find(|layer| {
                    layer.media_type == WASM_LAYER_MEDIA_TYPE_TAR
                        || layer.media_type == WASM_LAYER_MEDIA_TYPE_TAR_GZIP
                        || layer.media_type == WASM_LAYER_MEDIA_TYPE_TAR_ZSTD
                })
            });

        Ok(layer.map(|layer| {
            let digest = layer.sha256_digest();

            LoadFrom::Blob {
                data: Cow::Owned(layer.data.to_vec()),
                hash: Cow::Owned(digest.strip_prefix("sha256:").unwrap_or(&digest).into()),
                ext: match layer.media_type.as_str() {
                    WASM_LAYER_MEDIA_TYPE_TOML => "toml",
                    WASM_LAYER_MEDIA_TYPE_YAML => "yaml",
                    WASM_LAYER_MEDIA_TYPE_JSON => "json",
                    _ => "wasm",
                }
                .into(),
                ext_archive: match layer.media_type.as_str() {
                    WASM_LAYER_MEDIA_TYPE_TAR => Some("tar".into()),
                    WASM_LAYER_MEDIA_TYPE_TAR_GZIP => Some("tar.gz".into()),
                    WASM_LAYER_MEDIA_TYPE_TAR_ZSTD => Some("tar.zst".into()),
                    _ => None,
                },
            }
        }))
    }
}

impl LoaderProtocol<RegistryLocator> for OciLoader {
    fn is_latest(locator: &RegistryLocator) -> bool {
        locator.tag.as_ref().is_none_or(|tag| tag == "latest")
    }

    async fn load<'a>(
        &self,
        id: &'a Id,
        locator: &'a RegistryLocator,
    ) -> Result<LoadFrom<'a>, WarpgateLoaderError> {
        trace!(id = id.as_str(), "Loading from OCI registries");

        // If the locator has defined a specific registry (and namespace),
        // use the matching registry configuration (for its auth), if there is one
        if let Some(host) = &locator.registry {
            let config = self
                .registries
                .iter()
                .find(|registry| {
                    // Matches host (always)
                    host == &registry.registry
                        // Matches namespace (if specified)
                        && registry.namespace.as_ref().is_none_or(|ns| {
                            locator.namespace.as_ref().is_some_and(|loc_ns| loc_ns == ns)
                        })
                })
                .map(Cow::Borrowed)
                .unwrap_or_else(|| {
                    Cow::Owned(RegistryConfig {
                        auth: false,
                        default: false,
                        registry: host.into(),
                        namespace: locator.namespace.clone(),
                    })
                });

            return self
                .pull_image(id, locator, &config, false)
                .await?
                .ok_or_else(|| WarpgateLoaderError::OCIReferenceError {
                    message: format!("No valid layer found for {}.", locator.image),
                });
        }

        // Otherwise try all the configured registries
        for registry in &self.registries {
            if let Some(from) = self.pull_image(id, locator, registry, true).await? {
                return Ok(from);
            }
        }

        Err(WarpgateLoaderError::OCIReferenceError {
            message: format!("No valid registry or layer found for {}.", locator.image),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::{HttpOptions, create_oci_client_with_protocol};
    use oci_client::client::ClientProtocol;
    use starbase_utils::hash;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Mutex, OnceLock};
    use std::{env, fs, thread};

    const WASM: &[u8] = b"\0asm\x01\0\0\0";
    const CONFIG: &[u8] = b"{}";

    // `user:pass` in base64
    const CREDENTIAL: &str = "dXNlcjpwYXNz";

    struct Registry {
        host: String,
        requests: Mutex<Vec<String>>,
    }

    impl Registry {
        // Requests for an image, as `<path> <auth>`
        fn get_requests(&self, image: &str) -> Vec<String> {
            self.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|request| request.contains(&format!("/{image}/")))
                .cloned()
                .collect()
        }
    }

    fn respond(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 {status}\r\n{headers}content-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();

        response.extend_from_slice(body);
        response
    }

    fn handle_request(path: &str, authorized: bool) -> Vec<u8> {
        let unauthorized = || {
            respond(
                "401 Unauthorized",
                "www-authenticate: Basic realm=\"test\"\r\n",
                b"",
            )
        };

        // Challenge for Basic auth, so credentials are sent when there are some
        if path == "/v2/" {
            return unauthorized();
        }

        // Images under `private/` require credentials
        if path.starts_with("/v2/private/") && !authorized {
            return unauthorized();
        }

        if path.contains("/manifests/") {
            let manifest = format!(
                r#"{{"schemaVersion":2,"mediaType":"application/vnd.oci.image.manifest.v1+json","config":{{"mediaType":"application/vnd.oci.image.config.v1+json","digest":"sha256:{}","size":{}}},"layers":[{{"mediaType":"{WASM_LAYER_MEDIA_TYPE_WASM}","digest":"sha256:{}","size":{}}}]}}"#,
                hash::sha256::from_bytes(CONFIG),
                CONFIG.len(),
                hash::sha256::from_bytes(WASM),
                WASM.len(),
            );

            return respond(
                "200 OK",
                "content-type: application/vnd.oci.image.manifest.v1+json\r\n",
                manifest.as_bytes(),
            );
        }

        if path.ends_with(&hash::sha256::from_bytes(CONFIG)) {
            return respond("200 OK", "", CONFIG);
        }

        if path.ends_with(&hash::sha256::from_bytes(WASM)) {
            return respond("200 OK", "", WASM);
        }

        respond("404 Not Found", "", b"")
    }

    // A registry (shared by the tests of a process) that serves the same WASM image at every
    // path, and under `private/` only with credentials, which the Docker config has for it.
    fn get_registry() -> &'static Registry {
        static REGISTRY: OnceLock<Registry> = OnceLock::new();

        REGISTRY.get_or_init(|| {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let host = listener.local_addr().unwrap().to_string();

            let docker_dir = env::temp_dir().join(format!("warpgate-oci-{}", std::process::id()));
            fs::create_dir_all(&docker_dir).unwrap();
            fs::write(
                docker_dir.join("config.json"),
                format!(r#"{{"auths":{{"{host}":{{"auth":"{CREDENTIAL}"}}}}}}"#),
            )
            .unwrap();

            // Set once for the process, before any test reads it
            unsafe { env::set_var("DOCKER_CONFIG", &docker_dir) };

            thread::spawn(move || {
                for stream in listener.incoming() {
                    let mut stream = stream.unwrap();
                    let mut head = vec![];
                    let mut buffer = [0u8; 1024];

                    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                        let bytes = stream.read(&mut buffer).unwrap();

                        if bytes == 0 {
                            break;
                        }

                        head.extend_from_slice(&buffer[..bytes]);
                    }

                    let head = String::from_utf8_lossy(&head).to_lowercase();
                    let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                    let authorized = head.contains(&format!(
                        "authorization: basic {}",
                        CREDENTIAL.to_lowercase()
                    ));

                    get_registry().requests.lock().unwrap().push(format!(
                        "{path} {}",
                        if authorized { "auth" } else { "anonymous" }
                    ));

                    let _ = stream.write_all(&handle_request(&path, authorized));
                }
            });

            Registry {
                host,
                requests: Mutex::new(vec![]),
            }
        })
    }

    fn create_loader(registries: Vec<RegistryConfig>) -> OciLoader {
        OciLoader {
            client: Arc::new(
                create_oci_client_with_protocol(&HttpOptions::default(), ClientProtocol::Http)
                    .unwrap(),
            ),
            registries,
        }
    }

    fn create_config(namespace: Option<&str>, auth: bool) -> RegistryConfig {
        RegistryConfig {
            auth,
            default: false,
            registry: get_registry().host.clone(),
            namespace: namespace.map(|ns| ns.into()),
        }
    }

    fn create_locator(host: bool, namespace: &str, image: &str) -> RegistryLocator {
        RegistryLocator {
            registry: host.then(|| get_registry().host.clone()),
            namespace: Some(namespace.into()),
            image: image.into(),
            tag: Some("1.0".into()),
        }
    }

    async fn load(loader: &OciLoader, locator: &RegistryLocator) -> Result<Vec<u8>, String> {
        match loader.load(&Id::raw("test"), locator).await {
            Ok(LoadFrom::Blob { data, .. }) => Ok(data.into_owned()),
            Ok(_) => Err("not a blob".into()),
            Err(error) => Err(error.to_string()),
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn keeps_the_locator_namespace_with_a_config_without_one() {
        let loader = create_loader(vec![create_config(None, true)]);

        let data = load(&loader, &create_locator(true, "private", "ns-host"))
            .await
            .unwrap();

        // Credentials are only sent after the registry asks for them,
        // so this isn't the first request
        assert_eq!(data, WASM);
        assert!(
            get_registry()
                .get_requests("ns-host")
                .contains(&"/v2/private/ns-host/manifests/1.0 auth".to_owned())
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn keeps_the_locator_namespace_without_a_host() {
        let loader = create_loader(vec![create_config(Some("public"), false)]);

        let data = load(&loader, &create_locator(false, "other", "ns-no-host"))
            .await
            .unwrap();

        assert_eq!(data, WASM);
        assert_eq!(
            get_registry().get_requests("ns-no-host")[0],
            "/v2/other/ns-no-host/manifests/1.0 anonymous"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn uses_the_config_namespace_when_the_locator_has_none() {
        let loader = create_loader(vec![create_config(Some("public"), false)]);
        let mut locator = create_locator(false, "", "ns-config");
        locator.namespace = None;

        load(&loader, &locator).await.unwrap();

        assert_eq!(
            get_registry().get_requests("ns-config")[0],
            "/v2/public/ns-config/manifests/1.0 anonymous"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pulls_with_credentials_after_a_pull_without_them() {
        let loader = create_loader(vec![
            create_config(Some("public"), false),
            create_config(Some("private"), true),
        ]);

        load(&loader, &create_locator(true, "public", "auth-after"))
            .await
            .unwrap();

        let data = load(&loader, &create_locator(true, "private", "auth-after"))
            .await
            .unwrap();

        assert_eq!(data, WASM);
        assert!(
            get_registry()
                .get_requests("auth-after")
                .contains(&"/v2/private/auth-after/manifests/1.0 auth".to_owned())
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn pulls_without_credentials_when_no_config_matches() {
        let loader = create_loader(vec![create_config(Some("private"), true)]);

        let error = load(
            &loader,
            &create_locator(true, "private/team", "auth-no-match"),
        )
        .await
        .unwrap_err();

        assert!(error.contains("/private/team/auth-no-match:1.0"), "{error}");
        assert_eq!(
            get_registry().get_requests("auth-no-match"),
            ["/v2/private/team/auth-no-match/manifests/1.0 anonymous"]
        );
    }
}

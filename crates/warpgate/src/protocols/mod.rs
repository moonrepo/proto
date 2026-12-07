mod data;
mod file;
mod github;
mod http;
mod oci;

pub use data::*;
pub use file::*;
pub use github::*;
pub use http::*;
pub use oci::*;

use crate::helpers::extract_file_name_from_url;
use crate::loader_error::WarpgateLoaderError;
use starbase_archive::get_supported_archive_extensions;
use std::borrow::Cow;
use std::path::PathBuf;
use warpgate_api::Id;

/// A protocol for loading plugins with a specific locator strategy.
pub trait LoaderProtocol<T> {
    /// Return true if the locator is using a "latest" version or tag strategy,
    /// in which the cached plugin is only valid for a duration of time. Otherwise
    /// the plugin can't change, and the cached plugin is valid forever.
    fn is_latest(&self, locator: &T) -> bool;

    /// Return true if an internet connection is required to load the plugin.
    fn requires_online(&self) -> bool {
        true
    }

    /// Load the plugin using the provided locator, and return
    /// a [`LoadFrom`] source in which to acquire it from.
    async fn load<'a>(
        &self,
        id: &'a Id,
        locator: &'a T,
    ) -> Result<LoadFrom<'a>, WarpgateLoaderError>;
}

/// Sources in which to acquire a plugin from.
pub enum LoadFrom<'a> {
    /// Raw bytes, typically from an OCI registry layer.
    Blob {
        /// The raw bytes.
        data: Cow<'a, [u8]>,

        /// Extension of the final plugin file.
        ext: String,

        /// Extension of the archive, if the bytes represent an archive.
        ext_archive: Option<String>,

        /// A SHA256 hash of the bytes.
        #[allow(dead_code)]
        hash: Cow<'a, str>,
    },

    /// An existing file on the host's file system.
    File(PathBuf),

    /// A URL in which to download the file from.
    Url(Cow<'a, str>),
}

impl LoadFrom<'_> {
    /// Return the archive extension if the source represents
    /// an archive, otherwise return [`None`].
    pub fn is_archive(&self) -> Option<String> {
        match self {
            LoadFrom::Blob { ext_archive, .. } => ext_archive.clone(),
            LoadFrom::File(_) => None,
            LoadFrom::Url(url) => {
                let file_name = extract_file_name_from_url(url);

                get_supported_archive_extensions()
                    .into_iter()
                    .find(|ext| file_name.ends_with(format!(".{ext}").as_str()))
                    .map(|ext| ext.to_owned())
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn blob(ext_archive: Option<&str>) -> LoadFrom<'static> {
        LoadFrom::Blob {
            data: Cow::Owned(vec![]),
            ext: "wasm".into(),
            ext_archive: ext_archive.map(|s| s.to_owned()),
            hash: Cow::Owned(String::new()),
        }
    }

    fn url(value: &str) -> LoadFrom<'_> {
        LoadFrom::Url(Cow::Borrowed(value))
    }

    // A cached plugin only expires when the plugin at its locator can change
    mod is_latest {
        use crate::PluginLoader;
        use crate::protocols::LoaderProtocol;
        use warpgate_api::{DataLocator, GitHubLocator, RegistryLocator, UrlLocator};

        fn create_loader() -> PluginLoader {
            PluginLoader::new("plugins", "temp")
        }

        #[test]
        fn registry_without_a_version_tag() {
            let loader = create_loader();
            let oci = loader.get_oci_loader().unwrap();
            let locator = |tag: Option<&str>| RegistryLocator {
                image: "plugin".into(),
                tag: tag.map(Into::into),
                ..Default::default()
            };

            assert!(oci.is_latest(&locator(None)));
            assert!(oci.is_latest(&locator(Some("latest"))));
            assert!(!oci.is_latest(&locator(Some("1.2.3"))));
        }

        #[test]
        fn github_without_a_version_tag() {
            let loader = create_loader();
            let github = loader.get_github_loader().unwrap();
            let locator = |tag: Option<&str>| GitHubLocator {
                repo_slug: "org/repo".into(),
                tag: tag.map(Into::into),
                ..Default::default()
            };

            assert!(github.is_latest(&locator(None)));
            assert!(github.is_latest(&locator(Some("latest"))));
            assert!(!github.is_latest(&locator(Some("v1.2.3"))));
        }

        #[test]
        fn url_with_latest() {
            let loader = create_loader();
            let http = loader.get_http_loader().unwrap();
            let locator = |url: &str| UrlLocator { url: url.into() };

            assert!(http.is_latest(&locator(
                "https://github.com/org/repo/releases/latest/download/plugin.wasm"
            )));
            assert!(!http.is_latest(&locator(
                "https://github.com/org/repo/releases/download/v1.2.3/plugin.wasm"
            )));
        }

        // A file on a git branch changes with the branch
        #[test]
        fn url_with_master_or_main_branch() {
            let loader = create_loader();
            let http = loader.get_http_loader().unwrap();
            let locator = |url: &str| UrlLocator { url: url.into() };

            assert!(http.is_latest(&locator(
                "https://raw.githubusercontent.com/org/repo/master/tools/plugin.toml"
            )));
            assert!(http.is_latest(&locator(
                "https://raw.githubusercontent.com/org/repo/refs/heads/main/plugin.toml"
            )));
            assert!(http.is_latest(&locator(
                "https://gitlab.com/org/repo/-/raw/main/plugin.toml"
            )));

            // Only whole path segments
            assert!(!http.is_latest(&locator("https://main.github.io/plugin.toml")));
            assert!(!http.is_latest(&locator(
                "https://raw.githubusercontent.com/org/domain/maintenance/plugin.toml"
            )));
            assert!(!http.is_latest(&locator(
                "https://raw.githubusercontent.com/org/repo/v1/plugin.toml?ref=main"
            )));

            // Only on a git host
            assert!(!http.is_latest(&locator("https://example.com/org/repo/main/plugin.toml")));
        }

        // The cache path is a hash of the data, so the data can't change
        #[test]
        fn data_never() {
            let loader = create_loader();
            let data = loader.get_data_loader().unwrap();

            assert!(!data.is_latest(&DataLocator::default()));
        }
    }

    mod is_archive {
        use super::*;

        // -- Blob variants ----------------------------------------------------

        // OCI tar layers populate `ext_archive`. The method should pass the
        // value through untouched so the loader knows the temp file needs the
        // archive extension before unpacking.
        #[test]
        fn blob_with_archive_ext_is_returned_verbatim() {
            assert_eq!(blob(Some("tar.gz")).is_archive(), Some("tar.gz".into()));
            assert_eq!(blob(Some("tar.zst")).is_archive(), Some("tar.zst".into()));
            assert_eq!(blob(Some("tar")).is_archive(), Some("tar".into()));
        }

        // Plain WASM blobs (no archive layer) must report no archive so the
        // loader skips the unpack step.
        #[test]
        fn blob_without_archive_ext_returns_none() {
            assert_eq!(blob(None).is_archive(), None);
        }

        // -- File variants ---------------------------------------------------

        // File locators bypass caching/unpacking entirely, so `is_archive` must
        // never claim a file is an archive (regardless of its extension on disk).
        #[test]
        fn file_always_returns_none() {
            assert_eq!(
                LoadFrom::File(PathBuf::from("/tmp/whatever.tar.gz")).is_archive(),
                None
            );
            assert_eq!(
                LoadFrom::File(PathBuf::from("/tmp/plugin.wasm")).is_archive(),
                None
            );
        }

        // -- Url variants ----------------------------------------------------

        // URL detection uses `PathBuf::extension`, which only sees the LAST
        // extension component. The matching list from `starbase_archive`
        // includes single extensions like `gz`/`zst`/`zip`, so compound names
        // still resolve through that single suffix.
        #[test]
        fn url_with_supported_archive_extension() {
            assert_eq!(
                url("https://example.com/path/foo.tar.gz").is_archive(),
                Some("tar.gz".into())
            );
            assert_eq!(
                url("https://example.com/path/foo.tar.zst").is_archive(),
                Some("tar.zst".into())
            );
            assert_eq!(
                url("https://example.com/path/foo.zip").is_archive(),
                Some("zip".into())
            );
            assert_eq!(
                url("https://example.com/path/foo.tar").is_archive(),
                Some("tar".into())
            );
        }

        // WASM is not an archive — extension must be rejected even though it's
        // a familiar plugin payload.
        #[test]
        fn url_with_wasm_extension_returns_none() {
            assert_eq!(url("https://example.com/foo.wasm").is_archive(), None);
        }

        // Unsupported extensions and URLs without any extension must all
        // resolve to `None` so the loader treats them as plain downloads.
        #[test]
        fn url_with_unsupported_or_missing_extension() {
            assert_eq!(url("https://example.com/foo.7z").is_archive(), None);
            assert_eq!(url("https://example.com/foo.txt").is_archive(), None);
            assert_eq!(url("https://example.com/foo").is_archive(), None);
            assert_eq!(url("https://example.com/").is_archive(), None);
        }
    }
}

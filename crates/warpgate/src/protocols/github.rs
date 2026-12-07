use super::{LoadFrom, LoaderProtocol};
use crate::clients::{HttpClient, WarpgateHttpClientError};
use crate::loader_error::WarpgateLoaderError;
use reqwest::StatusCode;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use starbase_archive::is_supported_archive_extension;
use std::borrow::Cow;
use std::env;
use std::path::PathBuf;
use std::sync::Arc;
use tracing::{debug, instrument, trace};
use warpgate_api::{GitHubLocator, Id};

/// A loader for downloading plugins from GitHub releases,
/// using [`GitHubLocator`].
#[derive(Clone)]
pub struct GitHubLoader {
    /// Instance of our HTTP client, used for downloading assets.
    pub client: Arc<HttpClient>,
}

const GITHUB_API_URL: &str = "https://api.github.com";

/// Number of tags requested per page, which is the maximum.
const TAGS_PER_PAGE: usize = 100;

/// Maximum number of pages of tags to search through (1,000 tags), as each page is a request,
/// and requests without a token are limited to 60 per hour.
const MAX_TAG_PAGES: usize = 10;

impl GitHubLoader {
    /// Send a request to the GitHub API, and parse the response.
    /// Returns `None` if not found (404).
    #[instrument(skip(self))]
    async fn request_api<T: DeserializeOwned>(
        &self,
        url: &str,
        query: &[(&str, &str)],
    ) -> Result<Option<T>, WarpgateLoaderError> {
        let mut request = self.client.get(url).query(query);

        if let Ok(auth_token) = env::var("WARPGATE_GITHUB_TOKEN")
            .or_else(|_| env::var("GITHUB_TOKEN"))
            .or_else(|_| env::var("GH_TOKEN"))
        {
            request = request.bearer_auth(auth_token);
        }

        let response = request
            .send()
            .await
            .map_err(|error| HttpClient::map_error(url.to_owned(), error))?;
        let status = response.status();

        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }

        // A primary rate limit has no requests remaining, while
        // a secondary rate limit asks to retry after some time
        if status == StatusCode::TOO_MANY_REQUESTS
            || (status == StatusCode::FORBIDDEN
                && (response
                    .headers()
                    .get("x-ratelimit-remaining")
                    .is_some_and(|remaining| remaining == "0")
                    || response.headers().contains_key("retry-after")))
        {
            return Err(WarpgateLoaderError::GitHubRateLimited {
                url: url.to_owned(),
            });
        }

        let map_error = |error| WarpgateHttpClientError::Http {
            error: Box::new(error),
            url: url.to_owned(),
        };

        let data: T = response
            .error_for_status()
            .map_err(map_error)?
            .json()
            .await
            .map_err(map_error)?;

        Ok(Some(data))
    }

    /// Find the first tag of the project (in the order the API returns them),
    /// searching through pages of tags.
    async fn find_project_tag(
        &self,
        api_url: &str,
        locator: &GitHubLocator,
        project_name: &str,
    ) -> Result<Option<String>, WarpgateLoaderError> {
        let tags_url = format!("{api_url}/repos/{}/tags", locator.repo_slug);
        let per_page = TAGS_PER_PAGE.to_string();

        trace!(
            tag_prefix = project_name,
            tags_url = &tags_url,
            "Attempting to find a matching Git tag",
        );

        for page in 1..=MAX_TAG_PAGES {
            let page = page.to_string();

            let Some(tags) = self
                .request_api::<Vec<GitHubApiTag>>(
                    &tags_url,
                    &[("per_page", &per_page), ("page", &page)],
                )
                .await?
            else {
                return Ok(None);
            };

            if let Some(tag) = tags
                .iter()
                .find(|tag| is_project_tag(&tag.name, project_name))
            {
                return Ok(Some(tag.name.clone()));
            }

            // The last page
            if tags.len() < TAGS_PER_PAGE {
                return Ok(None);
            }
        }

        debug!(
            tag_prefix = project_name,
            "No matching Git tag found in the first {} tags",
            TAGS_PER_PAGE * MAX_TAG_PAGES,
        );

        Ok(None)
    }

    async fn load_from_api<'a>(
        &self,
        api_url: &str,
        id: &'a Id,
        locator: &'a GitHubLocator,
    ) -> Result<LoadFrom<'a>, WarpgateLoaderError> {
        let found_tag = if let Some(tag) = &locator.tag {
            Some(tag.to_owned())
        } else if let Some(project_name) = &locator.project_name {
            self.find_project_tag(api_url, locator, project_name)
                .await?
        } else {
            Some("latest".into())
        };

        let Some(release_tag) = found_tag else {
            return Err(WarpgateLoaderError::MissingGitHubTag {
                id: id.to_owned(),
                repo_slug: locator.repo_slug.to_owned(),
            });
        };

        // Then find a release with assets
        let release_url = if release_tag == "latest" {
            format!("{api_url}/repos/{}/releases/latest", locator.repo_slug)
        } else {
            format!(
                "{api_url}/repos/{}/releases/tags/{release_tag}",
                locator.repo_slug,
            )
        };

        trace!(
            id = id.as_str(),
            release_url = &release_url,
            release_tag = &release_tag,
            "Attempting to download plugin from GitHub release",
        );

        let Some(release) = self
            .request_api::<GitHubApiRelease>(&release_url, &[])
            .await?
        else {
            return Err(WarpgateLoaderError::MissingGitHubRelease {
                id: id.to_owned(),
                repo_slug: locator.repo_slug.to_owned(),
                tag: release_tag,
            });
        };

        let Some(asset) = find_release_asset(&release.assets, locator.project_name.as_deref())
        else {
            return Err(WarpgateLoaderError::MissingGitHubAsset {
                id: id.to_owned(),
                repo_slug: locator.repo_slug.to_owned(),
                tag: release_tag,
            });
        };

        trace!(
            id = id.as_str(),
            asset = &asset.name,
            "Found asset in GitHub release"
        );

        Ok(LoadFrom::Url(Cow::Owned(
            asset.browser_download_url.clone(),
        )))
    }
}

/// Return true if the tag is a version of the project, like `project-v1.2.3` or
/// `project@1.2.3`, and not of another project with the same prefix, like `project-other-v1.2.3`.
fn is_project_tag(tag: &str, project_name: &str) -> bool {
    tag.strip_prefix(project_name)
        .and_then(|rest| rest.strip_prefix('@').or_else(|| rest.strip_prefix('-')))
        .map(|version| version.strip_prefix('v').unwrap_or(version))
        .is_some_and(|version| version.starts_with(|ch: char| ch.is_ascii_digit()))
}

/// Find the plugin asset of a release: a WASM file, otherwise an archive of the project.
/// When a project name is provided, the project's own assets are preferred.
fn find_release_asset<'r>(
    assets: &'r [GitHubApiAsset],
    project_name: Option<&str>,
) -> Option<&'r GitHubApiAsset> {
    let is_wasm = |asset: &&GitHubApiAsset| {
        asset.content_type == "application/wasm" || asset.name.ends_with(".wasm")
    };

    if let Some(project_name) = project_name {
        let wasm_name = format!("{project_name}.wasm");

        if let Some(asset) = assets.iter().find(|asset| asset.name == wasm_name) {
            return Some(asset);
        }
    }

    if let Some(asset) = assets.iter().find(is_wasm) {
        return Some(asset);
    }

    let project_name = project_name?;
    let is_archive =
        |asset: &&GitHubApiAsset| is_supported_archive_extension(&PathBuf::from(&asset.name));

    assets
        .iter()
        .find(|asset| {
            asset.name == project_name
                || (is_archive(asset)
                    && asset
                        .name
                        .strip_prefix(project_name)
                        .is_some_and(|ext| ext.starts_with('.')))
        })
        .or_else(|| {
            assets
                .iter()
                .find(|asset| asset.name.starts_with(project_name) && is_archive(asset))
        })
}

impl LoaderProtocol<GitHubLocator> for GitHubLoader {
    fn is_latest(&self, locator: &GitHubLocator) -> bool {
        locator.tag.as_ref().is_none_or(|tag| tag == "latest")
    }

    async fn load<'a>(
        &self,
        id: &'a Id,
        locator: &'a GitHubLocator,
    ) -> Result<LoadFrom<'a>, WarpgateLoaderError> {
        self.load_from_api(GITHUB_API_URL, id, locator).await
    }
}

/// An asset of a GitHub release, from the GitHub API.
#[derive(Deserialize)]
pub struct GitHubApiAsset {
    /// URL in which to download the asset from.
    pub browser_download_url: String,

    /// Media/content type of the asset.
    pub content_type: String,

    /// File name of the asset.
    pub name: String,
}

/// A Git tag, from the GitHub API.
#[derive(Debug, Deserialize)]
pub struct GitHubApiTag {
    /// Name of the tag.
    pub name: String,
}

/// A GitHub release, from the GitHub API.
#[derive(Default, Deserialize)]
#[serde(default)]
pub struct GitHubApiRelease {
    /// Assets available for download.
    pub assets: Vec<GitHubApiAsset>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clients::{HttpOptions, create_http_client_with_options};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Mutex;
    use std::thread;

    type Handler = fn(&str) -> (&'static str, &'static str, String);

    // A GitHub API that responds with the handler's (status, headers, body) for
    // each path (with its query), and records the paths that were requested
    fn spawn_api(handler: Handler) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let paths = Arc::new(Mutex::new(vec![]));
        let paths_clone = Arc::clone(&paths);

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

                let head = String::from_utf8_lossy(&head);
                let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
                let (status, headers, body) = handler(&path);

                paths_clone.lock().unwrap().push(path);

                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 {status}\r\n{headers}content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            }
        });

        (url, paths)
    }

    fn tags(names: impl IntoIterator<Item = String>) -> String {
        let names = names
            .into_iter()
            .map(|name| format!(r#"{{"name":"{name}"}}"#))
            .collect::<Vec<_>>();

        format!("[{}]", names.join(","))
    }

    fn release(assets: &[&str]) -> String {
        let assets = assets
            .iter()
            .map(|name| {
                format!(
                    r#"{{"name":"{name}","content_type":"application/octet-stream","browser_download_url":"https://example.com/{name}"}}"#
                )
            })
            .collect::<Vec<_>>();

        format!(r#"{{"assets":[{}]}}"#, assets.join(","))
    }

    fn other_tags() -> String {
        tags((0..TAGS_PER_PAGE).map(|i| format!("other-v{i}.0.0")))
    }

    fn create_locator(project_name: Option<&str>, tag: Option<&str>) -> GitHubLocator {
        GitHubLocator {
            repo_slug: "org/repo".into(),
            project_name: project_name.map(|name| name.into()),
            tag: tag.map(|tag| tag.into()),
        }
    }

    async fn load(api_url: &str, locator: GitHubLocator) -> Result<String, WarpgateLoaderError> {
        // Without retries, as rate limits (429) are retried with a delay
        let client = create_http_client_with_options(&HttpOptions {
            retry_count: Some(0),
            ..Default::default()
        })
        .unwrap();

        let loader = GitHubLoader {
            client: Arc::new(client),
        };

        match loader
            .load_from_api(api_url, &Id::raw("test"), &locator)
            .await?
        {
            LoadFrom::Url(url) => Ok(url.into_owned()),
            _ => panic!("not a URL"),
        }
    }

    #[test]
    fn matches_project_tags() {
        for tag in ["foo-v1.0.0", "foo-1.0.0", "foo@1.0.0", "foo@v1.0.0"] {
            assert!(is_project_tag(tag, "foo"), "{tag}");
        }

        for tag in [
            "foo-bar-v1.0.0",
            "foo_v1.0.0",
            "foov1.0.0",
            "foo-latest",
            "bar-v1.0.0",
        ] {
            assert!(!is_project_tag(tag, "foo"), "{tag}");
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_with_the_status_when_a_request_fails() {
        let (url, _) = spawn_api(|_| {
            (
                "401 Unauthorized",
                "",
                r#"{"message":"Bad credentials"}"#.into(),
            )
        });

        let error = load(&url, create_locator(None, None)).await.unwrap_err();

        assert!(
            matches!(&error, WarpgateLoaderError::HttpClient(_))
                && format!("{error:?}").contains("401"),
            "{error:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_rate_limited() {
        let (url, _) = spawn_api(|_| {
            (
                "403 Forbidden",
                "x-ratelimit-remaining: 0\r\n",
                r#"{"message":"API rate limit exceeded"}"#.into(),
            )
        });

        let error = load(&url, create_locator(None, None)).await.unwrap_err();

        assert!(
            matches!(error, WarpgateLoaderError::GitHubRateLimited { .. }),
            "{error:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_rate_limited_by_too_many_requests() {
        let (url, _) = spawn_api(|_| ("429 Too Many Requests", "retry-after: 60\r\n", "{}".into()));

        let error = load(&url, create_locator(Some("foo"), None))
            .await
            .unwrap_err();

        assert!(
            matches!(error, WarpgateLoaderError::GitHubRateLimited { .. }),
            "{error:?}"
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_the_release_doesnt_exist() {
        let (url, paths) =
            spawn_api(|_| ("404 Not Found", "", r#"{"message":"Not Found"}"#.into()));

        let error = load(&url, create_locator(None, Some("v1.0.0")))
            .await
            .unwrap_err();

        assert!(
            matches!(&error, WarpgateLoaderError::MissingGitHubRelease { tag, .. } if tag == "v1.0.0"),
            "{error:?}"
        );
        assert_eq!(
            *paths.lock().unwrap(),
            ["/repos/org/repo/releases/tags/v1.0.0"]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn finds_a_project_tag_on_a_later_page() {
        let (url, paths) = spawn_api(|path| match path {
            "/repos/org/repo/tags?per_page=100&page=1" => ("200 OK", "", other_tags()),
            "/repos/org/repo/tags?per_page=100&page=2" => (
                "200 OK",
                "",
                tags(["foo-bar-v2.0.0".into(), "foo-v1.0.0".into()]),
            ),
            "/repos/org/repo/releases/tags/foo-v1.0.0" => {
                ("200 OK", "", release(&["bar.wasm", "foo.wasm"]))
            }
            _ => ("404 Not Found", "", "{}".into()),
        });

        let asset = load(&url, create_locator(Some("foo"), None)).await.unwrap();

        assert_eq!(asset, "https://example.com/foo.wasm");
        assert_eq!(
            *paths.lock().unwrap(),
            [
                "/repos/org/repo/tags?per_page=100&page=1",
                "/repos/org/repo/tags?per_page=100&page=2",
                "/repos/org/repo/releases/tags/foo-v1.0.0",
            ]
        );
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn errors_when_no_project_tag_matches_on_the_last_page() {
        let (url, paths) = spawn_api(|_| ("200 OK", "", tags(["foo-bar-v1.0.0".into()])));

        let error = load(&url, create_locator(Some("foo"), None))
            .await
            .unwrap_err();

        assert!(
            matches!(error, WarpgateLoaderError::MissingGitHubTag { .. }),
            "{error:?}"
        );
        assert_eq!(paths.lock().unwrap().len(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn stops_searching_tags_after_the_max_pages() {
        let (url, paths) = spawn_api(|_| ("200 OK", "", other_tags()));

        let error = load(&url, create_locator(Some("foo"), None))
            .await
            .unwrap_err();

        assert!(
            matches!(error, WarpgateLoaderError::MissingGitHubTag { .. }),
            "{error:?}"
        );
        assert_eq!(paths.lock().unwrap().len(), MAX_TAG_PAGES);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn prefers_the_project_wasm_with_an_explicit_tag() {
        let (url, _) = spawn_api(|_| ("200 OK", "", release(&["bar.wasm", "foo.wasm"])));

        let asset = load(&url, create_locator(Some("foo"), Some("v1.0.0")))
            .await
            .unwrap();

        assert_eq!(asset, "https://example.com/foo.wasm");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn uses_the_first_wasm_without_a_project() {
        let (url, _) = spawn_api(|_| ("200 OK", "", release(&["bar.wasm", "foo.wasm"])));

        let asset = load(&url, create_locator(None, None)).await.unwrap();

        assert_eq!(asset, "https://example.com/bar.wasm");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn prefers_the_project_archive() {
        let (url, _) = spawn_api(|_| {
            (
                "200 OK",
                "",
                release(&["foo-bar.tar.gz", "foo.tar.gz", "checksums.txt"]),
            )
        });

        let asset = load(&url, create_locator(Some("foo"), Some("v1.0.0")))
            .await
            .unwrap();

        assert_eq!(asset, "https://example.com/foo.tar.gz");
    }
}

use super::{LoadFrom, LoaderProtocol};
use crate::loader_error::WarpgateLoaderError;
use std::borrow::Cow;
use tracing::trace;
use warpgate_api::{Id, UrlLocator};

/// A loader for downloading plugins from secure URLs,
/// using [`UrlLocator`].
#[derive(Clone)]
pub struct HttpLoader {}

impl LoaderProtocol<UrlLocator> for HttpLoader {
    // Also a file on a git branch, like a `master` or `main` path segment in
    // `https://raw.githubusercontent.com/org/repo/master/plugin.toml`
    fn is_latest(&self, locator: &UrlLocator) -> bool {
        locator.url.contains("latest")
            || url::Url::parse(&locator.url).is_ok_and(|url| {
                url.host_str().is_some_and(|host| host.contains("git"))
                    && url.path_segments().is_some_and(|mut segments| {
                        segments.any(|segment| segment == "master" || segment == "main")
                    })
            })
    }

    async fn load<'a>(
        &self,
        id: &'a Id,
        locator: &'a UrlLocator,
    ) -> Result<LoadFrom<'a>, WarpgateLoaderError> {
        let url = &locator.url;

        trace!(id = id.as_str(), from = url, "Downloading plugin from URL");

        Ok(LoadFrom::Url(Cow::Borrowed(url)))
    }
}

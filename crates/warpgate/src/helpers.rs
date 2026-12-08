use crate::loader_error::WarpgateLoaderError;
use starbase_archive::{
    Archiver, get_supported_archive_extensions, is_supported_archive_extension,
};
use starbase_utils::fs::FsError;
use starbase_utils::net::{self, DownloadOptions, NetError};
use starbase_utils::{fs, glob};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use tracing::instrument;
use warpgate_api::{PluginLocator, UrlLocator};

/// Attempt to extract a file name from the provided URL,
/// which can be used for caching or temporary file creation.
pub fn extract_file_name_from_url(base: &str) -> String {
    match url::Url::parse(base) {
        Ok(url) => url
            .path_segments()
            .and_then(|mut segments| segments.next_back())
            .unwrap_or("unknown")
            .into(),
        Err(_) => if let Some(i) = base.rfind('/') {
            &base[i + 1..]
        } else {
            "unknown"
        }
        .into(),
    }
}

/// Return true if the URL downloads over an insecure connection (`http://`),
/// excluding loopback hosts (like `localhost`), as the connection never
/// leaves the machine.
pub fn is_insecure_url(url: &str) -> bool {
    let Ok(url) = url::Url::parse(url) else {
        return false;
    };

    if url.scheme() != "http" {
        return false;
    }

    match url.host() {
        Some(url::Host::Domain(domain)) => {
            let domain = domain.trim_end_matches('.');

            !(domain == "localhost" || domain.ends_with(".localhost"))
        }
        Some(url::Host::Ipv4(ip)) => !ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => !ip.is_loopback(),
        None => true,
    }
}

/// Download a file from the provided URL, with the provided HTTP(S)
/// client, and save it to a destination location.
#[instrument(skip(options))]
pub async fn download_from_url_to_file(
    source_url: &str,
    dest_file: &Path,
    options: DownloadOptions,
) -> Result<(), WarpgateLoaderError> {
    if let Err(error) = net::download_from_url_with_options(source_url, dest_file, options).await {
        return Err(match error {
            NetError::UrlNotFound { url } => WarpgateLoaderError::NotFound { url },
            e => WarpgateLoaderError::FailedDownload {
                url: source_url.into(),
                error: Box::new(e),
            },
        });
    };

    Ok(())
}

fn find_file_with_extension(paths: &[PathBuf], ext: &str) -> Option<PathBuf> {
    // Find a release file first, as some archives include the target folder
    if ext == "wasm"
        && let Some(release) = paths.iter().find(|path| {
            path.extension().is_some_and(|e| e == "wasm")
                && path.iter().any(|comp| comp == "release")
        })
    {
        return Some(release.to_path_buf());
    }

    // Otherwise, find the first file available
    paths
        .iter()
        .find(|path| path.extension().is_some_and(|e| e == ext))
        .cloned()
}

/// The bytes that every WASM binary starts with.
pub const WASM_MAGIC: &[u8; 4] = b"\0asm";

/// Return true if the file starts with the WASM magic bytes, like every
/// WASM binary. A download that was replaced, like by a proxy or firewall
/// page, doesn't.
pub fn is_wasm_file(path: &Path) -> bool {
    let mut magic = [0u8; 4];

    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut magic))
        .is_ok_and(|_| &magic == WASM_MAGIC)
}

/// Copy the file over the destination, by copying it next to the destination
/// and then moving it over, so that a destination that's replaced is never
/// partially written. The modified time is set to now, as it determines when
/// a cached plugin expires, and unpacking (and copying on macOS and Windows)
/// keeps the time from the archive, which may be years ago.
fn copy_file_over(file: &Path, dest_file: &Path) -> Result<(), WarpgateLoaderError> {
    let mut part_file = dest_file.to_path_buf();

    part_file.as_mut_os_string().push(".part");

    let result = fs::copy_file(file, &part_file)
        .and_then(|_| {
            std::fs::File::options()
                .write(true)
                .open(&part_file)
                .and_then(|handle| handle.set_modified(SystemTime::now()))
                .map_err(|error| FsError::Write {
                    path: part_file.clone(),
                    error: Box::new(error),
                })
        })
        .and_then(|_| fs::rename(&part_file, dest_file));

    if result.is_err() && part_file.exists() {
        let _ = fs::remove_file(&part_file);
    }

    Ok(result?)
}

/// If the temporary file is an archive, unpack it into the destination,
/// otherwise move the file into the destination. An existing destination
/// is replaced. A `.wasm` destination must be a WASM binary.
#[instrument]
pub fn move_or_unpack_file(
    temp_file: &Path,
    dest_file: &mut PathBuf,
    extensions: &[String],
) -> Result<(), WarpgateLoaderError> {
    // The temporary file is an archive that may contain a plugin/wasm file,
    // so we need to unpack it and find the plugin file inside!
    if is_supported_archive_extension(temp_file) {
        let mut out_dir = temp_file.to_path_buf();

        // Unpack the archive into a temporary directory, using the same name as
        // the file without its archive extension, so we can easily reference it
        // if needed. Not the name up to the first dot, which may be within the ID
        out_dir.set_file_name(
            temp_file
                .file_name()
                .and_then(|name| name.to_str())
                .and_then(|name| {
                    get_supported_archive_extensions()
                        .into_iter()
                        .find_map(|ext| name.strip_suffix(&format!(".{ext}")).map(String::from))
                })
                .unwrap_or_else(|| "out".into()),
        );

        Archiver::new(&out_dir, temp_file).unpack_from_ext()?;

        let ext_glob = format!("**/*.{{{}}}", extensions.join(","));
        let files = glob::walk_files(&out_dir, [&ext_glob])?;

        if files.is_empty() {
            return Err(WarpgateLoaderError::NoWasmFound {
                path: temp_file.to_path_buf(),
            });
        } else {
            for ext in extensions {
                if let Some(file) = find_file_with_extension(&files, ext) {
                    if ext == "wasm" && !is_wasm_file(&file) {
                        fs::remove_dir_all(out_dir)?;

                        return Err(WarpgateLoaderError::NotWasmFile {
                            path: temp_file.to_path_buf(),
                        });
                    }

                    // At this point, we know what type of file to use,
                    // so update the destination extension to match the file we found,
                    // otherwise "wasm" will be used for non-wasm files!
                    dest_file.set_extension(ext);

                    if let Err(error) = copy_file_over(&file, dest_file) {
                        fs::remove_dir_all(out_dir)?;

                        return Err(error);
                    }

                    break;
                }
            }
        }

        fs::remove_dir_all(out_dir)?;

        return Ok(());
    }

    // Non-archive supported extensions, typically the plugin file itself.
    // We extract the extension from the destination file, as that path is
    // the source of truth for the plugin file type, while the temporary
    // file is extensionless (when not an archive).
    match dest_file.extension().and_then(|ext| ext.to_str()) {
        Some(ext) => {
            if extensions.iter().any(|e| e == ext) {
                // Plugins can be downloaded in parallel, which means
                // that this temp file can also be moved by another process.
                // Because of this, proto constantly runs into "Failed to rename"
                // errors when hitting this block, so let's avoid the failure
                // if the condition is met and assume all is good! An existing
                // destination (like an expired cached plugin) is replaced
                if temp_file.exists() {
                    if ext == "wasm" && !is_wasm_file(temp_file) {
                        return Err(WarpgateLoaderError::NotWasmFile {
                            path: temp_file.to_path_buf(),
                        });
                    }

                    fs::rename(temp_file, dest_file)?;
                }
            } else {
                return Err(WarpgateLoaderError::UnsupportedDownloadExtension {
                    ext: ext.to_owned(),
                    path: temp_file.to_path_buf(),
                });
            }
        }

        None => {
            return Err(WarpgateLoaderError::UnknownDownloadType {
                path: temp_file.to_path_buf(),
            });
        }
    };

    Ok(())
}

/// Find a locator for a locally built debug WASM plugin with the provided name.
#[doc(hidden)]
#[cfg(any(debug_assertions, test))]
pub fn find_debug_locator(name: &str) -> Option<PluginLocator> {
    use crate::test_utils::find_wasm_file_with_name;
    use warpgate_api::FileLocator;

    find_wasm_file_with_name(name).map(|wasm_path| {
        PluginLocator::File(Box::new(FileLocator {
            file: format!("file://{}", wasm_path.display()),
            path: Some(wasm_path),
        }))
    })
}

/// Find a locator for a locally built debug WASM plugin with the provided name.
#[doc(hidden)]
#[cfg(not(any(debug_assertions, test)))]
pub fn find_debug_locator(_name: &str) -> Option<PluginLocator> {
    None
}

/// Find a locator for a locally built debug WASM plugin with the provided name,
/// and fall back to a `moonrepo/plugins` GitHub release URL when not found.
#[doc(hidden)]
pub fn find_debug_locator_with_url_fallback(name: &str, version: &str) -> PluginLocator {
    find_debug_locator(name).unwrap_or_else(|| {
        PluginLocator::Url(Box::new(UrlLocator {
            url: format!(
                "https://github.com/moonrepo/plugins/releases/download/{name}-v{version}/{name}.wasm"
            ),
        }))
    })
}

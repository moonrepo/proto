use starbase_archive::Archiver;
use starbase_archive::codecs::Gz;
use starbase_archive::tar::TarPacker;
use starbase_sandbox::{Sandbox, create_empty_sandbox, locate_fixture};
use starbase_utils::{
    fs,
    hash::{self, base64::native::prelude::*},
};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};
use warpgate::{
    DataLocator, FileLocator, GitHubLocator, HttpOptions, Id, PluginLoader, PluginLocator,
    RegistryConfig, RegistryLocator, UrlLocator, WarpgateLoaderError,
};

// A pinned, stable .wasm release to use across URL-based tests.
const SYSTEM_TOOLCHAIN_URL: &str = "https://github.com/moonrepo/plugins/releases/download/system_toolchain-v1.0.0/system_toolchain.wasm";

fn create_loader() -> (Sandbox, PluginLoader) {
    let sandbox = create_empty_sandbox();
    let loader = PluginLoader::new(sandbox.path().join("plugins"), sandbox.path().join("temp"));

    (sandbox, loader)
}

fn create_loader_with_registries(registries: Vec<RegistryConfig>) -> (Sandbox, PluginLoader) {
    let (sandbox, mut loader) = create_loader();
    loader.add_registries(registries);

    (sandbox, loader)
}

// Serve a static response from a local HTTP server, and return its address.
fn spawn_http_server(body: impl Into<Vec<u8>>) -> std::net::SocketAddr {
    use std::io::{Read, Write};

    let body = body.into();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else {
                break;
            };

            let mut request = [0; 1024];
            let _ = stream.read(&mut request);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len(),
            );
            let _ = stream.write_all(&body);
        }
    });

    addr
}

// Return a URL on a local port that nothing listens on, so that downloads fail.
fn closed_port_url(path: &str) -> String {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();

    format!("http://127.0.0.1:{port}/{path}")
}

fn set_modified_time(path: &std::path::Path, time: SystemTime) {
    std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

// Write a cached plugin file that has expired (is older than the default cache duration).
fn write_expired_cache_file(path: &std::path::Path, contents: &[u8]) -> SystemTime {
    let expired_time = SystemTime::now() - Duration::from_secs(60 * 60 * 24 * 181);

    fs::write_file(path, contents).unwrap();
    set_modified_time(path, expired_time);

    expired_time
}

// Returns the expected cache path for a URL download with id="test".
fn url_cache_path(loader: &PluginLoader, url: &str) -> PathBuf {
    loader.create_cache_path(
        &Id::raw("test"),
        &hash::sha256::from_bytes(url),
        "wasm",
        false,
    )
}

// Returns the expected cache path for a URL download with id="test", for a URL
// with a latest strategy (like the latest release), whose cached file expires.
fn latest_url_cache_path(loader: &PluginLoader, url: &str) -> PathBuf {
    loader.create_cache_path(
        &Id::raw("test"),
        &hash::sha256::from_bytes(url),
        "wasm",
        true,
    )
}

mod loader {
    use super::*;

    // -------------------------------------------------------------------------
    // Data / blob locator
    // -------------------------------------------------------------------------

    mod data {
        use super::*;

        fn make_locator(wasm: &[u8]) -> PluginLocator {
            PluginLocator::Data(Box::new(DataLocator {
                data: format!("data://{}", BASE64_STANDARD.encode(wasm)),
                bytes: None,
            }))
        }

        #[tokio::test]
        async fn decodes_bytes() {
            let (sandbox, loader) = create_loader();
            let fixture = locate_fixture("loader");
            let wasm = fs::read_file_bytes(fixture.join("test.wasm")).unwrap();

            let path = loader
                .load_plugin(Id::raw("test"), make_locator(&wasm))
                .await
                .unwrap();

            assert_eq!(
                path,
                sandbox.path().join(
                    "plugins/test-0fc0a40265e3f8c32ad0ffeb4d7b6e75f7d25c1136074d7b3a841eb46208e69e.wasm"
                )
            );
        }

        // Second call with identical blob data must return the same path from
        // cache without re-writing the file (modification time stays the same).
        #[tokio::test]
        async fn uses_cache_on_second_call() {
            let (_sandbox, loader) = create_loader();
            let fixture = locate_fixture("loader");
            let wasm = fs::read_file_bytes(fixture.join("test.wasm")).unwrap();

            let path1 = loader
                .load_plugin(Id::raw("test"), make_locator(&wasm))
                .await
                .unwrap();

            assert!(path1.exists());

            let mtime1 = path1.metadata().unwrap().modified().unwrap();

            let path2 = loader
                .load_plugin(Id::raw("test"), make_locator(&wasm))
                .await
                .unwrap();

            assert_eq!(path1, path2);

            let mtime2 = path2.metadata().unwrap().modified().unwrap();

            assert_eq!(mtime1, mtime2);
        }

        // The cache path is a hash of the data, which can't change,
        // so the cached file never expires, like a plugin with a version
        #[tokio::test]
        async fn doesnt_expire_cache_file() {
            let (_sandbox, loader) = create_loader();
            let bytes = b"\0asm plugin-payload".to_vec();
            let hash = hash::sha256::from_bytes(&bytes);
            let cache_path = loader.create_cache_path(&Id::raw("test"), &hash, "wasm", false);

            // Different contents, to tell whether the file was saved again
            fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
            let expired_time = write_expired_cache_file(&cache_path, b"\0asm cached-payload");

            let loaded = loader
                .load_plugin_with_metadata(
                    Id::raw("test"),
                    PluginLocator::Data(Box::new(DataLocator {
                        data: String::new(),
                        bytes: Some(bytes),
                    })),
                )
                .await
                .unwrap();

            assert_eq!(loaded.path, cache_path);
            assert!(loaded.cached);
            assert_eq!(
                fs::read_file_bytes(&cache_path).unwrap(),
                b"\0asm cached-payload"
            );
            assert_eq!(
                cache_path.metadata().unwrap().modified().unwrap(),
                expired_time
            );
        }

        #[tokio::test]
        async fn errors_when_the_data_is_not_wasm() {
            let (sandbox, loader) = create_loader();
            let bytes = b"<html>Blocked</html>".to_vec();
            let hash = hash::sha256::from_bytes(&bytes);

            let error = loader
                .load_plugin(
                    Id::raw("test"),
                    PluginLocator::Data(Box::new(DataLocator {
                        data: String::new(),
                        bytes: Some(bytes),
                    })),
                )
                .await
                .unwrap_err();

            assert!(
                matches!(error, WarpgateLoaderError::NotWasmPlugin { .. }),
                "{error:?}"
            );
            assert!(
                !loader
                    .create_cache_path(&Id::raw("test"), &hash, "wasm", false)
                    .exists()
            );
            // The download and its lock are removed
            assert!(
                fs::read_dir(sandbox.path().join("temp"))
                    .map(|entries| entries.is_empty())
                    .unwrap_or(true)
            );
        }

        #[tokio::test]
        async fn replaces_a_cached_file_that_is_not_wasm() {
            let (_sandbox, loader) = create_loader();
            let fixture = locate_fixture("loader");
            let wasm = fs::read_file_bytes(fixture.join("test.wasm")).unwrap();
            let locator = make_locator(&wasm);

            // Cache a page in place of the plugin, like an older version did
            let PluginLocator::Data(data) = &locator else {
                unreachable!();
            };
            let cache_path = loader.create_cache_path(
                &Id::raw("test"),
                &hash::sha256::from_bytes(data.data.as_bytes()),
                "wasm",
                false,
            );

            fs::write_file(&cache_path, b"<html>Blocked</html>").unwrap();

            let loaded = loader
                .load_plugin_with_metadata(Id::raw("test"), &locator)
                .await
                .unwrap();

            assert_eq!(loaded.path, cache_path);
            assert!(!loaded.cached);
            assert_eq!(fs::read_file_bytes(&cache_path).unwrap(), wasm);
        }

        fn set_cache_file_times(
            path: &std::path::Path,
            modified: SystemTime,
            accessed: SystemTime,
        ) {
            std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .unwrap()
                .set_times(
                    std::fs::FileTimes::new()
                        .set_modified(modified)
                        .set_accessed(accessed),
                )
                .unwrap();
        }

        // Reading the file doesn't reliably update its access time (APFS only does
        // when it's older than the modified time), which `clean` relies on, while
        // the modified time determines when the cache expires.
        #[tokio::test]
        async fn marks_cache_file_as_used_on_a_cache_hit() {
            let (_sandbox, loader) = create_loader();
            let fixture = locate_fixture("loader");
            let wasm = fs::read_file_bytes(fixture.join("test.wasm")).unwrap();

            let path = loader
                .load_plugin(Id::raw("test"), make_locator(&wasm))
                .await
                .unwrap();

            let modified = SystemTime::now() - Duration::from_secs(60 * 60 * 24 * 40);
            let accessed = SystemTime::now() - Duration::from_secs(60 * 60 * 24 * 35);

            set_cache_file_times(&path, modified, accessed);

            let result = loader
                .load_plugin_with_metadata(Id::raw("test"), make_locator(&wasm))
                .await
                .unwrap();

            assert!(result.cached);

            let metadata = path.metadata().unwrap();

            assert!(
                metadata.accessed().unwrap() > SystemTime::now() - Duration::from_secs(60 * 60),
            );
            assert_eq!(metadata.modified().unwrap(), modified);
        }

        #[tokio::test]
        async fn doesnt_mark_cache_file_used_within_the_last_day() {
            let (_sandbox, loader) = create_loader();
            let fixture = locate_fixture("loader");
            let wasm = fs::read_file_bytes(fixture.join("test.wasm")).unwrap();

            let path = loader
                .load_plugin(Id::raw("test"), make_locator(&wasm))
                .await
                .unwrap();

            let modified = SystemTime::now() - Duration::from_secs(60 * 60 * 24 * 40);
            let accessed = SystemTime::now() - Duration::from_secs(60 * 60 * 12);

            set_cache_file_times(&path, modified, accessed);

            let before = path.metadata().unwrap();

            // Let the clock move on, so that setting the times would change them
            tokio::time::sleep(Duration::from_millis(20)).await;

            loader
                .load_plugin(Id::raw("test"), make_locator(&wasm))
                .await
                .unwrap();

            let after = path.metadata().unwrap();

            // Reading the file (to check it's WASM) updates its access time on Linux,
            // as `relatime` does when it's older than the status change time (which
            // setting the times above changed), so there check that the status change
            // time, which setting the times changes but reading doesn't, is the same.
            // On macOS, setting only the access time doesn't change the status
            // change time, but reading doesn't change the access time either.
            #[cfg(target_os = "linux")]
            {
                use std::os::unix::fs::MetadataExt;

                assert_eq!(
                    (after.ctime(), after.ctime_nsec()),
                    (before.ctime(), before.ctime_nsec())
                );
            }

            #[cfg(not(target_os = "linux"))]
            assert_eq!(after.accessed().unwrap(), before.accessed().unwrap());

            assert_eq!(after.modified().unwrap(), modified);
        }

        // Concurrent calls with the same blob data must all resolve to the same
        // path without errors, and the in-process lock must prevent duplicate writes.
        #[tokio::test]
        async fn concurrent_calls_return_same_path() {
            let (_sandbox, loader) = create_loader();
            let fixture = locate_fixture("loader");
            let wasm = fs::read_file_bytes(fixture.join("test.wasm")).unwrap();

            let (r1, r2, r3) = tokio::join!(
                loader.load_plugin(Id::raw("test"), make_locator(&wasm)),
                loader.load_plugin(Id::raw("test"), make_locator(&wasm)),
                loader.load_plugin(Id::raw("test"), make_locator(&wasm)),
            );

            let path1 = r1.unwrap();
            let path2 = r2.unwrap();
            let path3 = r3.unwrap();

            assert!(path1.exists());
            assert_eq!(path1, path2);
            assert_eq!(path1, path3);
        }

        // The cache file extension was previously hardcoded to `.wasm` on
        // lookup, which silently re-fetched any plugin persisted under a
        // different extension (OCI TOML/YAML/JSON layers, primarily). Once
        // a non-WASM extension is registered via `add_extensions`, a
        // pre-existing `.toml` cache file with a matching hash must be
        // adopted as-is, without writing a fresh `.wasm` alongside.
        #[tokio::test]
        async fn cache_probe_finds_non_wasm_extension() {
            let (_sandbox, mut loader) = create_loader();
            loader.add_extensions(vec!["toml".into()]);

            let bytes = b"\0asm fake-plugin-payload".to_vec();
            let hash = hash::sha256::from_bytes(&bytes);

            let toml_path = loader.create_cache_path(&Id::raw("test"), &hash, "toml", false);
            fs::create_dir_all(toml_path.parent().unwrap()).unwrap();
            fs::write_file(&toml_path, b"# pre-existing toml plugin").unwrap();

            let locator = PluginLocator::Data(Box::new(DataLocator {
                data: String::new(),
                bytes: Some(bytes),
            }));

            let result = loader.load_plugin(Id::raw("test"), locator).await.unwrap();

            assert_eq!(result, toml_path);

            // The probe must short-circuit before the Data loader runs, so
            // no fresh `.wasm` is written.
            let wasm_path = loader.create_cache_path(&Id::raw("test"), &hash, "wasm", false);
            assert!(!wasm_path.exists());
        }

        // When the same plugin happens to exist under multiple supported
        // extensions, the probe must return the first one in `extensions`
        // (which defaults to `wasm`-first). This pins the canonical-preference
        // ordering so a stray non-WASM file can never shadow a valid WASM.
        #[tokio::test]
        async fn cache_probe_prefers_first_extension() {
            let (_sandbox, mut loader) = create_loader();
            loader.add_extensions(vec!["toml".into()]);

            let bytes = b"\0asm fake-plugin-payload".to_vec();
            let hash = hash::sha256::from_bytes(&bytes);

            let wasm_path = loader.create_cache_path(&Id::raw("test"), &hash, "wasm", false);
            let toml_path = loader.create_cache_path(&Id::raw("test"), &hash, "toml", false);
            fs::create_dir_all(wasm_path.parent().unwrap()).unwrap();
            fs::write_file(&wasm_path, b"\0asm fake wasm").unwrap();
            fs::write_file(&toml_path, b"# fake toml").unwrap();

            let locator = PluginLocator::Data(Box::new(DataLocator {
                data: String::new(),
                bytes: Some(bytes),
            }));

            let result = loader.load_plugin(Id::raw("test"), locator).await.unwrap();

            assert_eq!(result, wasm_path);
        }

        // Without an explicit `add_extensions`, the probe is constrained to
        // `wasm` only. A pre-existing `.toml` file with a matching hash must
        // be ignored, and the loader must fall through to its normal save
        // path (producing a fresh `.wasm`).
        #[tokio::test]
        async fn cache_probe_ignores_unregistered_extension() {
            let (_sandbox, loader) = create_loader();
            // Default extensions: ["wasm"]

            let bytes = b"\0asm fake-plugin-payload".to_vec();
            let hash = hash::sha256::from_bytes(&bytes);

            let toml_path = loader.create_cache_path(&Id::raw("test"), &hash, "toml", false);
            fs::create_dir_all(toml_path.parent().unwrap()).unwrap();
            fs::write_file(&toml_path, b"# orphan toml - must be ignored").unwrap();

            let locator = PluginLocator::Data(Box::new(DataLocator {
                data: String::new(),
                bytes: Some(bytes),
            }));

            let result = loader.load_plugin(Id::raw("test"), locator).await.unwrap();

            let wasm_path = loader.create_cache_path(&Id::raw("test"), &hash, "wasm", false);
            assert_eq!(result, wasm_path);
            assert!(wasm_path.exists());
            // The orphan `.toml` remains untouched — the loader doesn't sweep
            // unrelated cache entries.
            assert!(toml_path.exists());
        }
    }

    // -------------------------------------------------------------------------
    // File locator
    // -------------------------------------------------------------------------

    mod source_file {
        use super::*;

        #[tokio::test]
        #[should_panic(expected = "MissingSourceFile")]
        async fn errors_missing_file() {
            let (_sandbox, loader) = create_loader();

            loader
                .load_plugin(
                    Id::raw("test"),
                    PluginLocator::File(Box::new(FileLocator {
                        file: "".into(),
                        path: Some(PathBuf::from("fake-file")),
                    })),
                )
                .await
                .unwrap();
        }

        #[tokio::test]
        async fn returns_path_asis() {
            let (_sandbox, loader) = create_loader();
            let fixture = locate_fixture("loader");

            let path = loader
                .load_plugin(
                    Id::raw("test"),
                    PluginLocator::File(Box::new(FileLocator {
                        file: "".into(),
                        path: Some(fixture.join("test.wasm")),
                    })),
                )
                .await
                .unwrap();

            assert_eq!(path, fixture.join("test.wasm"));
        }

        fn make_locator(path: PathBuf) -> PluginLocator {
            PluginLocator::File(Box::new(FileLocator {
                file: "".into(),
                path: Some(path),
            }))
        }

        #[tokio::test]
        async fn errors_for_a_directory() {
            let (sandbox, loader) = create_loader();
            sandbox.create_file("plugin.wasm/file", "");

            let error = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator(sandbox.path().join("plugin.wasm")),
                )
                .await
                .unwrap_err();

            assert!(
                matches!(error, WarpgateLoaderError::UnsupportedSourceFile { .. }),
                "{error:?}"
            );
        }

        #[tokio::test]
        async fn errors_for_an_unsupported_extension() {
            let (sandbox, loader) = create_loader();
            sandbox.create_file("plugin.txt", "");

            let error = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator(sandbox.path().join("plugin.txt")),
                )
                .await
                .unwrap_err();

            assert!(
                matches!(error, WarpgateLoaderError::UnsupportedSourceFile { .. }),
                "{error:?}"
            );
            assert!(error.to_string().contains(".wasm"), "{error}");
        }

        #[tokio::test]
        async fn errors_for_a_file_without_an_extension() {
            let (sandbox, loader) = create_loader();
            sandbox.create_file("plugin", "");

            let error = loader
                .load_plugin(Id::raw("test"), make_locator(sandbox.path().join("plugin")))
                .await
                .unwrap_err();

            assert!(
                matches!(error, WarpgateLoaderError::UnsupportedSourceFile { .. }),
                "{error:?}"
            );
        }

        #[tokio::test]
        async fn returns_a_file_with_an_added_extension() {
            let (sandbox, mut loader) = create_loader();
            sandbox.create_file("plugin.toml", "");

            loader.add_extensions(vec!["toml".into()]);

            let path = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator(sandbox.path().join("plugin.toml")),
                )
                .await
                .unwrap();

            assert_eq!(path, sandbox.path().join("plugin.toml"));
        }
    }

    // -------------------------------------------------------------------------
    // URL locator
    // -------------------------------------------------------------------------

    mod source_url {
        use super::*;

        fn make_locator(url: &str) -> PluginLocator {
            PluginLocator::Url(Box::new(UrlLocator { url: url.into() }))
        }

        // -- Error cases ------------------------------------------------------

        #[tokio::test]
        async fn errors_when_the_download_is_not_wasm() {
            let (sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| false);

            let addr = spawn_http_server("<html>Blocked by proxy</html>");
            let url = format!("http://{addr}/plugin.wasm");

            let error = loader
                .load_plugin(Id::raw("test"), make_locator(&url))
                .await
                .unwrap_err();

            assert!(
                matches!(error, WarpgateLoaderError::NotWasmPlugin { ref locator, .. } if *locator == url),
                "{error:?}"
            );
            assert!(error.to_string().contains("is not a WASM file"), "{error}");
            assert!(!url_cache_path(&loader, &url).exists());
            assert!(
                fs::read_dir(sandbox.path().join("temp"))
                    .map(|entries| entries.is_empty())
                    .unwrap_or(true)
            );
        }

        // -- Expired cache ----------------------------------------------------

        // The latest release can change, so its cached file expires,
        // and is replaced when downloaded again
        #[tokio::test]
        async fn replaces_an_expired_cache_file() {
            let (sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| false);

            let addr = spawn_http_server(b"\0asm downloaded");
            let url = format!("http://{addr}/releases/latest/download/plugin.wasm");
            let cache_path = latest_url_cache_path(&loader, &url);

            fs::create_dir_all(sandbox.path().join("plugins")).unwrap();
            let expired_time = write_expired_cache_file(&cache_path, b"\0asm cached");

            let loaded = loader
                .load_plugin_with_metadata(Id::raw("test"), make_locator(&url))
                .await
                .unwrap();

            assert_eq!(loaded.path, cache_path);
            assert!(!loaded.cached);
            assert_eq!(
                fs::read_file_bytes(&cache_path).unwrap(),
                b"\0asm downloaded"
            );
            assert!(cache_path.metadata().unwrap().modified().unwrap() > expired_time);
        }

        // A URL without a latest strategy (like a release with a version)
        // can't change, so its cached file never expires
        #[tokio::test]
        async fn doesnt_expire_a_cache_file_with_a_version() {
            let (sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| false);

            let addr = spawn_http_server(b"\0asm downloaded");
            let url = format!("http://{addr}/releases/download/v1.0.0/plugin.wasm");
            let cache_path = url_cache_path(&loader, &url);

            fs::create_dir_all(sandbox.path().join("plugins")).unwrap();
            let expired_time = write_expired_cache_file(&cache_path, b"\0asm cached");

            let loaded = loader
                .load_plugin_with_metadata(Id::raw("test"), make_locator(&url))
                .await
                .unwrap();

            assert_eq!(loaded.path, cache_path);
            assert!(loaded.cached);
            assert_eq!(fs::read_file_bytes(&cache_path).unwrap(), b"\0asm cached");
            assert_eq!(
                cache_path.metadata().unwrap().modified().unwrap(),
                expired_time
            );
        }

        // The expired file is kept until it's replaced, so that it's still
        // used when its source can't be reached, instead of failing
        #[tokio::test]
        async fn uses_an_expired_cache_file_when_the_download_fails() {
            let (sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| false);

            let url = closed_port_url("releases/latest/download/plugin.wasm");
            let cache_path = latest_url_cache_path(&loader, &url);

            fs::create_dir_all(sandbox.path().join("plugins")).unwrap();
            write_expired_cache_file(&cache_path, b"\0asm cached");

            let loaded = loader
                .load_plugin_with_metadata(Id::raw("test"), make_locator(&url))
                .await
                .unwrap();

            assert_eq!(loaded.path, cache_path);
            assert!(loaded.cached);
            assert_eq!(fs::read_file_bytes(&cache_path).unwrap(), b"\0asm cached");
        }

        #[tokio::test]
        async fn uses_an_expired_cache_file_when_the_download_is_not_wasm() {
            let (sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| false);

            let addr = spawn_http_server("<html>Blocked by proxy</html>");
            let url = format!("http://{addr}/releases/latest/download/plugin.wasm");
            let cache_path = latest_url_cache_path(&loader, &url);

            fs::create_dir_all(sandbox.path().join("plugins")).unwrap();
            write_expired_cache_file(&cache_path, b"\0asm cached");

            let loaded = loader
                .load_plugin_with_metadata(Id::raw("test"), make_locator(&url))
                .await
                .unwrap();

            assert_eq!(loaded.path, cache_path);
            assert!(loaded.cached);
            assert_eq!(fs::read_file_bytes(&cache_path).unwrap(), b"\0asm cached");
        }

        // Unpacking keeps the modified time of the archived file, which would
        // make the cached file of the latest release expire, and be downloaded
        // on every load
        #[tokio::test]
        async fn doesnt_expire_a_cache_file_from_an_archive() {
            let (sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| false);

            let source_root = sandbox.path().join("src");
            let archive_path = sandbox.path().join("plugin.tar.gz");

            fs::write_file(source_root.join("plugin.wasm"), b"\0asm archived").unwrap();
            set_modified_time(
                &source_root.join("plugin.wasm"),
                SystemTime::UNIX_EPOCH + Duration::from_secs(86400),
            );

            let mut archiver = Archiver::new(&source_root, &archive_path);
            archiver.add_source_file("plugin.wasm", None);
            archiver
                .pack(|path| Ok(TarPacker::new(Gz::new(fs::create_file(path).unwrap()))))
                .unwrap();

            let addr = spawn_http_server(fs::read_file_bytes(&archive_path).unwrap());
            let url = format!("http://{addr}/releases/latest/download/plugin.tar.gz");

            let first = loader
                .load_plugin_with_metadata(Id::raw("test"), make_locator(&url))
                .await
                .unwrap();
            let second = loader
                .load_plugin_with_metadata(Id::raw("test"), make_locator(&url))
                .await
                .unwrap();

            assert!(!first.cached);
            assert!(second.cached);
            assert_eq!(first.path, second.path);
        }

        fn serve_archived_plugin(sandbox: &Sandbox) -> String {
            let source_root = sandbox.path().join("src");
            let archive_path = sandbox.path().join("plugin.tar.gz");

            fs::write_file(source_root.join("plugin.wasm"), b"\0asm archived").unwrap();

            let mut archiver = Archiver::new(&source_root, &archive_path);
            archiver.add_source_file("plugin.wasm", None);
            archiver
                .pack(|path| Ok(TarPacker::new(Gz::new(fs::create_file(path).unwrap()))))
                .unwrap();

            let addr = spawn_http_server(fs::read_file_bytes(&archive_path).unwrap());

            format!("http://{addr}/plugin.tar.gz")
        }

        // The temporary archive of `my.tool` was named `my.tar.gz`, which
        // every plugin with an ID starting with `my.` shared (like `my.other`)
        #[tokio::test]
        async fn doesnt_share_the_temp_archive_of_an_id_with_a_dot() {
            let (sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| false);
            sandbox.create_file("temp/my.tar.gz/other", "");

            let url = serve_archived_plugin(&sandbox);
            let path = loader
                .load_plugin(Id::raw("my.tool"), make_locator(&url))
                .await
                .unwrap();

            assert_eq!(fs::read_file_bytes(path).unwrap(), b"\0asm archived");
        }

        // The archive of `my.tool` was unpacked into `my`, which every
        // plugin with an ID starting with `my.` shared (like `my.other`)
        #[tokio::test]
        async fn doesnt_share_the_unpack_dir_of_an_id_with_a_dot() {
            let (sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| false);
            sandbox.create_file("temp/my", "");

            let url = serve_archived_plugin(&sandbox);
            let path = loader
                .load_plugin(Id::raw("my.tool"), make_locator(&url))
                .await
                .unwrap();

            assert_eq!(fs::read_file_bytes(path).unwrap(), b"\0asm archived");
        }

        #[tokio::test]
        #[should_panic(expected = "NotFound")]
        async fn errors_broken_url() {
            let (_sandbox, loader) = create_loader();

            loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator("https://github.com/moonrepo/deno-plugin/releases/download/v0.0.2/deno_plugin_invalid_name.wasm"),
                )
                .await
                .unwrap();
        }

        // When offline and the plugin is not yet cached, load_plugin must fail
        // with a RequiredInternetConnection error rather than hanging or panicking.
        #[tokio::test]
        #[should_panic(expected = "RequiredInternetConnection")]
        async fn offline_errors_when_no_cache() {
            let (_sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| true);

            loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator("http://127.0.0.1:9/plugin.wasm"),
                )
                .await
                .unwrap();
        }

        // The offline check probes hosts other than the plugin's source, so it
        // must not prevent a download from a source that is reachable.
        #[tokio::test]
        async fn downloads_when_offline_check_fails_but_source_is_reachable() {
            let (_sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| true);

            let path = loader
                .load_plugin(Id::raw("test"), make_locator(SYSTEM_TOOLCHAIN_URL))
                .await
                .unwrap();

            assert!(path.exists());
        }

        // When online, a failed download reports the actual error, rather
        // than claiming that an internet connection is required.
        #[tokio::test]
        #[should_panic(expected = "Http")]
        async fn online_reports_the_download_error() {
            let (_sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| false);

            loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator("http://127.0.0.1:9/plugin.wasm"),
                )
                .await
                .unwrap();
        }

        // Locators only accept https:// URLs, but URL rewrites may change them
        #[tokio::test]
        async fn errors_for_an_insecure_url() {
            let (_sandbox, loader) = create_loader();

            let error = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator("http://example.invalid/plugin.wasm"),
                )
                .await
                .unwrap_err();

            assert!(
                matches!(error, WarpgateLoaderError::InsecureUrl { .. }),
                "{error}"
            );
        }

        #[tokio::test]
        async fn downloads_from_an_insecure_url_when_allowed() {
            let (_sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| false);
            loader.set_http_client_options(&HttpOptions {
                allow_insecure_urls: true,
                retry_count: Some(0),
                ..Default::default()
            });

            let error = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator("http://example.invalid/plugin.wasm"),
                )
                .await
                .unwrap_err();

            // The download is attempted, but the host doesn't exist
            assert!(
                matches!(error, WarpgateLoaderError::FailedDownload { .. }),
                "{error}"
            );
        }

        // -- Download basics --------------------------------------------------

        #[tokio::test]
        async fn downloads_to_plugins() {
            let (sandbox, loader) = create_loader();

            let path = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator("https://github.com/moonrepo/deno-plugin/releases/download/v0.0.2/deno_plugin.wasm"),
                )
                .await
                .unwrap();

            assert_eq!(
                path,
                sandbox.path().join(
                    "plugins/test-1cab19a12ec96a1036dc5d51011634dddfa2911941f31e4957d7780bb70f88f0.wasm"
                )
            );
        }

        #[tokio::test]
        async fn supports_latest() {
            let (sandbox, loader) = create_loader();

            let path = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator("https://github.com/moonrepo/deno-plugin/releases/latest/download/deno_plugin.wasm"),
                )
                .await
                .unwrap();

            assert_eq!(
                path,
                sandbox.path().join(
                    "plugins/test-latest-db3f668c2fe22a7f9a6ce86b6fa8feeffbfd8e7874bdb854e82b154319675269.wasm"
                )
            );
        }

        // Downloaded file must be a valid, non-empty .wasm binary.
        #[tokio::test]
        async fn downloads_valid_wasm() {
            let (_sandbox, loader) = create_loader();

            let path = loader
                .load_plugin(Id::raw("test"), make_locator(SYSTEM_TOOLCHAIN_URL))
                .await
                .unwrap();

            assert!(path.exists());
            assert!(path.extension().is_some_and(|e| e == "wasm"));

            let bytes = fs::read_file_bytes(&path).unwrap();

            // All WASM binaries begin with the 4-byte magic header `\0asm`.
            assert!(bytes.starts_with(b"\0asm"));
        }

        // -- Cache behaviour --------------------------------------------------

        // The second call with the same URL must return the same path from the
        // local cache without triggering a network request (modification time
        // must be unchanged).
        #[tokio::test]
        async fn uses_cache_on_second_call() {
            let (_sandbox, loader) = create_loader();

            let path1 = loader
                .load_plugin(Id::raw("test"), make_locator(SYSTEM_TOOLCHAIN_URL))
                .await
                .unwrap();

            assert!(path1.exists());

            let mtime1 = path1.metadata().unwrap().modified().unwrap();

            let path2 = loader
                .load_plugin(Id::raw("test"), make_locator(SYSTEM_TOOLCHAIN_URL))
                .await
                .unwrap();

            assert_eq!(path1, path2);

            let mtime2 = path2.metadata().unwrap().modified().unwrap();

            assert_eq!(mtime1, mtime2);
        }

        // With zero cache duration the loader treats any cached file as stale
        // and calls download_plugin. However, when offline the stale file must
        // still be returned rather than failing.
        #[tokio::test]
        async fn offline_uses_stale_cache() {
            let (sandbox, mut loader) = create_loader();

            // Pre-create the cache file to simulate a previous download.
            let cache_path = url_cache_path(&loader, SYSTEM_TOOLCHAIN_URL);
            fs::create_dir_all(sandbox.path().join("plugins")).unwrap();
            fs::write_file(&cache_path, b"\0asm fake cached wasm").unwrap();

            // Zero duration means the file is always "stale" when online,
            // but the offline override should rescue it.
            loader.set_cache_duration(Duration::ZERO);
            loader.set_offline_checker(|| true);

            let path = loader
                .load_plugin(Id::raw("test"), make_locator(SYSTEM_TOOLCHAIN_URL))
                .await
                .unwrap();

            assert_eq!(path, cache_path);
        }

        // -- In-process locking behaviour -------------------------------------

        // When multiple async tasks concurrently request the same URL, they
        // must all receive the same valid path, and only one actual download
        // should be triggered (the rest skip via the in-process Mutex).
        #[tokio::test]
        async fn concurrent_calls_return_same_path() {
            let (_sandbox, loader) = create_loader();

            let (r1, r2, r3) = tokio::join!(
                loader.load_plugin(Id::raw("test"), make_locator(SYSTEM_TOOLCHAIN_URL)),
                loader.load_plugin(Id::raw("test"), make_locator(SYSTEM_TOOLCHAIN_URL)),
                loader.load_plugin(Id::raw("test"), make_locator(SYSTEM_TOOLCHAIN_URL)),
            );

            let path1 = r1.unwrap();
            let path2 = r2.unwrap();
            let path3 = r3.unwrap();

            assert!(path1.exists());
            assert_eq!(path1, path2);
            assert_eq!(path1, path3);
        }

        // When caching is disabled (a zero duration), the plugin is downloaded
        // on every load, and replaces the cached file
        #[tokio::test]
        async fn replaces_cache_file_when_caching_is_disabled() {
            let (sandbox, mut loader) = create_loader();
            loader.set_offline_checker(|| false);
            loader.set_cache_duration(Duration::ZERO);

            let addr = spawn_http_server(b"\0asm downloaded");
            let url = format!("http://{addr}/plugin.wasm");
            let cache_path = url_cache_path(&loader, &url);

            fs::create_dir_all(sandbox.path().join("plugins")).unwrap();
            fs::write_file(&cache_path, b"\0asm cached").unwrap();

            let loaded = loader
                .load_plugin_with_metadata(Id::raw("test"), make_locator(&url))
                .await
                .unwrap();

            assert_eq!(loaded.path, cache_path);
            assert!(!loaded.cached);
            assert_eq!(
                fs::read_file_bytes(&cache_path).unwrap(),
                b"\0asm downloaded"
            );
        }

        // After a successful download the per-URL temp file must be removed.
        // The temp subdirectory (keyed by the URL hash) may remain but must
        // contain no leftover files.
        #[tokio::test]
        async fn cleans_temp_file_after_download() {
            let (sandbox, loader) = create_loader();

            loader
                .load_plugin(Id::raw("test"), make_locator(SYSTEM_TOOLCHAIN_URL))
                .await
                .unwrap();

            let temp_url_dir = sandbox
                .path()
                .join("temp")
                .join(hash::sha256::from_bytes(SYSTEM_TOOLCHAIN_URL));

            if temp_url_dir.exists() {
                let leftover: Vec<_> = temp_url_dir
                    .read_dir()
                    .unwrap()
                    .filter_map(|e| e.ok())
                    .collect();

                assert!(
                    leftover.is_empty(),
                    "temp files were not cleaned up after download: {:?}",
                    leftover.iter().map(|e| e.path()).collect::<Vec<_>>()
                );
            }
        }
    }

    // -------------------------------------------------------------------------
    // GitHub locator
    // -------------------------------------------------------------------------

    mod github {
        use super::*;

        #[tokio::test]
        #[should_panic(expected = "MissingGitHubRelease")]
        async fn errors_invalid_slug() {
            let (_sandbox, loader) = create_loader();

            loader
                .load_plugin(
                    Id::raw("test"),
                    PluginLocator::GitHub(Box::new(GitHubLocator {
                        repo_slug: "moonrepo/invalid-repo".into(),
                        tag: None,
                        project_name: None,
                    })),
                )
                .await
                .unwrap();
        }

        #[tokio::test]
        async fn downloads_to_plugins() {
            let (sandbox, loader) = create_loader();

            let path = loader
                .load_plugin(
                    Id::raw("test"),
                    PluginLocator::GitHub(Box::new(GitHubLocator {
                        repo_slug: "moonrepo/bun-plugin".into(),
                        tag: Some("v0.0.3".into()),
                        project_name: None,
                    })),
                )
                .await
                .unwrap();

            assert_eq!(
                path,
                sandbox.path().join(
                    "plugins/test-0310ea7f16dfdf46d2b5650962d5b0906a14760a691fd1d6f2c32af321c595ef.wasm"
                )
            );
        }

        #[tokio::test]
        async fn supports_latest() {
            let (sandbox, loader) = create_loader();

            let path = loader
                .load_plugin(
                    Id::raw("test"),
                    PluginLocator::GitHub(Box::new(GitHubLocator {
                        repo_slug: "moonrepo/bun-plugin".into(),
                        tag: None,
                        project_name: None,
                    })),
                )
                .await
                .unwrap();

            assert_eq!(
                path,
                sandbox.path().join(
                    "plugins/test-latest-a819971be8d7e966f73c769fdca026ce01fac282e58c55a87a041ca71957e393.wasm"
                )
            );
        }

        // The rewrite's headline goal: once a GitHub plugin is cached, the
        // GitHub releases/tags APIs must never be touched again. We exercise
        // this with a deliberately unreachable repo slug — any actual network
        // attempt would error with MissingGitHubAsset or a transport error.
        // The pre-populated cache forces the probe to short-circuit before
        // load() ever runs, so `unwrap()` succeeding proves no API call fired.
        #[tokio::test]
        async fn cached_plugin_skips_github_api() {
            let (_sandbox, loader) = create_loader();

            let locator = PluginLocator::GitHub(Box::new(GitHubLocator {
                repo_slug: "warpgate-test-nonexistent/this-repo-must-never-exist".into(),
                tag: Some("v0.0.0-bogus".into()),
                project_name: None,
            }));

            let hash = hash::sha256::from_bytes(locator.to_string());
            let cache_path = loader.create_cache_path(&Id::raw("test"), &hash, "wasm", false);
            fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
            fs::write_file(&cache_path, b"\0asm fake wasm").unwrap();

            let result = loader.load_plugin(Id::raw("test"), locator).await.unwrap();

            assert_eq!(result, cache_path);
        }
    }

    // -------------------------------------------------------------------------
    // Registry (OCI) locator
    // -------------------------------------------------------------------------

    mod registry {
        use super::*;

        // A pinned, anonymous-pullable image on GHCR. This is one of the
        // built-in plugins shipped in `crates/core/src/config.rs`, so it must
        // remain available for the project to function.
        const FIXTURE_IMAGE: &str = "node_tool";
        const FIXTURE_TAG: &str = "0.17.9";
        const FIXTURE_HOST: &str = "ghcr.io";
        const FIXTURE_NAMESPACE: &str = "moonrepo";

        fn make_locator(
            registry: Option<&str>,
            namespace: Option<&str>,
            image: &str,
            tag: Option<&str>,
        ) -> PluginLocator {
            PluginLocator::Registry(Box::new(RegistryLocator {
                registry: registry.map(Into::into),
                namespace: namespace.map(Into::into),
                image: image.into(),
                tag: tag.map(Into::into),
            }))
        }

        fn assert_wasm(path: &std::path::Path) {
            assert!(path.exists(), "expected plugin path to exist: {path:?}");

            let bytes = fs::read_file_bytes(path).unwrap();

            // All WASM binaries begin with the 4-byte magic header `\0asm`.
            assert!(
                bytes.starts_with(b"\0asm"),
                "expected WASM magic header at {path:?}",
            );
        }

        // -- Step 1: locator host matches a configured registry --------------

        // When the locator's host AND namespace match a configured registry,
        // pull_image is called with that config (fallthrough = true) and the
        // blob is returned successfully.
        #[tokio::test]
        async fn matches_configured_registry() {
            let (_sandbox, loader) = create_loader_with_registries(vec![RegistryConfig {
                auth: false,
                default: false,
                registry: FIXTURE_HOST.into(),
                namespace: Some(FIXTURE_NAMESPACE.into()),
            }]);

            let path = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator(
                        Some(FIXTURE_HOST),
                        Some(FIXTURE_NAMESPACE),
                        FIXTURE_IMAGE,
                        Some(FIXTURE_TAG),
                    ),
                )
                .await
                .unwrap();

            assert_wasm(&path);
        }

        // The offline check probes public hosts, not the registry, so a failed
        // probe must not prevent pulling from a registry that is reachable.
        #[tokio::test]
        async fn pulls_when_offline_check_fails_but_registry_is_reachable() {
            let (_sandbox, mut loader) = create_loader_with_registries(vec![RegistryConfig {
                auth: false,
                default: false,
                registry: FIXTURE_HOST.into(),
                namespace: Some(FIXTURE_NAMESPACE.into()),
            }]);
            loader.set_offline_checker(|| true);

            let path = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator(
                        Some(FIXTURE_HOST),
                        Some(FIXTURE_NAMESPACE),
                        FIXTURE_IMAGE,
                        Some(FIXTURE_TAG),
                    ),
                )
                .await
                .unwrap();

            assert_wasm(&path);
        }

        // -- Step 2: locator host without a matching config ------------------

        // When the locator has a host but no registry config matches, the
        // loader synthesizes an explicit `RegistryConfig` (auth = true) and
        // tries it. With an anonymous-pullable image, this still resolves.
        #[tokio::test]
        async fn explicit_host_no_matching_config_uses_explicit_fallback() {
            let (_sandbox, loader) = create_loader_with_registries(vec![]);

            let path = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator(
                        Some(FIXTURE_HOST),
                        Some(FIXTURE_NAMESPACE),
                        FIXTURE_IMAGE,
                        Some(FIXTURE_TAG),
                    ),
                )
                .await
                .unwrap();

            assert_wasm(&path);
        }

        // -- Step 3: locator without a host, iterate configured registries --

        // With no host on the locator, Steps 1 & 2 are skipped and the final
        // for-loop tries each configured registry.
        #[tokio::test]
        async fn no_host_iterates_configured_registries() {
            let (_sandbox, loader) = create_loader_with_registries(vec![RegistryConfig {
                auth: false,
                default: false,
                registry: FIXTURE_HOST.into(),
                namespace: Some(FIXTURE_NAMESPACE.into()),
            }]);

            let path = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator(None, None, FIXTURE_IMAGE, Some(FIXTURE_TAG)),
                )
                .await
                .unwrap();

            assert_wasm(&path);
        }

        // -- Step 4: error path (no host, no registries) ---------------------

        // When the locator has no host and no registries are configured,
        // both early branches are skipped and the final for-loop is empty,
        // so the loader returns OCIReferenceError without making any network
        // requests.
        #[tokio::test]
        #[should_panic(expected = "No valid registry or layer found for node_tool.")]
        async fn no_registries_no_host_returns_oci_reference_error() {
            let (_sandbox, loader) = create_loader_with_registries(vec![]);

            loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator(None, None, FIXTURE_IMAGE, Some(FIXTURE_TAG)),
                )
                .await
                .unwrap();
        }

        // -- Tag / cache behaviour -------------------------------------------

        // A locator with no tag is treated as the `latest` tag, which is
        // reflected in the cache path by the `-latest-` segment.
        #[tokio::test]
        async fn uses_latest_when_tag_is_none() {
            let (sandbox, loader) = create_loader_with_registries(vec![]);

            let path = loader
                .load_plugin(
                    Id::raw("test"),
                    make_locator(
                        Some(FIXTURE_HOST),
                        Some(FIXTURE_NAMESPACE),
                        FIXTURE_IMAGE,
                        None,
                    ),
                )
                .await
                .unwrap();

            assert!(path.exists());

            let file_name = path.file_name().unwrap().to_string_lossy().to_string();
            assert!(
                file_name.contains("-latest-"),
                "expected cache filename to include `-latest-`, got {file_name}"
            );
            assert!(path.starts_with(sandbox.path().join("plugins")));
        }

        // After a successful pull, a second call with the same locator must
        // return the same path from cache without re-downloading (mtime is
        // unchanged).
        #[tokio::test]
        async fn uses_cache_on_second_call() {
            let (_sandbox, loader) = create_loader_with_registries(vec![RegistryConfig {
                auth: false,
                default: false,
                registry: FIXTURE_HOST.into(),
                namespace: Some(FIXTURE_NAMESPACE.into()),
            }]);

            let locator = make_locator(
                Some(FIXTURE_HOST),
                Some(FIXTURE_NAMESPACE),
                FIXTURE_IMAGE,
                Some(FIXTURE_TAG),
            );

            let path1 = loader
                .load_plugin(Id::raw("test"), locator.clone())
                .await
                .unwrap();

            assert!(path1.exists());

            let mtime1 = path1.metadata().unwrap().modified().unwrap();

            let path2 = loader.load_plugin(Id::raw("test"), locator).await.unwrap();

            assert_eq!(path1, path2);

            let mtime2 = path2.metadata().unwrap().modified().unwrap();

            assert_eq!(mtime1, mtime2);
        }

        // The primary motivation for this branch: an OCI plugin whose layer
        // is TOML/YAML/JSON used to silently re-pull on every load because
        // the cache lookup was hardcoded to `.wasm`. After `add_extensions`
        // is called, the probe must find a pre-existing non-WASM cache file
        // and skip the network round-trip entirely.
        //
        // We point the locator at a bogus host/image so any actual OCI pull
        // would error out at the network layer — `unwrap()` succeeding is
        // proof the registry was never contacted.
        #[tokio::test]
        async fn cached_non_wasm_layer_skips_oci_network() {
            let (_sandbox, mut loader) = create_loader_with_registries(vec![]);
            loader.add_extensions(vec!["toml".into()]);

            let locator = make_locator(
                Some("warpgate-test-nonexistent.invalid"),
                Some("nope"),
                "no_such_image",
                Some("v0.0.0-bogus"),
            );

            let hash = hash::sha256::from_bytes(locator.to_string());
            let toml_path = loader.create_cache_path(&Id::raw("test"), &hash, "toml", false);
            fs::create_dir_all(toml_path.parent().unwrap()).unwrap();
            fs::write_file(&toml_path, b"# fake toml plugin").unwrap();

            let result = loader.load_plugin(Id::raw("test"), locator).await.unwrap();

            assert_eq!(result, toml_path);
        }

        // Creating the client reads every system certificate on Linux, so it must
        // only happen when a plugin is pulled. The root certificate is missing, so
        // creating the client fails.
        #[tokio::test]
        async fn cached_plugin_doesnt_create_the_oci_client() {
            let (sandbox, mut loader) = create_loader_with_registries(vec![]);
            loader.set_http_client_options(&HttpOptions {
                root_cert: Some(sandbox.path().join("missing.pem")),
                ..Default::default()
            });

            assert!(loader.get_oci_client().is_err());

            let locator = make_locator(
                Some("warpgate-test-nonexistent.invalid"),
                Some("nope"),
                "no_such_image",
                Some("v0.0.0-bogus"),
            );

            // Not cached yet, so the client is required
            assert!(
                loader
                    .load_plugin(Id::raw("test"), locator.clone())
                    .await
                    .is_err()
            );

            let hash = hash::sha256::from_bytes(locator.to_string());
            let cache_path = loader.create_cache_path(&Id::raw("test"), &hash, "wasm", false);
            fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
            fs::write_file(&cache_path, b"\0asm fake wasm").unwrap();

            let result = loader.load_plugin(Id::raw("test"), locator).await.unwrap();

            assert_eq!(result, cache_path);
        }
    }

    // -------------------------------------------------------------------------
    // Cross-process locking (Windows race condition)
    // -------------------------------------------------------------------------
    //
    // On Windows, parallel proto processes could observe the cache file existing
    // while another process was still writing it, returning a partially written
    // plugin (or one mid-extraction). The fix uses a dedicated `.lock` file,
    // separate from the temp download file, that a writer holds for the whole
    // critical section (write temp -> move/unpack -> remove temp). A reader that
    // finds the cache file must also wait on that lock before trusting the cache.
    //
    // The in-process `Mutex` map only serialises tasks within a single
    // `PluginLoader`, so to exercise the cross-process file lock we either drive
    // the lock file directly or run several independent loaders (each with its
    // own in-process lock map) against a shared cache directory — the file lock
    // is then the only thing keeping them in sync, exactly as across processes.
    mod locking {
        use super::*;
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc;

        fn make_locator(bytes: Vec<u8>) -> PluginLocator {
            PluginLocator::Data(Box::new(DataLocator {
                data: String::new(),
                bytes: Some(bytes),
            }))
        }

        // The download target and its guard share a stem and temp directory, but
        // the guard is suffixed with `.lock`. Keeping them as distinct files is
        // the crux of the fix: the lock can outlive the temp file (it's removed
        // on unlock) and the temp download is never itself the thing being
        // locked, which is what tripped ERROR_LOCK_VIOLATION on Windows.
        #[test]
        fn temp_path_separates_lock_from_download() {
            let (_sandbox, loader) = create_loader();
            let id = Id::raw("test");
            let hash = "abc123";

            let download = loader.create_temp_path(&id, hash, false);
            let lock = loader.create_temp_path(&id, hash, true);

            assert_eq!(download.file_name().unwrap(), "test-abc123");
            assert_eq!(lock.file_name().unwrap(), "test-abc123.lock");
            // Same temp directory, so the lock genuinely guards the download.
            assert_eq!(download.parent(), lock.parent());
            assert_ne!(download, lock);
        }

        // The core of the fix: even when the cache file already exists, a reader
        // must block on the `.lock` file while a writer holds it, so it never
        // returns a path another process is still writing. We stand in for the
        // writer with a separate OS thread that grabs the exclusive lock, signals
        // that it holds it, then flips `released` immediately before unlocking.
        // Because `load_plugin` only returns after acquiring the same lock, the
        // flag must be observed as `true` — no timing assumptions required.
        #[tokio::test]
        async fn cache_hit_waits_for_inflight_writer_lock() {
            let (_sandbox, loader) = create_loader();
            let id = Id::raw("test");

            let bytes = b"\0asm plugin-payload".to_vec();
            let hash = hash::sha256::from_bytes(&bytes);

            // Pre-populate the cache so `is_cached` is true and the loader takes
            // the wait-on-lock branch instead of downloading.
            let cache_path = loader.create_cache_path(&id, &hash, "wasm", false);
            fs::create_dir_all(cache_path.parent().unwrap()).unwrap();
            fs::write_file(&cache_path, &bytes).unwrap();

            let lock_path = loader.create_temp_path(&id, &hash, true);

            let released = Arc::new(AtomicBool::new(false));
            let (tx, rx) = mpsc::channel();

            let writer = {
                let lock_path = lock_path.clone();
                let released = Arc::clone(&released);

                std::thread::spawn(move || {
                    let file = fs::create_file_if_missing(&lock_path).unwrap();
                    fs::acquire_exclusive_lock(&lock_path, &file).unwrap();

                    // The lock is now held; let the reader start.
                    tx.send(()).unwrap();

                    // Simulate the writer doing work (download + move) before it
                    // releases. The exact duration is irrelevant to correctness.
                    std::thread::sleep(Duration::from_millis(300));

                    released.store(true, Ordering::SeqCst);
                    fs::release_lock(&lock_path, &file).unwrap();
                })
            };

            // Don't load until the writer definitely holds the lock, otherwise
            // the loader could grab the (uncontended) lock first and the test
            // would prove nothing.
            rx.recv().unwrap();

            let path = loader.load_plugin(id, make_locator(bytes)).await.unwrap();

            assert!(
                released.load(Ordering::SeqCst),
                "load_plugin returned before the in-flight writer released its lock",
            );
            assert_eq!(path, cache_path);

            writer.join().unwrap();
        }

        // End-to-end simulation of parallel plugin loads across processes: four
        // independent loaders (separate in-process lock maps) sharing one cache
        // directory all acquire the same plugin at once. The file lock must
        // serialise the critical section so every loader resolves to the same
        // path with intact contents — no torn reads, no corruption, no errors.
        //
        // Each loader runs on its own OS thread with its own runtime so the
        // blocking file-lock acquisition can't starve the others (which a shared
        // single-threaded runtime would).
        #[test]
        fn parallel_loaders_resolve_same_plugin_without_corruption() {
            let sandbox = create_empty_sandbox();
            let plugins_dir = sandbox.path().join("plugins");
            let temp_dir = sandbox.path().join("temp");

            let fixture = locate_fixture("loader");
            let wasm = fs::read_file_bytes(fixture.join("test.wasm")).unwrap();

            let handles: Vec<_> = (0..4)
                .map(|_| {
                    let plugins_dir = plugins_dir.clone();
                    let temp_dir = temp_dir.clone();
                    let wasm = wasm.clone();

                    std::thread::spawn(move || {
                        let rt = tokio::runtime::Builder::new_current_thread()
                            .enable_all()
                            .build()
                            .unwrap();

                        rt.block_on(async move {
                            let loader = PluginLoader::new(&plugins_dir, &temp_dir);

                            loader
                                .load_plugin(Id::raw("test"), make_locator(wasm))
                                .await
                                .unwrap()
                        })
                    })
                })
                .collect();

            let paths: Vec<PathBuf> = handles
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect();

            // Every loader must agree on the same cache path.
            let expected = &paths[0];
            for path in &paths {
                assert_eq!(path, expected);
            }

            // And that path must hold the complete, uncorrupted plugin.
            assert!(expected.exists());
            assert_eq!(fs::read_file_bytes(expected).unwrap(), wasm);
        }

        // After a successful save, both the temp download file and its `.lock`
        // guard must be cleaned up (the lock is removed on unlock, the temp on
        // the explicit post-move sweep), leaving no leftovers in the temp dir.
        #[tokio::test]
        async fn cleans_lock_and_temp_files_after_save() {
            let (sandbox, loader) = create_loader();
            let id = Id::raw("test");

            let bytes = b"\0asm plugin-payload".to_vec();
            let hash = hash::sha256::from_bytes(&bytes);

            loader
                .load_plugin(id.clone(), make_locator(bytes))
                .await
                .unwrap();

            assert!(!loader.create_temp_path(&id, &hash, false).exists());
            assert!(!loader.create_temp_path(&id, &hash, true).exists());

            let temp_dir = sandbox.path().join("temp");

            if temp_dir.exists() {
                let leftover: Vec<_> = temp_dir
                    .read_dir()
                    .unwrap()
                    .filter_map(|entry| entry.ok())
                    .collect();

                assert!(
                    leftover.is_empty(),
                    "temp/lock files were not cleaned up after save: {:?}",
                    leftover
                        .iter()
                        .map(|entry| entry.path())
                        .collect::<Vec<_>>(),
                );
            }
        }
    }
}

use proto_core::test_utils::*;
use std::fs;
use std::time::{Duration, SystemTime};

mod clean {
    use super::*;
    use proto_core::warpgate::{PluginLocator, find_debug_locator};
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};
    use std::thread;

    // Serve the file for every request, and return the server's URL
    fn serve_file(path: PathBuf) -> String {
        let bytes = fs::read(path).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    break;
                };

                let mut request = Vec::new();
                let mut buffer = [0u8; 1024];

                while let Ok(read) = stream.read(&mut buffer) {
                    request.extend_from_slice(&buffer[..read]);

                    if read == 0 || request.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }

                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    bytes.len()
                );
                let _ = stream.write_all(&bytes);
            }
        });

        format!("http://{addr}")
    }

    fn make_stale(path: impl AsRef<Path>) {
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_times(
                fs::FileTimes::new().set_accessed(
                    SystemTime::now()
                        .checked_sub(Duration::from_secs(86400 * 2))
                        .unwrap(),
                ),
            )
            .unwrap();
    }

    fn days_ago(days: u64) -> SystemTime {
        SystemTime::now()
            .checked_sub(Duration::from_secs(86400 * days))
            .unwrap()
    }

    fn to_millis(time: SystemTime) -> u128 {
        time.duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis()
    }

    fn run_clean(sandbox: &ProtoSandbox, target: &str) {
        sandbox
            .run_bin(|cmd| {
                cmd.arg("clean")
                    .arg("--yes")
                    .arg(target)
                    .arg("--days")
                    .arg("1");
            })
            .success();
    }

    #[test]
    fn cleans_without_issue() {
        // Cleaning everything loads all tools, so share the plugin store
        let sandbox = create_empty_proto_sandbox_with_shared_plugins();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("clean")
                    .arg("--yes")
                    .timeout(Duration::from_mins(5));
            })
            .success();
    }

    #[test]
    fn cleans_plugins() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".proto/plugins/a_plugin.wasm", "{}");
        sandbox.create_file(".proto/plugins/b_plugin.wasm", "{}");

        make_stale(sandbox.path().join(".proto/plugins/a_plugin.wasm"));

        run_clean(&sandbox, "plugins");

        assert!(!sandbox.path().join(".proto/plugins/a_plugin.wasm").exists());
        assert!(sandbox.path().join(".proto/plugins/b_plugin.wasm").exists());
    }

    // Reading a plugin doesn't reliably update its access time (APFS only
    // does when it's older than the modified time), so loading it from the
    // cache sets it, and leaves the modified time (its cache expiry) as is
    #[test]
    fn keeps_plugins_loaded_recently() {
        let wasm = match find_debug_locator("proto_mocked_tool")
            .expect("Test plugins not available. Run `just build-wasm` to build them!")
        {
            PluginLocator::File(file) => file.path.unwrap(),
            _ => unreachable!(),
        };
        let url = serve_file(wasm);

        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(
            ".prototools",
            format!(
                r#"
[plugins.tools]
protostar = "https://example.invalid/protostar.wasm"

[settings]
builtin-backends = false
builtin-tools = false

[settings.url-rewrites]
"^https://example\\.invalid" = "{url}"

[settings.http]
allow-insecure-urls = true
"#
            ),
        );

        let load_plugin = || {
            sandbox
                .run_bin(|cmd| {
                    cmd.arg("versions").arg("protostar");
                })
                .success();
        };

        load_plugin();

        let plugins = fs::read_dir(sandbox.path().join(".proto/plugins"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "wasm"))
            .collect::<Vec<_>>();

        assert_eq!(plugins.len(), 1);

        // Downloaded 40 days ago, and its access time last updated 35 days ago
        let plugin = &plugins[0];
        let modified = days_ago(40);

        fs::File::options()
            .write(true)
            .open(plugin)
            .unwrap()
            .set_times(
                fs::FileTimes::new()
                    .set_modified(modified)
                    .set_accessed(days_ago(35)),
            )
            .unwrap();

        load_plugin();

        let metadata = fs::metadata(plugin).unwrap();

        assert!(metadata.accessed().unwrap() > days_ago(1));
        assert_eq!(metadata.modified().unwrap(), modified);

        sandbox
            .run_bin(|cmd| {
                cmd.arg("clean")
                    .arg("--yes")
                    .arg("plugins")
                    .arg("--days")
                    .arg("30");
            })
            .success();

        assert!(plugin.exists());
    }

    #[test]
    fn cleans_cache_subdirectories() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".proto/cache/requests-v2/nested/stale.json", "{}");

        make_stale(
            sandbox
                .path()
                .join(".proto/cache/requests-v2/nested/stale.json"),
        );

        run_clean(&sandbox, "cache");

        assert!(!sandbox.path().join(".proto/cache/requests-v2").exists());

        // But never the cache directory itself
        assert!(sandbox.path().join(".proto/cache").exists());
    }

    #[test]
    fn keeps_fresh_files_in_cache_subdirectories() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".proto/cache/registry/fresh.json", "{}");

        run_clean(&sandbox, "cache");

        assert!(
            sandbox
                .path()
                .join(".proto/cache/registry/fresh.json")
                .exists()
        );
    }

    #[test]
    fn doesnt_clean_dot_directories_in_cache() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".proto/cache/.internal/stale.json", "{}");

        make_stale(sandbox.path().join(".proto/cache/.internal/stale.json"));

        run_clean(&sandbox, "cache");

        assert!(
            sandbox
                .path()
                .join(".proto/cache/.internal/stale.json")
                .exists()
        );
    }

    #[cfg(unix)]
    #[test]
    fn doesnt_follow_or_delete_symlinks_in_cache() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file("external/stale.json", "{}");

        make_stale(sandbox.path().join("external/stale.json"));

        fs::create_dir_all(sandbox.path().join(".proto/cache")).unwrap();

        std::os::unix::fs::symlink(
            sandbox.path().join("external"),
            sandbox.path().join(".proto/cache/linked"),
        )
        .unwrap();

        std::os::unix::fs::symlink(
            sandbox.path().join("external/stale.json"),
            sandbox.path().join(".proto/cache/linked.json"),
        )
        .unwrap();

        run_clean(&sandbox, "cache");

        assert!(sandbox.path().join("external/stale.json").exists());
        assert!(sandbox.path().join(".proto/cache/linked").is_symlink());
        assert!(sandbox.path().join(".proto/cache/linked.json").is_symlink());
    }

    #[test]
    fn doesnt_recurse_into_temp() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".proto/temp/tool/hash/leftover.bin", "");

        make_stale(sandbox.path().join(".proto/temp/tool/hash/leftover.bin"));

        run_clean(&sandbox, "temp");

        assert!(
            sandbox
                .path()
                .join(".proto/temp/tool/hash/leftover.bin")
                .exists()
        );
    }

    #[test]
    fn cleans_multiple_stale_tool_versions() {
        // Cleaning everything loads all tools, so share the plugin store
        let sandbox = create_empty_proto_sandbox_with_shared_plugins();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install")
                    .arg("protostar")
                    .arg("1.0.0")
                    .timeout(Duration::from_mins(5));
            })
            .success();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install")
                    .arg("protostar")
                    .arg("2.0.0")
                    .timeout(Duration::from_mins(5));
            })
            .success();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install")
                    .arg("protostar")
                    .arg("3.0.0")
                    .timeout(Duration::from_mins(5));
            })
            .success();

        // Calculate timestamps - stale versions should have last-used time > 2 days ago
        let now_millis = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let stale_time = now_millis - (86400 * 2 * 1000); // 2 days ago in milliseconds

        // Set stale last-used timestamps for versions 1.0.0 and 2.0.0
        sandbox.create_file(
            ".proto/tools/protostar/1.0.0/.last-used",
            stale_time.to_string(),
        );
        sandbox.create_file(
            ".proto/tools/protostar/2.0.0/.last-used",
            stale_time.to_string(),
        );
        // Version 3.0.0 is recent (within 1 day)
        sandbox.create_file(
            ".proto/tools/protostar/3.0.0/.last-used",
            now_millis.to_string(),
        );

        sandbox
            .run_bin(|cmd| {
                cmd.arg("clean")
                    .arg("--yes")
                    .arg("tools")
                    .arg("--days")
                    .arg("1")
                    .timeout(Duration::from_mins(5));
            })
            .success();

        assert!(!sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
        assert!(!sandbox.path().join(".proto/tools/protostar/2.0.0").exists());
        assert!(sandbox.path().join(".proto/tools/protostar/3.0.0").exists());
    }

    #[test]
    fn keeps_versions_last_used_in_the_future() {
        // Cleaning everything loads all tools, so share the plugin store
        let sandbox = create_empty_proto_sandbox_with_shared_plugins();

        for version in ["1.0.0", "2.0.0"] {
            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg(version)
                        .timeout(Duration::from_mins(5));
                })
                .success();
        }

        // When the clock has been changed since it was written
        sandbox.create_file(
            ".proto/tools/protostar/1.0.0/.last-used",
            to_millis(SystemTime::now() + Duration::from_secs(86400)).to_string(),
        );
        sandbox.create_file(
            ".proto/tools/protostar/2.0.0/.last-used",
            to_millis(days_ago(2)).to_string(),
        );

        sandbox
            .run_bin(|cmd| {
                cmd.arg("clean")
                    .arg("--yes")
                    .arg("tools")
                    .arg("--days")
                    .arg("1")
                    .timeout(Duration::from_mins(5));
            })
            .success();

        assert!(sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
        assert!(!sandbox.path().join(".proto/tools/protostar/2.0.0").exists());
    }

    // Shims run a pinned proto binary directly, which doesn't track when it was
    // last used, and running it through proto doesn't update its access time
    #[test]
    fn cleans_proto_versions_not_used_or_accessed_recently() {
        // Cleaning everything loads all tools, so share the plugin store
        let sandbox = create_empty_proto_sandbox_with_shared_plugins();
        let exe = if cfg!(windows) { "proto.exe" } else { "proto" };
        let create_version = |version: &str, accessed: bool, last_used: Option<SystemTime>| {
            let binary = format!(".proto/tools/proto/{version}/{exe}");

            sandbox.create_file(&binary, "");

            if !accessed {
                make_stale(sandbox.path().join(binary));
            }

            if let Some(last_used) = last_used {
                sandbox.create_file(
                    format!(".proto/tools/proto/{version}/.last-used"),
                    to_millis(last_used).to_string(),
                );
            }
        };

        create_version("0.50.0", false, Some(days_ago(2)));
        create_version("0.51.0", false, Some(SystemTime::now()));
        create_version("0.52.0", false, None);
        create_version("0.53.0", true, Some(days_ago(2)));
        create_version("0.54.0", true, None);

        sandbox
            .run_bin(|cmd| {
                cmd.arg("clean")
                    .arg("--yes")
                    .arg("tools")
                    .arg("--days")
                    .arg("1")
                    .timeout(Duration::from_mins(5));
            })
            .success();

        let exists = |version: &str| {
            sandbox
                .path()
                .join(".proto/tools/proto")
                .join(version)
                .exists()
        };

        assert!(!exists("0.50.0"));
        assert!(exists("0.51.0"));
        assert!(!exists("0.52.0"));
        assert!(exists("0.53.0"));
        assert!(exists("0.54.0"));
    }

    #[test]
    fn cleans_untracked_versions_with_an_encoded_name() {
        // Cleaning everything loads all tools, so share the plugin store
        let sandbox = create_empty_proto_sandbox_with_shared_plugins();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install")
                    .arg("protostar")
                    .arg("1.0.0")
                    .timeout(Duration::from_mins(5));
            })
            .success();

        // The directory of alias `lts/iron`, which isn't in the manifest
        sandbox.create_file(".proto/tools/protostar/lts%2Firon/file", "");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("clean")
                    .arg("--yes")
                    .arg("tools")
                    .arg("--days")
                    .arg("1")
                    .timeout(Duration::from_mins(5));
            })
            .success();

        assert!(
            !sandbox
                .path()
                .join(".proto/tools/protostar/lts%2Firon")
                .exists()
        );
        assert!(sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
    }

    #[test]
    fn doesnt_clean_versions_being_installed() {
        use starbase_utils::{fs as sfs, hash};

        // Cleaning everything loads all tools, so share the plugin store
        let sandbox = create_empty_proto_sandbox_with_shared_plugins();

        for version in ["1.0.0", "2.0.0"] {
            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install")
                        .arg("protostar")
                        .arg(version)
                        .timeout(Duration::from_mins(5));
                })
                .success();
        }

        let stale_time = SystemTime::now()
            .checked_sub(Duration::from_secs(86400 * 2))
            .unwrap()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis();

        // Stale versions, where 1.0.0 is being reinstalled (`--force`)
        sandbox.create_file(
            ".proto/tools/protostar/1.0.0/.last-used",
            stale_time.to_string(),
        );
        sandbox.create_file(
            ".proto/tools/protostar/2.0.0/.last-used",
            stale_time.to_string(),
        );

        // Untracked versions, where 3.0.0 is being installed
        sandbox.create_file(".proto/tools/protostar/3.0.0/file", "");
        sandbox.create_file(".proto/tools/protostar/4.0.0/file", "");

        // Installs hold a lock on the version's temp directory
        let lock_version = |version: &str| {
            sfs::lock_directory(
                sandbox
                    .path()
                    .join(".proto/temp/protostar")
                    .join(hash::base64::from_bytes(version)),
            )
            .unwrap()
        };
        let _lock1 = lock_version("1.0.0");
        let _lock3 = lock_version("3.0.0");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("clean")
                    .arg("--yes")
                    .arg("tools")
                    .arg("--days")
                    .arg("1")
                    .timeout(Duration::from_mins(5));
            })
            .success();

        assert!(sandbox.path().join(".proto/tools/protostar/1.0.0").exists());
        assert!(!sandbox.path().join(".proto/tools/protostar/2.0.0").exists());
        assert!(
            sandbox
                .path()
                .join(".proto/tools/protostar/3.0.0/file")
                .exists()
        );
        assert!(!sandbox.path().join(".proto/tools/protostar/4.0.0").exists());
    }

    mod auto_clean {
        use super::*;

        // Auto-clean removes what `clean --days 30` would
        fn create_sandbox_with_stale_plugin() -> (ProtoSandbox, PathBuf) {
            let sandbox = create_empty_proto_sandbox();

            // Cleaning loads every configured tool, so disable the built-ins
            sandbox.create_file(
                ".prototools",
                r#"
[settings]
auto-clean = true
builtin-backends = false
builtin-tools = false
"#,
            );
            sandbox.create_file(".proto/plugins/stale_plugin.wasm", "{}");

            let plugin = sandbox.path().join(".proto/plugins/stale_plugin.wasm");

            fs::File::options()
                .write(true)
                .open(&plugin)
                .unwrap()
                .set_times(
                    fs::FileTimes::new()
                        .set_modified(days_ago(40))
                        .set_accessed(days_ago(40)),
                )
                .unwrap();

            (sandbox, plugin)
        }

        #[test]
        fn runs_after_status() {
            let (sandbox, plugin) = create_sandbox_with_stale_plugin();

            sandbox.run_bin(|cmd| {
                cmd.arg("status");
            });

            assert!(!plugin.exists());
        }

        // The shell hook runs `activate` on every prompt
        #[test]
        fn doesnt_run_after_activate() {
            let (sandbox, plugin) = create_sandbox_with_stale_plugin();

            for args in [
                vec!["activate", "bash"],
                vec!["activate", "bash", "--export"],
            ] {
                sandbox
                    .run_bin(|cmd| {
                        cmd.args(&args);
                    })
                    .success();
            }

            assert!(plugin.exists());
        }
    }
}

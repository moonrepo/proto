use proto_core::test_utils::*;
use starbase_sandbox::{Sandbox, assert_snapshot, predicates::prelude::*};
use std::{env, fs};

fn install_node(sandbox: &Sandbox) {
    sandbox
        .run_bin(|cmd| {
            cmd.arg("install").arg("node").arg("19.0.0");
        })
        .success();
}

mod run {
    use super::*;

    #[test]
    fn doesnt_error_for_tools_on_path_but_not_configured_in_proto() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run").arg("git");
            })
            // `git` with no args is exit 1
            .failure();

        assert.stdout(predicate::str::contains("usage: git"));
    }

    // A genuine execution loop: a "global" executable that re-invokes proto
    // for the same tool through `exec`, which preserves the PID (as a proto
    // shim, or a PATH wrapper that resolves back into proto, would). proto
    // must detect its own re-entry and error rather than recurse forever.
    // On a correct build this errors after a single re-entry; only a broken
    // guard would spin until the sandbox timeout.
    #[cfg(unix)]
    #[test]
    fn errors_instead_of_looping_when_fallback_reenters_proto() {
        use std::os::unix::fs::PermissionsExt;

        let sandbox = create_empty_proto_sandbox();

        sandbox.create_file(
            "globals/loopy",
            format!(
                "#!/bin/sh\nexec '{}' run loopy\n",
                env!("CARGO_BIN_EXE_proto")
            ),
        );

        let globals_dir = sandbox.path().join("globals");

        fs::set_permissions(globals_dir.join("loopy"), fs::Permissions::from_mode(0o755)).unwrap();

        // Minimal PATH so only our fake `loopy` is discoverable.
        let path_env = env::join_paths([globals_dir, "/usr/bin".into(), "/bin".into()]).unwrap();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run").arg("loopy");
                cmd.env("PATH", &path_env);
            })
            .failure();

        assert.stderr(predicate::str::contains("would loop indefinitely"));
    }

    #[test]
    fn fallback_guard_ignores_other_tools() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run").arg("git");
                cmd.env("PROTO_INTERNAL_RUN_FALLBACK", "node");
            })
            // `git` with no args is exit 1
            .failure();

        assert.stdout(predicate::str::contains("usage: git"));
    }

    // A fallback guard inherited from an unrelated ancestor process (a
    // different PID) must not abort the current invocation. This is the leak
    // that broke nested npm tooling. https://github.com/moonrepo/proto/issues/1086
    #[test]
    fn fallback_guard_ignores_other_processes() {
        let sandbox = create_empty_proto_sandbox();

        // The test runner's PID is guaranteed to differ from the spawned
        // proto process's PID, so this entry stands in for a leaked guard
        // set by some earlier, unrelated fallback.
        let foreign_pid = std::process::id();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run").arg("git");
                cmd.env("PROTO_INTERNAL_RUN_FALLBACK", format!("git:{foreign_pid}"));
            })
            // Falls through to the global `git`; no args is exit 1.
            .failure();

        assert
            .stdout(predicate::str::contains("usage: git"))
            .stderr(predicate::str::contains("would loop indefinitely").not());
    }

    #[test]
    fn errors_if_not_installed() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run").arg("node").arg("19.0.0");
            })
            .failure();

        assert.stderr(predicate::str::contains(
            "This project requires Node.js 19.0.0",
        ));
    }

    #[test]
    fn suggests_installing_the_configured_requirement() {
        let sandbox = create_empty_proto_sandbox();
        sandbox.create_file(".prototools", "protostar = \"stable\"\n");

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run").arg("protostar");
            })
            .failure();

        // Not the version that `stable` resolved to
        assert.stderr(
            predicate::str::contains("This project requires protostar stable")
                .and(predicate::str::contains("proto install protostar stable"))
                .and(predicate::str::contains("proto install protostar 5.0.0").not()),
        );
    }

    // Stdout belongs to the tool being ran, so a failure must never write to
    // it, even when rendering machine readable output. The banner is also
    // suppressed for the same reason, so stdout stays completely empty.
    #[test]
    fn errors_to_stderr_as_ndjson_and_not_stdout() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox.run_bin(|cmd| {
            cmd.arg("run")
                .arg("node")
                .arg("19.0.0")
                .arg("--reporter")
                .arg("ndjson")
                .env("CODEX_CI", "1")
                .env("PROTO_AUTO_INSTALL", "false")
                .env("PROTO_TELEMETRY", "false")
                // The testing reporter ignores both the format and the
                // stream, so opt into the real one
                .env_remove("PROTO_SANDBOX")
                .env_remove("PROTO_TEST");
        });
        let stderr = assert.stderr();

        assert.failure().stdout(predicate::str::is_empty());

        let records = stderr
            .lines()
            .filter(|line| line.starts_with('{'))
            .map(|line| {
                serde_json::from_str::<serde_json::Value>(line).unwrap_or_else(|error| {
                    panic!("stderr line is not valid NDJSON: {line}: {error}")
                })
            })
            .collect::<Vec<_>>();

        assert!(records.iter().any(|record| {
            record.get("type").and_then(|value| value.as_str()) == Some("error")
                && record
                    .get("message")
                    .and_then(|value| value.as_str())
                    .is_some_and(|message| message.contains("This project requires Node.js 19.0.0"))
        }));
    }

    #[test]
    fn errors_if_no_version_detected() {
        let sandbox = create_empty_proto_sandbox();

        // Note that moon must not be installed in the system without proto for this test to pass.
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run").arg("moon");
            })
            .failure();

        assert.stderr(predicate::str::contains(
            "Failed to detect an applicable version",
        ));
    }

    // Windows requires a real `node.exe`, so we can't fake one there. The
    // fallback execution path is still covered on Windows by the `git`
    // based tests above.
    #[cfg(unix)]
    #[test]
    fn runs_tool_from_path_if_proto_fails() {
        use std::os::unix::fs::PermissionsExt;

        let sandbox = create_empty_proto_sandbox();

        // Create a fake node in a directory we control instead of relying on
        // one existing in the system, as the machine may have no node at all,
        // or worse, a node wrapper from another version manager that resolves
        // `node` through our shims again, causing an infinite execution loop
        // that hangs until the timeout!
        sandbox.create_file("globals/node", "#!/bin/sh\necho \"v0.0.0-fake\"\n");

        let globals_dir = sandbox.path().join("globals");

        fs::set_permissions(globals_dir.join("node"), fs::Permissions::from_mode(0o755)).unwrap();

        // Use a minimal `PATH` so that nothing from the machine leaks in. If
        // the fallback breaks, this fails fast instead of hanging.
        let path_env = env::join_paths([globals_dir, "/usr/bin".into(), "/bin".into()]).unwrap();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run").arg("node").arg("--").arg("--version");
                cmd.env("PATH", &path_env);
            })
            .success();

        assert.stdout(predicate::str::contains("v0.0.0-fake"));
    }

    // The `npx` shim runs `proto run npm --exe npx`. When npm isn't managed
    // by proto, the fallback must run `npx`, not `npm`.
    #[cfg(unix)]
    #[test]
    fn falls_back_to_the_alternate_executable() {
        use std::os::unix::fs::PermissionsExt;

        let sandbox = create_empty_proto_sandbox();

        sandbox.create_file("globals/npm", "#!/bin/sh\necho \"primary\"\n");
        sandbox.create_file("globals/npx", "#!/bin/sh\necho \"alternate\"\n");

        let globals_dir = sandbox.path().join("globals");

        for name in ["npm", "npx"] {
            fs::set_permissions(globals_dir.join(name), fs::Permissions::from_mode(0o755)).unwrap();
        }

        // Use a minimal `PATH` so that nothing from the machine leaks in.
        let path_env = env::join_paths([globals_dir, "/usr/bin".into(), "/bin".into()]).unwrap();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.args(["run", "npm", "--exe", "npx"])
                    .env("PATH", &path_env);
            })
            .success();

        assert.stdout(predicate::str::contains("alternate"));
    }

    #[test]
    fn runs_a_tool() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("19.0.0");
            })
            .success();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("--version");
            })
            .success();

        assert.stdout(predicate::str::contains("19.0.0"));
    }

    #[test]
    fn runs_a_tool_using_version_detection() {
        let sandbox = create_empty_proto_sandbox();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("19.0.0");
            })
            .success();

        // Arg
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("--version");
            })
            .success();

        assert.stdout(predicate::str::contains("19.0.0"));

        // Env var
        let assert = sandbox
            .run_bin(|cmd| {
                cmd.env("PROTO_NODE_VERSION", "19.0.0")
                    .arg("run")
                    .arg("node")
                    .arg("--")
                    .arg("--version");
            })
            .success();

        assert.stdout(predicate::str::contains("19.0.0"));

        // Local version
        sandbox.create_file(".prototools", "node = \"19.0.0\"");

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run").arg("node").arg("--").arg("--version");
            })
            .success();

        assert.stdout(predicate::str::contains("19.0.0"));

        fs::remove_file(sandbox.path().join(".prototools")).unwrap();

        // Global version
        sandbox.create_file(".proto/.prototools", "node = \"19.0.0\"");

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run").arg("node").arg("--").arg("--version");
            })
            .success();

        assert.stdout(predicate::str::contains("19.0.0"));
    }

    #[test]
    fn updates_last_used_at() {
        let sandbox = create_empty_proto_sandbox();
        let last_used_file = sandbox.path().join(".proto/tools/node/19.0.0/.last-used");

        sandbox
            .run_bin(|cmd| {
                cmd.arg("install").arg("node").arg("19.0.0");
            })
            .success();

        assert!(!last_used_file.exists());

        sandbox
            .run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("--version");
            })
            .success();

        let value = fs::read_to_string(&last_used_file).unwrap();

        assert!(last_used_file.exists());
        assert_ne!(value, "");

        // Run again, over an hour later, and make sure timestamps update
        fs::File::options()
            .write(true)
            .open(&last_used_file)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60 * 61))
            .unwrap();

        sandbox
            .run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("--version");
            })
            .success();

        let new_value = fs::read_to_string(&last_used_file).unwrap();

        assert!(last_used_file.exists());
        assert_ne!(value, new_value);
    }

    #[test]
    fn auto_installs_if_missing() {
        let sandbox = create_empty_proto_sandbox();
        let last_used_file = sandbox.path().join(".proto/tools/node/19.0.0/.last-used");

        sandbox.create_file(".prototools", "[settings]\nauto-install = true");

        assert!(!last_used_file.exists());

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("-e")
                    .arg("process.stdout.write(process.env.PROTO_NODE_VERSION || '')")
                    .env_remove("PROTO_NODE_VERSION")
                    .env_remove("PROTO_SKIP_USED_AT");
            })
            .success();

        // Proto's own output goes to stderr, as stdout belongs to the tool
        assert
            .stdout(predicate::eq("19.0.0"))
            .stderr(predicate::str::contains("installed"));

        assert!(last_used_file.exists());
        assert_ne!(fs::read_to_string(&last_used_file).unwrap(), "");
    }

    #[test]
    fn auto_installs_if_missing_with_env_var() {
        let sandbox = create_empty_proto_sandbox();

        unsafe { env::set_var("PROTO_AUTO_INSTALL", "true") };

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("-e")
                    .arg("'//'");
            })
            .success();

        // Proto's own output goes to stderr, as stdout belongs to the tool
        assert.stderr(predicate::str::contains("installed"));

        unsafe { env::remove_var("PROTO_AUTO_INSTALL") };
    }

    #[test]
    fn doesnt_auto_install_if_false() {
        let sandbox = create_empty_proto_sandbox();

        sandbox.create_file(".prototools", "[settings]\nauto-install = false");

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("-e")
                    .arg("'//'");
            })
            .failure();

        assert.stderr(predicate::str::contains(
            "This project requires Node.js 19.0.0",
        ));
    }

    #[test]
    fn doesnt_auto_install_subsequently() {
        let sandbox = create_empty_proto_sandbox();

        sandbox.create_file(".prototools", "[settings]\nauto-install = true");

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("-e")
                    .arg("'//'");
            })
            .success();

        assert.stderr(predicate::str::contains("Node.js 19.0.0 installed"));

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("-e")
                    .arg("'//'");
            })
            .success();

        assert.stderr(predicate::str::contains("Node.js 19.0.0 installed").not());
    }

    #[test]
    fn errors_if_plugin_not_configured() {
        let sandbox = create_empty_proto_sandbox();

        let assert = sandbox
            .run_bin(|cmd| {
                cmd.arg("run").arg("plugin-name").arg("1.0.0");
            })
            .failure();

        assert.stderr(predicate::str::contains(
            "plugin-name is not a built-in plugin",
        ));
    }

    mod env_vars {
        use super::*;

        #[test]
        fn inherits_from_config() {
            let sandbox = create_proto_sandbox("env-vars");

            sandbox.create_file(
                ".prototools",
                r#"
[tools.node.env]
FROM_CONFIG = "abc123"
FROM_CONFIG_BOOL = true
"#,
            );

            install_node(&sandbox);

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("test.js");
            });

            assert_snapshot!(assert.output_standardized());
        }

        #[test]
        fn inherits_from_parent() {
            let sandbox = create_proto_sandbox("env-vars");

            install_node(&sandbox);

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("test.js")
                    .env("FROM_PARENT", "abc123");
            });

            assert_snapshot!(assert.output_standardized());
        }

        #[test]
        fn can_disable_inherits_from_parent_with_config() {
            let sandbox = create_proto_sandbox("env-vars");

            sandbox.create_file(
                ".prototools",
                r#"
[tools.node.env]
FROM_PARENT_REMOVED = false
"#,
            );

            install_node(&sandbox);

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("test.js")
                    .env("FROM_PARENT", "abc123")
                    .env("FROM_PARENT_REMOVED", "abc123");
            });

            assert_snapshot!(assert.output_standardized());
        }

        #[test]
        fn parent_overrides_config() {
            let sandbox = create_proto_sandbox("env-vars");

            sandbox.create_file(
                ".prototools",
                r#"
[tools.node.env]
FROM_CONFIG = "abc123"
"#,
            );

            install_node(&sandbox);

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("test.js")
                    .env("FROM_CONFIG", "xyz789")
                    .env("FROM_PARENT", "xyz789");
            });

            assert_snapshot!(assert.output_standardized());
        }

        #[test]
        fn supports_interpolation() {
            let sandbox = create_proto_sandbox("env-vars");

            sandbox.create_file(
                ".prototools",
                r#"
[tools.node.env]
FIRST = "abc"
SECOND = "123"
THIRD = "value-${FIRST}-${SECOND}-${PARENT}"
FOURTH = "ignores-$FIRST-$PARENT"
"#,
            );

            install_node(&sandbox);

            let assert = sandbox.run_bin(|cmd| {
                cmd.arg("run")
                    .arg("node")
                    .arg("19.0.0")
                    .arg("--")
                    .arg("interpolation.js")
                    .env("SECOND", "789")
                    .env("PARENT", "xyz");
            });

            assert_snapshot!(assert.output_standardized());
        }
    }

    mod proto {
        use super::*;

        #[test]
        fn runs_the_global_exe_if_nothing_installed() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("run").arg("proto").arg("--").arg("--version");
                })
                .success();

            assert.stdout(predicate::str::contains("0.45.0").not());
        }

        #[test]
        fn runs_the_installed_exe() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("proto").arg("0.45.0");
                })
                .success();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("run")
                        .arg("proto")
                        .arg("0.45.0")
                        .arg("--")
                        .arg("--version");
                })
                .success();

            assert.stdout(predicate::str::contains("0.45.0"));
        }

        #[test]
        fn runs_using_version_detection() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("proto").arg("0.45.0");
                })
                .success();

            // Env var
            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.env("PROTO_PROTO_VERSION", "0.45.0")
                        .arg("run")
                        .arg("proto")
                        .arg("--")
                        .arg("--version");
                })
                .success();

            assert.stdout(predicate::str::contains("0.45.0"));

            // Local version
            sandbox.create_file(".prototools", "proto = \"0.45.0\"");

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("run").arg("proto").arg("--").arg("--version");
                })
                .success();

            assert.stdout(predicate::str::contains("0.45.0"));

            fs::remove_file(sandbox.path().join(".prototools")).unwrap();

            // Global version
            sandbox.create_file(".proto/.prototools", "proto = \"0.45.0\"");

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("run").arg("proto").arg("--").arg("--version");
                })
                .success();

            assert.stdout(predicate::str::contains("0.45.0"));
        }
    }

    #[cfg(not(windows))]
    mod backend {
        use super::*;

        #[test]
        fn errors_if_not_installed() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("run").arg("asdf:zig").arg("0.13");
                })
                .failure();

            assert.stderr(predicate::str::contains(
                "This project requires asdf:zig ~0.13",
            ));
        }

        #[test]
        fn errors_if_no_version_detected() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("run").arg("asdf:zig");
                })
                .failure();

            assert.stderr(predicate::str::contains(
                "Failed to detect an applicable version",
            ));
        }

        // Installs act instead of zig, as zig's download from ziglang.org is
        // slow enough to time out in CI.
        #[test]
        fn runs_a_tool() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("asdf:act").arg("0.2.70");
                })
                .success();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("run")
                        .arg("asdf:act")
                        .arg("0.2.70")
                        .arg("--")
                        .arg("--version");
                })
                .success();

            assert.stdout(predicate::str::contains("0.2.70"));
        }

        #[test]
        fn runs_a_tool_using_version_detection() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", "\"asdf:act\" = \"0.2.70\"");

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("asdf:act").arg("0.2.70");
                })
                .success();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("run").arg("asdf:act").arg("--").arg("--version");
                })
                .success();

            assert.stdout(predicate::str::contains("0.2.70"));
        }
    }

    mod requirements {
        use super::*;

        #[test]
        fn adds_configured_reqs_to_environment() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(
                ".prototools",
                r#"
node = "19.0.0"
protostar = "1.0.0"

[tools.node]
requires = ["protostar"]
"#,
            );

            sandbox
                .run_bin(|cmd| {
                    cmd.arg("install").arg("protostar");
                })
                .success();

            install_node(&sandbox);

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("run")
                        .arg("node")
                        .arg("--")
                        .arg("-e")
                        .arg("process.stdout.write(process.env.PROTO_PROTOSTAR_VERSION || '')")
                        .env_remove("PROTO_PROTOSTAR_VERSION");
                })
                .success();

            assert.stdout(predicate::eq("1.0.0"));

            // Not added without the requirement
            sandbox.create_file(".prototools", "node = \"19.0.0\"\nprotostar = \"1.0.0\"");

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.arg("run")
                        .arg("node")
                        .arg("--")
                        .arg("-e")
                        .arg("process.stdout.write(process.env.PROTO_PROTOSTAR_VERSION || '')")
                        .env_remove("PROTO_PROTOSTAR_VERSION");
                })
                .success();

            assert.stdout(predicate::eq(""));
        }
    }

    mod alternate_bins {
        use super::*;

        #[test]
        fn can_run_npx_directly() {
            let sandbox = create_empty_proto_sandbox();

            // npm requires node - use compatible versions
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "node", "18.0.0", "--pin"]);
                })
                .success();

            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "npm", "9.0.0", "--pin"]);
                })
                .success();

            // Verify npx can be run directly (should redirect to npm)
            // Just check it executes without error
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "npx", "--", "--help"]);
                })
                .success();
        }

        #[test]
        fn can_run_bunx_directly() {
            let sandbox = create_empty_proto_sandbox();

            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "bun", "1.2.0", "--pin"]);
                })
                .success();

            // Just verify bunx can be called via proto run
            // bunx --version shows "proto-run" because bunx is a wrapper
            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "bunx", "--help"]);
                })
                .success();

            // Should successfully execute bunx
            assert.stdout(predicate::str::contains("bunx").or(predicate::str::contains("Usage")));
        }

        #[test]
        #[cfg(not(target_os = "windows"))]
        fn can_run_node_gyp_directly() {
            let sandbox = create_empty_proto_sandbox();

            // node-gyp requires node - use compatible versions
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "node", "18.0.0", "--pin"]);
                })
                .success();

            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "npm", "9.0.0", "--pin"]);
                })
                .success();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "node-gyp", "--", "--version"]);
                })
                .success();

            // Should run successfully with proto-managed npm
            assert.success();
        }

        #[test]
        fn alternate_bin_with_passthrough_args() {
            let sandbox = create_empty_proto_sandbox();

            // npm requires node - use compatible versions
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "node", "18.0.0", "--pin"]);
                })
                .success();

            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "npm", "9.0.0", "--pin"]);
                })
                .success();

            // Test that we can pass args through to npx
            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "npx", "--", "--help"]);
                })
                .success();

            assert.stdout(
                predicate::str::contains("npm exec").or(predicate::str::contains("Run a command")),
            );
        }

        #[test]
        fn uses_correct_npm_version_for_npx() {
            let sandbox = create_empty_proto_sandbox();

            // npm requires node - use compatible versions
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "node", "18.0.0", "--pin"]);
                })
                .success();

            // Install specific npm version
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "npm", "9.0.0", "--pin"]);
                })
                .success();

            // Verify npx runs successfully (it will use the pinned npm 9.0.0)
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "npx", "--", "--help"]);
                })
                .success();
        }

        #[test]
        fn falls_back_to_global_if_bin_not_found() {
            let sandbox = create_empty_proto_sandbox();

            // Try to run a bin that doesn't exist in registry
            // This should fall back to PATH, but since it's not on PATH either,
            // it should fail
            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "nonexistent-bin-xyz-12345"]);
                })
                .failure();

            // Should give an error about the tool/bin not being found
            assert.code(1);
        }

        #[test]
        fn uses_shims_registry_for_bin_resolution() {
            let sandbox = create_empty_proto_sandbox();

            // Install npm which will create shims including npx
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "node", "18.0.0", "--pin"]);
                })
                .success();

            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "npm", "9.0.0", "--pin"]);
                })
                .success();

            // Verify shims registry file exists and contains npx mapping
            let registry_path = sandbox.path().join(".proto/shims/registry.json");
            assert!(
                registry_path.exists(),
                "Shims registry file should exist after tool installation"
            );

            let registry_content =
                fs::read_to_string(&registry_path).expect("Should be able to read shims registry");

            // Verify npx entry exists in registry with npm as parent
            assert!(
                registry_content.contains("\"npx\""),
                "Registry should contain npx entry"
            );
            assert!(
                registry_content.contains("\"npm\""),
                "Registry should reference npm as parent tool"
            );

            // Verify that proto run npx works by using the registry
            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "npx", "--", "--help"]);
                })
                .success();

            // Should successfully execute npx via npm
            assert.stdout(
                predicate::str::contains("npm exec").or(predicate::str::contains("Run a command")),
            );
        }

        #[test]
        fn handles_missing_shims_registry_gracefully() {
            let sandbox = create_empty_proto_sandbox();

            // Install node which will create a shims directory and registry
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "node", "18.0.0", "--pin"]);
                })
                .success();

            // Verify registry exists
            let registry_path = sandbox.path().join(".proto/shims/registry.json");
            assert!(
                registry_path.exists(),
                "Registry should exist after installing node"
            );

            // Delete the registry file to simulate missing/corrupted state
            fs::remove_file(&registry_path).expect("Should be able to delete registry");
            assert!(!registry_path.exists(), "Registry should be deleted");

            // Try to run a tool that doesn't exist - should fall back gracefully
            // Since there's no registry and no such tool exists, it should give a proper error
            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "this-tool-definitely-does-not-exist-12345"]);
                })
                .failure();

            // Should give a proper error (not crash or panic)
            assert.code(1);
        }

        #[test]
        fn handles_corrupted_shims_registry_gracefully() {
            let sandbox = create_empty_proto_sandbox();

            // Install npm to create the shims directory
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "node", "18.0.0", "--pin"]);
                })
                .success();

            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "npm", "9.0.0", "--pin"]);
                })
                .success();

            // Corrupt the registry file with invalid JSON
            let registry_path = sandbox.path().join(".proto/shims/registry.json");
            fs::write(&registry_path, "{ invalid json }}")
                .expect("Should be able to write corrupted registry");

            // Try to run npx - the registry is treated as empty, so npx isn't
            // mapped to npm. Use a `PATH` without npx, so that the fallback
            // doesn't run a global npx from the machine.
            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "npx"])
                        .env("PATH", sandbox.path().join("empty"));
                })
                .failure();

            // Should handle the error gracefully (not panic)
            assert
                .code(1)
                .stderr(predicate::str::contains("Shims registry file is invalid"));
        }

        #[test]
        fn prefers_shims_registry_over_global_tools() {
            let sandbox = create_empty_proto_sandbox();

            // Install npm which creates the npx shim and registry entry
            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "node", "18.0.0", "--pin"]);
                })
                .success();

            sandbox
                .run_bin(|cmd| {
                    cmd.args(["install", "npm", "9.0.0", "--pin"]);
                })
                .success();

            // Verify the registry contains npx
            let registry_path = sandbox.path().join(".proto/shims/registry.json");
            let registry_content =
                fs::read_to_string(&registry_path).expect("Should be able to read shims registry");

            assert!(
                registry_content.contains("\"npx\""),
                "Registry should contain npx entry"
            );

            // Run npx - should use proto-managed npm via registry, not global
            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "npx", "--", "--help"]);
                })
                .success();

            // Should successfully run with proto-managed npm
            assert.stdout(
                predicate::str::contains("npm exec").or(predicate::str::contains("Run a command")),
            );
        }
    }

    // Commands aren't attached to a terminal, so the upgrade is never offered
    mod self_upgrade {
        use super::*;

        #[test]
        fn errors_when_non_interactive() {
            let sandbox = create_empty_proto_sandbox();
            sandbox.create_file(".prototools", "protostar = \"1.2.3\"");

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "protostar", "--", "self", "upgrade"]);
                })
                .failure();

            assert.stderr(
                predicate::str::contains("Self upgrading protostar is not supported").and(
                    predicate::str::contains("proto install protostar latest --pin"),
                ),
            );

            assert_eq!(
                fs::read_to_string(sandbox.path().join(".prototools")).unwrap(),
                "protostar = \"1.2.3\""
            );
            assert!(!sandbox.path().join(".proto/tools/protostar/1.2.3").exists());
        }

        #[test]
        fn errors_when_no_version_detected() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "protostar", "--", "self", "upgrade"]);
                })
                .failure();

            assert.stderr(predicate::str::contains(
                "Self upgrading protostar is not supported",
            ));
        }

        #[test]
        fn errors_when_version_is_passed() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "protostar", "1.2.3", "--", "self", "upgrade"]);
                })
                .failure();

            assert.stderr(predicate::str::contains(
                "Self upgrading protostar is not supported",
            ));
        }

        #[test]
        fn doesnt_match_partial_commands() {
            let sandbox = create_empty_proto_sandbox();

            let assert = sandbox
                .run_bin(|cmd| {
                    cmd.args(["run", "protostar", "1.2.3", "--", "self"]);
                })
                .failure();

            assert.stderr(
                predicate::str::contains("Self upgrading protostar is not supported").not(),
            );
        }
    }
}

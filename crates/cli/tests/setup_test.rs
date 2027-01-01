// Windows resolves the home directory without `HOME`, and also updates the
// system `PATH` during setup
#[cfg(unix)]
mod setup {
    use proto_core::test_utils::*;
    use starbase_sandbox::assert_cmd::Command;
    use starbase_sandbox::predicates::prelude::*;
    use starbase_sandbox::{Sandbox, SandboxAssert};
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};

    const PROTO_HOME_SETUP: &str = "set -gx PROTO_HOME \"$HOME/.proto\";\n";

    const PROTO_SETUP: &str = "set -gx PROTO_HOME \"$HOME/.proto\";\nset -gx PATH \"$PROTO_HOME/shims\" \"$PROTO_HOME/bin\" $PATH;\n";

    const PATH_SETUP: &str = "set -gx PATH \"$PROTO_HOME/shims\" \"$PROTO_HOME/bin\" $PATH;";

    const POSIX_PROTO_HOME_SETUP: &str = "export PROTO_HOME=\"$HOME/.proto\";\n";

    const POSIX_PROTO_SETUP: &str = "export PROTO_HOME=\"$HOME/.proto\";\nexport PATH=\"$PROTO_HOME/shims:$PROTO_HOME/bin:$PATH\";\n";

    const POSIX_PATH_SETUP: &str = "export PATH=\"$PROTO_HOME/shims:$PROTO_HOME/bin:$PATH\";";

    fn run_fish_setup(sandbox: &Sandbox, handler: impl FnOnce(&mut Command)) -> SandboxAssert<'_> {
        run_base_setup(sandbox, "fish", |cmd| {
            cmd.arg("--no-modify-path");

            handler(cmd);
        })
    }

    fn run_base_setup<'s>(
        sandbox: &'s Sandbox,
        shell: &str,
        handler: impl FnOnce(&mut Command),
    ) -> SandboxAssert<'s> {
        sandbox.run_bin(|cmd| {
            cmd.arg("setup")
                .arg("--shell")
                .arg(shell)
                .arg("--yes")
                .env("HOME", sandbox.path().join(".home"))
                // Otherwise setup is skipped, as proto is already on PATH
                .env("PATH", "/usr/bin:/bin")
                .env_remove("XDG_CONFIG_HOME")
                .env_remove("ZDOTDIR")
                .env_remove("PROTO_SHELL_PROFILE")
                .env_remove("PROTO_NO_MODIFY_PROFILE")
                .env_remove("PROTO_NO_MODIFY_PATH");

            handler(cmd);
        })
    }

    fn fish_dir(sandbox: &Sandbox) -> PathBuf {
        sandbox.path().join(".home/.config/fish")
    }

    fn read_file(path: &Path) -> String {
        fs::read_to_string(path).unwrap()
    }

    fn write_file(path: &Path, content: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn preferred_profile(sandbox: &Sandbox) -> PathBuf {
        read_file(&sandbox.path().join(".proto/profile")).into()
    }

    #[test]
    fn sets_up_config_fish_by_default() {
        let sandbox = create_empty_proto_sandbox();
        let config_path = fish_dir(&sandbox).join("config.fish");

        run_fish_setup(&sandbox, |_| {}).success();

        let config = read_file(&config_path);

        assert!(config.contains("set -gx PROTO_HOME"));
        assert!(config.contains("set -gx PATH \"$PROTO_HOME/shims\" \"$PROTO_HOME/bin\" $PATH;"));
        assert!(!fish_dir(&sandbox).join("conf.d/proto.fish").exists());
        assert_eq!(preferred_profile(&sandbox), config_path);
    }

    #[test]
    fn sets_up_missing_profile_from_env_var() {
        let sandbox = create_empty_proto_sandbox();
        let conf_path = fish_dir(&sandbox).join("conf.d/proto.fish");

        run_fish_setup(&sandbox, |cmd| {
            cmd.env("PROTO_SHELL_PROFILE", &conf_path);
        })
        .success();

        assert!(read_file(&conf_path).contains("set -gx PROTO_HOME"));
        assert!(!fish_dir(&sandbox).join("config.fish").exists());
        assert_eq!(preferred_profile(&sandbox), conf_path);
    }

    #[test]
    fn keeps_using_conf_d_when_already_set_up() {
        let sandbox = create_empty_proto_sandbox();
        let config_path = fish_dir(&sandbox).join("config.fish");
        let conf_path = fish_dir(&sandbox).join("conf.d/proto.fish");

        write_file(&config_path, "# mine\n");
        write_file(&conf_path, PROTO_SETUP);

        run_fish_setup(&sandbox, |_| {}).success();

        // Neither file is set up again
        assert_eq!(read_file(&config_path), "# mine\n");
        assert_eq!(read_file(&conf_path), PROTO_SETUP);
        assert_eq!(preferred_profile(&sandbox), conf_path);
    }

    #[test]
    fn keeps_using_config_fish_when_already_set_up() {
        let sandbox = create_empty_proto_sandbox();
        let config_path = fish_dir(&sandbox).join("config.fish");

        write_file(&config_path, PROTO_SETUP);

        run_fish_setup(&sandbox, |_| {}).success();

        assert_eq!(read_file(&config_path), PROTO_SETUP);
        assert!(!fish_dir(&sandbox).join("conf.d/proto.fish").exists());
        assert_eq!(preferred_profile(&sandbox), config_path);
    }

    #[test]
    fn finds_conf_d_in_xdg_config_home() {
        let sandbox = create_empty_proto_sandbox();
        let xdg_dir = sandbox.path().join(".xdg");
        let config_path = xdg_dir.join("fish/config.fish");
        let conf_path = xdg_dir.join("fish/conf.d/proto.fish");

        write_file(&config_path, "# mine\n");
        write_file(&conf_path, PROTO_SETUP);

        run_fish_setup(&sandbox, |cmd| {
            cmd.env("XDG_CONFIG_HOME", &xdg_dir);
        })
        .success();

        assert_eq!(read_file(&config_path), "# mine\n");
        assert_eq!(read_file(&conf_path), PROTO_SETUP);
        assert_eq!(preferred_profile(&sandbox), conf_path);
    }

    #[test]
    fn reports_a_profile_that_is_already_set_up() {
        let sandbox = create_empty_proto_sandbox();
        let config_path = fish_dir(&sandbox).join("config.fish");

        write_file(&config_path, PROTO_SETUP);

        run_fish_setup(&sandbox, |_| {})
            .success()
            .stdout(predicate::str::contains("is already set up"))
            .stdout(predicate::str::contains("updated the shell profile").not());

        assert_eq!(read_file(&config_path), PROTO_SETUP);
    }

    #[test]
    fn reports_an_updated_profile() {
        let sandbox = create_empty_proto_sandbox();

        run_fish_setup(&sandbox, |_| {})
            .success()
            .stdout(predicate::str::contains("updated the shell profile"))
            .stdout(predicate::str::contains("Launch a new terminal"));
    }

    #[test]
    fn adds_path_to_a_profile_that_only_sets_proto_home() {
        let sandbox = create_empty_proto_sandbox();
        let config_path = fish_dir(&sandbox).join("config.fish");

        write_file(&config_path, PROTO_HOME_SETUP);

        run_fish_setup(&sandbox, |_| {})
            .success()
            .stdout(predicate::str::contains("updated the shell profile"));

        let config = read_file(&config_path);

        // The existing `PROTO_HOME` is kept, and not set again
        assert!(config.starts_with(PROTO_HOME_SETUP));
        assert_eq!(config.matches("PROTO_HOME \"").count(), 1);
        assert!(config.ends_with(PATH_SETUP));
    }

    #[test]
    fn ignores_commented_lines() {
        let sandbox = create_empty_proto_sandbox();
        let config_path = fish_dir(&sandbox).join("config.fish");
        let commented = "# set -gx PROTO_HOME \"$HOME/.proto\";\n  # set -gx PATH \"$PROTO_HOME/shims\" $PATH;\n";

        write_file(&config_path, commented);

        run_fish_setup(&sandbox, |_| {}).success();

        let config = read_file(&config_path);

        assert!(config.starts_with(commented));
        assert!(config.contains("\nset -gx PROTO_HOME"));
        assert!(config.ends_with(PATH_SETUP));
    }

    #[test]
    fn prefers_a_profile_that_only_sets_proto_home() {
        let sandbox = create_empty_proto_sandbox();
        let config_path = fish_dir(&sandbox).join("config.fish");
        let conf_path = fish_dir(&sandbox).join("conf.d/proto.fish");

        write_file(&config_path, "# mine\n");
        write_file(&conf_path, PROTO_HOME_SETUP);

        run_fish_setup(&sandbox, |_| {}).success();

        assert_eq!(read_file(&config_path), "# mine\n");
        assert!(read_file(&conf_path).ends_with(PATH_SETUP));
        assert_eq!(preferred_profile(&sandbox), conf_path);
    }

    #[test]
    fn prints_exports_without_modifying_a_profile() {
        let sandbox = create_empty_proto_sandbox();

        // Without `--no-modify-path`, as there's no system path on Unix
        run_base_setup(&sandbox, "fish", |cmd| {
            cmd.arg("--no-modify-profile");
        })
        .success()
        .stdout(predicate::str::contains(
            "Add the following to your shell profile",
        ))
        .stdout(predicate::str::contains(PATH_SETUP))
        .stdout(predicate::str::contains("Launch a new terminal").not());

        assert!(!fish_dir(&sandbox).exists());
        assert!(!sandbox.path().join(".proto/profile").exists());
    }

    #[test]
    fn changes_nothing_without_prompts_when_on_path() {
        let sandbox = create_empty_proto_sandbox();
        let shims_dir = sandbox.path().join(".proto/shims");

        run_fish_setup(&sandbox, |cmd| {
            cmd.env("PATH", format!("{}:/usr/bin:/bin", shims_dir.display()));
        })
        .success()
        .stdout(predicate::str::contains("Successfully installed proto"))
        .stdout(predicate::str::contains("shell profile").not());

        assert!(!fish_dir(&sandbox).exists());
        assert!(!sandbox.path().join(".proto/profile").exists());
    }

    #[test]
    fn changes_nothing_without_a_terminal_when_on_path() {
        let sandbox = create_empty_proto_sandbox();
        let home_dir = sandbox.path().join(".home");
        let shims_dir = sandbox.path().join(".proto/shims");

        // Without `--yes`, and not in CI, so that only the terminal is missing
        sandbox
            .run_bin(|cmd| {
                cmd.args(["setup", "--shell", "zsh"])
                    .env("HOME", &home_dir)
                    .env("PATH", format!("{}:/usr/bin:/bin", shims_dir.display()))
                    .env_remove("ZDOTDIR")
                    .env_remove("PROTO_SHELL_PROFILE")
                    .env_remove("PROTO_YES")
                    .env("CI", "false");
            })
            .success()
            .stdout(predicate::str::contains("shell profile").not());

        assert!(!home_dir.join(".zshrc").exists());
        assert!(!sandbox.path().join(".proto/profile").exists());
    }

    #[test]
    fn uses_the_default_profile_without_a_terminal() {
        let sandbox = create_empty_proto_sandbox();
        let home_dir = sandbox.path().join(".home");
        let env_path = home_dir.join(".zshenv");

        write_file(&env_path, POSIX_PROTO_SETUP);

        // Prompts can't be shown, and would return the first profile instead
        sandbox
            .run_bin(|cmd| {
                cmd.args(["setup", "--shell", "zsh"])
                    .env("HOME", &home_dir)
                    .env("PATH", "/usr/bin:/bin")
                    .env_remove("ZDOTDIR")
                    .env_remove("PROTO_SHELL_PROFILE")
                    .env_remove("PROTO_YES")
                    .env("CI", "false");
            })
            .success();

        assert!(!home_dir.join(".zshrc").exists());
        assert_eq!(preferred_profile(&sandbox), env_path);
    }

    #[test]
    fn names_the_previous_profile_when_another_is_set_up() {
        let sandbox = create_empty_proto_sandbox();
        let config_path = fish_dir(&sandbox).join("config.fish");
        let conf_path = fish_dir(&sandbox).join("conf.d/proto.fish");

        run_fish_setup(&sandbox, |_| {})
            .success()
            .stdout(predicate::str::contains("is also set up in").not());

        let config = read_file(&config_path);

        run_fish_setup(&sandbox, |cmd| {
            cmd.env("PROTO_SHELL_PROFILE", &conf_path);
        })
        .success()
        .stdout(predicate::str::contains(format!(
            "proto is also set up in {}",
            config_path.display()
        )));

        // The previous profile isn't changed
        assert_eq!(read_file(&config_path), config);
        assert!(read_file(&conf_path).ends_with(PATH_SETUP));
        assert_eq!(preferred_profile(&sandbox), conf_path);
    }

    #[test]
    fn doesnt_name_the_previous_profile_when_its_the_same() {
        let sandbox = create_empty_proto_sandbox();

        run_fish_setup(&sandbox, |_| {}).success();
        run_fish_setup(&sandbox, |_| {})
            .success()
            .stdout(predicate::str::contains("is already set up"))
            .stdout(predicate::str::contains("is also set up in").not());
    }

    #[test]
    fn doesnt_name_a_previous_profile_that_is_no_longer_set_up() {
        let sandbox = create_empty_proto_sandbox();
        let config_path = fish_dir(&sandbox).join("config.fish");
        let conf_path = fish_dir(&sandbox).join("conf.d/proto.fish");

        run_fish_setup(&sandbox, |_| {}).success();

        write_file(&config_path, "# mine\n");

        run_fish_setup(&sandbox, |cmd| {
            cmd.env("PROTO_SHELL_PROFILE", &conf_path);
        })
        .success()
        .stdout(predicate::str::contains("is also set up in").not());
    }

    #[test]
    fn doesnt_name_the_previous_profile_when_its_a_symlink() {
        let sandbox = create_empty_proto_sandbox();
        let config_path = fish_dir(&sandbox).join("config.fish");
        let linked_file = sandbox.path().join("linked.fish");
        let linked_dir = sandbox.path().join("linked");

        run_fish_setup(&sandbox, |_| {}).success();

        symlink(&config_path, &linked_file).unwrap();
        symlink(fish_dir(&sandbox), &linked_dir).unwrap();

        for profile in [linked_file, linked_dir.join("config.fish")] {
            run_fish_setup(&sandbox, |cmd| {
                cmd.env("PROTO_SHELL_PROFILE", &profile);
            })
            .success()
            .stdout(predicate::str::contains("is already set up"))
            .stdout(predicate::str::contains("is also set up in").not());

            assert_eq!(preferred_profile(&sandbox), profile);
        }
    }

    /// Set up Zsh with `XDG_DATA_HOME` and the `handler`'s `PROTO_HOME`, which
    /// is given the sandbox, and assert the value that's written to the profile.
    fn assert_writes_proto_home(
        handler: impl FnOnce(&mut Command, &Path),
        expected: impl FnOnce(&Path) -> String,
    ) {
        let sandbox = create_empty_proto_sandbox();

        run_base_setup(&sandbox, "zsh", |cmd| {
            cmd.env("XDG_DATA_HOME", sandbox.path().join(".xdg"))
                // Otherwise `PROTO_HOME` is ignored for the sandbox's own
                .env_remove("PROTO_SANDBOX");

            handler(cmd, sandbox.path());
        })
        .success();

        assert_eq!(
            read_file(&sandbox.path().join(".home/.zshrc")),
            format!(
                "\n# proto\nexport PROTO_HOME={};\n{POSIX_PATH_SETUP}",
                expected(sandbox.path())
            )
        );
    }

    #[test]
    fn writes_the_default_proto_home_with_a_variable() {
        assert_writes_proto_home(
            |cmd, root| {
                cmd.env("PROTO_HOME", root.join(".home/.proto"));
            },
            |_| "\"$HOME/.proto\"".into(),
        );
    }

    #[test]
    fn writes_the_xdg_proto_home_as_a_full_path() {
        let expected = |root: &Path| root.join(".xdg/proto").display().to_string();

        assert_writes_proto_home(
            |cmd, root| {
                cmd.env("PROTO_HOME", root.join(".xdg/proto"));
            },
            expected,
        );

        assert_writes_proto_home(
            |cmd, _| {
                cmd.env_remove("PROTO_HOME");
            },
            expected,
        );

        assert_writes_proto_home(
            |cmd, _| {
                cmd.env("PROTO_HOME", "");
            },
            expected,
        );
    }

    #[test]
    fn writes_a_custom_proto_home_as_a_full_path() {
        assert_writes_proto_home(
            |cmd, root| {
                cmd.env("PROTO_HOME", root.join(".custom"));
            },
            |root| root.join(".custom").display().to_string(),
        );

        // Relative to the current directory, which is the sandbox
        assert_writes_proto_home(
            |cmd, _| {
                cmd.env("PROTO_HOME", ".custom");
            },
            |root| {
                root.canonicalize()
                    .unwrap()
                    .join(".custom")
                    .display()
                    .to_string()
            },
        );
    }

    /// Set up a shell whose home directory only has the `existing` files, and
    /// assert that only the `expected` file is changed.
    fn assert_sets_up_profile(shell: &str, existing: &[&str], expected: &str) {
        let sandbox = create_empty_proto_sandbox();
        let home_dir = sandbox.path().join(".home");

        for file in existing {
            write_file(&home_dir.join(file), "# mine\n");
        }

        run_base_setup(&sandbox, shell, |_| {}).success();

        for file in existing.iter().filter(|file| **file != expected) {
            assert_eq!(read_file(&home_dir.join(file)), "# mine\n");
        }

        assert!(read_file(&home_dir.join(expected)).ends_with(POSIX_PATH_SETUP));
        assert_eq!(preferred_profile(&sandbox), home_dir.join(expected));
    }

    /// Set up a shell that has a profile that only sets `PROTO_HOME`, and assert
    /// that the `expected` profile is set up instead.
    fn assert_skips_home_only_profile(shell: &str, home_only: &str, expected: &str) {
        let sandbox = create_empty_proto_sandbox();
        let home_only_path = sandbox.path().join(".home").join(home_only);
        let expected_path = sandbox.path().join(".home").join(expected);

        write_file(&home_only_path, POSIX_PROTO_HOME_SETUP);
        write_file(&expected_path, "# mine\n");

        run_base_setup(&sandbox, shell, |_| {}).success();

        assert_eq!(read_file(&home_only_path), POSIX_PROTO_HOME_SETUP);
        assert!(read_file(&expected_path).contains("\nexport PROTO_HOME="));
        assert!(read_file(&expected_path).ends_with(POSIX_PATH_SETUP));
        assert_eq!(preferred_profile(&sandbox), expected_path);
    }

    mod zsh {
        use super::*;

        /// Set up Zsh with a `.zshenv`, and assert which profile is set up.
        fn assert_sets_up_with_zshenv(
            content: &str,
            expected: &str,
            handler: impl FnOnce(&mut Command, &Path),
        ) {
            let sandbox = create_empty_proto_sandbox();
            let home_dir = sandbox.path().join(".home");
            let env_path = home_dir.join(".zshenv");
            let expected_path = home_dir.join(expected);

            write_file(&env_path, content);
            fs::create_dir_all(home_dir.join("zsh")).unwrap();

            run_base_setup(&sandbox, "zsh", |cmd| handler(cmd, &home_dir)).success();

            assert!(read_file(&expected_path).ends_with(POSIX_PATH_SETUP));
            assert_eq!(preferred_profile(&sandbox), expected_path);

            if expected_path == env_path {
                assert!(!home_dir.join(".zshrc").exists());
            } else {
                assert_eq!(read_file(&env_path), content);
            }
        }

        #[test]
        fn sets_up_zshenv_when_it_sets_zdotdir() {
            for content in [
                "ZDOTDIR=$HOME/zsh\n",
                "  export ZDOTDIR=\"$HOME/zsh\"\n",
                ": ${ZDOTDIR:=$HOME/zsh}\n",
            ] {
                assert_sets_up_with_zshenv(content, ".zshenv", |_, _| {});
            }
        }

        #[test]
        fn sets_up_zshrc_in_zdotdir_from_the_environment() {
            assert_sets_up_with_zshenv(
                "export ZDOTDIR=$HOME/zsh\n",
                "zsh/.zshrc",
                |cmd, home_dir| {
                    cmd.env("ZDOTDIR", home_dir.join("zsh"));
                },
            );
        }

        #[test]
        fn sets_up_zshrc_when_zshenv_only_mentions_zdotdir() {
            assert_sets_up_with_zshenv("# ZDOTDIR=$HOME/zsh\necho $ZDOTDIR\n", ".zshrc", |_, _| {});
        }

        #[test]
        fn skips_zshenv_when_it_only_sets_proto_home() {
            assert_skips_home_only_profile("zsh", ".zshenv", ".zshrc");
        }

        #[test]
        fn sets_up_zshrc_by_default() {
            assert_sets_up_profile("zsh", &[], ".zshrc");
        }

        #[test]
        fn sets_up_zshrc_when_only_zshenv_exists() {
            assert_sets_up_profile("zsh", &[".zshenv"], ".zshrc");
        }

        #[test]
        fn sets_up_zshrc_when_only_zprofile_exists() {
            assert_sets_up_profile("zsh", &[".zprofile"], ".zshrc");
        }

        #[test]
        fn keeps_using_zshenv_when_already_set_up() {
            let sandbox = create_empty_proto_sandbox();
            let home_dir = sandbox.path().join(".home");
            let env_path = home_dir.join(".zshenv");

            write_file(&env_path, POSIX_PROTO_SETUP);

            run_base_setup(&sandbox, "zsh", |_| {}).success();

            assert_eq!(read_file(&env_path), POSIX_PROTO_SETUP);
            assert!(!home_dir.join(".zshrc").exists());
            assert_eq!(preferred_profile(&sandbox), env_path);
        }

        #[test]
        fn diagnose_names_the_profile_that_setup_uses() {
            let sandbox = create_empty_proto_sandbox();
            let home_dir = sandbox.path().join(".home");

            write_file(&home_dir.join(".zshenv"), "# mine\n");

            let assert = sandbox.run_bin(|cmd| {
                cmd.args(["diagnose", "--shell", "zsh", "--json"])
                    .env("HOME", &home_dir)
                    .env_remove("ZDOTDIR")
                    .env_remove("PROTO_SHELL_PROFILE");
            });
            let output: serde_json::Value = serde_json::from_str(&assert.stdout()).unwrap();

            assert_eq!(
                output["shell_profile"].as_str().unwrap(),
                home_dir.join(".zshrc").to_str().unwrap()
            );
        }
    }

    mod bash {
        use super::*;

        // Terminals on macOS open login shells, which don't read `.bashrc`

        #[test]
        fn skips_a_profile_that_only_sets_proto_home() {
            if cfg!(target_os = "macos") {
                assert_skips_home_only_profile("bash", ".bashrc", ".bash_profile");
            } else {
                assert_skips_home_only_profile("bash", ".bash_profile", ".bashrc");
            }
        }

        #[test]
        fn sets_up_the_profile_that_terminals_read() {
            assert_sets_up_profile(
                "bash",
                &[".bash_profile", ".bashrc"],
                if cfg!(target_os = "macos") {
                    ".bash_profile"
                } else {
                    ".bashrc"
                },
            );
        }

        #[test]
        fn sets_up_the_profile_that_terminals_read_when_only_bashrc_exists() {
            assert_sets_up_profile(
                "bash",
                &[".bashrc"],
                if cfg!(target_os = "macos") {
                    ".profile"
                } else {
                    ".bashrc"
                },
            );
        }
    }
}

use proto_core::{ConfigMode, PinLocation, ProtoEnvironment};
use starbase_sandbox::create_empty_sandbox;
use std::path::Path;

fn create_env(sandbox_path: &Path, working_dir: &Path) -> ProtoEnvironment {
    let mut env = ProtoEnvironment::new_testing(sandbox_path).unwrap();
    env.working_dir = working_dir.to_path_buf();
    env
}

mod get_config_dir {
    use super::*;

    mod closest {
        use super::*;

        #[test]
        fn returns_working_dir_when_no_configs() {
            let sandbox = create_empty_sandbox();
            let cwd = sandbox.path().join("a/b/c");
            let env = create_env(sandbox.path(), &cwd);

            assert_eq!(env.get_config_dir(PinLocation::Closest).unwrap(), cwd);
        }

        #[test]
        fn returns_working_dir_when_it_has_a_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/b/c/.prototools", "");

            let cwd = sandbox.path().join("a/b/c");
            let env = create_env(sandbox.path(), &cwd);

            assert_eq!(env.get_config_dir(PinLocation::Closest).unwrap(), cwd);
        }

        #[test]
        fn returns_parent_dir_with_a_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/.prototools", "");

            let env = create_env(sandbox.path(), &sandbox.path().join("a/b/c"));

            assert_eq!(
                env.get_config_dir(PinLocation::Closest).unwrap(),
                sandbox.path().join("a")
            );
        }

        #[test]
        fn returns_closest_parent_dir_with_a_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");
            sandbox.create_file("a/b/.prototools", "");

            let env = create_env(sandbox.path(), &sandbox.path().join("a/b/c"));

            assert_eq!(
                env.get_config_dir(PinLocation::Closest).unwrap(),
                sandbox.path().join("a/b")
            );
        }

        #[test]
        fn prefers_working_dir_config_over_parents() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/.prototools", "");
            sandbox.create_file("a/b/c/.prototools", "");

            let cwd = sandbox.path().join("a/b/c");
            let env = create_env(sandbox.path(), &cwd);

            assert_eq!(env.get_config_dir(PinLocation::Closest).unwrap(), cwd);
        }

        #[test]
        fn ignores_env_config_when_env_active() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/.prototools.prod", "");

            let cwd = sandbox.path().join("a/b/c");
            let mut env = create_env(sandbox.path(), &cwd);
            env.env_mode = Some("prod".into());

            assert_eq!(env.get_config_dir(PinLocation::Closest).unwrap(), cwd);
        }

        #[test]
        fn returns_same_dir_regardless_of_env() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/.prototools", "");
            sandbox.create_file("a/b/.prototools.prod", "");

            let cwd = sandbox.path().join("a/b/c");

            for env_mode in [None, Some("prod".to_owned())] {
                let mut env = create_env(sandbox.path(), &cwd);
                env.env_mode = env_mode;

                assert_eq!(
                    env.get_config_dir(PinLocation::Closest).unwrap(),
                    sandbox.path().join("a")
                );
            }
        }

        #[test]
        fn returns_dir_with_both_base_and_env_configs() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".prototools", "");
            sandbox.create_file("a/.prototools", "");
            sandbox.create_file("a/.prototools.prod", "");

            let mut env = create_env(sandbox.path(), &sandbox.path().join("a/b/c"));
            env.env_mode = Some("prod".into());

            assert_eq!(
                env.get_config_dir(PinLocation::Closest).unwrap(),
                sandbox.path().join("a")
            );
        }

        #[test]
        fn ignores_env_config_when_env_not_active() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file("a/.prototools.prod", "");

            let cwd = sandbox.path().join("a/b/c");
            let env = create_env(sandbox.path(), &cwd);

            assert_eq!(env.get_config_dir(PinLocation::Closest).unwrap(), cwd);
        }

        #[test]
        fn ignores_global_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".proto/.prototools", "");

            let cwd = sandbox.path().join("a/b/c");
            let env = create_env(sandbox.path(), &cwd);

            assert_eq!(env.get_config_dir(PinLocation::Closest).unwrap(), cwd);
        }

        #[test]
        fn ignores_user_config() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".home/.prototools", "");

            let cwd = sandbox.path().join(".home/projects/a");
            let env = create_env(sandbox.path(), &cwd);

            assert_eq!(env.get_config_dir(PinLocation::Closest).unwrap(), cwd);
        }

        #[test]
        fn returns_parent_dir_within_user_dir() {
            let sandbox = create_empty_sandbox();
            sandbox.create_file(".home/.prototools", "");
            sandbox.create_file(".home/projects/.prototools", "");

            let env = create_env(sandbox.path(), &sandbox.path().join(".home/projects/a"));

            assert_eq!(
                env.get_config_dir(PinLocation::Closest).unwrap(),
                sandbox.path().join(".home/projects")
            );
        }
    }

    #[test]
    fn returns_static_dirs_for_other_locations() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file("a/.prototools", "");

        let cwd = sandbox.path().join("a/b/c");
        let env = create_env(sandbox.path(), &cwd);

        assert_eq!(env.get_config_dir(PinLocation::Local).unwrap(), cwd);
        assert_eq!(
            env.get_config_dir(PinLocation::Global).unwrap(),
            sandbox.path().join(".proto")
        );
        assert_eq!(
            env.get_config_dir(PinLocation::User).unwrap(),
            sandbox.path().join(".home")
        );
    }
}

mod config_mode {
    use super::*;
    use proto_core::{Id, PluginType, ProtoConfigEnvOptions, ProtoConfigFile, ToolContext};
    use starbase_sandbox::Sandbox;

    const GLOBAL: &str = r#"
protostar = "1.0.0"

[env]
SCOPE = "global"
GLOBAL_VAR = "global"

[plugins.tools]
global-tool = "file://./global.toml"

[settings]
auto-clean = true
telemetry = false

[shell.aliases]
global-alias = "echo global"

[tools.moonbase.aliases]
global-alias = "2.0.0"
"#;

    // The working directory is within the home directory,
    // so that the user config is also found
    fn create_mode_sandbox() -> Sandbox {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".proto/.prototools", GLOBAL);
        sandbox.create_file(
            ".home/.prototools",
            "moonstone = \"3.0.0\"\n\n[env]\nUSER_VAR = \"user\"\n",
        );
        sandbox.create_file(
            ".home/project/.prototools",
            r#"
moonbase = "2.0.0"

[env]
SCOPE = "local"
LOCAL_VAR = "local"

[settings]
telemetry = true
"#,
        );
        sandbox
    }

    fn create_mode_env(sandbox: &Sandbox, working_dir: &str, mode: ConfigMode) -> ProtoEnvironment {
        let mut env = create_env(sandbox.path(), &sandbox.path().join(working_dir));
        env.config_mode = mode;
        env
    }

    fn get_pinned_tools(env: &ProtoEnvironment) -> Vec<&str> {
        env.load_config()
            .unwrap()
            .versions
            .keys()
            .map(|context| context.id.as_str())
            .collect()
    }

    // Directories without a config have a file that doesn't exist
    fn get_paths<'a>(sandbox: &Sandbox, files: Vec<&'a ProtoConfigFile>) -> Vec<&'a Path> {
        files
            .into_iter()
            .filter(|file| file.exists)
            .map(|file| file.path.strip_prefix(sandbox.path()).unwrap())
            .collect()
    }

    #[test]
    fn upwards_inherits_global_config_without_versions() {
        let sandbox = create_mode_sandbox();
        let env = create_mode_env(&sandbox, ".home/project", ConfigMode::Upwards);
        let config = env.load_config().unwrap();

        assert!(config.settings.auto_clean);
        assert!(config.env.contains_key("GLOBAL_VAR"));
        assert!(config.shell.aliases.contains_key("global-alias"));
        assert!(config.plugins.tools.contains_key("global-tool"));
        assert!(
            config
                .get_tool_config(&ToolContext::new(Id::raw("moonbase")))
                .unwrap()
                .aliases
                .contains_key("global-alias")
        );

        assert_eq!(get_pinned_tools(&env), ["moonbase", "moonstone"]);
        assert!(!config.unknown.contains_key("protostar"));
    }

    #[test]
    fn upwards_overrides_global_config() {
        let sandbox = create_mode_sandbox();
        let env = create_mode_env(&sandbox, ".home/project", ConfigMode::Upwards);
        let config = env.load_config().unwrap();

        assert!(config.settings.telemetry);
        assert_eq!(config.env["SCOPE"].to_value().unwrap(), "local");
    }

    #[test]
    fn upwards_keeps_versions_when_working_dir_is_store() {
        let sandbox = create_mode_sandbox();
        let env = create_mode_env(&sandbox, ".proto", ConfigMode::Upwards);

        assert_eq!(get_pinned_tools(&env), ["protostar"]);
    }

    #[test]
    fn ignores_global_proto_pin_when_working_dir_is_in_store() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".proto/.prototools",
            "proto = \"0.60.0\"\nprotostar = \"1.0.0\"",
        );
        sandbox.create_file(".proto/tools/.gitkeep", "");

        for dir in [".proto", ".proto/tools"] {
            for mode in [ConfigMode::Upwards, ConfigMode::UpwardsGlobal] {
                let env = create_mode_env(&sandbox, dir, mode);

                assert_eq!(get_pinned_tools(&env), ["protostar"], "{dir} {mode}");
            }
        }
    }

    // The working directory is resolved by the OS, unlike the store
    #[cfg(unix)]
    #[test]
    fn ignores_global_proto_pin_when_store_is_symlinked() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file("real/.prototools", "proto = \"0.60.0\"");
        std::os::unix::fs::symlink(sandbox.path().join("real"), sandbox.path().join(".proto"))
            .unwrap();

        let working_dir = sandbox.path().join("real").canonicalize().unwrap();
        let mut env = create_env(sandbox.path(), &working_dir);
        env.config_mode = ConfigMode::Upwards;

        assert!(get_pinned_tools(&env).is_empty());
    }

    #[test]
    fn keeps_proto_pin_of_project() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".home/project/.prototools", "proto = \"0.60.0\"");

        let env = create_mode_env(&sandbox, ".home/project", ConfigMode::Upwards);

        assert_eq!(get_pinned_tools(&env), ["proto"]);
    }

    #[test]
    fn upwards_global_inherits_versions() {
        let sandbox = create_mode_sandbox();
        let env = create_mode_env(&sandbox, ".home/project", ConfigMode::UpwardsGlobal);
        let config = env.load_config().unwrap();

        assert!(config.settings.auto_clean);
        assert_eq!(
            get_pinned_tools(&env),
            ["moonbase", "moonstone", "protostar"]
        );
    }

    #[test]
    fn local_only_uses_working_dir() {
        let sandbox = create_mode_sandbox();
        let env = create_mode_env(&sandbox, ".home/project", ConfigMode::Local);
        let config = env.load_config().unwrap();

        assert!(!config.settings.auto_clean);
        assert!(config.env.contains_key("LOCAL_VAR"));
        assert!(!config.env.contains_key("USER_VAR"));
        assert!(!config.env.contains_key("GLOBAL_VAR"));
        assert_eq!(get_pinned_tools(&env), ["moonbase"]);
    }

    #[test]
    fn global_only_uses_store_dir() {
        let sandbox = create_mode_sandbox();
        let env = create_mode_env(&sandbox, ".home/project", ConfigMode::Global);
        let config = env.load_config().unwrap();

        assert!(!config.settings.telemetry);
        assert!(config.env.contains_key("GLOBAL_VAR"));
        assert!(!config.env.contains_key("USER_VAR"));
        assert!(!config.env.contains_key("LOCAL_VAR"));
        assert_eq!(get_pinned_tools(&env), ["protostar"]);
    }

    #[test]
    fn upwards_excludes_global_file_from_version_files() {
        let sandbox = create_mode_sandbox();
        let env = create_mode_env(&sandbox, ".home/project", ConfigMode::Upwards);
        let project = Path::new(".home/project/.prototools");
        let user = Path::new(".home/.prototools");
        let global = Path::new(".proto/.prototools");

        assert_eq!(
            get_paths(&sandbox, env.load_config_files().unwrap()),
            [project, user, global]
        );
        assert_eq!(
            get_paths(&sandbox, env.load_version_config_files().unwrap()),
            [project, user]
        );
    }

    #[test]
    fn upwards_keeps_version_file_when_working_dir_is_store() {
        let sandbox = create_mode_sandbox();
        let env = create_mode_env(&sandbox, ".proto", ConfigMode::Upwards);

        assert_eq!(
            get_paths(&sandbox, env.load_version_config_files().unwrap()),
            [Path::new(".proto/.prototools")]
        );
    }

    #[test]
    fn other_modes_use_same_files_for_versions() {
        let sandbox = create_mode_sandbox();
        let project = Path::new(".home/project/.prototools");
        let user = Path::new(".home/.prototools");
        let global = Path::new(".proto/.prototools");

        for (mode, paths) in [
            (ConfigMode::Local, vec![project]),
            (ConfigMode::Global, vec![global]),
            (ConfigMode::UpwardsGlobal, vec![project, user, global]),
        ] {
            let env = create_mode_env(&sandbox, ".home/project", mode);

            assert_eq!(get_paths(&sandbox, env.load_config_files().unwrap()), paths);
            assert_eq!(
                get_paths(&sandbox, env.load_version_config_files().unwrap()),
                paths
            );
        }
    }

    #[test]
    fn upwards_returns_global_config_as_plugin_source() {
        let sandbox = create_mode_sandbox();
        let env = create_mode_env(&sandbox, ".home/project", ConfigMode::Upwards);
        let locator = &env.load_config().unwrap().plugins.tools["global-tool"];
        let plugin = env
            .get_trusted_plugin(
                &ToolContext::new(Id::raw("global-tool")),
                PluginType::Tool,
                locator,
            )
            .unwrap();

        assert_eq!(
            plugin.config,
            Some(sandbox.path().join(".proto/.prototools"))
        );
    }

    // The name of the environment config is longer than the name of the directory
    #[test]
    fn closer_env_files_override_environment_ones_of_parents() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file("a/.env.production", "");
        sandbox.create_file(
            "a/.prototools.production",
            "[env]\nfile = \".env.production\"\n",
        );
        sandbox.create_file("a/b/.env", "");
        sandbox.create_file("a/b/.prototools", "[env]\nfile = \".env\"\n");

        let mut env = create_mode_env(&sandbox, "a/b", ConfigMode::Upwards);
        env.env_mode = Some("production".into());

        assert_eq!(
            env.load_config()
                .unwrap()
                .get_env_files(&ProtoConfigEnvOptions {
                    include_shared: true,
                    ..Default::default()
                }),
            [
                &sandbox.path().join("a/.env.production"),
                &sandbox.path().join("a/b/.env"),
            ]
        );
    }

    // The path of the project is shorter than the path of the store
    #[test]
    fn closer_env_files_override_global_ones() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(".proto/.env", "SCOPE=global");
        sandbox.create_file(".proto/.env.tool", "SCOPE=global-tool");
        sandbox.create_file(
            ".proto/.prototools",
            r#"
[env]
file = ".env"

[tools.protostar.env]
file = ".env.tool"
"#,
        );
        sandbox.create_file("a/.env", "SCOPE=project");
        sandbox.create_file("a/.prototools", "[env]\nfile = \".env\"\n");
        sandbox.create_file("a/.env.dev", "SCOPE=project-dev");
        sandbox.create_file("a/.prototools.dev", "[env]\nfile = \".env.dev\"\n");

        let context = ToolContext::new(Id::raw("protostar"));
        let options = ProtoConfigEnvOptions {
            context: Some(&context),
            check_process: false,
            include_shared: true,
        };

        for mode in [ConfigMode::Upwards, ConfigMode::UpwardsGlobal] {
            for (env_mode, scope) in [(None, "project"), (Some("dev"), "project-dev")] {
                let mut env = create_mode_env(&sandbox, "a", mode);
                env.env_mode = env_mode.map(String::from);

                let config = env.load_config().unwrap();
                let mut files = vec![".proto/.env", ".proto/.env.tool", "a/.env"];

                if env_mode.is_some() {
                    files.push("a/.env.dev");
                }

                assert_eq!(
                    config
                        .get_env_files(&options)
                        .into_iter()
                        .map(|file| file.strip_prefix(sandbox.path()).unwrap())
                        .collect::<Vec<_>>(),
                    files.iter().map(Path::new).collect::<Vec<_>>()
                );
                assert_eq!(
                    config.get_env_vars(&options).unwrap()["SCOPE"].as_deref(),
                    Some(scope)
                );
            }
        }
    }
}

mod get_host_platform {
    use super::*;
    use system_env::{SystemArch, SystemLibc, SystemOS, SystemPlatform};

    #[test]
    fn detects_current_platform() {
        let sandbox = create_empty_sandbox();
        let env = create_env(sandbox.path(), sandbox.path());

        assert_eq!(env.get_host_platform(), &SystemPlatform::from_env());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn detects_libc_on_linux() {
        let sandbox = create_empty_sandbox();
        let env = create_env(sandbox.path(), sandbox.path());

        assert!(matches!(
            env.get_host_platform().libc,
            SystemLibc::Gnu | SystemLibc::Musl
        ));
    }

    #[test]
    fn can_override_platform() {
        let sandbox = create_empty_sandbox();
        let mut env = create_env(sandbox.path(), sandbox.path());
        let platform = SystemPlatform {
            os: SystemOS::Linux,
            arch: SystemArch::Riscv64,
            libc: SystemLibc::Musl,
        };

        env.set_host_platform(platform);

        assert_eq!(env.get_host_platform(), &platform);

        // Is preserved when cloning and reloading
        assert_eq!(env.clone().get_host_platform(), &platform);
        assert_eq!(env.reload().get_host_platform(), &platform);
    }

    #[test]
    fn overriding_doesnt_affect_clones() {
        let sandbox = create_empty_sandbox();
        let env = create_env(sandbox.path(), sandbox.path());
        let mut other = env.clone();

        other.set_host_platform(SystemPlatform::new(SystemOS::Solaris, SystemArch::Sparc64));

        assert_eq!(env.get_host_platform(), &SystemPlatform::from_env());
        assert_eq!(other.get_host_platform().os, SystemOS::Solaris);
    }
}

mod for_platform {
    use super::*;
    use system_env::{SystemArch, SystemLibc, SystemOS, SystemPlatform};

    fn foreign_platform() -> SystemPlatform {
        SystemPlatform::new(SystemOS::Linux, SystemArch::Riscv64).with_libc(SystemLibc::Musl)
    }

    #[test]
    fn targets_the_platform() {
        let sandbox = create_empty_sandbox();
        let env = create_env(sandbox.path(), sandbox.path());
        let other = env.for_platform(foreign_platform());

        assert_eq!(other.get_host_platform(), &foreign_platform());
        assert!(other.is_foreign_platform());

        // The original is not affected
        assert_eq!(env.get_host_platform(), &SystemPlatform::from_env());
        assert!(!env.is_foreign_platform());
    }

    #[test]
    fn is_not_foreign_when_targeting_the_host() {
        let sandbox = create_empty_sandbox();
        let env = create_env(sandbox.path(), sandbox.path());
        let other = env.for_platform(SystemPlatform::from_env());

        assert!(!other.is_foreign_platform());
    }

    #[test]
    fn remains_foreign_when_retargeting() {
        let sandbox = create_empty_sandbox();
        let env = create_env(sandbox.path(), sandbox.path());
        let other = env
            .for_platform(foreign_platform())
            .for_platform(foreign_platform());

        assert!(other.is_foreign_platform());
    }

    #[test]
    fn is_preserved_when_cloning_and_reloading() {
        let sandbox = create_empty_sandbox();
        let env = create_env(sandbox.path(), sandbox.path()).for_platform(foreign_platform());

        for other in [env.clone(), env.reload()] {
            assert_eq!(other.get_host_platform(), &foreign_platform());
            assert!(other.is_foreign_platform());
        }
    }

    #[test]
    fn shares_config_and_lockfile_state() {
        let sandbox = create_empty_sandbox();
        let env = create_env(sandbox.path(), sandbox.path());
        let other = env.for_platform(foreign_platform());

        assert!(std::ptr::eq(
            env.load_file_manager().unwrap(),
            other.load_file_manager().unwrap()
        ));
    }
}

// The working directory is always resolved on Unix, so when the home directory
// is a symlink, the configs found by traversal are within its resolved form
#[cfg(unix)]
mod symlinked_home {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;

    // Returns the environment, the resolved home, and the resolved store
    fn create_env_with_symlinks(root: &Path) -> (ProtoEnvironment, PathBuf, PathBuf) {
        fs::create_dir_all(root.join("real-home/proj")).unwrap();
        fs::create_dir_all(root.join("real-store")).unwrap();
        symlink(root.join("real-home"), root.join("home")).unwrap();
        symlink(root.join("real-store"), root.join("store")).unwrap();

        let home = fs::canonicalize(root.join("real-home")).unwrap();
        let store = fs::canonicalize(root.join("real-store")).unwrap();

        let mut env = ProtoEnvironment::from(root.join("store"), root.join("home")).unwrap();
        env.working_dir = home.join("proj");
        env.trust.trust_all = false;

        (env, home, store)
    }

    #[test]
    fn stops_traversal_at_resolved_home() {
        let sandbox = create_empty_sandbox();
        let (env, home, _) = create_env_with_symlinks(sandbox.path());
        let manager = env.load_file_manager().unwrap();

        let user = manager
            .entries
            .iter()
            .find(|entry| entry.location == PinLocation::User)
            .unwrap();

        assert_eq!(user.path, home);
        assert!(
            manager
                .entries
                .iter()
                .all(|entry| entry.path.starts_with(&home) || entry.location == PinLocation::Global)
        );
    }

    #[test]
    fn applies_user_config_without_trust() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file("real-home/.prototools", "[env]\nUSER_VAR = \"user\"");
        sandbox.create_file(".prototools", "[env]\nPARENT_VAR = \"parent\"");

        let (env, _, _) = create_env_with_symlinks(sandbox.path());
        let config = env.load_config().unwrap();

        assert!(config.env.contains_key("USER_VAR"));
        assert!(!config.env.contains_key("PARENT_VAR"));
        assert!(
            env.load_file_manager()
                .unwrap()
                .get_untrusted_config_files()
                .is_empty()
        );
    }

    #[test]
    fn owns_configs_in_either_form() {
        let sandbox = create_empty_sandbox();
        let (env, home, store) = create_env_with_symlinks(sandbox.path());

        assert!(env.is_config_owned_by_user(&sandbox.path().join("home/.prototools")));
        assert!(env.is_config_owned_by_user(&home.join(".prototools")));
        assert!(env.is_config_owned_by_user(&sandbox.path().join("store/.prototools")));
        assert!(env.is_config_owned_by_user(&store.join(".prototools")));
        assert!(!env.is_config_owned_by_user(&home.join("proj/.prototools")));
    }

    #[test]
    fn returns_both_home_forms() {
        let sandbox = create_empty_sandbox();
        let (env, home, _) = create_env_with_symlinks(sandbox.path());

        assert_eq!(env.get_home_dirs(), vec![sandbox.path().join("home"), home]);
    }

    // Plugins can only access the working directory through its own mapping,
    // as the home directory is mapped in its symlinked form
    #[test]
    fn still_maps_working_dir_for_plugins() {
        let sandbox = create_empty_sandbox();
        let (env, home, _) = create_env_with_symlinks(sandbox.path());

        assert!(
            env.get_virtual_paths()
                .iter()
                .any(|(host, _)| host == &home.join("proj"))
        );
    }
}

// Trust settings are only applied from the configs owned by the user
mod trust_settings {
    use super::*;
    use proto_core::{ProtoConfigFile, TrustSource, TrustState};
    use starbase_sandbox::Sandbox;

    const SENSITIVE: &str = "[env]\nKEY = \"value\"\n";

    // Without the trust that tests have by default
    fn create_untrusted_env(sandbox: &Sandbox, working_dir: &str) -> ProtoEnvironment {
        let root = sandbox.path();
        let mut env = ProtoEnvironment::from(root.join(".proto"), root.join(".home")).unwrap();
        env.working_dir = root.join(working_dir);
        env.trust.trust_all = false;
        env.trust.trusted_paths.clear();
        env
    }

    fn is_applied(env: &ProtoEnvironment) -> bool {
        env.load_config().unwrap().env.contains_key("KEY")
    }

    fn get_file<'a>(env: &'a ProtoEnvironment, path: &Path) -> &'a ProtoConfigFile {
        env.load_file_manager()
            .unwrap()
            .get_config_files()
            .into_iter()
            .find(|file| file.path == path)
            .unwrap()
    }

    // Literal strings, as Windows paths contain backslashes
    fn trust_paths(paths: &[&Path]) -> String {
        format!(
            "[settings.trust]\npaths = [{}]\n",
            paths
                .iter()
                .map(|path| format!("'{}'", path.display()))
                .collect::<Vec<_>>()
                .join(", ")
        )
    }

    #[test]
    fn global_config_trusts_paths() {
        let sandbox = create_empty_sandbox();
        let global = sandbox.path().join(".proto/.prototools");

        sandbox.create_file(
            ".proto/.prototools",
            trust_paths(&[&sandbox.path().join("work")]),
        );
        sandbox.create_file("work/repo/.prototools", SENSITIVE);
        sandbox.create_file("other/repo/.prototools", SENSITIVE);

        let env = create_untrusted_env(&sandbox, "work/repo");
        let config = sandbox.path().join("work/repo/.prototools");

        assert!(is_applied(&env));
        assert_eq!(get_file(&env, &config).trust, TrustState::Trusted);
        assert!(matches!(
            env.load_trust_store().unwrap().get_trust_source(&config),
            Some(TrustSource::PathSetting { config, .. }) if config == global
        ));

        let env = create_untrusted_env(&sandbox, "other/repo");
        let config = sandbox.path().join("other/repo/.prototools");

        assert!(!is_applied(&env));
        assert_eq!(get_file(&env, &config).trust, TrustState::Untrusted);
    }

    #[test]
    fn user_config_trusts_paths_within_home() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".home/.prototools",
            "[settings.trust]\npaths = [\"~/work\"]\n",
        );
        sandbox.create_file(".home/work/repo/.prototools", SENSITIVE);
        sandbox.create_file(".home/other/repo/.prototools", SENSITIVE);

        assert!(is_applied(&create_untrusted_env(
            &sandbox,
            ".home/work/repo"
        )));
        assert!(!is_applied(&create_untrusted_env(
            &sandbox,
            ".home/other/repo"
        )));
    }

    #[test]
    fn global_config_allows_all() {
        let sandbox = create_empty_sandbox();
        let global = sandbox.path().join(".proto/.prototools");

        sandbox.create_file(
            ".proto/.prototools",
            "[settings.trust]\ndangerously-allow-all = true\n",
        );
        sandbox.create_file("repo/.prototools", SENSITIVE);

        let env = create_untrusted_env(&sandbox, "repo");

        assert!(is_applied(&env));
        assert_eq!(
            env.load_trust_store()
                .unwrap()
                .get_trust_source(&sandbox.path().join("repo/.prototools")),
            Some(TrustSource::AllowAllSetting { config: global })
        );
    }

    #[test]
    fn user_config_overrides_allow_all() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".proto/.prototools",
            "[settings.trust]\ndangerously-allow-all = true\n",
        );
        sandbox.create_file(
            ".home/.prototools",
            "[settings.trust]\ndangerously-allow-all = false\n",
        );
        sandbox.create_file(".home/repo/.prototools", SENSITIVE);

        let env = create_untrusted_env(&sandbox, ".home/repo");

        assert!(!is_applied(&env));
        assert!(env.load_trust_store().unwrap().allow_all_config.is_none());
    }

    // The environment's own store doesn't know of the settings
    #[test]
    fn only_the_loaded_store_includes_settings() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".proto/.prototools",
            "[settings.trust]\ndangerously-allow-all = true\n",
        );
        sandbox.create_file("repo/.prototools", SENSITIVE);

        let env = create_untrusted_env(&sandbox, "repo");
        let config = sandbox.path().join("repo/.prototools");

        assert!(!env.trust.is_trusted(&config));
        assert!(env.load_trust_store().unwrap().is_trusted(&config));
    }

    // A cloned repository would otherwise trust itself
    #[test]
    fn ignores_settings_in_project_configs() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            "repo/.prototools",
            format!(
                "{SENSITIVE}\n[settings.trust]\ndangerously-allow-all = true\npaths = ['{}']\n",
                sandbox.path().display()
            ),
        );

        let env = create_untrusted_env(&sandbox, "repo");
        let file = get_file(&env, &sandbox.path().join("repo/.prototools"));
        let store = env.load_trust_store().unwrap();

        assert!(!is_applied(&env));
        assert_eq!(file.trust, TrustState::Untrusted);
        assert_eq!(file.sensitive, ["env"]);
        assert!(file.trust_settings_ignored);
        assert!(store.allow_all_config.is_none());
        assert!(store.config_paths.is_empty());
    }

    // A trusted repository would otherwise trust every other one
    #[test]
    fn ignores_settings_in_trusted_project_configs() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file("a/.prototools", SENSITIVE);
        sandbox.create_file(
            "a/b/.prototools",
            "[env]\nTRUSTED = \"value\"\n\n[settings.trust]\ndangerously-allow-all = true\n",
        );

        let env = create_untrusted_env(&sandbox, "a/b");
        let trusted = sandbox.path().join("a/b/.prototools");

        // Only this file
        env.trust.trust(&trusted).unwrap();

        let config = env.load_config().unwrap();
        let file = get_file(&env, &trusted);

        assert!(config.env.contains_key("TRUSTED"));
        assert!(!config.env.contains_key("KEY"));
        assert!(!config.settings.trust.dangerously_allow_all);
        assert_eq!(file.trust, TrustState::Trusted);
        assert!(file.trust_settings_ignored);
        assert!(env.load_trust_store().unwrap().allow_all_config.is_none());
    }

    // There's nothing to trust, as the settings are never applied
    #[test]
    fn project_config_with_only_trust_settings_does_not_require_trust() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            "repo/.prototools",
            "node = \"20\"\n\n[settings.trust]\ndangerously-allow-all = true\n",
        );

        let env = create_untrusted_env(&sandbox, "repo");
        let file = get_file(&env, &sandbox.path().join("repo/.prototools"));

        assert_eq!(file.trust, TrustState::NotRequired);
        assert!(file.sensitive.is_empty());
        assert!(file.trust_settings_ignored);
    }

    #[test]
    fn empty_table_in_project_config_is_not_reported() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file("repo/.prototools", "[settings.trust]\n");

        let env = create_untrusted_env(&sandbox, "repo");
        let file = get_file(&env, &sandbox.path().join("repo/.prototools"));

        assert!(!file.trust_settings_ignored);
    }

    #[test]
    fn ignores_relative_paths() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".proto/.prototools",
            "[settings.trust]\npaths = [\".\", \"repo\"]\n",
        );
        sandbox.create_file("repo/.prototools", SENSITIVE);

        let env = create_untrusted_env(&sandbox, "repo");

        assert!(!is_applied(&env));
        assert!(env.load_trust_store().unwrap().config_paths.is_empty());
    }

    #[test]
    fn shows_settings_of_user_configs_in_merged_config() {
        let sandbox = create_empty_sandbox();
        sandbox.create_file(
            ".home/.prototools",
            "[settings.trust]\ndangerously-allow-all = true\npaths = [\"~/work\"]\n",
        );

        let env = create_untrusted_env(&sandbox, ".home/repo");
        let config = env.load_config().unwrap();

        assert!(config.settings.trust.dangerously_allow_all);
        assert_eq!(
            config.settings.trust.paths,
            vec![std::path::PathBuf::from("~/work")]
        );
    }
}

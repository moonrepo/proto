use proto_core::{PinLocation, ProtoEnvironment};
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

use system_env::*;

fn one_dep() -> DependencyConfig {
    SystemDependency::name("foo").to_config()
}

fn many_dep() -> DependencyConfig {
    SystemDependency::names(["bar", "baz", "foo"]).to_config()
}

mod pm {
    use super::*;

    mod apk {
        use super::*;

        #[test]
        fn install_package() {
            let pm = System::with_manager(SystemPackageManager::Apk);
            let one_cfg = one_dep();
            let many_cfg = many_dep();

            assert_eq!(
                pm.get_install_package_command(&one_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["apk", "add", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&one_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["apk", "add", "foo", "-i"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["apk", "add", "bar", "baz", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["apk", "add", "bar", "baz", "foo", "-i"]
            );
        }

        #[test]
        fn install_package_with_version() {
            let pm = System::with_manager(SystemPackageManager::Apk);
            let mut cfg = one_dep();
            cfg.version = Some("1.2.3".into());

            assert_eq!(
                pm.get_install_package_command(&cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["apk", "add", "foo=1.2.3"]
            );
        }

        #[test]
        fn list_packages() {
            let pm = System::with_manager(SystemPackageManager::Apk);

            assert_eq!(
                pm.get_list_packages_command(false).unwrap().unwrap(),
                vec!["apk", "list", "--installed"]
            );
            assert_eq!(
                pm.get_list_packages_command(true).unwrap().unwrap(),
                vec!["apk", "list", "--installed"]
            );
        }

        #[test]
        fn update_index() {
            let pm = System::with_manager(SystemPackageManager::Apk);

            assert_eq!(
                pm.get_update_index_command(false).unwrap().unwrap(),
                vec!["apk", "update"]
            );
            assert_eq!(
                pm.get_update_index_command(true).unwrap().unwrap(),
                vec!["apk", "update", "-i"]
            );
        }
    }

    mod apt {
        use super::*;

        #[test]
        fn install_package() {
            let pm = System::with_manager(SystemPackageManager::Apt);
            let one_cfg = one_dep();
            let many_cfg = many_dep();

            assert_eq!(
                pm.get_install_package_command(&one_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["apt", "install", "--install-recommends", "foo", "-y"]
            );
            assert_eq!(
                pm.get_install_package_command(&one_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["apt", "install", "--install-recommends", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec![
                    "apt",
                    "install",
                    "--install-recommends",
                    "bar",
                    "baz",
                    "foo",
                    "-y"
                ]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec![
                    "apt",
                    "install",
                    "--install-recommends",
                    "bar",
                    "baz",
                    "foo",
                ]
            );
        }

        #[test]
        fn install_package_with_version() {
            let pm = System::with_manager(SystemPackageManager::Apt);
            let mut cfg = one_dep();
            cfg.version = Some("1.2.3".into());

            assert_eq!(
                pm.get_install_package_command(&cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["apt", "install", "--install-recommends", "foo=1.2.3", "-y"]
            );
        }

        #[test]
        fn list_packages() {
            let pm = System::with_manager(SystemPackageManager::Apt);

            assert_eq!(
                pm.get_list_packages_command(false).unwrap().unwrap(),
                vec!["apt", "list", "--installed"]
            );
            assert_eq!(
                pm.get_list_packages_command(true).unwrap().unwrap(),
                vec!["apt", "list", "--installed"]
            );
        }

        #[test]
        fn update_index() {
            let pm = System::with_manager(SystemPackageManager::Apt);

            assert_eq!(
                pm.get_update_index_command(false).unwrap().unwrap(),
                vec!["apt", "update", "-y"]
            );
            assert_eq!(
                pm.get_update_index_command(true).unwrap().unwrap(),
                vec!["apt", "update"]
            );
        }
    }

    mod brew {
        use super::*;

        #[test]
        fn install_package() {
            let pm = System::with_manager(SystemPackageManager::Brew);
            let one_cfg = one_dep();
            let many_cfg = many_dep();

            assert_eq!(
                pm.get_install_package_command(&one_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["brew", "install", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&one_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["brew", "install", "foo"], // , "-i"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["brew", "install", "bar", "baz", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["brew", "install", "bar", "baz", "foo"], // , "-i"]
            );
        }

        #[test]
        fn install_package_with_version() {
            let pm = System::with_manager(SystemPackageManager::Brew);
            let mut cfg = one_dep();
            cfg.version = Some("1.2.3".into());

            assert_eq!(
                pm.get_install_package_command(&cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["brew", "install", "foo@1.2.3"]
            );
        }

        #[test]
        fn list_packages() {
            let pm = System::with_manager(SystemPackageManager::Brew);

            assert_eq!(
                pm.get_list_packages_command(false).unwrap().unwrap(),
                vec!["brew", "list", "--formula", "--versions"]
            );
            assert_eq!(
                pm.get_list_packages_command(true).unwrap().unwrap(),
                vec!["brew", "list", "--formula", "--versions"]
            );
        }

        #[test]
        fn update_index() {
            let pm = System::with_manager(SystemPackageManager::Brew);

            assert_eq!(
                pm.get_update_index_command(false).unwrap().unwrap(),
                vec!["brew", "update"]
            );
            assert_eq!(
                pm.get_update_index_command(true).unwrap().unwrap(),
                vec!["brew", "update"]
            );
        }
    }

    mod choco {
        use super::*;

        #[test]
        fn install_package() {
            let pm = System::with_manager(SystemPackageManager::Choco);
            let one_cfg = one_dep();
            let many_cfg = many_dep();

            assert_eq!(
                pm.get_install_package_command(&one_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["choco", "install", "foo", "-y"]
            );
            assert_eq!(
                pm.get_install_package_command(&one_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["choco", "install", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["choco", "install", "bar", "baz", "foo", "-y"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["choco", "install", "bar", "baz", "foo"]
            );
        }

        #[test]
        fn install_package_with_version() {
            let pm = System::with_manager(SystemPackageManager::Choco);
            let mut cfg = one_dep();
            cfg.version = Some("1.2.3".into());

            assert_eq!(
                pm.get_install_package_command(&cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["choco", "install", "foo", "--version", "1.2.3", "-y"]
            );
        }

        #[test]
        fn list_packages() {
            let pm = System::with_manager(SystemPackageManager::Choco);

            assert_eq!(
                pm.get_list_packages_command(false).unwrap().unwrap(),
                vec!["choco", "list"]
            );
            assert_eq!(
                pm.get_list_packages_command(true).unwrap().unwrap(),
                vec!["choco", "list"]
            );
        }

        #[test]
        fn update_index() {
            let pm = System::with_manager(SystemPackageManager::Choco);

            assert_eq!(pm.get_update_index_command(false).unwrap(), None);
        }
    }

    mod dnf {
        use super::*;

        #[test]
        fn install_package() {
            let pm = System::with_manager(SystemPackageManager::Dnf);
            let one_cfg = one_dep();
            let many_cfg = many_dep();

            assert_eq!(
                pm.get_install_package_command(&one_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["dnf", "install", "foo", "-y"]
            );
            assert_eq!(
                pm.get_install_package_command(&one_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["dnf", "install", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["dnf", "install", "bar", "baz", "foo", "-y"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["dnf", "install", "bar", "baz", "foo"]
            );
        }

        #[test]
        fn install_package_with_version() {
            let pm = System::with_manager(SystemPackageManager::Dnf);
            let mut cfg = one_dep();
            cfg.version = Some("1.2.3".into());

            assert_eq!(
                pm.get_install_package_command(&cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["dnf", "install", "foo-1.2.3", "-y"]
            );
        }

        #[test]
        fn list_packages() {
            let pm = System::with_manager(SystemPackageManager::Dnf);

            assert_eq!(
                pm.get_list_packages_command(false).unwrap().unwrap(),
                vec!["dnf", "list", "installed"]
            );
            assert_eq!(
                pm.get_list_packages_command(true).unwrap().unwrap(),
                vec!["dnf", "list", "installed"]
            );
        }

        #[test]
        fn update_index() {
            let pm = System::with_manager(SystemPackageManager::Dnf);

            assert_eq!(
                pm.get_update_index_command(false).unwrap().unwrap(),
                vec!["dnf", "makecache", "-y"]
            );
            assert_eq!(
                pm.get_update_index_command(true).unwrap().unwrap(),
                vec!["dnf", "makecache"]
            );
        }
    }

    mod pacman {
        use super::*;

        #[test]
        fn install_package() {
            let pm = System::with_manager(SystemPackageManager::Pacman);
            let one_cfg = one_dep();
            let many_cfg = many_dep();

            assert_eq!(
                pm.get_install_package_command(&one_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["pacman", "-S", "foo", "--noconfirm"]
            );
            assert_eq!(
                pm.get_install_package_command(&one_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["pacman", "-S", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["pacman", "-S", "bar", "baz", "foo", "--noconfirm"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["pacman", "-S", "bar", "baz", "foo"]
            );
        }

        #[test]
        fn install_package_with_version() {
            let pm = System::with_manager(SystemPackageManager::Pacman);
            let mut cfg = one_dep();
            cfg.version = Some("1.2.3".into());

            assert_eq!(
                pm.get_install_package_command(&cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["pacman", "-S", "foo>=1.2.3", "--noconfirm"]
            );
        }

        #[test]
        fn list_packages() {
            let pm = System::with_manager(SystemPackageManager::Pacman);

            assert_eq!(
                pm.get_list_packages_command(false).unwrap().unwrap(),
                vec!["pacman", "-Q"]
            );
            assert_eq!(
                pm.get_list_packages_command(true).unwrap().unwrap(),
                vec!["pacman", "-Q"]
            );
        }

        #[test]
        fn update_index() {
            let pm = System::with_manager(SystemPackageManager::Pacman);

            assert_eq!(
                pm.get_update_index_command(false).unwrap().unwrap(),
                vec!["pacman", "-Syy"]
            );
            assert_eq!(
                pm.get_update_index_command(true).unwrap().unwrap(),
                vec!["pacman", "-Syy"]
            );
        }
    }

    mod pkg {
        use super::*;

        #[test]
        fn install_package() {
            let pm = System::with_manager(SystemPackageManager::Pkg);
            let one_cfg = one_dep();
            let many_cfg = many_dep();

            assert_eq!(
                pm.get_install_package_command(&one_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["pkg", "install", "foo", "-y"]
            );
            assert_eq!(
                pm.get_install_package_command(&one_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["pkg", "install", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["pkg", "install", "bar", "baz", "foo", "-y"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["pkg", "install", "bar", "baz", "foo"]
            );
        }

        #[test]
        fn install_package_with_version() {
            let pm = System::with_manager(SystemPackageManager::Pkg);
            let mut cfg = one_dep();
            cfg.version = Some("1.2.3".into());

            assert_eq!(
                pm.get_install_package_command(&cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["pkg", "install", "foo", "-y"]
            );
        }

        #[test]
        fn list_packages() {
            let pm = System::with_manager(SystemPackageManager::Pkg);

            assert_eq!(
                pm.get_list_packages_command(false).unwrap().unwrap(),
                vec!["pkg", "info", "--all"]
            );
            assert_eq!(
                pm.get_list_packages_command(true).unwrap().unwrap(),
                vec!["pkg", "info", "--all"]
            );
        }

        #[test]
        fn update_index() {
            let pm = System::with_manager(SystemPackageManager::Pkg);

            assert_eq!(
                pm.get_update_index_command(false).unwrap().unwrap(),
                vec!["pkg", "update"]
            );
            assert_eq!(
                pm.get_update_index_command(true).unwrap().unwrap(),
                vec!["pkg", "update"]
            );
        }
    }

    mod pkgin {
        use super::*;

        #[test]
        fn install_package() {
            let pm = System::with_manager(SystemPackageManager::Pkgin);
            let one_cfg = one_dep();
            let many_cfg = many_dep();

            assert_eq!(
                pm.get_install_package_command(&one_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["pkgin", "install", "foo", "-y"]
            );
            assert_eq!(
                pm.get_install_package_command(&one_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["pkgin", "install", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["pkgin", "install", "bar", "baz", "foo", "-y"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["pkgin", "install", "bar", "baz", "foo"]
            );
        }

        #[test]
        fn install_package_with_version() {
            let pm = System::with_manager(SystemPackageManager::Pkgin);
            let mut cfg = one_dep();
            cfg.version = Some("1.2.3".into());

            assert_eq!(
                pm.get_install_package_command(&cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["pkgin", "install", "foo-1.2.3", "-y"]
            );
        }

        #[test]
        fn list_packages() {
            let pm = System::with_manager(SystemPackageManager::Pkgin);

            assert_eq!(
                pm.get_list_packages_command(false).unwrap().unwrap(),
                vec!["pkgin", "list"]
            );
            assert_eq!(
                pm.get_list_packages_command(true).unwrap().unwrap(),
                vec!["pkgin", "list"]
            );
        }

        #[test]
        fn update_index() {
            let pm = System::with_manager(SystemPackageManager::Pkgin);

            assert_eq!(
                pm.get_update_index_command(false).unwrap().unwrap(),
                vec!["pkgin", "update", "-y"]
            );
            assert_eq!(
                pm.get_update_index_command(true).unwrap().unwrap(),
                vec!["pkgin", "update"]
            );
        }
    }

    mod scoop {
        use super::*;

        #[test]
        fn install_package() {
            let pm = System::with_manager(SystemPackageManager::Scoop);
            let one_cfg = one_dep();
            let many_cfg = many_dep();

            assert_eq!(
                pm.get_install_package_command(&one_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["scoop", "install", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&one_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["scoop", "install", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["scoop", "install", "bar", "baz", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["scoop", "install", "bar", "baz", "foo"]
            );
        }

        #[test]
        fn install_package_with_version() {
            let pm = System::with_manager(SystemPackageManager::Scoop);
            let mut cfg = one_dep();
            cfg.version = Some("1.2.3".into());

            assert_eq!(
                pm.get_install_package_command(&cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["scoop", "install", "foo@1.2.3"]
            );
        }

        #[test]
        fn list_packages() {
            let pm = System::with_manager(SystemPackageManager::Scoop);

            assert_eq!(
                pm.get_list_packages_command(false).unwrap().unwrap(),
                vec!["scoop", "list"]
            );
            assert_eq!(
                pm.get_list_packages_command(true).unwrap().unwrap(),
                vec!["scoop", "list"]
            );
        }

        #[test]
        fn update_index() {
            let pm = System::with_manager(SystemPackageManager::Scoop);

            assert_eq!(
                pm.get_update_index_command(false).unwrap().unwrap(),
                vec!["scoop", "update"]
            );
            assert_eq!(
                pm.get_update_index_command(true).unwrap().unwrap(),
                vec!["scoop", "update"]
            );
        }
    }

    mod yum {
        use super::*;

        #[test]
        fn install_package() {
            let pm = System::with_manager(SystemPackageManager::Yum);
            let one_cfg = one_dep();
            let many_cfg = many_dep();

            assert_eq!(
                pm.get_install_package_command(&one_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["yum", "install", "foo", "-y"]
            );
            assert_eq!(
                pm.get_install_package_command(&one_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["yum", "install", "foo"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["yum", "install", "bar", "baz", "foo", "-y"]
            );
            assert_eq!(
                pm.get_install_package_command(&many_cfg, true)
                    .unwrap()
                    .unwrap(),
                vec!["yum", "install", "bar", "baz", "foo"]
            );
        }

        #[test]
        fn install_package_with_version() {
            let pm = System::with_manager(SystemPackageManager::Yum);
            let mut cfg = one_dep();
            cfg.version = Some("1.2.3".into());

            assert_eq!(
                pm.get_install_package_command(&cfg, false)
                    .unwrap()
                    .unwrap(),
                vec!["yum", "install", "foo-1.2.3", "-y"]
            );
        }

        #[test]
        fn list_packages() {
            let pm = System::with_manager(SystemPackageManager::Yum);

            assert_eq!(
                pm.get_list_packages_command(false).unwrap().unwrap(),
                vec!["yum", "list", "installed"]
            );
            assert_eq!(
                pm.get_list_packages_command(true).unwrap().unwrap(),
                vec!["yum", "list", "installed"]
            );
        }

        #[test]
        fn update_index() {
            let pm = System::with_manager(SystemPackageManager::Yum);

            assert_eq!(
                pm.get_update_index_command(false).unwrap().unwrap(),
                vec!["yum", "makecache"]
            );
            assert_eq!(
                pm.get_update_index_command(true).unwrap().unwrap(),
                vec!["yum", "makecache"]
            );
        }
    }
}

mod from_distro {
    use super::*;

    fn detect(os_release: &str) -> Option<SystemPackageManager> {
        SystemPackageManager::from_distro(&SystemDistro::parse_os_release(os_release).unwrap())
    }

    #[test]
    fn matches_the_id() {
        assert_eq!(detect("ID=debian"), Some(SystemPackageManager::Apt));
        assert_eq!(
            detect("ID=ubuntu\nID_LIKE=debian"),
            Some(SystemPackageManager::Apt)
        );
        assert_eq!(detect("ID=fedora"), Some(SystemPackageManager::Dnf));
        assert_eq!(detect("ID=arch"), Some(SystemPackageManager::Pacman));
        assert_eq!(detect("ID=alpine"), Some(SystemPackageManager::Apk));
        assert_eq!(
            detect("ID=\"rhel\"\nID_LIKE=\"fedora\""),
            Some(SystemPackageManager::Yum)
        );
    }

    #[test]
    fn matches_the_id_before_the_ids_its_like() {
        assert_eq!(
            detect("ID=manjaro\nID_LIKE=arch"),
            Some(SystemPackageManager::Pacman)
        );
        assert_eq!(
            detect("ID=fedora\nID_LIKE=rhel"),
            Some(SystemPackageManager::Dnf)
        );
    }

    #[test]
    fn matches_derived_distros() {
        // Rocky Linux and AlmaLinux
        assert_eq!(
            detect("ID=\"rocky\"\nID_LIKE=\"rhel centos fedora\""),
            Some(SystemPackageManager::Yum)
        );
        assert_eq!(
            detect("ID=\"almalinux\"\nID_LIKE=\"rhel centos fedora\""),
            Some(SystemPackageManager::Yum)
        );

        // Oracle Linux and Amazon Linux 2023
        assert_eq!(
            detect("ID=\"ol\"\nID_LIKE=\"fedora\""),
            Some(SystemPackageManager::Dnf)
        );
        assert_eq!(
            detect("ID=\"amzn\"\nID_LIKE=\"fedora\""),
            Some(SystemPackageManager::Dnf)
        );

        // Amazon Linux 2
        assert_eq!(
            detect("ID=\"amzn\"\nID_LIKE=\"centos rhel fedora\""),
            Some(SystemPackageManager::Yum)
        );

        // Pop!_OS, elementary OS, and Linux Mint
        assert_eq!(
            detect("ID=pop\nID_LIKE=\"ubuntu debian\""),
            Some(SystemPackageManager::Apt)
        );
        assert_eq!(
            detect("ID=elementary\nID_LIKE=ubuntu"),
            Some(SystemPackageManager::Apt)
        );
        assert_eq!(
            detect("ID=linuxmint\nID_LIKE=\"ubuntu debian\""),
            Some(SystemPackageManager::Apt)
        );

        // EndeavourOS and postmarketOS
        assert_eq!(
            detect("ID=endeavouros\nID_LIKE=arch"),
            Some(SystemPackageManager::Pacman)
        );
        assert_eq!(
            detect("ID=\"postmarketos\"\nID_LIKE=\"alpine\""),
            Some(SystemPackageManager::Apk)
        );
    }

    #[test]
    fn matches_distros_without_an_id_like() {
        assert_eq!(detect("ID=kali"), Some(SystemPackageManager::Apt));
        assert_eq!(detect("ID=deepin"), Some(SystemPackageManager::Apt));
    }

    #[test]
    fn matches_single_quoted_values() {
        assert_eq!(
            detect("ID='rocky'\nID_LIKE='rhel centos fedora'"),
            Some(SystemPackageManager::Yum)
        );
    }

    #[test]
    fn matches_an_uppercase_id() {
        assert_eq!(detect("ID=Deepin"), Some(SystemPackageManager::Apt));
    }

    #[test]
    fn doesnt_match_unsupported_distros() {
        // openSUSE uses zypper
        assert_eq!(
            detect("ID=\"opensuse-leap\"\nID_LIKE=\"suse opensuse\""),
            None
        );
        assert_eq!(detect("ID=nixos"), None);
        assert_eq!(detect("ID=gentoo"), None);
    }
}

mod list_parser {
    use super::*;
    use std::collections::HashMap;

    fn parse(pm: SystemPackageManager, output: &str) -> HashMap<String, Option<String>> {
        pm.get_config().list_parser.parse(output)
    }

    fn version(value: &str) -> Option<String> {
        Some(value.into())
    }

    #[test]
    fn apt() {
        // From `apt list --installed` on Debian 12 and Ubuntu 24.04
        let packages = parse(
            SystemPackageManager::Apt,
            r#"Listing...
adduser/now 3.134 all [installed,local]
base-files/now 12.4+deb12u15 amd64 [installed,local]
bsdutils/now 1:2.38.1-5+deb12u3 amd64 [installed,local]
libbz2-1.0/now 1.0.8-5+b1 amd64 [installed,local]
libgmp10/now 2:6.2.1+dfsg1-1.1 amd64 [installed,local]
libstdc++6/now 12.2.0-14+deb12u1 amd64 [installed,local]
apt/now 2.8.4ubuntu0.1 amd64 [installed,local]
libglib2.0-0t64/noble-updates,now 2.80.0-6ubuntu3.4 amd64 [installed,automatic]
g++/noble,now 4:13.2.0-7ubuntu1 amd64 [installed]
"#,
        );

        assert_eq!(packages.get("adduser"), Some(&version("3.134.0")));
        assert_eq!(packages.get("base-files"), Some(&version("12.4.0")));
        assert_eq!(packages.get("bsdutils"), Some(&version("2.38.1")));
        assert_eq!(packages.get("libbz2-1.0"), Some(&version("1.0.8")));
        assert_eq!(packages.get("libgmp10"), Some(&version("6.2.1")));
        assert_eq!(packages.get("libstdc++6"), Some(&version("12.2.0")));
        assert_eq!(packages.get("apt"), Some(&version("2.8.4")));
        assert_eq!(packages.get("libglib2.0-0t64"), Some(&version("2.80.0")));
        assert_eq!(packages.get("g++"), Some(&version("13.2.0")));
        assert_eq!(packages.len(), 9);
    }

    #[test]
    fn dnf_and_yum() {
        // From `dnf list installed` on Rocky Linux 9, Fedora, and Amazon Linux 2023
        let output = r#"Installed Packages
alternatives.x86_64                1.24-2.el9                    @baseos
basesystem.noarch                  11-13.el9.0.1                 @baseos
ca-certificates.noarch             2026.2.92_v9.0.319-90.3.el9_8 @baseos
findutils.x86_64                   1:4.8.0-7.el9                 @baseos
libstdc++.x86_64                   14.2.1-7.amzn2023.0.3         @System
python3.11-libs.aarch64            3.11.9-1.el9                  @appstream
gcc-c++.x86_64                     11.5.0-5.el9                  @appstream
dnf5.x86_64                        5.4.6.0-3.fc45                f18332a422324da9b45596b39ceaf28a
glibc.i686                         2.34-100.el9                  @baseos
"#;

        for pm in [SystemPackageManager::Dnf, SystemPackageManager::Yum] {
            let packages = parse(pm, output);

            assert_eq!(packages.get("alternatives"), Some(&version("1.24.0")));
            assert_eq!(packages.get("basesystem"), Some(&version("11.0.0")));
            assert_eq!(packages.get("ca-certificates"), Some(&version("2026.2.92")));
            assert_eq!(packages.get("findutils"), Some(&version("4.8.0")));
            assert_eq!(packages.get("libstdc++"), Some(&version("14.2.1")));
            assert_eq!(packages.get("python3.11-libs"), Some(&version("3.11.9")));
            assert_eq!(packages.get("gcc-c++"), Some(&version("11.5.0")));
            assert_eq!(packages.get("dnf5"), Some(&version("5.4.6.0")));
            assert_eq!(packages.get("glibc"), Some(&version("2.34.0")));
            assert_eq!(packages.len(), 9);
        }
    }

    #[test]
    fn apk() {
        // From `apk list --installed` on Alpine 3
        let packages = parse(
            SystemPackageManager::Apk,
            r#"alpine-baselayout-data-3.8.0-r0 x86_64 {alpine-baselayout} (GPL-2.0-only) [installed]
ca-certificates-bundle-20261020-r0 x86_64 {ca-certificates} (MPL-2.0 AND MIT) [installed]
libstdc++-14.2.0-r4 x86_64 {gcc} (GPL-2.0-or-later AND LGPL-2.1-or-later) [installed]
lua5.4-5.4.7-r0 x86_64 {lua5.4} (MIT) [installed]
py3-setuptools-70.3.0-r0 noarch {py3-setuptools} (MIT) [installed]
"#,
        );

        assert_eq!(
            packages.get("alpine-baselayout-data"),
            Some(&version("3.8.0"))
        );
        assert_eq!(
            packages.get("ca-certificates-bundle"),
            Some(&version("20261020.0.0"))
        );
        assert_eq!(packages.get("libstdc++"), Some(&version("14.2.0")));
        assert_eq!(packages.get("lua5.4"), Some(&version("5.4.7")));
        assert_eq!(packages.get("py3-setuptools"), Some(&version("70.3.0")));
        assert_eq!(packages.len(), 5);
    }

    #[test]
    fn pacman() {
        // From `pacman -Q` on Arch Linux
        let packages = parse(
            SystemPackageManager::Pacman,
            r#"acl 2.4.0-1
gcc-libs 16.2.1+r23+gd564253eb6c8-1
iptables 1:1.8.13-1
libstdc++ 16.2.1+r23+gd564253eb6c8-1
"#,
        );

        assert_eq!(packages.get("acl"), Some(&version("2.4.0")));
        assert_eq!(packages.get("gcc-libs"), Some(&version("16.2.1")));
        assert_eq!(packages.get("iptables"), Some(&version("1.8.13")));
        assert_eq!(packages.get("libstdc++"), Some(&version("16.2.1")));
        assert_eq!(packages.len(), 4);
    }

    #[test]
    fn brew() {
        // From `brew list --formula --versions`
        let packages = parse(
            SystemPackageManager::Brew,
            r#"autoconf 2.72
cocoapods 1.16.2_1
folly 2024.12.02.00_1
openssl@3 3.6.3
python@3.13 3.13.1 3.13.5
"#,
        );

        assert_eq!(packages.get("autoconf"), Some(&version("2.72.0")));
        assert_eq!(packages.get("cocoapods"), Some(&version("1.16.2")));
        assert_eq!(packages.get("folly"), Some(&version("2024.12.2.0")));
        assert_eq!(packages.get("openssl@3"), Some(&version("3.6.3")));
        assert_eq!(packages.get("python@3.13"), Some(&version("3.13.1")));
        assert_eq!(packages.len(), 5);
    }

    #[test]
    fn pkg() {
        // Format of `pkg info --all` on FreeBSD
        let packages = parse(
            SystemPackageManager::Pkg,
            r#"gcc13-13.2.0_4                 GNU Compiler Collection 13
perl5.36-5.36.3_1              Practical Extraction and Report Language
py311-setuptools-63.1.0_1      Python packages installer
xorg-server-21.1.11,1          X.Org X server and related programs
"#,
        );

        assert_eq!(packages.get("gcc13"), Some(&version("13.2.0")));
        assert_eq!(packages.get("perl5.36"), Some(&version("5.36.3")));
        assert_eq!(packages.get("py311-setuptools"), Some(&version("63.1.0")));
        assert_eq!(packages.get("xorg-server"), Some(&version("21.1.11")));
        assert_eq!(packages.len(), 4);
    }

    #[test]
    fn pkgin() {
        // Format of `pkgin list`
        let packages = parse(
            SystemPackageManager::Pkgin,
            r#"gcc13-13.2.0nb1      The GNU Compiler Collection (GCC) - 13.0 Release Series
py311-setuptools-69.0.2 New Python packaging system
"#,
        );

        assert_eq!(packages.get("gcc13"), Some(&version("13.2.0")));
        assert_eq!(packages.get("py311-setuptools"), Some(&version("69.0.2")));
        assert_eq!(packages.len(), 2);
    }

    #[test]
    fn choco() {
        // Format of `choco list` in Chocolatey 2
        let packages = parse(
            SystemPackageManager::Choco,
            r#"Chocolatey v2.2.2
chocolatey 2.2.2
git.install 2.43.0
vcredist140 14.38.33130
3 packages installed.
"#,
        );

        assert_eq!(packages.get("chocolatey"), Some(&version("2.2.2")));
        assert_eq!(packages.get("git.install"), Some(&version("2.43.0")));
        assert_eq!(packages.get("vcredist140"), Some(&version("14.38.33130")));
        assert_eq!(packages.len(), 3);
    }

    #[test]
    fn scoop() {
        // Format of `scoop list`
        let packages = parse(
            SystemPackageManager::Scoop,
            r#"Installed apps:

Name   Version Source Updated             Info
----   ------- ------ -------             ----
7zip   23.01   main   2023-12-06 10:00:00
python 3.12.1  main   2023-12-08 10:00:00
"#,
        );

        assert_eq!(packages.get("7zip"), Some(&version("23.1.0")));
        assert_eq!(packages.get("python"), Some(&version("3.12.1")));
        assert_eq!(packages.len(), 2);
    }
}

mod package_arguments {
    use super::*;

    #[test]
    fn errors_for_a_name_that_starts_with_a_dash() {
        let pm = System::with_manager(SystemPackageManager::Apt);
        let cfg = SystemDependency::names(["foo", "--allow-unauthenticated"]).to_config();

        assert!(matches!(
            pm.get_install_packages_command(&[cfg], false),
            Err(Error::InvalidPackageArgument(name)) if name == "--allow-unauthenticated"
        ));
    }

    #[test]
    fn errors_for_a_version_that_starts_with_a_dash() {
        let pm = System::with_manager(SystemPackageManager::Choco);
        let mut cfg = one_dep();
        cfg.version = Some("-force".into());

        assert!(matches!(
            pm.get_install_package_command(&cfg, false),
            Err(Error::InvalidPackageArgument(version)) if version == "-force"
        ));
    }

    #[test]
    fn allows_dashes_within_names() {
        let pm = System::with_manager(SystemPackageManager::Apt);
        let cfg = SystemDependency::names(["g++", "libglib2.0-dev"]).to_config();

        assert_eq!(
            pm.get_install_packages_command(&[cfg], false)
                .unwrap()
                .unwrap(),
            vec![
                "apt",
                "install",
                "--install-recommends",
                "g++",
                "libglib2.0-dev",
                "-y"
            ]
        );
    }
}

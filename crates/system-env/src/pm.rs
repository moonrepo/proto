use crate::details::SystemDistro;
use crate::error::Error;
use crate::pm_vendor::*;
use serde::{Deserialize, Serialize};
use std::fmt;

/// Package manager of the system environment.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[cfg_attr(feature = "schematic", derive(schematic::Schematic))]
#[serde(rename_all = "kebab-case")]
pub enum SystemPackageManager {
    // BSD
    Pkg,
    Pkgin,

    // Linux
    Apk,
    Apt,
    Dnf,
    Pacman,
    Yum,

    // MacOS
    #[serde(alias = "homebrew")]
    Brew,

    // Windows
    #[serde(alias = "chocolatey")]
    Choco,
    Scoop,

    // Used for name indexing
    #[serde(alias = "*")]
    All,
}

impl SystemPackageManager {
    /// Detect the package manager from the current system environment
    /// using the following rules:
    ///
    /// - On Linux, maps the distribution in the `os-release` file (see
    ///   [`SystemPackageManager::from_distro`]), and otherwise checks for
    ///   commands on `PATH`.
    /// - On MacOS and BSD, checks for commands on `PATH`.
    /// - On Windows, checks for programs on `PATH`, using `PATHEXT`.
    pub fn detect() -> Result<Self, Error> {
        #[cfg(target_os = "linux")]
        {
            use crate::is_command_on_path;

            let distro = SystemDistro::detect();

            if let Some(pm) = distro.as_ref().and_then(Self::from_distro) {
                return Ok(pm);
            }

            // `apt-get` instead of `apt`, as old JDKs have an `apt` command,
            // and `dnf` before `yum`, as both are available on Fedora
            for (command, pm) in [
                ("apt-get", SystemPackageManager::Apt),
                ("dnf", SystemPackageManager::Dnf),
                ("yum", SystemPackageManager::Yum),
                ("pacman", SystemPackageManager::Pacman),
                ("apk", SystemPackageManager::Apk),
            ] {
                if is_command_on_path(command) {
                    return Ok(pm);
                }
            }

            if let Some(distro) = distro {
                return Err(Error::UnknownPackageManager(distro.id));
            }
        }

        #[cfg(any(
            target_os = "dragonfly",
            target_os = "freebsd",
            target_os = "netbsd",
            target_os = "openbsd"
        ))]
        {
            use crate::is_command_on_path;

            if is_command_on_path("pkg") {
                return Ok(SystemPackageManager::Pkg);
            }

            if is_command_on_path("pkgin") {
                return Ok(SystemPackageManager::Pkgin);
            }
        }

        #[cfg(target_os = "macos")]
        {
            use crate::is_command_on_path;

            if is_command_on_path("brew") {
                return Ok(SystemPackageManager::Brew);
            }
        }

        #[cfg(target_os = "windows")]
        {
            use crate::is_command_on_path;

            if is_command_on_path("choco") {
                return Ok(SystemPackageManager::Choco);
            }

            if is_command_on_path("scoop") {
                return Ok(SystemPackageManager::Scoop);
            }
        }

        Err(Error::MissingPackageManager)
    }

    /// Return the package manager of a Linux distribution, by its identifier,
    /// or otherwise the first identifier it's like (the `ID_LIKE` field), so
    /// that derived distributions, like Rocky Linux and Pop!_OS, are matched.
    /// Returns none if no identifier is known.
    pub fn from_distro(distro: &SystemDistro) -> Option<Self> {
        [&distro.id]
            .into_iter()
            .chain(&distro.id_like)
            .find_map(|id| match id.as_str() {
                "debian" | "ubuntu" | "linuxmint" | "pop" | "elementary" | "deepin" | "kali" => {
                    Some(SystemPackageManager::Apt)
                }
                "arch" | "manjaro" => Some(SystemPackageManager::Pacman),
                "rhel" | "centos" => Some(SystemPackageManager::Yum),
                "fedora" => Some(SystemPackageManager::Dnf),
                "alpine" => Some(SystemPackageManager::Apk),
                _ => None,
            })
    }

    /// Return vendor configuration for the current package manager.
    pub fn get_config(&self) -> PackageManagerConfig {
        match self {
            Self::Apk => apk(),
            Self::Apt => apt(),
            Self::Dnf => dnf(),
            Self::Pacman => pacman(),
            Self::Pkg => pkg(),
            Self::Pkgin => pkgin(),
            Self::Yum => yum(),
            Self::Brew => brew(),
            Self::Choco => choco(),
            Self::Scoop => scoop(),
            Self::All => unreachable!(),
        }
    }

    /// Return the command to use for elevated access. On Unix, this will use
    /// "doas" or "sudo", and on Windows or WASM this does nothing.
    pub fn get_elevated_command(&self) -> Option<&str> {
        // Does not support sudo!
        if matches!(self, Self::Brew | Self::All) {
            return None;
        }

        #[cfg(unix)]
        {
            use crate::is_command_on_path;

            if is_command_on_path("doas") {
                Some("doas")
            } else if is_command_on_path("sudo") {
                Some("sudo")
            } else {
                None
            }
        }

        #[cfg(any(windows, target_arch = "wasm32"))]
        None
    }
}

impl fmt::Display for SystemPackageManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", format!("{self:?}").to_lowercase())
    }
}

use crate::error::Error;
use crate::helpers::find_command_on_path;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::env::consts;
use std::fmt;
use std::path::Path;
use std::process::Command;
use std::str::FromStr;

/// Architecture of the system environment.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[cfg_attr(feature = "schematic", derive(schematic::Schematic))]
#[serde(rename_all = "lowercase")]
pub enum SystemArch {
    X86,
    #[serde(alias = "x86_64")]
    X64,
    Arm,
    #[serde(alias = "aarch64")]
    Arm64,
    #[serde(alias = "loongarch64")]
    LongArm64,
    M68k,
    Mips,
    Mips64,
    Powerpc,
    Powerpc64,
    Riscv64,
    S390x,
    Sparc64,
}

impl SystemArch {
    /// Return an instance derived from [`std::env::consts::ARCH`].
    pub fn from_env() -> SystemArch {
        serde_json::from_value(Value::String(consts::ARCH.to_owned()))
            .expect("Unknown architecture!")
    }

    /// Convert to a [`std::env::consts::ARCH`] compatible string.
    pub fn to_rust_arch(&self) -> String {
        match self {
            Self::X64 => "x86_64".into(),
            Self::Arm64 => "aarch64".into(),
            Self::LongArm64 => "loongarch64".into(),
            _ => self.to_string(),
        }
    }
}

impl Default for SystemArch {
    #[cfg(target_arch = "wasm32")]
    fn default() -> Self {
        SystemArch::X64
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn default() -> Self {
        SystemArch::from_env()
    }
}

impl fmt::Display for SystemArch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Arm => "arm",
            Self::Arm64 => "arm64",
            Self::LongArm64 => "longarm64",
            Self::M68k => "m68k",
            Self::Mips => "mips",
            Self::Mips64 => "mips64",
            Self::Powerpc => "powerpc",
            Self::Powerpc64 => "powerpc64",
            Self::Riscv64 => "riscv64",
            Self::S390x => "s390x",
            Self::Sparc64 => "sparc64",
            Self::X64 => "x64",
            Self::X86 => "x86",
        })
    }
}

/// Operating system of the current environment.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[cfg_attr(feature = "schematic", derive(schematic::Schematic))]
#[serde(rename_all = "lowercase")]
pub enum SystemOS {
    Android,
    Dragonfly,
    FreeBSD,
    IOS,
    Linux,
    #[serde(alias = "mac")]
    MacOS,
    NetBSD,
    OpenBSD,
    Solaris,
    Windows,
}

impl SystemOS {
    /// Return an instance derived from [`std::env::consts::OS`].
    pub fn from_env() -> SystemOS {
        serde_json::from_value(Value::String(consts::OS.to_owned()))
            .expect("Unknown operating system!")
    }

    /// Return either a Unix or Windows value based on the current native system.
    pub fn for_native<'value, T: AsRef<str> + ?Sized>(
        &self,
        unix: &'value T,
        windows: &'value T,
    ) -> &'value str {
        if self.is_windows() {
            windows.as_ref()
        } else {
            unix.as_ref()
        }
    }

    /// Return the provided name as a system formatted file name for executables.
    /// On Windows this will append an ".exe" extension. On Unix, no extension.
    pub fn get_exe_name(&self, name: impl AsRef<str>) -> String {
        self.get_file_name(name, "exe")
    }

    /// Return the provided file name formatted with the extension (without dot)
    /// when on Windows. On Unix, returns the name as-is.
    pub fn get_file_name(&self, name: impl AsRef<str>, windows_ext: impl AsRef<str>) -> String {
        let name = name.as_ref();
        let ext = windows_ext.as_ref();

        if self.is_windows() && !name.ends_with(ext) {
            format!("{name}.{ext}")
        } else {
            name.to_owned()
        }
    }

    /// Return true if in the BSD family.
    pub fn is_bsd(&self) -> bool {
        matches!(
            self,
            Self::Dragonfly | Self::FreeBSD | Self::NetBSD | Self::OpenBSD
        )
    }

    /// Return true if Linux.
    pub fn is_linux(&self) -> bool {
        matches!(self, Self::Linux)
    }

    /// Return true if MacOS.
    pub fn is_mac(&self) -> bool {
        matches!(self, Self::MacOS)
    }

    /// Return true if a Unix based OS.
    pub fn is_unix(&self) -> bool {
        self.is_bsd() || matches!(self, Self::Linux | Self::MacOS)
    }

    /// Return true if Windows.
    pub fn is_windows(&self) -> bool {
        matches!(self, Self::Windows)
    }

    /// Convert to a [`std::env::consts::OS`] compatible string.
    pub fn to_rust_os(&self) -> String {
        self.to_string()
    }
}

impl Default for SystemOS {
    #[cfg(target_arch = "wasm32")]
    fn default() -> Self {
        SystemOS::Linux
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn default() -> Self {
        SystemOS::from_env()
    }
}

impl fmt::Display for SystemOS {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Android => "android",
            Self::Dragonfly => "dragonfly",
            Self::FreeBSD => "freebsd",
            Self::IOS => "ios",
            Self::Linux => "linux",
            Self::MacOS => "macos",
            Self::NetBSD => "netbsd",
            Self::OpenBSD => "openbsd",
            Self::Solaris => "solaris",
            Self::Windows => "windows",
        })
    }
}

/// Libc being used in the system environment.
#[derive(
    Clone, Copy, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize,
)]
#[cfg_attr(feature = "schematic", derive(schematic::Schematic))]
#[serde(rename_all = "lowercase")]
pub enum SystemLibc {
    /// Android
    // Bionic,

    /// GNU C Library
    #[serde(alias = "glibc")]
    Gnu,

    /// macOS & iOS
    // #[serde(alias = "macos")]
    // LibSystem,

    /// Alpine Linux
    Musl,

    /// Microsoft Visual C++ / UCRT (Universal C Runtime)
    // #[serde(alias = "ucrt")]
    // Msvc,

    /// Unknown or unsupported libc. Values that are not supported by this
    /// version (for example, a libc added in a future version of proto) will
    /// deserialize to this variant instead of failing.
    #[default]
    #[serde(other)]
    Unknown,
}

impl SystemLibc {
    /// Detect the libc type from the current system environment.
    pub fn detect(os: SystemOS) -> Self {
        match os {
            // SystemOS::Android => Self::Bionic,
            // SystemOS::IOS | SystemOS::MacOS => Self::LibSystem,
            // SystemOS::Windows => Self::Msvc,
            SystemOS::Android => Self::Unknown,
            SystemOS::IOS | SystemOS::MacOS => Self::Unknown,
            SystemOS::Windows => Self::Unknown,
            _ => {
                if Self::is_musl() {
                    Self::Musl
                } else {
                    Self::Gnu
                }
            }
        }
    }

    /// Check if musl is the libc of the current machine, by looking for the
    /// dynamic loaders of glibc and musl. If that's inconclusive, runs the
    /// `ldd --version` command, or the `uname` command. This will return false
    /// on systems that have neither of those commands.
    pub fn is_musl() -> bool {
        if let Some(libc) = Self::detect_from_loaders(consts::ARCH, |path| Path::new(path).exists())
        {
            return libc == Self::Musl;
        }

        let mut command = if let Some(ldd_path) = find_command_on_path("ldd") {
            let mut cmd = Command::new(ldd_path);
            cmd.arg("--version");
            cmd
        } else if let Some(uname_path) = find_command_on_path("uname") {
            Command::new(uname_path)
        } else {
            return false;
        };

        if let Ok(result) = command.output() {
            let output = if result.status.success() {
                String::from_utf8_lossy(&result.stdout).to_lowercase()
            } else {
                // ldd on apline returns stderr with a 1 exit code
                String::from_utf8_lossy(&result.stderr).to_lowercase()
            };

            return output.contains("musl") || output.contains("alpine");
        }

        false
    }

    /// Detect the libc from the dynamic loader that is installed, as its path
    /// is fixed by the ABI of each libc and architecture. This avoids running
    /// `ldd`, which is a shell script on glibc systems.
    ///
    /// Returns [`None`] when neither exists (like on NixOS), or when both do, as
    /// musl can be installed on a glibc system, and the other way around.
    fn detect_from_loaders(arch: &str, exists: impl Fn(&str) -> bool) -> Option<Self> {
        let (gnu, musl): (&[&str], &[&str]) = match arch {
            "x86" => (&["/lib/ld-linux.so.2"], &["/lib/ld-musl-i386.so.1"]),
            "x86_64" => (
                &["/lib64/ld-linux-x86-64.so.2"],
                &["/lib/ld-musl-x86_64.so.1"],
            ),
            "arm" => (
                &["/lib/ld-linux-armhf.so.3", "/lib/ld-linux.so.3"],
                &["/lib/ld-musl-armhf.so.1", "/lib/ld-musl-arm.so.1"],
            ),
            "aarch64" => (
                &["/lib/ld-linux-aarch64.so.1"],
                &["/lib/ld-musl-aarch64.so.1"],
            ),
            "loongarch64" => (
                &["/lib64/ld-linux-loongarch-lp64d.so.1"],
                &["/lib/ld-musl-loongarch64.so.1"],
            ),
            "riscv64" => (
                &["/lib/ld-linux-riscv64-lp64d.so.1"],
                &["/lib/ld-musl-riscv64.so.1"],
            ),
            "s390x" => (&["/lib/ld64.so.1"], &["/lib/ld-musl-s390x.so.1"]),
            _ => return None,
        };

        match (
            gnu.iter().any(|path| exists(path)),
            musl.iter().any(|path| exists(path)),
        ) {
            (true, false) => Some(Self::Gnu),
            (false, true) => Some(Self::Musl),
            _ => None,
        }
    }

    /// Return true if the libc appears in a Rust target triple.
    pub fn appears_in_triple(&self) -> bool {
        matches!(self, Self::Gnu | Self::Musl) //  | Self::Msvc)
    }
}

impl fmt::Display for SystemLibc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            // Self::Bionic => "bionic",
            Self::Gnu => "gnu",
            // Self::LibSystem => "libsystem",
            Self::Musl => "musl",
            // Self::Msvc => "msvc",
            Self::Unknown => "unknown",
        })
    }
}

/// ABI (Application Binary Interface) of a target triple.
#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, Hash, PartialEq, Serialize)]
#[cfg_attr(feature = "schematic", derive(schematic::Schematic))]
#[serde(rename_all = "lowercase")]
pub enum SystemABI {
    Eabi,
    Eabihf,
    Llvm,

    /// Unknown or unsupported ABI. Values that are not supported by this
    /// version (for example, an ABI added in a future version of proto) will
    /// deserialize to this variant instead of failing.
    #[default]
    #[serde(other)]
    Unknown,
}

impl fmt::Display for SystemABI {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Eabi => "eabi",
            Self::Eabihf => "eabihf",
            Self::Llvm => "llvm",
            Self::Unknown => "unknown",
        })
    }
}

/// A platform target, composed of an architecture, operating system, and libc.
/// Is formatted as `<arch>-<os>` or `<arch>-<os>-<libc>`, for example,
/// `arm64-macos`, `x64-linux-gnu`, or `arm64-linux-musl`.
///
/// When parsing, the operating system may also come first (`<os>-<arch>` or
/// `<os>-<arch>-<libc>`, for example, `linux-x64-musl`), and Rust target
/// triples (`<arch>-<vendor>-<os>-<env>`) are also supported, for example, `aarch64-apple-darwin`, `x86_64-unknown-linux-musl`,
/// or `aarch64-linux-android`. Each part supports the same aliases as their
/// respective types (`mac`, `x86_64`, `aarch64`, `glibc`, etc), and the Rust
/// variants of each (`i686`, `armv7`, `darwin`, `gnueabihf`, etc). If the libc
/// is not provided, it defaults to GNU for Linux, and unknown for everything else.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(into = "String", try_from = "String")]
pub struct SystemPlatform {
    pub os: SystemOS,
    pub arch: SystemArch,
    pub libc: SystemLibc,
}

impl SystemPlatform {
    /// Create a new platform with the default libc for the operating system.
    pub fn new(os: SystemOS, arch: SystemArch) -> Self {
        Self {
            os,
            arch,
            libc: Self::default_libc(os),
        }
    }

    /// Return an instance derived from the current system environment.
    /// The libc is detected, which may require executing a command on Linux.
    pub fn from_env() -> Self {
        let os = SystemOS::from_env();

        Self {
            os,
            arch: SystemArch::from_env(),
            libc: SystemLibc::detect(os),
        }
    }

    /// Return the libc to use for the operating system when one has not
    /// been explicitly provided.
    pub fn default_libc(os: SystemOS) -> SystemLibc {
        if os.is_linux() {
            SystemLibc::Gnu
        } else {
            SystemLibc::Unknown
        }
    }

    /// Parse a platform from a string, in the format of `<arch>-<os>`,
    /// `<arch>-<os>-<libc>`, `<os>-<arch>`, `<os>-<arch>-<libc>`, or a
    /// Rust target triple.
    pub fn parse(value: impl AsRef<str>) -> Result<Self, Error> {
        Self::from_str(value.as_ref())
    }

    /// Return a copy of this platform with the provided libc.
    pub fn with_libc(mut self, libc: SystemLibc) -> Self {
        self.libc = libc;
        self
    }

    /// Convert to a Rust target triple, for example, `aarch64-apple-darwin`,
    /// `x86_64-unknown-linux-musl`, or `x86_64-pc-windows-msvc`.
    ///
    /// The libc only applies to Linux, which defaults to GNU when unknown, and
    /// Windows, which uses MSVC unless the libc is GNU. 32-bit ARM targets the
    /// hard-float ABI, for example, `arm-unknown-linux-gnueabihf`.
    pub fn to_rust_platform(&self) -> String {
        let arch = match (self.arch, self.os) {
            (SystemArch::X86, _) => "i686".into(),
            (SystemArch::Riscv64, _) => "riscv64gc".into(),
            (SystemArch::Sparc64, SystemOS::Solaris) => "sparcv9".into(),
            (arch, _) => arch.to_rust_arch(),
        };

        match self.os {
            SystemOS::Android => format!(
                "{arch}-linux-android{}",
                if self.arch == SystemArch::Arm {
                    "eabi"
                } else {
                    ""
                }
            ),
            SystemOS::IOS => format!("{arch}-apple-ios"),
            SystemOS::Linux => format!(
                "{arch}-unknown-linux-{}{}",
                if self.libc == SystemLibc::Musl {
                    "musl"
                } else {
                    "gnu"
                },
                match self.arch {
                    SystemArch::Arm => "eabihf",
                    SystemArch::Mips64 => "abi64",
                    _ => "",
                }
            ),
            SystemOS::MacOS => format!("{arch}-apple-darwin"),
            SystemOS::Solaris => format!(
                "{arch}-{}-solaris",
                if matches!(self.arch, SystemArch::X86 | SystemArch::X64) {
                    "pc"
                } else {
                    "sun"
                }
            ),
            SystemOS::Windows => format!(
                "{arch}-pc-windows-{}",
                if self.libc == SystemLibc::Gnu {
                    "gnu"
                } else {
                    "msvc"
                }
            ),
            SystemOS::Dragonfly | SystemOS::FreeBSD | SystemOS::NetBSD | SystemOS::OpenBSD => {
                format!("{arch}-unknown-{}", self.os)
            }
        }
    }
}

fn parse_enum<T: DeserializeOwned>(value: &str) -> Option<T> {
    serde_json::from_value(Value::String(value.to_owned())).ok()
}

fn parse_platform_arch(value: &str) -> Option<SystemArch> {
    if let Some(arch) = parse_enum(value) {
        return Some(arch);
    }

    // Rust target triple architectures
    Some(match value {
        "i386" | "i586" | "i686" => SystemArch::X86,
        "x86_64h" => SystemArch::X64,
        "aarch64_be" | "arm64e" => SystemArch::Arm64,
        "mipsel" | "mipsisa32r6" | "mipsisa32r6el" => SystemArch::Mips,
        "mips64el" | "mipsisa64r6" | "mipsisa64r6el" => SystemArch::Mips64,
        "powerpc64le" => SystemArch::Powerpc64,
        "sparcv9" => SystemArch::Sparc64,
        arch if arch.starts_with("riscv64") => SystemArch::Riscv64,
        arch if arch.starts_with("armv")
            || arch.starts_with("armeb")
            || arch.starts_with("thumb") =>
        {
            SystemArch::Arm
        }
        _ => return None,
    })
}

fn parse_platform_os(value: &str) -> Option<SystemOS> {
    match value {
        // Rust target triple operating systems
        "darwin" => Some(SystemOS::MacOS),
        _ => parse_enum(value),
    }
}

/// Parse the trailing part, which is either a libc (`gnu`, `musl`, etc), or a
/// Rust target triple environment (`gnueabihf`, `musleabi`, `msvc`, etc).
fn parse_platform_libc(os: SystemOS, value: Option<&str>) -> Option<(SystemOS, SystemLibc)> {
    let Some(value) = value else {
        return Some((os, SystemPlatform::default_libc(os)));
    };

    // Don't parse with serde, as unsupported values deserialize to unknown
    Some(match value {
        "glibc" => (os, SystemLibc::Gnu),
        "unknown" => (os, SystemLibc::Unknown),
        env if env.starts_with("gnu") => (os, SystemLibc::Gnu),
        env if env.starts_with("musl") => (os, SystemLibc::Musl),
        // Android is a Linux target in Rust triples (`aarch64-linux-android`)
        env if os.is_linux() && env.starts_with("android") => {
            (SystemOS::Android, SystemLibc::Unknown)
        }
        "eabi" | "eabihf" | "macabi" | "msvc" | "sim" => (os, SystemLibc::Unknown),
        _ => return None,
    })
}

impl FromStr for SystemPlatform {
    type Err = Error;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let platform = value.trim().to_lowercase();
        let parts = platform.split('-').collect::<Vec<_>>();

        if parts.len() < 2 || parts.len() > 4 || parts.iter().any(|part| part.is_empty()) {
            return Err(Error::InvalidPlatform(value.to_owned()));
        }

        let unknown_part = |kind: &str, part: &str| Error::UnknownPlatformPart {
            kind: kind.into(),
            value: part.to_owned(),
            platform: value.to_owned(),
        };

        // The operating system may come first (`<os>-<arch>-<libc>`), but
        // only when the first part is not an architecture
        if parse_platform_arch(parts[0]).is_none()
            && let Some(os) = parse_platform_os(parts[0])
        {
            if parts.len() > 3 {
                return Err(Error::InvalidPlatform(value.to_owned()));
            }

            let arch = parse_platform_arch(parts[1])
                .ok_or_else(|| unknown_part("architecture", parts[1]))?;

            let (os, libc) = parse_platform_libc(os, parts.get(2).copied())
                .ok_or_else(|| unknown_part("libc", parts[2]))?;

            return Ok(Self { os, arch, libc });
        }

        let arch =
            parse_platform_arch(parts[0]).ok_or_else(|| unknown_part("architecture", parts[0]))?;

        // The operating system follows the architecture, or the vendor
        // when a Rust target triple (`x86_64-unknown-linux-gnu`)
        let Some((os_index, os)) = parts
            .iter()
            .enumerate()
            .skip(1)
            .take(2)
            .find_map(|(index, part)| parse_platform_os(part).map(|os| (index, os)))
        else {
            let is_vendor = matches!(parts[1], "apple" | "pc" | "sun" | "unknown");

            return Err(unknown_part(
                "operating system",
                parts
                    .get(if is_vendor { 2 } else { 1 })
                    .unwrap_or(&parts[1]),
            ));
        };

        let rest = &parts[os_index + 1..];

        if rest.len() > 1 {
            return Err(Error::InvalidPlatform(value.to_owned()));
        }

        let (os, libc) = parse_platform_libc(os, rest.first().copied())
            .ok_or_else(|| unknown_part("libc", rest[0]))?;

        Ok(Self { os, arch, libc })
    }
}

impl TryFrom<String> for SystemPlatform {
    type Error = Error;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::from_str(&value)
    }
}

impl From<SystemPlatform> for String {
    fn from(platform: SystemPlatform) -> Self {
        platform.to_string()
    }
}

impl fmt::Display for SystemPlatform {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.arch, self.os)?;

        if self.libc != SystemLibc::Unknown {
            write!(f, "-{}", self.libc)?;
        }

        Ok(())
    }
}

#[cfg(feature = "schematic")]
impl schematic::Schematic for SystemPlatform {
    fn schema_name() -> Option<String> {
        Some("SystemPlatform".into())
    }

    fn build_schema(mut schema: schematic::SchemaBuilder) -> schematic::Schema {
        schema.set_description(
            "A platform target, composed of an architecture, operating system, and libc.",
        );
        schema.string_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    mod detect_from_loaders {
        use super::*;

        fn detect(arch: &str, files: &[&str]) -> Option<SystemLibc> {
            SystemLibc::detect_from_loaders(arch, |path| files.contains(&path))
        }

        #[test]
        fn glibc_only() {
            for (arch, file) in [
                ("x86", "/lib/ld-linux.so.2"),
                ("x86_64", "/lib64/ld-linux-x86-64.so.2"),
                ("arm", "/lib/ld-linux-armhf.so.3"),
                ("aarch64", "/lib/ld-linux-aarch64.so.1"),
            ] {
                assert_eq!(detect(arch, &[file]), Some(SystemLibc::Gnu), "{arch}");
            }
        }

        #[test]
        fn musl_only() {
            for (arch, file) in [
                ("x86", "/lib/ld-musl-i386.so.1"),
                ("x86_64", "/lib/ld-musl-x86_64.so.1"),
                ("arm", "/lib/ld-musl-armhf.so.1"),
                ("aarch64", "/lib/ld-musl-aarch64.so.1"),
            ] {
                assert_eq!(detect(arch, &[file]), Some(SystemLibc::Musl), "{arch}");
            }
        }

        // Like the `musl` package on Debian, or `gcompat` on Alpine
        #[test]
        fn inconclusive_with_both() {
            assert_eq!(
                detect(
                    "x86_64",
                    &["/lib64/ld-linux-x86-64.so.2", "/lib/ld-musl-x86_64.so.1"]
                ),
                None
            );
        }

        // Like NixOS
        #[test]
        fn inconclusive_with_neither() {
            assert_eq!(detect("x86_64", &[]), None);
        }

        #[test]
        fn ignores_loaders_of_other_architectures() {
            assert_eq!(detect("x86_64", &["/lib/ld-musl-aarch64.so.1"]), None);
        }

        #[test]
        fn inconclusive_for_unsupported_architectures() {
            assert_eq!(SystemLibc::detect_from_loaders("powerpc64", |_| true), None);
        }
    }
}

mod build;
mod checksum;
mod source;
mod verify;

use crate::shapes::*;
use derive_setters::Setters;
use rustc_hash::FxHashMap;
use schematic::Schema;
use std::path::PathBuf;
use version_spec::*;
use warpgate_api::*;

pub use build::*;
pub use checksum::*;
pub use source::*;
pub use verify::*;

/// Enumeration of all available plugin functions that can be implemented by plugins.
///
/// This enum provides type-safe access to plugin function names and eliminates
/// the risk of typos when calling plugin functions. Each variant corresponds to
/// a specific plugin function with its associated input/output types.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PluginFunction {
    /// Register and configure a tool with proto.
    ///
    /// Called when proto first loads a plugin to get basic metadata about the tool
    /// including its name, type, and configuration schema.
    ///
    /// **Input:** [`RegisterToolInput`] | **Output:** [`RegisterToolOutput`]
    RegisterTool,

    /// Define the tool configuration schema.
    ///
    /// **Input:** [`DefineToolConfigInput`] | **Output:** [`DefineToolConfigOutput`]
    DefineToolConfig,

    /// Register a backend with proto.
    ///
    /// Allows plugins to define custom backends for sourcing tools from locations
    /// other than the default registry.
    ///
    /// **Input:** [`RegisterBackendInput`] | **Output:** [`RegisterBackendOutput`]
    RegisterBackend,

    /// Define the backend configuration schema.
    ///
    /// **Input:** [`DefineBackendConfigInput`] | **Output:** [`DefineBackendConfigOutput`]
    DefineBackendConfig,

    /// Detect version files in a project.
    ///
    /// Returns a list of file patterns that should be checked for version information
    /// when auto-detecting tool versions.
    ///
    /// **Input:** [`DetectVersionInput`] | **Output:** [`DetectVersionOutput`]
    DetectVersionFiles,

    /// Parse version information from files.
    ///
    /// Extracts version specifications from configuration files like `.nvmrc`,
    /// `package.json`, `pyproject.toml`, etc.
    ///
    /// **Input:** [`ParseVersionFileInput`] | **Output:** [`ParseVersionFileOutput`]
    ParseVersionFile,

    /// Pin a version to a file in the provided directory.
    ///
    /// **Input:** [`PinVersionInput`] | **Output:** [`PinVersionOutput`]
    PinVersion,

    /// Unpin a version from a file in the provided directory.
    ///
    /// **Input:** [`UnpinVersionInput`] | **Output:** [`UnpinVersionOutput`]
    UnpinVersion,

    /// Load available versions for a tool.
    ///
    /// Fetches the list of available versions that can be installed, including
    /// version aliases like "latest" or "lts".
    ///
    /// **Input:** [`LoadVersionsInput`] | **Output:** [`LoadVersionsOutput`]
    LoadVersions,

    /// Resolve version specifications to concrete versions.
    ///
    /// Takes version requirements or aliases and resolves them to specific
    /// installable versions.
    ///
    /// **Input:** [`ResolveVersionInput`] | **Output:** [`ResolveVersionOutput`]
    ResolveVersion,

    /// Download prebuilt tool archives.
    ///
    /// Provides URLs and metadata for downloading pre-compiled tool binaries
    /// instead of building from source.
    ///
    /// **Input:** [`DownloadPrebuiltInput`] | **Output:** [`DownloadPrebuiltOutput`]
    DownloadPrebuilt,

    /// Provide build instructions for tools.
    ///
    /// Returns the steps needed to build a tool from source, including dependencies,
    /// build commands, and environment requirements.
    ///
    /// **Input:** [`BuildInstructionsInput`] | **Output:** [`BuildInstructionsOutput`]
    BuildInstructions,

    /// Unpack downloaded archives.
    ///
    /// Handles custom unpacking logic for tool archives when the default extraction
    /// methods are insufficient.
    ///
    /// **Input:** [`UnpackArchiveInput`] | **Output:** None
    UnpackArchive,

    /// Verify download checksums.
    ///
    /// Provides custom checksum verification logic for downloaded tool archives
    /// to ensure integrity. Only called for the deprecated `checksum*` fields of
    /// [`DownloadPrebuiltOutput`], and never when its `verify` field is set.
    ///
    /// **Input:** [`VerifyChecksumInput`] | **Output:** [`VerifyChecksumOutput`]
    VerifyChecksum,

    /// Native tool installation.
    ///
    /// Handles tool installation using the tool's own installation methods rather
    /// than proto's standard process.
    ///
    /// **Input:** [`NativeInstallInput`] | **Output:** [`NativeInstallOutput`]
    NativeInstall,

    /// Native tool uninstallation.
    ///
    /// Handles tool removal using the tool's own uninstallation methods rather
    /// than simple directory deletion.
    ///
    /// **Input:** [`NativeUninstallInput`] | **Output:** [`NativeUninstallOutput`]
    NativeUninstall,

    /// Locate tool executables.
    ///
    /// Identifies where executables are located within an installed tool and
    /// configures them for proto's shim system.
    ///
    /// **Input:** [`LocateExecutablesInput`] | **Output:** [`LocateExecutablesOutput`]
    LocateExecutables,

    /// Sync the tool manifest.
    ///
    /// Allows plugins to update proto's inventory of installed versions with
    /// external changes.
    ///
    /// **Input:** [`SyncManifestInput`] | **Output:** [`SyncManifestOutput`]
    SyncManifest,

    /// Sync shell profile configuration.
    ///
    /// Configures shell environment variables and PATH modifications needed for
    /// the tool to work properly.
    ///
    /// **Input:** [`SyncShellProfileInput`] | **Output:** [`SyncShellProfileOutput`]
    SyncShellProfile,

    /// Setup the environment during activation or execution.
    ///
    /// **Input:** [`ActivateEnvironmentInput`] | **Output:** [`ActivateEnvironmentOutput`]
    ActivateEnvironment,
}

impl PluginFunction {
    /// Get the string representation of the plugin function name.
    ///
    /// This returns the actual function name that should be used when calling
    /// the plugin function via WASM.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::RegisterTool => "register_tool",
            Self::DefineToolConfig => "define_tool_config",
            Self::RegisterBackend => "register_backend",
            Self::DefineBackendConfig => "define_backend_config",
            Self::DetectVersionFiles => "detect_version_files",
            Self::ParseVersionFile => "parse_version_file",
            Self::PinVersion => "pin_version",
            Self::UnpinVersion => "unpin_version",
            Self::LoadVersions => "load_versions",
            Self::ResolveVersion => "resolve_version",
            Self::DownloadPrebuilt => "download_prebuilt",
            Self::BuildInstructions => "build_instructions",
            Self::UnpackArchive => "unpack_archive",
            Self::VerifyChecksum => "verify_checksum",
            Self::NativeInstall => "native_install",
            Self::NativeUninstall => "native_uninstall",
            Self::LocateExecutables => "locate_executables",
            Self::SyncManifest => "sync_manifest",
            Self::SyncShellProfile => "sync_shell_profile",
            Self::ActivateEnvironment => "activate_environment",
        }
    }
}

impl AsRef<str> for PluginFunction {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

pub(crate) fn is_false(value: &bool) -> bool {
    !(*value)
}

pub(crate) fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    value == &T::default()
}

api_struct!(
    /// Information about the current state of the plugin,
    /// after a version has been resolved.
    pub struct PluginContext {
        /// The version of proto (the core crate) calling plugin functions.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub proto_version: Option<Version>,

        /// Virtual path to the tool's temporary directory.
        pub temp_dir: VirtualPath,

        /// Virtual path to the tool's installation directory.
        pub tool_dir: VirtualPath,

        /// Current version. Will be a "latest" alias if not resolved.
        pub version: VersionSpec,

        /// Virtual path to the current working directory.
        pub working_dir: VirtualPath,
    }
);

api_struct!(
    /// Information about the current state of the plugin,
    /// before a version has been resolved.
    pub struct PluginUnresolvedContext {
        /// The version of proto (the core crate) calling plugin functions.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub proto_version: Option<Version>,

        /// Virtual path to the tool's temporary directory.
        pub temp_dir: VirtualPath,

        /// Virtual path to the current working directory.
        pub working_dir: VirtualPath,
    }
);

api_unit_enum!(
    /// Supported types of plugins.
    pub enum PluginType {
        #[serde(alias = "CommandLine", alias = "CLI", alias = "cli")]
        CommandLine,
        #[default]
        #[serde(alias = "Language", alias = "lang")]
        Language,
        #[serde(
            alias = "DependencyManager",
            alias = "DM",
            alias = "dm",
            alias = "PackageManager",
            alias = "PM",
            alias = "pm"
        )]
        DependencyManager,
        #[serde(alias = "VersionManager", alias = "VM", alias = "vm")]
        VersionManager,
    }
);

api_struct!(
    /// Input passed to the `register_tool` function.
    pub struct RegisterToolInput {
        /// ID of the tool, as it was configured.
        pub id: Id,
    }
);

api_struct!(
    /// Controls aspects of the tool inventory.
    #[serde(default)]
    pub struct ToolInventoryOptions {
        /// Override the tool inventory directory path (where all versions are installed).
        /// This is an advanced feature and should only be used when absolutely necessary.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub override_dir: Option<VirtualPath>,

        /// Override the name of the tool inventory directory. If you want to override the
        /// entire path, use `override_dir` instead.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub override_dir_name: Option<String>,

        /// When the inventory is backend managed, scope the inventory directory name
        /// with the backend as a prefix.
        #[serde(skip_serializing_if = "is_false")]
        pub scoped_backend_dir: bool,

        /// Suffix to append to all versions when labeling directories.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub version_suffix: Option<String>,
    }
);

api_unit_enum!(
    /// Supported strategies for installing a tool.
    pub enum InstallStrategy {
        #[serde(alias = "BuildFromSource")]
        BuildFromSource,
        #[default]
        #[serde(alias = "DownloadPrebuilt")]
        DownloadPrebuilt,
    }
);

api_struct!(
    /// Options related to lockfile integration.
    #[serde(default)]
    pub struct ToolLockOptions {
        /// Ignore operating system and architecture values
        /// when matching against records in the lockfile.
        #[serde(skip_serializing_if = "is_false")]
        pub ignore_os_arch: bool,

        /// Additional metadata to include in lockfile records for this tool.
        #[serde(skip_serializing_if = "FxHashMap::is_empty")]
        pub metadata: FxHashMap<String, String>,

        /// Do not record the install in the lockfile.
        #[serde(skip_serializing_if = "is_false")]
        pub no_record: bool,
    }
);

api_struct!(
    /// Output returned by the `register_tool` function.
    pub struct RegisterToolOutput {
        /// Default strategy to use when installing a tool.
        #[serde(default)]
        pub default_install_strategy: InstallStrategy,

        /// Default alias or version to use as a fallback.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub default_version: Option<UnresolvedVersionSpec>,

        /// List of deprecation messages that will be displayed to users
        /// of this plugin.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub deprecations: Vec<String>,

        /// Controls aspects of the tool inventory.
        #[serde(default, skip_serializing_if = "is_default", alias = "inventory")]
        pub inventory_options: ToolInventoryOptions,

        /// Options for integrating with a lockfile.
        #[serde(default, skip_serializing_if = "is_default")]
        pub lock_options: ToolLockOptions,

        /// Minimum version of proto required to execute this plugin.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub minimum_proto_version: Option<Version>,

        /// Human readable name of the tool.
        pub name: String,

        /// Version of the plugin.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub plugin_version: Option<Version>,

        /// Other plugins that this plugin requires.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub requires: Vec<String>,

        /// Names of commands that will self-upgrade the tool, and conflict with
        /// proto's inventory. When ran through proto, the command will not execute.
        /// Instead an upgrade through proto is offered in interactive terminals,
        /// otherwise an error is returned.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub self_upgrade_commands: Vec<String>,

        /// Type of the tool.
        #[serde(rename = "type")]
        pub type_of: PluginType,

        /// Whether this plugin is unstable or not.
        #[serde(default)]
        pub unstable: Switch,
    }
);

pub type ConfigSchema = Schema;

api_struct!(
    /// Output returned from the `define_tool_config` function.
    pub struct DefineToolConfigOutput {
        /// Schema shape of the tool's configuration.
        pub schema: ConfigSchema,
    }
);

// BACKEND

api_struct!(
    /// Input passed to the `register_backend` function.
    pub struct RegisterBackendInput {
        /// Current tool context.
        pub context: PluginUnresolvedContext,

        /// ID of the tool, as it was configured.
        pub id: Id,
    }
);

api_struct!(
    /// Output returned by the `register_backend` function.
    pub struct RegisterBackendOutput {
        /// Unique identifier for this backend. Will be used as the folder name
        /// when utilizing builders (via `source`).
        pub backend_id: Id,

        /// List of executables, relative from the backend directory,
        /// that will be executed in the context of proto.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub exes: Vec<PathBuf>,

        /// Location in which to acquire source files for the backend.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub source: Option<SourceLocation>,
    }
);

api_struct!(
    /// Output returned from the `define_backend_config` function.
    pub struct DefineBackendConfigOutput {
        /// Schema shape of the backend's configuration.
        pub schema: ConfigSchema,
    }
);

// VERSION DETECTION/PINNING

api_struct!(
    /// Input passed to the `detect_version_files` function.
    pub struct DetectVersionInput {
        /// Current tool context.
        pub context: PluginUnresolvedContext,
    }
);

api_struct!(
    /// Output returned by the `detect_version_files` function.
    #[serde(default)]
    pub struct DetectVersionOutput {
        /// List of files that should be checked for version information.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub files: Vec<String>,

        /// List of path patterns to ignore when traversing directories.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub ignore: Vec<String>,
    }
);

api_struct!(
    /// Input passed to the `parse_version_file` function.
    pub struct ParseVersionFileInput {
        /// File contents to parse/extract a version from.
        #[deprecated(note = "Use `path` to read the file contents instead.")]
        pub content: String,

        /// Current tool context.
        pub context: PluginUnresolvedContext,

        /// Name of file that's being parsed.
        pub file: String,

        /// Virtual path to the file being parsed.
        pub path: VirtualPath,
    }
);

api_struct!(
    /// Output returned by the `parse_version_file` function.
    #[serde(default)]
    pub struct ParseVersionFileOutput {
        /// The version that was extracted from the file.
        /// Can be a semantic version or a version requirement/range.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub version: Option<UnresolvedVersionSpec>,

        /// When true and no `version` is returned, skip the plugin's remaining
        /// files in the current directory. Parent directories are still checked.
        #[serde(skip_serializing_if = "is_false")]
        pub stop: bool,
    }
);

api_struct!(
    /// Input passed to the `pin_version` function.
    pub struct PinVersionInput {
        /// Current tool context.
        pub context: PluginUnresolvedContext,

        /// Virtual directory in which the pin should occur.
        pub dir: VirtualPath,

        /// The version to pin.
        pub version: UnresolvedVersionSpec,
    }
);

api_struct!(
    /// Output returned by the `pin_version` function.
    #[serde(default)]
    pub struct PinVersionOutput {
        /// Virtual path of the file the version was pinned to.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub file: Option<VirtualPath>,

        /// Error message if the pin failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,

        /// Whether the pin was successful.
        pub pinned: bool,
    }
);

api_struct!(
    /// Input passed to the `unpin_version` function.
    pub struct UnpinVersionInput {
        /// Current tool context.
        pub context: PluginUnresolvedContext,

        /// Virtual directory in which the unpin should occur.
        pub dir: VirtualPath,
    }
);

api_struct!(
    /// Output returned by the `unpin_version` function.
    #[serde(default)]
    pub struct UnpinVersionOutput {
        /// Virtual path of the file the version was unpinned from.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub file: Option<VirtualPath>,

        /// Error message if the unpin failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,

        /// Whether the unpin was successful.
        pub unpinned: bool,

        /// The version that was unpinned.
        pub version: Option<UnresolvedVersionSpec>,
    }
);

// DOWNLOAD, BUILD, INSTALL, VERIFY

api_struct!(
    /// Input passed to the `native_install` function.
    pub struct NativeInstallInput {
        /// Current tool context.
        pub context: PluginContext,

        /// Whether to force install or not.
        pub force: bool,

        /// Virtual directory to install to.
        pub install_dir: VirtualPath,

        /// Virtual directory for temporary files, unique to this install,
        /// and removed once the install finishes.
        #[serde(default)]
        pub temp_dir: VirtualPath,
    }
);

api_struct!(
    /// Output returned by the `native_install` function.
    pub struct NativeInstallOutput {
        /// A checksum/hash that was generated.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub checksum: Option<Checksum>,

        /// Error message if the install failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,

        /// Whether the install was successful.
        pub installed: bool,

        /// Whether to skip the install process or not.
        #[serde(default)]
        pub skip_install: bool,
    }
);

api_struct!(
    /// Input passed to the `native_uninstall` function.
    pub struct NativeUninstallInput {
        /// Current tool context.
        pub context: PluginContext,

        /// Virtual directory to uninstall from.
        pub uninstall_dir: VirtualPath,
    }
);

api_struct!(
    /// Output returned by the `native_uninstall` function.
    pub struct NativeUninstallOutput {
        /// Error message if the uninstall failed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub error: Option<String>,

        /// Whether the install was successful.
        pub uninstalled: bool,

        /// Whether to skip the uninstall process or not.
        #[serde(default)]
        pub skip_uninstall: bool,
    }
);

api_struct!(
    /// Input passed to the `download_prebuilt` function.
    pub struct DownloadPrebuiltInput {
        /// Current tool context.
        pub context: PluginContext,

        /// Virtual directory to install to.
        pub install_dir: VirtualPath,

        /// Virtual directory for temporary files, which the pre-built is also
        /// downloaded to. Unique to this download, and removed once it finishes.
        #[serde(default)]
        pub temp_dir: VirtualPath,
    }
);

api_struct!(
    /// Output returned by the `download_prebuilt` function.
    #[serde(default)]
    pub struct DownloadPrebuiltOutput {
        /// Name of the direct folder within the archive that contains the tool,
        /// and will be removed when unpacking the archive.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub archive_prefix: Option<String>,

        /// The checksum hash itself.
        ///
        /// Deprecated, use `verify` instead.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub checksum: Option<Checksum>,

        /// File name of the checksum to download. If not provided,
        /// will attempt to extract it from the URL.
        ///
        /// Deprecated, use `verify` instead.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub checksum_name: Option<String>,

        /// Public key to use for checksum verification.
        ///
        /// Deprecated, use `verify` instead.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub checksum_public_key: Option<String>,

        /// A secure URL to download the checksum file for verification.
        /// If the tool does not support checksum verification, this setting can be omitted.
        ///
        /// Deprecated, use `verify` instead.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub checksum_url: Option<String>,

        /// File name of the archive to download. If not provided,
        /// will attempt to extract it from the URL.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub download_name: Option<String>,

        /// A secure URL to download the tool/archive.
        pub download_url: String,

        /// A map of HTTP headers to include in all requests
        /// during the download phase.
        #[serde(skip_serializing_if = "FxHashMap::is_empty")]
        pub http_headers: FxHashMap<String, String>,

        /// A script file, relative from the install directory, to execute after
        /// the prebuilt has been installed.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub post_script: Option<PathBuf>,

        /// A list of arguments to pass to the script file when executing it.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub post_script_args: Vec<String>,

        /// Name of the build that was chosen, when the tool distributes more
        /// than one build for the same platform, for example, `baseline` for a
        /// build that doesn't require AVX2. The default build should not have a
        /// variant. Recorded in the lockfile, so that each build is verified
        /// against its own checksum.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub variant: Option<String>,

        /// Verifiers for the downloaded archive, all of which must pass. When set,
        /// the deprecated `checksum*` fields, and the `verify_checksum` function,
        /// are ignored. If empty, and those fields are not set, the download is
        /// not verified.
        #[cfg_attr(feature = "schematic", schema(nested))]
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub verify: Vec<Verifier>,
    }
);

api_struct!(
    /// Input passed to the `unpack_archive` function.
    pub struct UnpackArchiveInput {
        /// Current tool context.
        pub context: PluginContext,

        /// Virtual path to the downloaded file.
        pub input_file: VirtualPath,

        /// Virtual directory to unpack the archive into, or copy the executable to.
        pub output_dir: VirtualPath,
    }
);

api_struct!(
    /// Input passed to the `verify_checksum` function.
    pub struct VerifyChecksumInput {
        /// Current tool context.
        pub context: PluginContext,

        /// Virtual path to the checksum file.
        pub checksum_file: VirtualPath,

        /// A checksum of the downloaded file. Uses the algorithm of the inline
        /// checksum, otherwise it's detected from the name of the checksum file,
        /// or the hashes within it. Defaults to SHA256 if it can't be detected,
        /// and for signature files.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub download_checksum: Option<Checksum>,

        /// Virtual path to the downloaded file.
        pub download_file: VirtualPath,
    }
);

api_struct!(
    /// Output returned by the `verify_checksum` function.
    pub struct VerifyChecksumOutput {
        /// Was the checksum correct?
        pub verified: bool,
    }
);

// EXECUTABLES, BINARYS, GLOBALS

api_struct!(
    /// Input passed to the `locate_executables` function.
    pub struct LocateExecutablesInput {
        /// Current tool context.
        pub context: PluginContext,

        /// Virtual directory the tool was installed to.
        pub install_dir: VirtualPath,
    }
);

api_struct!(
    /// Configuration for generated shim and symlinked executable files.
    #[derive(Setters)]
    #[serde(default)]
    pub struct ExecutableConfig {
        /// The file to execute, relative from the tool directory.
        /// Does *not* support virtual paths.
        #[setters(strip_option)]
        #[serde(skip_serializing_if = "Option::is_none")]
        pub exe_path: Option<PathBuf>,

        /// The executable path to use for symlinking instead of `exe_path`.
        /// This should only be used when `exe_path` is a non-standard executable.
        #[setters(strip_option)]
        #[serde(skip_serializing_if = "Option::is_none")]
        pub exe_link_path: Option<PathBuf>,

        /// Do not symlink a binary in `~/.proto/bin`.
        #[serde(skip_serializing_if = "is_false")]
        pub no_bin: bool,

        /// Do not generate a shim in `~/.proto/shims`.
        #[serde(skip_serializing_if = "is_false")]
        pub no_shim: bool,

        /// List of arguments to append to the parent executable, but prepend before
        /// all other arguments.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub parent_exe_args: Vec<String>,

        /// The parent executable name required to execute the local executable path.
        #[setters(into, strip_option)]
        #[serde(skip_serializing_if = "Option::is_none")]
        pub parent_exe_name: Option<String>,

        /// Whether this is the primary executable or not.
        #[serde(skip_serializing_if = "is_false")]
        pub primary: bool,

        /// Custom args to prepend to user-provided args within the generated shim.
        #[setters(strip_option)]
        #[serde(skip_serializing_if = "Option::is_none")]
        pub shim_before_args: Option<StringOrVec>,

        /// Custom args to append to user-provided args within the generated shim.
        #[setters(strip_option)]
        #[serde(skip_serializing_if = "Option::is_none")]
        pub shim_after_args: Option<StringOrVec>,

        /// Custom environment variables to set when executing the shim.
        #[setters(strip_option)]
        #[serde(skip_serializing_if = "Option::is_none")]
        pub shim_env_vars: Option<FxHashMap<String, String>>,

        /// Update the file permissions to executable. This only exists as these
        /// values cannot be changed from within WASM.
        #[serde(skip_serializing_if = "is_false")]
        pub update_perms: bool,
    }
);

impl ExecutableConfig {
    pub fn new<T: AsRef<str>>(exe_path: T) -> Self {
        Self {
            exe_path: Some(PathBuf::from(exe_path.as_ref())),
            ..ExecutableConfig::default()
        }
    }

    pub fn new_primary<T: AsRef<str>>(exe_path: T) -> Self {
        Self {
            exe_path: Some(PathBuf::from(exe_path.as_ref())),
            primary: true,
            ..ExecutableConfig::default()
        }
    }

    pub fn with_parent<T: AsRef<str>, P: AsRef<str>>(exe_path: T, parent_exe: P) -> Self {
        Self {
            exe_path: Some(PathBuf::from(exe_path.as_ref())),
            parent_exe_name: Some(parent_exe.as_ref().to_owned()),
            ..ExecutableConfig::default()
        }
    }
}

api_struct!(
    /// Output returned by the `locate_executables` function.
    #[serde(default)]
    pub struct LocateExecutablesOutput {
        /// Configures executable information to be used as proto bins/shims.
        /// The map key will be the name of the executable file.
        #[serde(skip_serializing_if = "FxHashMap::is_empty")]
        pub exes: FxHashMap<String, ExecutableConfig>,

        /// Relative directory path from the tool install directory in which
        /// pre-installed executables can be located. This directory path
        /// will be used during `proto activate`, but not for bins/shims.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub exes_dirs: Vec<PathBuf>,

        /// List of directory paths to find the globals installation directory.
        /// Each path supports environment variable expansion.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub globals_lookup_dirs: Vec<String>,

        /// A string that all global executables are prefixed with, and will be removed
        /// when listing and filtering available globals.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub globals_prefix: Option<String>,
    }
);

api_struct!(
    /// Input passed to the `activate_environment` function.
    pub struct ActivateEnvironmentInput {
        /// Current tool context.
        pub context: PluginContext,

        /// Path to the global packages directory for the tool, if found.
        pub globals_dir: Option<VirtualPath>,
    }
);

api_struct!(
    /// Output returned by the `activate_environment` function.
    #[serde(default)]
    pub struct ActivateEnvironmentOutput {
        /// Additional environment variables to set. Will overwrite any existing variables.
        pub env: FxHashMap<String, String>,

        /// List of real or virtual paths to prepend to `PATH`. Tool specific executables
        /// and globals directories do NOT need to be included here, as they
        /// are automatically included.
        pub paths: Vec<PathBuf>,
    }
);

// VERSION RESOLVING

api_struct!(
    /// Input passed to the `load_versions` function.
    pub struct LoadVersionsInput {
        /// Current tool context.
        pub context: PluginUnresolvedContext,

        /// The alias or version currently being resolved.
        pub initial: UnresolvedVersionSpec,
    }
);

api_struct!(
    /// Output returned by the `load_versions` function.
    #[serde(default)]
    pub struct LoadVersionsOutput {
        /// Latest canary version.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub canary: Option<UnresolvedVersionSpec>,

        /// Latest stable version.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub latest: Option<UnresolvedVersionSpec>,

        /// Mapping of aliases (channels, etc) to a version.
        #[serde(skip_serializing_if = "FxHashMap::is_empty")]
        pub aliases: FxHashMap<String, UnresolvedVersionSpec>,

        /// List of available production versions to install.
        #[serde(skip_serializing_if = "Vec::is_empty")]
        pub versions: Vec<VersionSpec>,
    }
);

impl LoadVersionsOutput {
    /// Create the output from a list of strings that'll be parsed as versions.
    /// The latest version will be the highest version number.
    pub fn from(values: Vec<String>) -> Result<Self, SpecError> {
        let mut versions = vec![];

        for value in values {
            versions.push(VersionSpec::parse(&value)?);
        }

        Ok(Self::from_versions(versions))
    }

    /// Create the output from a list of version specifications.
    /// The latest version will be the highest version number.
    pub fn from_versions(versions: Vec<VersionSpec>) -> Self {
        let mut output = LoadVersionsOutput::default();
        let mut latest: Option<&VersionSpec> = None;

        for version in &versions {
            if let Some(inner) = version.as_version()
                && inner.prerelease.is_none()
                && inner.build.is_none()
                && latest
                    .and_then(|spec| spec.as_version())
                    .is_none_or(|max| inner > max)
            {
                latest = Some(version);
            }
        }

        output.latest = Some(match latest {
            Some(spec) => spec.to_unresolved_spec(),
            None => UnresolvedVersionSpec::parse("0.0.0").unwrap(),
        });

        output
            .aliases
            .insert("latest".into(), output.latest.clone().unwrap());

        output.versions = versions;
        output
    }
}

api_struct!(
    /// Input passed to the `resolve_version` function.
    pub struct ResolveVersionInput {
        /// Current tool context.
        pub context: PluginUnresolvedContext,

        /// The alias or version currently being resolved.
        pub initial: UnresolvedVersionSpec,
    }
);

api_struct!(
    /// Output returned by the `resolve_version` function.
    #[serde(default)]
    pub struct ResolveVersionOutput {
        /// New alias or version candidate to resolve.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub candidate: Option<UnresolvedVersionSpec>,

        /// An explicitly resolved version to be used as-is.
        /// Note: Only use this field if you know what you're doing!
        #[serde(skip_serializing_if = "Option::is_none")]
        pub version: Option<VersionSpec>,
    }
);

// MISCELLANEOUS

api_struct!(
    /// Input passed to the `sync_manifest` function.
    pub struct SyncManifestInput {
        /// Current tool context.
        pub context: PluginUnresolvedContext,
    }
);

api_struct!(
    /// Output returned by the `sync_manifest` function.
    #[serde(default)]
    pub struct SyncManifestOutput {
        /// List of versions that are currently installed. Will replace
        /// what is currently in the manifest.
        #[serde(skip_serializing_if = "Option::is_none")]
        pub versions: Option<Vec<VersionSpec>>,

        /// Whether to skip the syncing process or not.
        pub skip_sync: bool,
    }
);

api_struct!(
    /// Input passed to the `sync_shell_profile` function.
    pub struct SyncShellProfileInput {
        /// Current tool context.
        pub context: PluginContext,

        /// Arguments passed after `--` that was directly passed to the tool's executable.
        pub passthrough_args: Vec<String>,
    }
);

api_struct!(
    /// Output returned by the `sync_shell_profile` function.
    pub struct SyncShellProfileOutput {
        /// An environment variable to check for in the shell profile.
        /// If the variable exists, injecting path and exports will be avoided.
        pub check_var: String,

        /// A mapping of environment variables that will be injected as exports.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub export_vars: Option<FxHashMap<String, String>>,

        /// A list of paths to prepend to the `PATH` environment variable.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub extend_path: Option<Vec<String>>,

        /// Whether to skip the syncing process or not.
        #[serde(default)]
        pub skip_sync: bool,
    }
);

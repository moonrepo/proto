use crate::config::PluginType;
use crate::env::ProtoEnvironment;
use crate::helpers::get_proto_version;
use crate::host::create_proto_host_functions;
use crate::id::Id;
use crate::layout::{Inventory, encode_dir_name};
use crate::lockfile::LockRecord;
use crate::tool_context::ToolContext;
use crate::tool_error::ProtoToolError;
use crate::tool_spec::ToolSpec;
use crate::utils::{archive, git};
use proto_pdk_api::{
    PluginContext, PluginFunction, PluginUnresolvedContext, RealPath, RegisterBackendInput,
    RegisterBackendOutput, RegisterToolInput, RegisterToolOutput, SourceLocation, VersionSpec,
};
use rustc_hash::FxHashMap;
use starbase_styles::color;
use starbase_utils::net::DownloadOptions;
use starbase_utils::{fs, hash, path};
use std::fmt::{self, Debug};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use system_env::SystemPlatform;
use tracing::{debug, instrument};
use warpgate::{
    PluginContainer, PluginLocator, PluginManifest, VirtualPath, Wasm, host::HostData,
    is_insecure_url,
};

pub type ToolMetadata = RegisterToolOutput;

pub struct Tool {
    pub context: ToolContext,
    pub locator: Option<PluginLocator>,
    pub metadata: ToolMetadata,
    pub plugin: Arc<PluginContainer>,
    pub proto: Arc<ProtoEnvironment>,
    pub ty: PluginType,

    // Store
    pub inventory: Inventory,

    // Cache
    pub(crate) backend_registered: bool,
    pub(crate) cache: bool,
}

impl Tool {
    pub async fn new(
        context: ToolContext,
        proto: Arc<ProtoEnvironment>,
        plugin: Arc<PluginContainer>,
    ) -> Result<Self, ProtoToolError> {
        debug!(
            "Created tool {} and its WASM runtime",
            color::id(context.as_str())
        );

        let mut tool = Tool {
            backend_registered: false,
            cache: true,
            context,
            inventory: Inventory::default(),
            locator: None,
            metadata: ToolMetadata::default(),
            plugin,
            proto,
            ty: PluginType::Tool,
        };

        tool.register_tool().await?;

        if tool.context.backend.is_some() {
            tool.register_backend().await?;
        }

        Ok(tool)
    }

    #[instrument(name = "new_tool", skip(wasm))]
    pub async fn load<I: AsRef<ToolContext> + Debug, P: AsRef<ProtoEnvironment> + Debug>(
        context: I,
        proto: P,
        wasm: Wasm,
    ) -> Result<Self, ProtoToolError> {
        let proto = proto.as_ref();

        Self::load_from_manifest(context, proto, Self::create_plugin_manifest(proto, wasm)?).await
    }

    pub async fn load_from_manifest<I: AsRef<ToolContext>, P: AsRef<ProtoEnvironment>>(
        context: I,
        proto: P,
        manifest: PluginManifest,
    ) -> Result<Self, ProtoToolError> {
        let context = context.as_ref();
        let proto = proto.as_ref();
        let config = proto.load_config()?;

        debug!(
            "Creating tool {} and instantiating plugin",
            color::id(context.as_str())
        );

        Self::new(
            context.to_owned(),
            Arc::new(proto.to_owned()),
            Arc::new(PluginContainer::new(
                context.id.clone(),
                manifest,
                create_proto_host_functions(
                    HostData {
                        cache_dir: proto.store.cache_dir.clone(),
                        foreign_platform: proto
                            .is_foreign_platform()
                            .then(|| proto.get_host_platform().to_string()),
                        http_client: Arc::clone(proto.get_plugin_loader()?.get_http_client()?),
                        virtual_paths: proto.get_virtual_paths(),
                        working_dir: proto.working_dir.clone(),
                    },
                    config
                        .get_tool_config(context)
                        .and_then(|tool_config| tool_config.versions_source.as_ref())
                        .map(|source| source.to_owned()),
                ),
            )?),
        )
        .await
    }

    pub fn create_plugin_manifest<P: AsRef<ProtoEnvironment>>(
        proto: P,
        wasm: Wasm,
    ) -> Result<PluginManifest, ProtoToolError> {
        let proto = proto.as_ref();
        let paths = proto.get_virtual_paths();

        // The host path must exist or extism errors!
        proto.create_virtual_path_dirs(&paths)?;

        let virtual_paths = paths
            .into_iter()
            .map(|(host, guest)| (host.to_string_lossy().to_string(), guest))
            .collect::<FxHashMap<_, _>>();

        let mut manifest = PluginManifest::new([wasm]);
        manifest = manifest.with_allowed_host("*");
        manifest = manifest.with_allowed_paths(virtual_paths.into_iter());
        // manifest = manifest.with_timeout(Duration::from_secs(90));

        #[cfg(debug_assertions)]
        {
            manifest = manifest.with_timeout(std::time::Duration::from_secs(300));
        }

        Ok(manifest)
    }

    /// Disable caching when applicable.
    pub fn disable_caching(&mut self) {
        self.cache = false;
    }

    /// Return the backend identifier.
    pub fn get_backend(&self) -> Option<&Id> {
        self.context.backend.as_ref()
    }

    /// Return the prefix for environment variable names.
    pub fn get_env_var_prefix(&self) -> String {
        format!("PROTO_{}", self.get_id().to_env_var())
    }

    /// Return the tool identifier for use within file names.
    pub fn get_file_name(&self) -> &str {
        let id = self.get_id().as_str();

        // May be an npm package with a scope,
        // so remove the scope and return the name
        match id.rfind('/') {
            Some(index) => &id[index + 1..],
            None => id,
        }
    }

    /// Return the tool identifier.
    pub fn get_id(&self) -> &Id {
        &self.context.id
    }

    /// Return an absolute path to the tool's inventory directory.
    /// The inventory houses installed versions, the manifest, and more.
    pub fn get_inventory_dir(&self) -> &Path {
        &self.inventory.dir
    }

    /// Return a human readable name for the tool.
    pub fn get_name(&self) -> &str {
        &self.metadata.name
    }

    /// Return the platform that the tool is installed and locked for, which is
    /// the host machine's, unless it was loaded for another platform with
    /// [`ProtoEnvironment::for_platform`].
    pub fn get_platform(&self) -> &SystemPlatform {
        self.proto.get_host_platform()
    }

    /// Return the tools that this tool requires, which are those required by
    /// the plugin, followed by those configured with `[tools.*].requires`.
    pub fn get_requires(&self) -> Result<Vec<ToolContext>, ProtoToolError> {
        let mut requires = vec![];

        for require in &self.metadata.requires {
            requires.push(ToolContext::parse(require)?);
        }

        if let Some(tool_config) = self.proto.load_config()?.get_tool_config(&self.context) {
            requires.extend(tool_config.requires.iter().cloned());
        }

        let mut list: Vec<ToolContext> = Vec::with_capacity(requires.len());

        for context in requires {
            if context == self.context {
                return Err(ProtoToolError::RequiresItself {
                    tool: self.context.to_string(),
                });
            }

            if !list.contains(&context) {
                list.push(context);
            }
        }

        Ok(list)
    }

    /// Return an absolute path to a temp directory solely for this tool.
    pub fn get_temp_dir(&self) -> &Path {
        &self.inventory.temp_dir
    }

    /// Return an absolute path to a temp directory unique to the resolved
    /// version of this tool. Downloads are staged here, and the directory
    /// also acts as the lock root that serializes concurrent installs of
    /// the same version. This *requires* the spec to have been resolved
    /// before hand, so that all processes derive the same path regardless
    /// of the version requirement they started from.
    pub fn get_version_temp_dir(&self, spec: &ToolSpec) -> PathBuf {
        self.get_temp_dir().join(hash::base64::from_bytes(
            spec.get_resolved_version().to_string(),
        ))
    }

    /// Return an absolute path to the tool's install directory for the currently resolved version.
    pub fn get_product_dir(&self, spec: &ToolSpec) -> PathBuf {
        match &spec.version {
            Some(version) => self.inventory.get_product_dir(version),
            None => self.inventory.get_product_dir(&VersionSpec::default()),
        }
    }

    /// Return true if this tool instance is a backend plugin.
    pub fn is_backend_plugin(&self) -> bool {
        self.ty == PluginType::Backend
    }

    /// Return true if the tool has been installed. This *requires* the spec to
    /// have been resolved before hand.
    ///
    /// A version whose temp directory is locked is reported as not installed,
    /// since another process is currently (re)installing it. Callers that hold
    /// that install lock themselves must use [`Tool::is_installed_while_locked`]
    /// instead, as the probe cannot tell their own lock apart from another
    /// process's.
    pub fn is_installed(&self, spec: &ToolSpec) -> bool {
        self.check_is_installed(spec, false)
    }

    /// Variant of [`Tool::is_installed`] for callers that hold the install lock
    /// on the version's temp directory, which skips the lock probe.
    pub fn is_installed_while_locked(&self, spec: &ToolSpec) -> bool {
        self.check_is_installed(spec, true)
    }

    fn check_is_installed(&self, spec: &ToolSpec, holds_install_lock: bool) -> bool {
        let dir = self.get_product_dir(spec);

        debug!(
            tool = self.context.as_str(),
            install_dir = ?dir,
            "Checking if tool is installed",
        );

        let installed = spec.version.as_ref().is_some_and(|v| {
            !v.is_latest() && self.inventory.manifest.installed_versions.contains(v)
        }) && dir.exists()
            && (holds_install_lock || !self.is_installing(spec));

        if installed {
            debug!(
                tool = self.context.as_str(),
                install_dir = ?dir,
                "Tool has already been installed",
            );
        } else {
            debug!(tool = self.context.as_str(), "Tool has not been installed");
        }

        installed
    }

    /// Return true if another process is currently installing the version,
    /// as it holds the install lock on the version's temp directory. This
    /// *requires* the spec to have been resolved before hand. A process that
    /// holds the lock itself also receives true.
    pub fn is_installing(&self, spec: &ToolSpec) -> bool {
        fs::is_dir_locked(self.get_version_temp_dir(spec))
    }

    /// Return true if another process is currently installing any version
    /// of this tool. See [`Tool::is_installing`] for more information.
    pub fn is_installing_any(&self) -> bool {
        let Ok(entries) = fs::read_dir(self.get_temp_dir()) else {
            return false;
        };

        entries
            .iter()
            .any(|entry| entry.path().is_dir() && fs::is_dir_locked(entry.path()))
    }

    /// Convert a virtual path to a real path.
    pub fn to_real_path(&self, path: impl AsRef<Path>) -> RealPath {
        self.plugin.to_real_path(path)
    }

    /// Convert a real path to a virtual path.
    pub fn to_virtual_path(&self, path: impl AsRef<Path>) -> VirtualPath {
        self.plugin.to_virtual_path(path)
    }
}

// APIs

impl Tool {
    /// Return contextual information to pass to WASM plugin functions.
    pub fn create_plugin_context(&self, spec: &ToolSpec) -> PluginContext {
        PluginContext {
            proto_version: Some(get_proto_version().to_owned()),
            temp_dir: self.to_virtual_path(self.get_temp_dir()),
            tool_dir: self.to_virtual_path(self.get_product_dir(spec)),
            version: spec.get_resolved_version(),
            working_dir: self.to_virtual_path(&self.proto.working_dir),
        }
    }

    /// Return contextual information to pass to WASM plugin functions,
    /// representing an unresolved state, which has no version or tool
    /// data.
    pub fn create_plugin_unresolved_context(&self) -> PluginUnresolvedContext {
        PluginUnresolvedContext {
            proto_version: Some(get_proto_version().to_owned()),
            temp_dir: self.to_virtual_path(&self.inventory.temp_dir),
            working_dir: self.to_virtual_path(&self.proto.working_dir),
        }
    }

    /// Create an initial lock record.
    pub fn create_locked_record(&self) -> LockRecord {
        let mut record = LockRecord {
            backend: self.context.backend.clone(),
            ..Default::default()
        };

        if !self.metadata.lock_options.ignore_os_arch {
            record.set_platform(self.get_platform());
        }

        record
    }

    /// Register the tool by loading initial metadata and persisting it.
    #[instrument(skip(self))]
    pub async fn register_tool(&mut self) -> Result<(), ProtoToolError> {
        let metadata: RegisterToolOutput = self
            .plugin
            .cache_func_with(
                PluginFunction::RegisterTool,
                RegisterToolInput {
                    id: self.get_id().to_owned(),
                },
            )
            .await?;

        #[cfg(not(debug_assertions))]
        if let Some(mut expected_version) = metadata.minimum_proto_version.clone() {
            if expected_version.prerelease.is_none() {
                expected_version.prerelease = Some("alpha.0".into());
            }

            let actual_version = get_proto_version();

            if actual_version < &expected_version {
                return Err(ProtoToolError::InvalidMinimumVersion {
                    tool: metadata.name,
                    id: self.get_id().clone(),
                    expected: expected_version.to_string(),
                    actual: actual_version.to_string(),
                }
                .into());
            }
        }

        let inventory_id =
            if metadata.inventory_options.scoped_backend_dir && self.context.backend.is_some() {
                Id::new(
                    self.context
                        .as_str()
                        .replace(':', "__")
                        .replace('/', "_")
                        .replace('@', ""),
                )?
            } else if let Some(custom_id) = &metadata.inventory_options.override_dir_name {
                Id::new(custom_id)?
            } else {
                self.context.id.clone()
            };

        let mut inventory = self
            .proto
            .store
            .create_inventory(&inventory_id, &metadata.inventory_options)?;

        if let Some(override_dir) = &metadata.inventory_options.override_dir {
            let override_dir_path = self.to_real_path(override_dir);

            debug!(
                tool = self.context.as_str(),
                override_virtual = ?override_dir,
                override_real = ?override_dir_path,
                "Attempting to override inventory directory"
            );

            if override_dir_path.is_relative() {
                return Err(ProtoToolError::RequiredAbsoluteInventoryDir {
                    tool: metadata.name.clone(),
                    dir: override_dir_path.to_path_buf(),
                });
            }

            inventory.dir_original = Some(inventory.dir);
            inventory.dir = override_dir_path.to_path_buf();
        }

        self.inventory = inventory;
        self.metadata = metadata;

        Ok(())
    }

    /// Register the backend by acquiring necessary source files.
    #[instrument(skip(self))]
    pub async fn register_backend(&mut self) -> Result<(), ProtoToolError> {
        if !self.plugin.has_func(PluginFunction::RegisterBackend).await || self.backend_registered {
            return Ok(());
        }

        let Some(backend) = &self.context.backend else {
            return Ok(());
        };

        let metadata: RegisterBackendOutput = self
            .plugin
            .cache_func_with(
                PluginFunction::RegisterBackend,
                RegisterBackendInput {
                    context: self.create_plugin_unresolved_context(),
                    id: self.get_id().to_owned(),
                },
            )
            .await?;

        let Some(source) = metadata.source else {
            self.backend_registered = true;

            return Ok(());
        };

        let backend_id = metadata.backend_id;
        let backend_dir = self
            .proto
            .store
            .backends_dir
            .join(encode_dir_name(backend)?) // asdf
            .join(encode_dir_name(&backend_id)?); // node
        let update_perms = !backend_dir.exists();
        let config = self.proto.load_config()?;

        debug!(
            tool = self.context.as_str(),
            backend_id = ?backend_id,
            backend_dir = ?backend_dir,
            "Acquiring backend sources",
        );

        let ensure_secure_url = |url: &str| {
            if !config.settings.http.allow_insecure_urls && is_insecure_url(url) {
                return Err(ProtoToolError::InsecureBackendUrl {
                    tool: self.get_name().to_owned(),
                    url: url.to_owned(),
                });
            }

            Ok(())
        };

        match source {
            SourceLocation::Archive(mut src) => {
                if !backend_dir.exists() {
                    src.url = config.rewrite_url(src.url);

                    ensure_secure_url(&src.url)?;

                    debug!(
                        tool = self.context.as_str(),
                        url = &src.url,
                        "Downloading backend archive",
                    );

                    archive::download_and_unpack(
                        &src,
                        &backend_dir,
                        &self.proto.store.temp_dir,
                        DownloadOptions::new(
                            self.proto
                                .get_plugin_loader()?
                                .get_http_client()?
                                .create_downloader(),
                        ),
                    )
                    .await?;
                }
            }
            SourceLocation::Git(src) => {
                ensure_secure_url(&src.url)?;

                debug!(
                    tool = self.context.as_str(),
                    url = &src.url,
                    "Cloning backend repository",
                );

                git::clone_or_pull_repo(&src, &backend_dir).await?;
            }
        };

        if update_perms {
            for exe in metadata.exes {
                let exe_path = backend_dir.join(path::normalize_separators(exe));

                if exe_path.exists() && !fs::is_executable(&exe_path) {
                    fs::update_perms(exe_path, None)?;
                }
            }
        }

        self.ty = PluginType::Backend;
        self.backend_registered = true;

        Ok(())
    }
}

impl fmt::Debug for Tool {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tool")
            .field("id", self.get_id())
            .field("metadata", &self.metadata)
            .field("locator", &self.locator)
            .field("proto", &self.proto)
            .field("inventory", &self.inventory)
            .finish()
    }
}

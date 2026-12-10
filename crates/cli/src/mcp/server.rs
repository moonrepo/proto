use super::resources::*;
use super::tools::*;
use crate::commands::{enforce_requirements, track_uninstall, uninstall_version};
use crate::session::ProtoSession;
use crate::utils::redact::redact_config;
use crate::workflows::*;
use proto_core::flow::resolve::Resolver;
use proto_core::{
    ConfigMode, MatchesVersion, PROTO_PLUGIN_KEY, PinLocation, PluginType, ProtoConfig,
    ProtoConfigEnvOptions, Requirement, ToolContext, ToolManifest, ToolSpec, UnresolvedVersionSpec,
    get_proto_version, is_safe_pin,
};
use rmcp::{
    ErrorData as McpError, RoleServer, ServerHandler,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::*,
    service::RequestContext,
    tool, tool_handler, tool_router,
};
use serde_json::json;
use starbase_utils::{envx, fs};
use std::fmt::Display;
use std::mem;
use std::sync::Arc;
use tracing::warn;

const RESOURCE_MIME_TYPE: &str = "application/json";

macro_rules! handle_tool_error {
    ($result:expr) => {
        match $result {
            Ok(inner) => inner,
            Err(error) => {
                return Ok(CallToolResult::error(vec![ContentBlock::text(
                    error.to_string(),
                )]));
            }
        }
    };
}

/// Return why a tool can't be installed through MCP, if it can't. A client may
/// act on untrusted input, like instructions within a file it has read, so it
/// may only install the tools that ship with proto, or that a trusted config
/// (or the user's own) has already configured.
fn get_install_refusal(context: &ToolContext, config: &ProtoConfig) -> Option<String> {
    if context.id == PROTO_PLUGIN_KEY {
        return Some(format!(
            "{PROTO_PLUGIN_KEY} can't be installed through MCP, as it determines which proto binary runs. Run proto upgrade or proto install {PROTO_PLUGIN_KEY} instead."
        ));
    }

    // The settings of an untrusted config that load third-party code, like pins
    // and plugins for these tools, are not in the merged config, so any
    // that remain were configured by a trusted config
    if is_safe_pin(context)
        || config.versions.contains_key(context)
        || context.backend.is_none() && config.get_plugin(context, PluginType::Tool).is_some()
    {
        return None;
    }

    Some(format!(
        "{context} can't be installed through MCP, as it isn't a built-in tool, and a trusted config hasn't configured it. Add it to a config, or run proto install {context} instead."
    ))
}

/// The input schema of tools without parameters, as recommended by the
/// specification. rmcp defaults to an object with any properties.
fn schema_for_no_input() -> Arc<JsonObject> {
    let mut schema = JsonObject::new();
    schema.insert("type".into(), json!("object"));
    schema.insert("additionalProperties".into(), json!(false));

    Arc::new(schema)
}

#[derive(Clone)]
pub struct ProtoMcp {
    session: ProtoSession,

    pub tool_router: ToolRouter<ProtoMcp>,
}

impl ProtoMcp {
    /// Return a session for a request. The configs (along with their trust
    /// and lockfiles) are loaded for every request, instead of once for the
    /// lifetime of the server, as they may change while it runs, also by the
    /// server itself (like a pin), while a request sees a single snapshot.
    fn load_session(&self) -> ProtoSession {
        let mut session = self.session.clone();
        session.env = Arc::new(self.session.env.reload());
        session
    }

    pub fn list_all_resources(&self) -> ListResourcesResult {
        ListResourcesResult::with_all_items(vec![
            Resource::new("proto://config", "config")
                .with_title("Configuration")
                .with_description(
                    "The configuration for the working directory, merged from its config files, and the files it was loaded from.",
                )
                .with_mime_type(RESOURCE_MIME_TYPE),
            Resource::new("proto://env", "env")
                .with_title("Environment")
                .with_description(
                    "The proto environment: the working and store directories, the active environment and its files, the names of the environment variables that proto sets, and the host platform.",
                )
                .with_mime_type(RESOURCE_MIME_TYPE),
            Resource::new("proto://tools", "tools")
                .with_title("Installed tools")
                .with_description("The tools installed in the store, and their installed versions.")
                .with_mime_type(RESOURCE_MIME_TYPE),
        ])
    }

    // Invalid arguments are returned as tool errors, not protocol errors, so
    // that the model sees the message and can correct them (SEP-1303)
    fn parse_context(&self, value: &str) -> Result<ToolContext, String> {
        if value.is_empty() {
            return Err("Tool identifier/context required.".into());
        }

        ToolContext::parse(value).map_err(|error| error.to_string())
    }

    fn parse_spec(&self, value: &str) -> Result<ToolSpec, String> {
        if value.is_empty() {
            return Err("Tool version/specification required.".into());
        }

        ToolSpec::parse(value).map_err(|error| error.to_string())
    }

    fn resource_config<'a>(&self, session: &'a ProtoSession) -> miette::Result<ConfigResource<'a>> {
        let env = &session.env;

        Ok(ConfigResource {
            working_dir: env.working_dir.clone(),
            config_mode: env.config_mode,
            config_files: env
                .load_file_manager()?
                .entries
                .iter()
                .map(|entry| &entry.path)
                .collect(),
            config: redact_config(env.load_config()?),
        })
    }

    fn resource_env<'a>(&self, session: &'a ProtoSession) -> miette::Result<EnvResource<'a>> {
        let env = &session.env;
        let config = env.load_config()?;
        let options = ProtoConfigEnvOptions {
            include_shared: true,
            ..Default::default()
        };

        Ok(EnvResource {
            working_dir: env.working_dir.clone(),
            store_dir: env.store.dir.clone(),
            env_mode: env.env_mode.clone(),
            env_files: config.get_env_files(&options),
            // Only the names, as the values (including the contents of `.env`
            // files, and interpolated variables) may be secrets
            env_vars: config
                .get_env_vars(&options)?
                .into_iter()
                .filter_map(|(name, value)| value.map(|_| name))
                .collect(),
            proto_version: get_proto_version().to_string(),
            system_arch: env.get_host_platform().arch,
            system_os: env.get_host_platform().os,
        })
    }

    /// Read from the manifests in the store, instead of loading tools, which
    /// executes (and may download) their plugins, and only loads the tools
    /// configured for the working directory. Tools are keyed by their directory,
    /// which is their identifier, apart from the tools of backends that scope
    /// it (like `npm__typescript`), and plugins that rename it.
    fn resource_tools(&self, session: &ProtoSession) -> miette::Result<ToolsResource> {
        let mut resource = ToolsResource {
            tools: Default::default(),
        };
        let tools_dir = &session.env.store.inventory_dir;

        if !tools_dir.exists() {
            return Ok(resource);
        }

        for entry in fs::read_dir(tools_dir)? {
            let tool_dir = entry.path();
            let name = fs::file_name(&tool_dir);

            if name.starts_with('.') || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }

            let manifest = match ToolManifest::load_from(&tool_dir) {
                Ok(manifest) => manifest,
                Err(error) => {
                    warn!(dir = ?tool_dir, "Skipping a tool with an unreadable manifest: {error}");
                    continue;
                }
            };

            if manifest.installed_versions.is_empty() {
                continue;
            }

            resource.tools.insert(
                name,
                ToolResourceEntry {
                    tool_dir,
                    installed_versions: Vec::from_iter(manifest.installed_versions),
                },
            );
        }

        Ok(resource)
    }
}

#[tool_router]
impl ProtoMcp {
    pub fn new(session: ProtoSession) -> Self {
        Self {
            session,
            tool_router: Self::tool_router(),
            // prompt_router: Self::prompt_router(),
        }
    }

    #[tool(
        description = "Get configuration for the current working directory.",
        input_schema = schema_for_no_input(),
        annotations(read_only_hint = true)
    )]
    async fn get_config(&self) -> Result<CallToolResult, McpError> {
        let session = self.load_session();
        let config = handle_tool_error!(session.load_config());

        Ok(CallToolResult::structured(
            serde_json::to_value(redact_config(config)).unwrap(),
        ))
    }

    #[tool(
        description = "Install a tool with a specification.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn install_tool(
        &self,
        params: Parameters<InstallToolRequest>,
    ) -> Result<CallToolResult, McpError> {
        let req = params.0;
        let context = handle_tool_error!(self.parse_context(&req.tool));
        let mut spec = handle_tool_error!(self.parse_spec(req.spec.as_deref().unwrap_or("latest")));

        // Include global versions, so that our requirements can be satisfied
        let session = self.load_session();
        let config = handle_tool_error!(session.load_config_with_mode(ConfigMode::UpwardsGlobal));

        // Before loading the tool, which executes its plugin
        if let Some(refusal) = get_install_refusal(&context, config) {
            return Ok(CallToolResult::error(vec![ContentBlock::text(refusal)]));
        }

        // Read like `proto install` reads its `--immutable-lockfile` argument
        let immutable_lockfile = envx::bool_var("PROTO_IMMUTABLE_LOCKFILE");

        if immutable_lockfile && req.pin {
            return Ok(CallToolResult::error(vec![ContentBlock::text(
                "A tool can't be pinned while PROTO_IMMUTABLE_LOCKFILE is set.",
            )]));
        }

        spec.update_lockfile = !immutable_lockfile;
        spec.immutable = immutable_lockfile;

        let tool = handle_tool_error!(session.load_tool(&context).await);

        handle_tool_error!(enforce_requirements(&tool, &config.versions));

        let mut workflow = InstallWorkflow::new(tool, session.console.clone());

        let outcome = handle_tool_error!(
            workflow
                .install(
                    &mut spec,
                    InstallWorkflowParams {
                        // A client may act on untrusted input
                        auto_trust_pin: false,
                        force: req.force,
                        log_writer: None,
                        multiple: false,
                        passthrough_args: vec![],
                        pin_config: None,
                        pin_to: if req.pin {
                            Some(PinLocation::Closest)
                        } else {
                            None
                        },
                        quiet: true,
                        skip_prompts: true,
                        strategy: None,
                    },
                )
                .await
        );

        Ok(CallToolResult::structured(
            serde_json::to_value(InstallToolResponse {
                installed: matches!(
                    outcome,
                    InstallOutcome::AlreadyInstalled(_) | InstallOutcome::Installed(_)
                ),
                spec: spec.get_resolved_version().to_string(),
            })
            .unwrap(),
        ))
    }

    #[tool(
        description = "Uninstall a tool with a specification.",
        annotations(destructive_hint = true, open_world_hint = true)
    )]
    async fn uninstall_tool(
        &self,
        params: Parameters<UninstallToolRequest>,
    ) -> Result<CallToolResult, McpError> {
        let req = params.0;
        let context = handle_tool_error!(self.parse_context(&req.tool));
        let mut spec = handle_tool_error!(self.parse_spec(&req.spec));

        let session = self.load_session();
        let mut tool = handle_tool_error!(session.load_tool(&context).await);

        handle_tool_error!(Resolver::resolve(&tool, &mut spec, false).await);

        // Use the same flow as `proto uninstall`, so that the manifest,
        // lockfiles, bins, and shims are updated, and not just the directory
        let uninstalled = handle_tool_error!(uninstall_version(&mut tool, &mut spec).await);

        if uninstalled {
            track_uninstall(&tool, Some(&spec)).await;
        }

        Ok(CallToolResult::structured(
            serde_json::to_value(UninstallToolResponse {
                uninstalled,
                spec: spec.get_resolved_version().to_string(),
            })
            .unwrap(),
        ))
    }

    #[tool(
        description = "List available and installed versions for a tool.",
        annotations(read_only_hint = true)
    )]
    async fn list_tool_versions(
        &self,
        params: Parameters<ListToolVersionsRequest>,
    ) -> Result<CallToolResult, McpError> {
        let req = params.0;
        let context = handle_tool_error!(self.parse_context(&req.tool));
        let req_filter = match req.filter {
            Some(filter) => Some(handle_tool_error!(Requirement::parse(&filter))),
            None => None,
        };

        let session = self.load_session();
        let tool = handle_tool_error!(session.load_tool(&context).await);
        let mut resolver = Resolver::new(&tool);

        handle_tool_error!(
            resolver
                .load_versions(&match req_filter.clone() {
                    Some(filter) => UnresolvedVersionSpec::Requirement(filter),
                    None => UnresolvedVersionSpec::default(),
                })
                .await
        );

        let mut versions = mem::take(&mut resolver.data.versions);

        if let Some(filter) = req_filter {
            versions.retain(|item| {
                item.as_version()
                    .is_some_and(|version| filter.matches(version))
            });
        }

        let versions = versions
            .into_iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>();
        let versions_len = versions.len();

        Ok(CallToolResult::structured(
            serde_json::to_value(ListToolVersionsResponse {
                aliases: resolver
                    .data
                    .aliases
                    .into_iter()
                    .map(|(k, v)| (k, v.to_string()))
                    .collect(),
                installed_versions: tool
                    .inventory
                    .manifest
                    .installed_versions
                    .iter()
                    .map(|v| v.to_string())
                    .collect(),
                versions: if req.all {
                    versions
                } else {
                    versions[0..versions_len.min(25)].to_vec()
                },
            })
            .unwrap(),
        ))
    }
}

#[tool_handler]
impl ServerHandler for ProtoMcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                // .enable_prompts()
                .enable_resources()
                .enable_tools()
                .build()
        )
        // Not `Implementation::from_build_env`, as it's expanded within rmcp,
        // and would report rmcp's name and version
        .with_server_info(
            Implementation::new("proto", self.session.cli_version.to_string())
                .with_website_url("https://moonrepo.dev/proto")
        )
        .with_instructions(
            "The proto MCP server provides resources and tools for managing your toolchain, environment, and more."
        )
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        let mut result = self.list_all_resources();

        // The resource list is static, so mirror the cache hints that the tool
        // router emits, but only for peers that negotiated a protocol version
        // that supports them (SEP-2549)
        if context
            .protocol_version()
            .is_some_and(|version| version >= ProtocolVersion::V_2026_07_28)
        {
            result = result.with_ttl_ms(0).with_cache_scope(CacheScope::Public);
        }

        Ok(result)
    }

    async fn read_resource(
        &self,
        ReadResourceRequestParams { uri, .. }: ReadResourceRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        let session = self.load_session();

        let text = match uri.as_str() {
            "proto://config" => {
                let resource = self
                    .resource_config(&session)
                    .map_err(|error| map_resource_error(error, &uri))?;

                serde_json::to_string_pretty(&resource).unwrap()
            }
            "proto://env" => {
                let resource = self
                    .resource_env(&session)
                    .map_err(|error| map_resource_error(error, &uri))?;

                serde_json::to_string_pretty(&resource).unwrap()
            }
            "proto://tools" => {
                let resource = self
                    .resource_tools(&session)
                    .map_err(|error| map_resource_error(error, &uri))?;

                serde_json::to_string_pretty(&resource).unwrap()
            }
            _ => {
                return Err(McpError::resource_not_found(
                    "Resource does not exist.",
                    Some(json!({
                        "uri": uri
                    })),
                ));
            }
        };

        Ok(
            ReadResourceResult::new(vec![ResourceContents::TextResourceContents {
                uri,
                text,
                mime_type: Some(RESOURCE_MIME_TYPE.into()),
                meta: None,
            }])
            .into(),
        )
    }
}

fn map_resource_error(error: impl Display, uri: &str) -> McpError {
    McpError::internal_error(
        error.to_string(),
        Some(json!({
            "uri": uri
        })),
    )
}

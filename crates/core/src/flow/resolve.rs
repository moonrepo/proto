pub use super::resolve_error::ProtoResolveError;
use crate::flow::lock::{Locker, ProtoLockError};
use crate::helpers::is_offline;
use crate::tool::Tool;
use crate::tool_spec::ToolSpec;
use crate::version_resolver::VersionResolver;
use proto_pdk_api::*;
use std::env;
use tracing::{debug, instrument, warn};

/// Loads, resolves, and validates versions.
pub struct Resolver<'tool> {
    tool: &'tool Tool,

    /// Collection of loaded versions.
    pub data: VersionResolver<'tool>,
}

impl<'tool> Resolver<'tool> {
    pub fn new(tool: &'tool Tool) -> Self {
        Self {
            tool,
            data: VersionResolver::default(),
        }
    }

    #[instrument]
    pub async fn resolve(
        tool: &'tool Tool,
        spec: &mut ToolSpec,
        short_circuit: bool,
    ) -> Result<VersionSpec, ProtoResolveError> {
        Self::new(tool).resolve_version(spec, short_circuit).await
    }

    /// Load available versions to install and return a resolver instance.
    /// To reduce network overhead, results will be cached for 12 hours.
    #[instrument(skip(self))]
    pub async fn load_versions(
        &mut self,
        initial_version: &UnresolvedVersionSpec,
    ) -> Result<(), ProtoResolveError> {
        let versions = self.load_available_versions(initial_version).await?;

        self.create_resolver(versions)
    }

    /// Load the available versions from the cache, or from the plugin, falling
    /// back to an expired cache when the plugin fails. Errors when offline or
    /// when the plugin fails, and there's no cache.
    async fn load_available_versions(
        &self,
        initial_version: &UnresolvedVersionSpec,
    ) -> Result<LoadVersionsOutput, ProtoResolveError> {
        debug!(
            tool = self.tool.context.as_str(),
            "Loading available versions"
        );

        let mut versions = LoadVersionsOutput::default();
        let mut cached = false;

        if let Some(cached_versions) = self
            .tool
            .inventory
            .load_remote_versions(!self.tool.cache, initial_version.get_scope())?
        {
            versions = cached_versions;
            cached = true;
        }

        // Nothing cached, so load from the plugin
        if !cached {
            if is_offline() {
                return Err(ProtoResolveError::RequiredInternetConnectionForVersion {
                    command: format!(
                        "{}_VERSION=1.2.3 {}",
                        self.tool.get_env_var_prefix(),
                        self.tool.get_id()
                    ),
                    bin_dir: self.tool.proto.store.bin_dir.clone(),
                });
            }

            if env::var("PROTO_BYPASS_VERSION_CHECK").is_err() {
                let result = self
                    .tool
                    .plugin
                    .cache_func_with(
                        PluginFunction::LoadVersions,
                        LoadVersionsInput {
                            context: self.tool.create_plugin_unresolved_context(),
                            initial: initial_version.to_owned(),
                        },
                    )
                    .await;

                match result {
                    Ok(remote_versions) => {
                        versions = remote_versions;

                        // The versions have already been loaded, so a store that
                        // can't be written to (read-only or sandboxed) shouldn't
                        // fail the entire flow
                        if !versions.versions.is_empty()
                            && let Err(error) = self
                                .tool
                                .inventory
                                .save_remote_versions(&versions, initial_version.get_scope())
                        {
                            warn!(
                                tool = self.tool.context.as_str(),
                                "Failed to cache available versions: {}",
                                error.to_string(),
                            );
                        }
                    }
                    // The remote is unreachable, which is typically a transient
                    // network failure, so fallback to the previously cached
                    // versions instead of failing the entire flow
                    Err(error) => {
                        let Some(expired_versions) = self
                            .tool
                            .inventory
                            .load_expired_remote_versions(initial_version.get_scope())?
                        else {
                            return Err(error.into());
                        };

                        warn!(
                            tool = self.tool.context.as_str(),
                            "Failed to load available versions, falling back to the previously cached versions: {}",
                            error.to_string(),
                        );

                        versions = expired_versions;
                    }
                }
            }
        }

        Ok(versions)
    }

    /// Create a resolver for the available versions, which also resolves to
    /// installed versions, and the aliases in the tool's config.
    fn create_resolver(&mut self, versions: LoadVersionsOutput) -> Result<(), ProtoResolveError> {
        let mut resolver = VersionResolver::from_output(versions);

        resolver.with_manifest(&self.tool.inventory.manifest);

        let config = self.tool.proto.load_config()?;

        if let Some(tool_config) = config.get_tool_config(&self.tool.context) {
            resolver.with_config(tool_config);
        }

        self.data = resolver;

        Ok(())
    }

    /// Given an initial spec, resolve it to a fully qualifed and semantic version
    /// (or alias) according to the tool's ecosystem.
    #[instrument(skip(self))]
    pub async fn resolve_version(
        &mut self,
        spec: &mut ToolSpec,
        short_circuit: bool,
    ) -> Result<VersionSpec, ProtoResolveError> {
        if spec.is_resolved() {
            return Ok(spec.get_resolved_version());
        }

        debug!(
            tool = self.tool.context.as_str(),
            spec = spec.to_string(),
            "Resolving a semantic version or alias",
        );

        let mut candidate = spec.req.clone();

        // If requested, resolve the version from a lockfile
        if spec.resolve_from_lockfile {
            if let Some(record) = Locker::new(self.tool).resolve_locked_record(spec)? {
                let version = record
                    .version
                    .clone()
                    .expect("Version missing from lockfile record!");

                debug!(
                    tool = self.tool.context.as_str(),
                    spec = candidate.to_string(),
                    "Inherited version {} from lockfile",
                    version
                );

                spec.version_locked = Some(record);
                candidate = version.to_unresolved_spec();
            }
            // When immutable, the lockfile is authoritative and must already
            // contain a record for the requested specification. Resolving a
            // fresh version would require writing to the lockfile, so error
            // instead of silently falling through to remote resolution
            else if spec.immutable {
                return Err(ProtoLockError::ImmutableMissingRecord {
                    tool: self.tool.get_name().to_owned(),
                    spec: spec.req.to_string(),
                }
                .into());
            }
        }

        let version = self
            .resolve_version_candidate(&candidate, short_circuit, spec.resolve_from_manifest)
            .await?;

        debug!(
            tool = self.tool.context.as_str(),
            spec = candidate.to_string(),
            "Resolved to {}",
            version
        );

        spec.resolve(version.clone());

        Ok(version)
    }

    #[instrument(skip(self))]
    pub async fn resolve_version_candidate(
        &mut self,
        candidate: &UnresolvedVersionSpec,
        short_circuit: bool,
        resolve_from_manifest: bool,
    ) -> Result<VersionSpec, ProtoResolveError> {
        let mut candidate = candidate.to_owned();

        // Resolve the version from the plugin if it has a custom resolver,
        // as we need to inherit any custom scopes for caching
        let mut version = None;

        if self
            .tool
            .plugin
            .has_func(PluginFunction::ResolveVersion)
            .await
        {
            let output: ResolveVersionOutput = self
                .tool
                .plugin
                .call_func_with(
                    PluginFunction::ResolveVersion,
                    ResolveVersionInput {
                        context: self.tool.create_plugin_unresolved_context(),
                        initial: candidate.to_owned(),
                    },
                )
                .await?;

            if let Some(new_candidate) = output.candidate {
                debug!(
                    tool = self.tool.context.as_str(),
                    candidate = new_candidate.to_string(),
                    "Received a possible version or alias to use",
                );

                candidate = new_candidate;
            }

            if let Some(new_version) = output.version {
                debug!(
                    tool = self.tool.context.as_str(),
                    version = new_version.to_string(),
                    "Received an explicit version or alias to use",
                );

                version = Some(new_version);
            }
        }

        // If we have a fully qualified semantic version,
        // exit early and assume the version is legitimate!
        // Also canary is a special type that we can simply just use.
        if (short_circuit && (candidate.is_fully_qualified() || version.is_some()))
            || matches!(candidate, UnresolvedVersionSpec::Canary)
        {
            let resolved_version = version.unwrap_or_else(|| candidate.to_resolved_spec());

            debug!(
                tool = self.tool.context.as_str(),
                spec = candidate.to_string(),
                "Resolved to {} (without validation)",
                resolved_version
            );

            return Ok(resolved_version);
        }

        if version.is_none() {
            // Without the available versions (offline or the plugin failed,
            // and there's no cache), the installed versions are all that
            // can be used, so resolve against them instead of failing
            let unavailable = match self.load_available_versions(&candidate).await {
                Ok(versions) => {
                    self.create_resolver(versions)?;

                    None
                }
                Err(error) => {
                    self.create_resolver(LoadVersionsOutput::default())?;

                    Some(error)
                }
            };

            if let Some(alias) = self.is_scoped_req_an_alias(&candidate) {
                debug!(
                    tool = self.tool.context.as_str(),
                    spec = candidate.to_string(),
                    alias,
                    "Resolved a requirement to an alias",
                );

                candidate = UnresolvedVersionSpec::Alias(alias.into());
            }

            version = match unavailable {
                Some(error) => Some(self.resolve_without_available_versions(&candidate, error)?),
                None => {
                    self.resolve_version_from_list(&candidate, resolve_from_manifest)
                        .await
                }
            };
        }

        if let Some(version) = version {
            return Ok(version);
        }

        if let Some(cycle) = self.data.find_alias_cycle(&candidate) {
            return Err(ProtoResolveError::AliasCycle {
                tool: self.tool.get_name().to_owned(),
                alias: candidate.to_string(),
                cycle: cycle.join(" → "),
            });
        }

        Err(ProtoResolveError::FailedVersionResolve {
            tool: self.tool.get_name().to_owned(),
            version: candidate.to_string(),
        })
    }

    /// Given a list of version candidates, resolve one to a valid version by
    /// calling the plugin to validate and choose.
    #[instrument(skip(self))]
    pub async fn resolve_version_from_list(
        &self,
        candidate: &UnresolvedVersionSpec,
        with_manifest: bool,
    ) -> Option<VersionSpec> {
        if with_manifest {
            self.data.resolve(candidate)
        } else {
            self.data.resolve_without_manifest(candidate)
        }
    }

    /// Resolve the candidate against the installed versions (and config
    /// aliases) only, as the available versions couldn't be loaded, and
    /// return the error that occurred when nothing installed satisfies it.
    fn resolve_without_available_versions(
        &self,
        candidate: &UnresolvedVersionSpec,
        error: ProtoResolveError,
    ) -> Result<VersionSpec, ProtoResolveError> {
        let Some(version) = self.data.resolve(candidate) else {
            return Err(error);
        };

        if matches!(
            error,
            ProtoResolveError::RequiredInternetConnectionForVersion { .. }
        ) {
            debug!(
                tool = self.tool.context.as_str(),
                spec = candidate.to_string(),
                "Unable to load available versions while offline, resolved to installed version {}",
                version
            );
        } else {
            warn!(
                tool = self.tool.context.as_str(),
                "Failed to load available versions, resolved {} to installed version {}: {}",
                candidate,
                version,
                error.to_string(),
            );
        }

        Ok(version)
    }

    // Some requirements like `next-12` are actually aliases for a specific version,
    // and should not be treated as a scoped requirement like `~next-12`. The
    // alias may be defined by the plugin, or in the tool's config.
    fn is_scoped_req_an_alias(&self, candidate: &UnresolvedVersionSpec) -> Option<String> {
        get_scoped_alias_names(candidate)
            .into_iter()
            .find(|alias| self.data.has_alias(alias))
    }
}

/// Return the alias names that a scoped requirement (like `next-12` or
/// `next-12.3`) may refer to, in the order they're checked. Only operators
/// that match the alias's own versions apply, as resolving `!=next-12` or
/// `<next-12` to the alias would do the opposite of what was requested.
fn get_scoped_alias_names(candidate: &UnresolvedVersionSpec) -> Vec<String> {
    let mut names = vec![];

    if let UnresolvedVersionSpec::Requirement(req) = candidate
        && matches!(req.op, Op::Tilde | Op::Exact | Op::Wildcard)
        && let Some(scope) = &req.scope
    {
        let mut alias = scope.to_string();

        if let Some(major) = &req.major {
            alias.push_str(&format!("-{major}"));
        }

        names.push(alias.clone());

        if let Some(minor) = &req.minor {
            alias.push_str(&format!(".{minor}"));
            names.push(alias);
        }
    }

    names
}

/// Return true if the name can be used as an alias, like in a config's
/// `[tools.*.aliases]`. A version is first parsed as a version, requirement,
/// or range, and only then as an alias, so names like `v1` or `x` are never
/// looked up as an alias, nor is `canary`. The exceptions are scoped
/// requirements like `lts-20` or `lts-20.1`, which are resolved to an alias
/// of the same name when one exists.
pub fn is_valid_alias_name(name: &str) -> bool {
    let Ok(spec) = UnresolvedVersionSpec::parse(name) else {
        return false;
    };

    match &spec {
        UnresolvedVersionSpec::Alias(alias) => alias == name,
        UnresolvedVersionSpec::Requirement(_) => get_scoped_alias_names(&spec)
            .iter()
            .any(|alias| alias == name),
        _ => false,
    }
}

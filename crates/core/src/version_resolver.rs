use crate::config::ProtoToolConfig;
use crate::tool_manifest::ToolManifest;
use proto_pdk_api::LoadVersionsOutput;
use rustc_hash::FxHashSet;
use std::collections::BTreeMap;
use tracing::{debug, trace};
use version_spec::*;

#[derive(Default)]
pub struct VersionResolver<'tool> {
    pub aliases: BTreeMap<String, UnresolvedVersionSpec>,
    pub versions: Vec<VersionSpec>,

    manifest: Option<&'tool ToolManifest>,
    config: Option<&'tool ProtoToolConfig>,
}

impl<'tool> VersionResolver<'tool> {
    pub fn from_output(output: LoadVersionsOutput) -> Self {
        let mut resolver = Self::default();

        if output.versions.is_empty() {
            return resolver;
        }

        resolver.versions.extend(output.versions);

        for (alias, spec) in output.aliases {
            resolver.aliases.insert(alias, spec);
        }

        if let Some(latest) = output.latest {
            resolver.aliases.insert("latest".into(), latest);
        }

        // An alias may point to an exact version that the plugin didn't
        // list (for example, a dev build), which would never resolve, as
        // explicit versions must exist in the list
        for (alias, spec) in &resolver.aliases {
            if let UnresolvedVersionSpec::Version(version) = spec {
                let target = VersionSpec::Version(version.to_owned());

                if !resolver.versions.contains(&target) {
                    // If the download fails, the plugin's alias may be stale
                    debug!(
                        alias = alias.as_str(),
                        version = target.to_string(),
                        "Alias points to a version that isn't in the plugin's list of versions, adding it"
                    );

                    resolver.versions.push(target);
                }
            }
        }

        // Sort from newest to oldest
        resolver.versions.sort_by(|a, d| d.cmp(a));

        // Plugins didn't define it, so use the highest stable version
        if !resolver.aliases.contains_key("latest")
            && let Some(latest) = resolver.versions.iter().find(|spec| {
                spec.as_version()
                    .is_some_and(|version| version.prerelease.is_none())
            })
        {
            resolver
                .aliases
                .insert("latest".into(), latest.to_unresolved_spec());
        }

        resolver
    }

    pub fn with_manifest(&mut self, manifest: &'tool ToolManifest) {
        self.manifest = Some(manifest);
    }

    pub fn with_config(&mut self, config: &'tool ProtoToolConfig) {
        self.config = Some(config);
    }

    pub fn resolve(&self, candidate: &UnresolvedVersionSpec) -> Option<VersionSpec> {
        resolve_version(
            candidate,
            &self.versions,
            &self.aliases,
            self.manifest,
            self.config,
        )
    }

    /// Resolve without preferring locally installed versions. Config aliases
    /// are still applied, as they are user-defined and not installed state.
    pub fn resolve_without_manifest(
        &self,
        candidate: &UnresolvedVersionSpec,
    ) -> Option<VersionSpec> {
        resolve_version(candidate, &self.versions, &self.aliases, None, self.config)
    }

    /// Return true if an alias with the provided name exists, in the config's
    /// aliases or the plugin's.
    pub fn has_alias(&self, alias: &str) -> bool {
        get_alias_value(alias, &self.aliases, self.config).is_some()
    }

    /// If the provided candidate is an alias that refers back to itself, directly
    /// or through other aliases, return the chain of aliases that were followed,
    /// ending with the alias that was repeated (like `a`, `b`, `a`).
    pub fn find_alias_cycle(&self, candidate: &UnresolvedVersionSpec) -> Option<Vec<String>> {
        let mut chain: Vec<String> = vec![];
        let mut visited = FxHashSet::default();
        let mut current = candidate;

        while let UnresolvedVersionSpec::Alias(alias) = current {
            chain.push(alias.to_string());

            if !visited.insert(alias.as_str()) {
                return Some(chain);
            }

            current = get_alias_value(alias.as_str(), &self.aliases, self.config)?;
        }

        None
    }
}

/// Return the value of an alias, preferring the config's aliases over the plugin's.
fn get_alias_value<'a>(
    alias: &str,
    aliases: &'a BTreeMap<String, UnresolvedVersionSpec>,
    config: Option<&'a ProtoToolConfig>,
) -> Option<&'a UnresolvedVersionSpec> {
    config
        .and_then(|config| config.aliases.get(alias))
        .map(|spec| &spec.req)
        .or_else(|| aliases.get(alias))
}

pub fn match_highest_version<T: MatchesVersion>(
    req: &T,
    specs: &[&VersionSpec],
) -> Option<VersionSpec> {
    let mut highest_match: Option<VersionSpec> = None;

    for spec in specs {
        if let Some(version) = spec.as_version()
            && req.matches(version)
            && (highest_match.is_none() || highest_match.as_ref().is_some_and(|v| *spec > v))
        {
            highest_match = Some((*spec).clone());
        }
    }

    highest_match
}

pub fn resolve_version(
    candidate: &UnresolvedVersionSpec,
    versions: &[VersionSpec],
    aliases: &BTreeMap<String, UnresolvedVersionSpec>,
    manifest: Option<&ToolManifest>,
    config: Option<&ProtoToolConfig>,
) -> Option<VersionSpec> {
    resolve_version_with_visited(
        candidate,
        versions,
        aliases,
        manifest,
        config,
        &mut FxHashSet::default(),
    )
}

/// Like [`resolve_version`], but with the aliases that have been followed so far.
fn resolve_version_with_visited<'a>(
    candidate: &'a UnresolvedVersionSpec,
    versions: &[VersionSpec],
    aliases: &'a BTreeMap<String, UnresolvedVersionSpec>,
    manifest: Option<&ToolManifest>,
    config: Option<&'a ProtoToolConfig>,
    visited: &mut FxHashSet<&'a str>,
) -> Option<VersionSpec> {
    let remote_versions = versions.iter().collect::<Vec<_>>();
    let installed_versions = if let Some(manifest) = manifest {
        Vec::from_iter(&manifest.installed_versions)
    } else {
        vec![]
    };

    if manifest.is_some() {
        trace!(
            candidate = candidate.to_string(),
            "Resolving a version with manifest"
        );
    } else {
        trace!(
            candidate = candidate.to_string(),
            "Resolving a version without manifest"
        );
    }

    match &candidate {
        UnresolvedVersionSpec::Canary => {
            trace!("Resolved to canary");

            return Some(VersionSpec::Canary);
        }
        UnresolvedVersionSpec::Alias(alias) => {
            trace!(alias = alias.as_str(), "Found an alias, resolving further");

            // An alias that refers back to itself, directly or through
            // other aliases, never resolves to a version
            if !visited.insert(alias.as_str()) {
                trace!(alias = alias.as_str(), "Alias refers back to itself");

                return None;
            }

            if let Some(value) = get_alias_value(alias.as_str(), aliases, config) {
                trace!(
                    alias = alias.as_str(),
                    candidate = value.to_string(),
                    "Alias exists with a potential candidate"
                );

                return resolve_version_with_visited(
                    value, versions, aliases, manifest, config, visited,
                );
            } else {
                trace!(
                    alias = alias.as_str(),
                    "Alias does not exist, trying others"
                );
            }
        }
        UnresolvedVersionSpec::Requirement(req) => {
            trace!(
                requirement = req.to_string(),
                "Found a requirement, resolving further"
            );

            // Check locally installed versions first
            if !installed_versions.is_empty()
                && let Some(version) = match_highest_version(req, &installed_versions)
            {
                trace!(
                    version = version.to_string(),
                    "Resolved to locally installed version"
                );

                return Some(version);
            }

            // Otherwise we'll need to download from remote
            if let Some(version) = match_highest_version(req, &remote_versions) {
                trace!(
                    version = version.to_string(),
                    "Resolved to remote available version"
                );

                return Some(version);
            }

            trace!(
                req = req.to_string(),
                "No match for requirement, trying others"
            );
        }
        UnresolvedVersionSpec::Range(range) => {
            trace!(
                range = ?range.to_string(),
                "Found a range, resolving further"
            );

            // Check locally installed versions first
            if !installed_versions.is_empty()
                && let Some(version) = match_highest_version(range, &installed_versions)
            {
                trace!(
                    version = version.to_string(),
                    "Resolved to locally installed version"
                );

                return Some(version);
            }

            // Otherwise we'll need to download from remote
            if let Some(version) = match_highest_version(range, &remote_versions) {
                trace!(
                    version = version.to_string(),
                    "Resolved to remote available version"
                );

                return Some(version);
            }

            trace!(
                range = ?range.to_string(),
                "No match for range, trying others",
            );
        }
        // Calendar
        // Semantic
        _ => {
            let version_string = candidate.to_string();
            let resolved_spec = candidate.to_resolved_spec();

            trace!(
                version = &version_string,
                "Found an explicit version, resolving further"
            );

            // Check locally installed versions first
            if installed_versions.contains(&&resolved_spec) {
                trace!(
                    version = &version_string,
                    "Resolved to locally installed version"
                );

                return Some(resolved_spec);
            }

            // Otherwise we'll need to download from remote
            for version in versions {
                if &resolved_spec == version {
                    trace!(
                        version = &version_string,
                        "Resolved to remote available version"
                    );

                    return Some(resolved_spec);
                }
            }

            trace!(
                version = &version_string,
                "No match for version, trying others",
            );
        }
    }

    None
}

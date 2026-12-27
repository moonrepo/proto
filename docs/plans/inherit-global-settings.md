# Inherit global settings in `upwards` config mode

**Status:** Based on `91642fe29` · Implementing since `91642fe29` · 4 of 4 steps done

## Goal

In `upwards` mode, `~/.proto/.prototools` is skipped entirely, so the settings, plugins, tool config,
environment variables and shell aliases in it don't apply to `proto activate`, `install`, `lock`,
`outdated` and `status`, which default to that mode. A global `telemetry = false`, HTTP proxy, or
registered plugin is ignored by `proto install`, but used by `proto run`.

After this change, `upwards` merges the global config like `upwards-global` does, except for the
versions pinned in it. The only difference between the two modes is whether global pins apply.

This is finding F1 (decision D2) of `docs/todo/AUDIT.md`.

**Out of scope:**

- `global` and `local` modes. They keep reading only their own files, settings included, as decided
  by the user.
- Which mode each command defaults to.
- Variables that extend themselves growing with every activation (see Risks). Project configs already
  have this problem, so it's separate work.
- Loading the user config (`~/.prototools`) when the working directory is outside the home directory.
- The documentation website, which is another repository. Several pages say that the global config
  isn't loaded in `upwards` mode, and need an update when this is released: `(fundamentals)/config`,
  `detection`, `store`, `version-spec` and `workflows`, `guides/troubleshooting`, and
  `commands/install`, `activate`, `status`, `outdated`, `alias`, `plugin/add` and `debug/config`.

## Current state

- `ProtoEnvironment::load_file_manager` (`crates/core/src/env.rs:496`) always parses the global
  config, and adds it as the last entry, with `PinLocation::Global`. Only merging skips it, so no
  loading has to change.
- `ProtoFileManager` (`crates/core/src/file_manager.rs:554-625`) has a cached merged config for each
  mode. `get_merged_config_without_global` is the one for `upwards`, and filters out the entry with
  `PinLocation::Global`. All four pass a list of files to `merge_configs` (`file_manager.rs:727`).
- Versions are parsed into two maps, `versions` and `unknown`, because both are flattened
  (`crates/core/src/config.rs:106-112`). Code that removes versions clears both, like
  `remove_proto_pins` (`file_manager.rs:627`).
- `ProtoEnvironment::load_config_files` (`env.rs:373`) returns the files that apply in the current
  mode, without the global one in `upwards`. It has two kinds of callers:
  - `Detector::detect_version` (`crates/core/src/flow/detect.rs:67`) reads versions from the files,
    and scans the directory of each for ecosystem files, like `.nvmrc`.
  - Everything else asks which files have settings that apply: `get_trusted_plugin` and
    `get_untrusted_plugin` (`env.rs`), the trust warnings in `crates/cli/src/systems.rs`, and
    `activate`, `diagnose` and `status`.
- `install_one` checks a tool's requirements against the versions of the `upwards-global` config
  (`crates/cli/src/commands/install.rs:189-195`). `install_all` checks them against the versions it
  detected (`install.rs:347`), which don't include global pins.
- `moon` uses `proto_core` in `upwards` mode. Its plugin registry reads `load_config`, and its
  toolchains are installed with `Tool` and `Manager`, which do too. So it also inherits the global
  settings, like the HTTP proxies, once it updates `proto_core`. The versions it uses don't change.

**Specs and ADRs:** none cover config loading. The project has no ADRs.

## Decisions

- **`versions` is the only setting that depends on the mode**: every other one was checked, and
  either has to apply everywhere (`settings`, `plugins`, `tools`, `backends`), or already ignores the
  mode (`settings.lockfile` is read per file, `settings.trust` is applied while loading). Version
  aliases in `[tools.*.aliases]` are inherited too: they don't pin a version, but change what a spec
  resolves to, and `proto run` already resolves with them.
- **Only `upwards` changes** (user): `global` is for working with that file in isolation, and
  `proto plugin list` relies on it to list global plugins only.
- **Activation applies the global `[env]` and `[shell.aliases]`** (user): it matches `proto run` and
  shims, which already apply the global `[env]`. It's listed as breaking, as it changes existing
  shells. It differs in one way: a variable that extends itself grows (see Risks).
- **`proto install` accepts a global pin as meeting a requirement** (user): the global
  `[tools.*].requires` now applies to it, so an install that passes today would otherwise fail when
  the required tool is only pinned globally. `proto install <tool>` already accepts this, in every
  mode, so this does too, which is the one change that also affects `local` and `global`. The global
  tool itself still isn't installed.
- **Public names that would be wrong are renamed, without deprecated aliases**: this is a breaking
  release of `proto_core`, and neither `moon` nor the plugins repository uses them. _Assumption._

## Steps

### 1. `upwards` merges the global config without its versions (Done)

**Files:** `crates/core/src/file_manager.rs`, `crates/core/src/env.rs`,
`crates/core/tests/file_manager_test.rs`, `crates/core/tests/env_test.rs`

Change `merge_configs` to receive the directory entries to merge instead of a list of files, and
whether to include global versions. While merging from the lowest to the highest precedence, set
`versions` and `unknown` to `None` on the cloned partial of an entry with `PinLocation::Global` when
they're not included. Go by the entry's location and not by its path: when the working directory is
the store itself, the same file is also a `Local` entry, whose versions apply today and should keep
applying.

The four getters keep their caches, and each passes its entries. `get_merged_config_without_global`
now passes every entry, so rename it to `get_merged_config_without_global_versions`, with its cache,
debug message, its caller in `load_config_with_mode`, and the test that uses it.

Update the comment on `apply_trust` that says most commands don't use the global config otherwise.

Add tests in `env_test.rs`, in a `config_mode` module. `ProtoFileManager::load` doesn't add the
global entry, so they have to go through `ProtoEnvironment`, with the existing `create_env`:

- In `upwards`, `settings`, `env`, `shell.aliases`, `plugins.tools` and `tools.*.aliases` of
  `.proto/.prototools` are inherited, while its versions aren't.
- In `upwards`, a project setting overrides the global one.
- In `upwards-global`, versions are inherited too.
- In `local` and `global`, settings of other files still aren't inherited.
- In `upwards` with the store as the working directory, its versions still apply.

**Verify:** `cargo nextest run -p proto_core --test env_test --test file_manager_test` passes. See
"Testing" in `docs/todo/AUDIT.md` for `WARPGATE_PLUGINS_DIR`, which these tests need when
`CARGO_TARGET_DIR` is outside of the repository.

### 2. Files that apply are listed separately from files that provide versions (Done)

**Files:** `crates/core/src/env.rs`, `crates/core/src/flow/detect.rs`,
`crates/core/tests/env_test.rs`

Without this, a plugin inherited from the global config has no source in `proto plugin info`, as
`get_trusted_plugin` doesn't look at the file.

Change `load_config_files` to return the files whose settings apply in the current mode, so it
includes the global one in `upwards`. `local` is still limited to the working directory, and `global`
to the store directory. All callers but the detector stay as they are.

Add `load_version_config_files` next to it, which returns the same files without the
`PinLocation::Global` entry when the mode doesn't include it (`ConfigMode::includes_global`). This is
exactly what `load_config_files` returns today. Share the filter on the directory between the two in
a private method. Use the new method in `Detector::detect_version`, so that neither global pins nor
ecosystem files in the store directory are detected in `upwards`. Document on both which one to use.

Add tests in the same module: in `upwards`, the global file is in `load_config_files` but not in
`load_version_config_files`, and `get_trusted_plugin` returns the global config as the source of a
plugin that's configured there.

**Verify:** the new tests, and the existing detection and mode tests, pass:
`cargo nextest run -p proto_core --test env_test --test version_detector_test` and
`cargo nextest run -p proto_cli --features proto_cli/test-plugins --test status_test --test outdated_test --test activate_test --test trust_test`

### 3. `proto install` accepts global pins as requirements (Done)

**Files:** `crates/cli/src/commands/install.rs`, `crates/cli/src/commands/diagnose.rs`,
`crates/cli/tests/install_all_test.rs`

In `install_all`, check requirements against the versions of the `upwards-global` config, extended
with the detected versions, as those can also come from ecosystem files. Load the config like
`install_one` does, once, before the loop. Only the versions passed to `enforce_requirements` change,
not the tools that are installed. `InstallGraph` already ignores requirements that aren't being
installed (`crates/cli/src/utils/install_graph.rs:84`), so nothing waits on them.

`proto diagnose` warns that an install will fail when a requirement has no version. In `upwards`, that
would now be wrong for a requirement that's pinned globally. Pass the versions of the
`upwards-global` config to `gather_requirement_warnings` (`diagnose.rs:300`) as a second argument,
and only use them to check whether a requirement has a version. The tools and requirements to report
still come from the config of the current mode, as an install doesn't use the others. The unit tests
at the end of the file call this function too.

Add tests to the `requirements` module: `moonbase` pinned in the project with `moonstone` pinned
globally installs `moonbase` and not `moonstone`, and so does a requirement that's configured with
`[tools.protostar]` in the global config.

**Verify:** `cargo nextest run -p proto_cli --features proto_cli/test-plugins --test install_all_test`,
and `proto diagnose --config-mode upwards` doesn't warn about the second case.

### 4. Command tests and changelog (Done)

**Files:** `crates/cli/tests/activate_test.rs`, `crates/cli/tests/status_test.rs`, `CHANGELOG.md`

Add a test for each effect that users notice:

- `activate bash --export` applies `[env]` and `[shell.aliases]` of the global config, but not a tool
  pinned in it. A pinned tool that isn't installed leaves nothing in the output, so give it a variable
  in `[tools.protostar.env]`, and check that it's exported in `upwards-global` but not in `upwards`.
- `status` uses a global `detect-strategy = "only-prototools"`, so a tool in `.protostarrc` isn't
  listed (compare `can_include_ecosystem_config`).
- `status` in `upwards` doesn't list a tool that's only in a `.protostarrc` in the store directory, but
  does in `upwards-global`.

Add to "Unreleased" in the changelog, under "Breaking", a **Config** entry: the `upwards` mode now
inherits everything but versions from `~/.proto/.prototools`. Name the commands that default to it,
and the effects that are easiest to notice:

- Activation exports the global `[env]` and aliases, including variables that extend themselves.
- `auto-clean`, `pin-latest`, `telemetry` and version aliases apply to `proto install`.
- `builtin-tools` and `builtin-backends` apply to all of them, so a project that pins a disabled tool
  fails to activate.

Under "Updates", add that `proto install` accepts a global pin as meeting a requirement.

**Verify:** `just test`, `just lint` and `just format-check` pass.

## Edge cases

- **The working directory is `~/.proto`**: its config is both a local and a global entry. Its
  versions still apply in `upwards`, through the local one (steps 1 and 2).
- **A project plugin is untrusted, and the global config has one for the same tool**: the global one
  is used, with the existing warning about the ignored override, like `proto run` does. Today,
  `upwards` uses the built-in plugin instead, or fails with a trust error when there is none. Nothing
  to implement.
- **A global `lockfile = true`**: still has no effect, as lockfiles are enabled per file while
  loading. Nothing to implement.
- **A `proto` pin in the global config**: already removed while loading, in every mode.

## Testing

The steps cover the tests to add. Before finishing, compare the modes with a built binary, in a
throwaway `HOME` and `PROTO_HOME` (see "Testing" in `docs/todo/AUDIT.md`), with a global config that
has a pin, `[settings]`, `[env]` and a plugin:

```bash
proto debug config --json --config-mode upwards
```

Its `config` should only differ from the output of `--config-mode upwards-global` by the global pins.

## Spec changes

- `docs/specs/config-modes.md` (new): how config files are found, what each mode reads from them, that
  versions are the only thing `upwards` leaves out of the global config, and which of
  `load_config_files` and `load_version_config_files` to use.

## Risks

- **A global plugin that can't be loaded now fails `proto install`, `lock`, `outdated` and
  `status`**, as they load every registered plugin to detect its version. Commands in
  `upwards-global` that load every tool, like `proto clean`, already fail this way. Removing the
  plugin fixes it.
- **`auto-clean = true` in the global config takes effect** after `install`, `outdated` and `status`,
  and removes versions that haven't been used in 30 days, without prompting. That's what the setting
  is for, but it was ignored until now, so the changelog has to say it.
- **A global alias that replaces a tool's own, like `latest = "20"`, now changes what these commands
  resolve**: `proto install node` without a pin installs 20, and `proto outdated --update --latest`
  writes it to project configs. `proto run` already resolves it this way.
- **A global `builtin-tools` or `builtin-backends` that leaves out a tool the project pins now fails
  every one of these commands**, with "python is not a built-in plugin". For `activate`, that's on
  every prompt in the project, and none of its other tools or variables are applied. `proto run`
  already fails for that tool, but someone who only uses activation has a working setup that breaks.
  Allowing the tool in the global config fixes it.
- **A global variable that extends itself grows on every prompt**, like
  `NODE_OPTIONS = "--foo ${NODE_OPTIONS}"`, as `${NODE_OPTIONS}` is read from the shell, where the last
  activation set it. `proto run` applies it once per process.
- To back out, revert steps 1 and 2 together. Step 3 works without them.

## Review log

### Round 1

- **Fixed**: A `.env` file of the global config overrode the project's when the path of the store was
  longer than the project's, like `~/.proto` and `~/app`, as `EnvFile.weight` went by the length of
  the config's path. `merge_configs` now ranks the files by the precedence of their configs
  (`rank_env_files`). This also applies to `upwards-global`, and to a parent's
  `.prototools.<env>`, which could override a child's `.prototools`.
- **Fixed**: Merging a config exported its `[settings.offline]` for the whole process. As
  `install_all` now also merges the `upwards-global` config, `proto install` in `local` and `global`
  mode used offline settings from files outside the mode. `load_config_with_mode` now only exports
  those of the environment's own mode, once, which also fixes `proto install <tool>`.
  - `moon` calls `get_local_config` on the file manager at startup
    (`crates/app/src/systems/startup.rs`), which no longer exports them. When it updates `proto_core`,
    it has to call `load_config` before its first `is_offline`, or it ignores those settings.
- **Fixed**: `ConfigMode::includes_global` was false for `upwards`, which now does include the global
  config, so it's renamed to `includes_global_versions`.
- **Dropped**: A global `[env]` variable overrides the same variable in a project's `.env` file. This
  is documented: variables in the table take precedence over those from files, in every config.

---
applies-to:
  - crates/core/src/behaviors/activated_env.rs
  - crates/core/src/config.rs
  - crates/core/src/env.rs
  - crates/core/src/file_manager.rs
  - crates/core/src/flow/detect.rs
  - crates/core/src/settings/mod.rs
  - crates/cli/src/commands/activate.rs
  - crates/cli/src/commands/diagnose.rs
  - crates/cli/src/commands/install.rs
  - crates/cli/src/systems.rs
---

# Config modes

A project can be covered by several `.prototools` files. The config mode decides which of them a
command uses, and what it takes from them. This spec covers which files are found, how they're
merged in each mode, and which of them provide versions. Which settings an untrusted config loses,
and how lockfiles work, isn't covered.

## Flow chart

```mermaid
flowchart TD
    A["load_file_manager"] --> B["Local and user configs, from the working directory up"]
    A --> C["Global config, lowest precedence"]
    B --> D["Remove proto pins and untrusted settings"]
    C --> D
    D -->|"every entry"| E{"Config mode"}
    E -->|"local, global"| F["Merge only the entries of that directory"]
    E -->|"upwards"| G["Merge every entry, without global versions"]
    E -->|"upwards-global"| H["Merge every entry"]
    E -->|"load_config_files"| I["Files whose settings apply in this mode"]
    E -->|"load_version_config_files"| J["Files whose versions apply in this mode"]
    J --> K["Detector: pins and ecosystem files"]
```

## Behaviour

### Finding files

- **Local configs** are the `.prototools` in the working directory and in each of its parents. In
  the home directory, it's the **user config**, and the search stops there. When the working
  directory is outside of the home directory, the search goes up to the root, and the user config
  isn't loaded.
- **The global config** is the `.prototools` in the store directory (`~/.proto` by default). When
  the working directory is the store, or inside it, the same file is also a local config, and
  everything that applies to one applies to it, including its versions in `upwards`, except for a
  `proto` pin (see below).
- When `PROTO_ENV` is set, a `.prototools.<env>` in the directory of a local or user config is
  loaded too, even without a `.prototools`, and takes precedence over it. The global config has no
  such variant.
- On Unix, a config that's owned by another user (except root), in a directory that anyone can write
  to, like `/tmp`, must be ignored, even when it's invalid.
- Every other file that's found is parsed in every mode, so an invalid one is always an error.
- A `proto` pin in the user or global config must be ignored in every mode, as proto would otherwise
  keep starting other versions of itself. This goes by the directory of the file, so it also applies
  when the file is found as a local config.
- `[settings.trust]` of the user and global configs applies in every mode, as it's a policy of the
  machine.

### Modes

| Mode | Settings from | Versions from |
| --- | --- | --- |
| `local` | Working directory | Working directory |
| `global` | Global config | Global config |
| `upwards` | Every file | Every file but the global config |
| `upwards-global` | Every file | Every file |

"Settings" is everything in a config that isn't a version pin: `[settings]`, `[env]`, `[shell]`,
`[plugins]`, `[tools]` and `[backends]`, including version aliases.

- `upwards` and `upwards-global` must only differ by the versions pinned in the global config, and
  by the ecosystem files in the store directory, like `.nvmrc`.
- In `local` and `global`, the settings and versions of files outside of their directory must not
  apply, except for the trust settings above, and the requirements below.
- `proto uninstall` removes the pins of a tool from every file that's found, in every mode.
- Commands that act on the tools that a project needs default to `upwards`, so that they leave out
  global fallback versions: `activate`, `install`, `lock`, `outdated` and `status`. Every other
  command defaults to `upwards-global`, and so does every shim. `ProtoEnvironment::new`, which
  `moon` uses, defaults to `upwards`.

### Merging

- Configs are merged from the lowest to the highest precedence: the global config, the user config,
  then local configs, with the closest one last.
- Tables are merged key by key, and any other value is replaced by the one of the closer config.
  `[settings.http]` is replaced as a whole. `registries` and `requires` are combined.
- The environment variable of a setting, like `PROTO_AUTO_INSTALL`, overrides every config, in every
  mode.

Some values can be set at two levels, and then the level goes before the precedence of the config:

- **Variables**: shared ones (`[env]`) are applied first, then those of the tool
  (`[backends.*.env]`, then `[tools.*.env]`). So a global `[tools.*.env]` overrides a project's
  `[env]`. In `proto run`, and so in shims, a tool's variable doesn't replace one that's already set
  in the environment.
- **Plugins**: `plugin` in `[tools.*]` or `[backends.*]` overrides `[plugins]`.

An `env` table can also load a `.env` file, with `file`. Within a level, a variable in a table
overrides the same one from a file, even when the file belongs to a closer config. Between files,
the one of the closer config wins. The length of a path must not matter.

A variable can extend itself, like `NODE_OPTIONS = "--foo ${NODE_OPTIONS}"`. As `proto activate` runs
on every prompt, it must extend the value from before the activation, and not the one that the
previous activation applied. When the variable was changed in the shell since, it must extend that
value instead. A reference to any other variable uses its current value.

### Versions

- Version detection, both of pins and of ecosystem files, must only use the files whose versions
  apply.
- `proto install` accepts a tool that's pinned in any `.prototools`, including the global one, as
  meeting a requirement (`requires`), in every mode. A required tool that the mode leaves out isn't
  installed. `proto diagnose` accepts the same pins before it warns that an install will fail.

### Process-wide settings

A setting that applies to the whole process, like `[settings.offline]`, must only come from the
active mode, also when a command loads another mode to read its versions. Offline settings must be
applied before the first check for a connection, as the result is cached.

## Interface

- **`--config-mode` (`-c`)** and **`PROTO_CONFIG_MODE`** set the mode, instead of the default of the
  command. `all` is an alias of `upwards-global`.
- **`ProtoEnvironment::load_config`** returns the merged config of the active mode, and applies its
  offline settings. Call it before `is_offline`.
- **`ProtoEnvironment::load_config_with_mode`** returns the config of any mode.
- **`ProtoEnvironment::load_config_files`** returns the files whose settings apply. Use it for
  anything but versions, like finding which file configures a plugin.
- **`ProtoEnvironment::load_version_config_files`** returns the files whose versions apply. Use it
  to read or detect versions.
- The config getters of **`ProtoFileManager`** don't apply offline settings.

## Design decisions

- **Versions are the only thing that `upwards` leaves out**: every other setting is meant to apply
  on the whole machine, like proxies, telemetry and registered plugins. Skipping the entire file
  meant that `proto install` and `proto run` used different settings.
- **`local` and `global` don't inherit settings**: they're for working with one file in isolation,
  and `proto plugin list` relies on it to list global plugins.
- **Activation uses the global `[env]` and `[shell.aliases]`**: `proto run` and shims already use
  the global `[env]`, and a shell would otherwise miss those variables.
- **Version aliases are inherited**: they don't pin a version, but change what a version resolves
  to. Without them, `proto install` and `proto run` could resolve the same version differently.
- **A global pin meets a requirement in every mode**: `proto install <tool>` accepts it, so an
  install of every tool would otherwise fail over a tool that the user does have pinned.
- **The global config is found by its location, not by its path**: comparing paths would also drop
  the versions of the local config when working in the store.

## Limits

- **A change to some variables in the shell is lost.** When a variable extends itself, and its value
  contains a `$`, the shell may expand it, so a change can't be detected. The next activation
  replaces it, like for any other variable in a config.
- **A broken global config affects projects.** A global plugin that can't be loaded fails commands
  that load every plugin, like `install`, `lock`, `outdated` and `status`. A global `builtin-tools`
  or `builtin-backends` that leaves out a tool that a project pins fails every command that loads
  that tool, including `activate`.
- **A global `lockfile` setting has no effect** outside of the store. Lockfiles are only enabled for
  the local config that sets it.

**Code:** [activated_env.rs](../../crates/core/src/behaviors/activated_env.rs),
[file_manager.rs](../../crates/core/src/file_manager.rs),
[env.rs](../../crates/core/src/env.rs), [config.rs](../../crates/core/src/config.rs),
[detect.rs](../../crates/core/src/flow/detect.rs), [systems.rs](../../crates/cli/src/systems.rs),
[install.rs](../../crates/cli/src/commands/install.rs), and [mode
tests](../../crates/core/tests/env_test.rs)

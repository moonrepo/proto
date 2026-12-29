# Config modes: follow-up work

What's left after making the `upwards` config mode inherit everything but versions from the global
config. How modes work is in the [config modes spec](../specs/config-modes.md), which covers finding
F1 (decision D2) of [AUDIT.md](AUDIT.md), and the first problem listed in H2.

## Before the next release

- **Test on Linux and Windows.** Everything so far ran on macOS.
- **Test what was only read in the code**: `auto-clean = true` in the global config removing unused
  versions after `proto install`, `outdated` and `status`, and a global `[settings.http]` proxy
  being used by `proto install`.

## proto

- **Variables that extend themselves grow.** `proto activate` runs on every prompt, and resolves
  `${NODE_OPTIONS}` in `NODE_OPTIONS = "--foo ${NODE_OPTIONS}"` from the shell, where the last run
  set it. This was already a problem for project configs, and now also affects the global one.
  Resolve it from the value before activation instead, which has to be tracked like
  `_PROTO_ACTIVATED_ENV` (`ProtoConfig::get_env_vars` in `crates/core/src/config.rs`, and
  `crates/cli/src/commands/activate.rs`).
- **Ignore the `proto` pin of the global config in the store.** `remove_proto_pins`
  (`crates/core/src/file_manager.rs`) only removes it from the user and global entries. When the
  working directory is `~/.proto`, or inside it, the same file is also a local entry, so `proto
  activate` exports its version as `PROTO_VERSION`. It's removed to prevent proto from starting
  itself in a loop. Whether that happens here wasn't tested.

## moon (`moonrepo/moon`)

- **Load the config before checking for a connection**, when updating `proto_core`. At startup,
  `load_toolchains_config` (`crates/app/src/systems/startup.rs`) reads the local config from the
  file manager, which no longer applies `[settings.offline]`. Call `ProtoEnvironment::load_config`
  there, or `moon upgrade` and the version check can ignore those settings, and as the result is
  cached, so does the rest of the process.
- **Mention the change in its changelog**: moon uses `upwards`, so it also inherits the global
  settings, like proxies, plugins and version aliases.

## Website docs

Several pages say that the global config isn't loaded in `upwards` mode. Update them for the
release:

- `(fundamentals)`: `config`, `detection`, `store`, `version-spec` and `workflows`
- `guides/troubleshooting`
- `commands`: `install`, `activate`, `status`, `outdated`, `alias`, `plugin/add` and `debug/config`

## Decisions to make

- **User config outside of the home directory**: `~/.prototools` isn't loaded when the working
  directory is outside of the home directory, so its settings don't apply there, unlike those of the
  global config. Should they?
- **Requirements in ecosystem files**: a required tool that only has a version in a file like
  `.nvmrc` is accepted by `proto install`, but not by `proto install <tool>`, and `proto diagnose`
  warns about it. Should all three accept it? (`install_one` in
  `crates/cli/src/commands/install.rs`, and `gather_requirement_warnings` in `diagnose.rs`)
- **Untrusted plugins outside of the mode**: in `local` and `global`, a tool without a plugin fails
  with "has not been trusted" when an untrusted parent config has one, though trusting it wouldn't
  help. It also blocks the community registry. Should it only look at the files of the mode?
  (`crates/core/src/loader.rs`)

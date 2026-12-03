# proto flow audit: fix plan

Plan for the findings of the flow audit run on 2026-12-02 and 2026-12-03 against `master` at
`61e513f6` (v0.64.2, `proto_core` 0.64.5, `warpgate` 0.38.3). The audit covered install, download,
verify, unpack, build, uninstall, clean, resolve, detect, lockfiles, pin, locate, link, shims, run,
exec, plugin loading, the WASM host boundary, config loading, trust, activation, setup, upgrade,
system environment detection, MCP and telemetry.

Dependency and plugin versions read during the audit: `starbase_utils` 0.14.13, `starbase_archive`
0.14.8, `starbase_shell` 0.14.6, `starbase_process` 0.4.1, `node_depman_tool` 0.21.1, `npm_backend`
0.2.0, `cargo_backend` 0.2.0, `rust_tool` 0.14.1.

Items are grouped by theme and numbered within the group (`A1`, `B3`, ...). Each has:

- **Severity**: high, medium or low.
- **Evidence**:
  - _Reproduced_: run against the installed 0.64.2 in a throwaway `HOME` and `PROTO_HOME`.
  - _Read_: the full code path was read, callers and guards included, but nothing was run.
  - _Untested_: the logic was read, but the outcome depends on an OS, network or timing that was not
    exercised.
- **Repo**: where the fix lands. `proto` is this repo, `plugins` is `moonrepo/plugins`, `starbase` is
  the starbase crates.

Nothing was executed on Windows or Linux, so every Windows- and Linux-specific item is _Read_ or
_Untested_.

## Testing

```bash
just build-wasm
```

```bash
just test <name>
```

Notes carried over from earlier work in this repo:

- When `CARGO_TARGET_DIR` points outside the repo, the freshly built test plugins are not under
  `plugins/target`, and the core suite loads a stale copy. Set `WARPGATE_PLUGINS_DIR` to the
  directory that holds the fresh build. Rebuild the WASM after any PDK change.
- Running `proto_cli` sandbox tests as a single package needs `--features proto_cli/test-plugins`.
- Test git helpers should pass `-c core.fsmonitor=false`, or a global `core.fsmonitor=true` hangs
  sandbox commits.

To reproduce a finding against a built binary without touching the real store, use a clean
environment. Agent and CI variables otherwise switch the reporter and trust behaviour.

```bash
env -i HOME="$S/home" PROTO_HOME="$S/home/.proto" PATH=/usr/bin:/bin PROTO_VERSION_CHECK=0 PROTO_TELEMETRY=0 PROTO_OFFLINE=1 proto <command>
```

For offline runs that need a plugin or a version list, copy `~/.proto/plugins` and the tool's
`remote-versions*.json` into the throwaway store first. A working directory outside the throwaway
`HOME` is treated as an untrusted project.

Commit one item per commit on a single branch, with the item ID in the message.

## Decisions needed

| Decision                                                                         | Recommendation                                                       |
| -------------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| D1: are `npm:` and `cargo:` pins allowed from untrusted configs? (A2)            | No. Treat every backend-prefixed pin as sensitive                    |
| D2: does `ConfigMode::Upwards` drop global `[settings]`, or only pins? (F1)      | Only pins. Always merge non-version settings                         |
| D3: what does `proto uninstall <tool>` remove under an `override_dir`? (C3)      | Only versions proto tracked, plus the original inventory dir         |
| D4: may config loading delete `.protolock`? (C4)                                 | No. Remove it only from explicit write flows                         |
| D5: does `--immutable-lockfile` accept a record with no checksum? (B4)           | No, when the install produced a checksum                             |
| D6: release-build plugin timeout, and consent for non-built-in plugins? (D1)     | Add a generous timeout now. Document plugins as trusted code         |
| D7: when does `proto exec` use a shell? (A3)                                     | Only for standalone operator tokens. Quote every other argument      |
| D8: which variables may switch on CI auto-trust? (A6)                            | None that a previous activation exported                             |
| D9: does `proto upgrade` replace a binary outside the store? (G1)                | No. Refuse and say how that install is upgraded                      |
| D10: what may MCP `install_tool` install and pin? (A5)                           | Not `proto`. Backends only when already configured. Never auto-trust |
| D11: keep auto-trust when proto writes a sensitive setting? (A5)                 | Yes, with a visible notice, and never via `pin-latest`               |
| D12: are configs owned by another user honoured during the walk? (A11)           | No on Unix. Skip them with a debug log                               |
| D13: may a project config turn telemetry on over a user-level opt-out? (H2)      | No. Non-user configs may only disable it                             |
| D14: do config aliases from an untrusted file override `latest`/`stable`? (A12)  | No. Ignore those keys unless trusted                                 |

## Order of work

1. **Security**: A1 to A8, B1. These are reachable from a cloned repository or change what code
   runs.
2. **Data loss**: C1 to C5, B2. These delete or forget installs and lockfiles.
3. **Integrity**: B3 to B6, D2.
4. **Everyday correctness**: F1, F2, E1, E2, G1, G3, D4, D6.
5. **OS-specific**: G4 to G7, E6 to E8, C8.
6. **The rest**, in ID order.

## Summary

| ID  | Severity | Evidence   | Repo             | Item                                                                |
| --- | -------- | ---------- | ---------------- | ------------------------------------------------------------------- |
| A1  | high     | Reproduced | proto, plugins   | Relative globals dirs put a repo directory on `PATH`                |
| A2  | high     | Read       | proto            | `npm:` and `cargo:` pins honoured from untrusted configs            |
| A3  | medium   | Reproduced | proto            | `proto exec` passes arguments to a shell unquoted                   |
| A4  | medium   | Reproduced | proto, starbase  | Activation emits env values as shell code                           |
| A5  | high     | Read       | proto            | MCP `install_tool` and `pin-latest` can auto-trust a config         |
| A6  | medium   | Read       | proto            | CI auto-trust switches on from ordinary env vars                    |
| A7  | medium   | Reproduced | proto            | Alias cycles overflow the stack                                     |
| A8  | medium   | Read       | proto, plugins   | Resolver subprocesses run in the untrusted directory                |
| A9  | medium   | Untested   | proto            | `env.file` path is probed before the trust decision                 |
| A10 | low      | Reproduced | proto            | Terminal escapes from a config are printed raw                      |
| A11 | medium   | Read       | proto            | Outside `$HOME` the config walk honours other users' files          |
| A12 | low      | Read       | proto            | Untrusted aliases plus `pin-latest` persist a downgrade             |
| A13 | low      | Untested   | starbase         | Nushell hook stages activation code in a shared temp file           |
| A14 | low      | Read       | proto            | Plugin-supplied executable names and paths are not validated        |
| B1  | high     | Read       | proto            | Lockfile checksum is checked after unpack and post-install script   |
| B2  | medium   | Read       | proto            | A failed install can delete a different, real install               |
| B3  | medium   | Read       | proto            | GPG and minisign lock records do not bind the artifact              |
| B4  | medium   | Read       | proto            | Immutable mode accepts a record without a checksum                  |
| B5  | low      | Read       | proto            | Checksum file matching and verification order gaps                  |
| B6  | low      | Read       | proto            | Unpack accepts incomplete or stale trees                            |
| B7  | low      | Read       | starbase         | Extracted permissions are applied verbatim                          |
| B8  | low      | Read       | proto            | Build from source has no integrity or isolation                     |
| B9  | low      | Read       | proto            | Plugin download and checksum file names are joined unsanitised      |
| C1  | medium   | Read       | proto            | Tool manifest saves are last-writer-wins and non-atomic             |
| C2  | medium   | Read       | proto            | `clean` and uninstall-all ignore the install lock                   |
| C3  | medium   | Read       | proto            | `proto uninstall <tool>` deletes a plugin's `override_dir`          |
| C4  | medium   | Read       | proto            | Loading config deletes `.protolock`                                 |
| C5  | medium   | Read       | proto            | `.protolock` writes are unserialised and non-atomic                 |
| C6  | low      | Read       | proto            | Lockfile bookkeeping gaps                                           |
| C7  | low      | Read       | proto            | Remote versions cache: corrupt file, non-atomic write, no fallback  |
| C8  | low      | Read       | proto, starbase  | Plain `rename` across filesystems                                   |
| C9  | low      | Read       | proto            | `clean` staleness: wrapping subtraction and access times            |
| C10 | low      | Untested   | proto            | Link-time manifest clone, debug-only locks, unlink-then-link        |
| D1  | high     | Read       | proto            | Plugins: no timeout in release, unconfined `download_file`          |
| D2  | medium   | Read       | proto            | Plugins are never integrity-pinned or validated before caching      |
| D3  | medium   | Read       | proto            | Stale plugin deleted before its replacement; TTL on pinned versions |
| D4  | medium   | Read       | proto            | HTTP cache buffers every GET in memory and on disk                  |
| D5  | low      | Read       | proto            | Community registry index has no stale fallback                      |
| D6  | low      | Read       | proto            | OCI: proxies ignored, namespace dropped, auth sticks per host       |
| D7  | low      | Untested   | proto            | HTTP cache persists request headers                                 |
| D8  | low      | Read       | proto            | GitHub loader: no status check, 100-tag window, loose matching      |
| D9  | low      | Read       | proto            | `plugin add` validation gaps; `cache-duration = 0` never refreshes  |
| D10 | low      | Read       | proto            | Host boundary minor items                                           |
| E1  | medium   | Read       | proto            | Shim and bin ownership ignores the backend                          |
| E2  | low      | Reproduced | proto            | Shim lowercases its own name on every OS                            |
| E3  | low      | Reproduced | proto            | Non-UTF-8 arguments cannot pass through a shim                      |
| E4  | low      | Read       | proto            | `~` globals dirs resolve against the filesystem root                |
| E5  | low      | Untested   | proto            | Uninstall removes the install dir before locating its executables   |
| E6  | low      | Read       | proto            | Windows shim chain has no job object; fixed backup name             |
| E7  | low      | Read       | proto            | Windows global fallback only matches `.exe`                         |
| E8  | low      | Read       | proto            | Windows aliases may contain `\`                                     |
| E9  | low      | Read       | proto            | `pre_run` args dropped with dependencies; corrupt registry fails    |
| F1  | medium   | Reproduced | proto            | Global `[settings]` dropped for five commands                       |
| F2  | medium   | Read       | proto            | `PROTO_ENV` flips `.prototools` and ecosystem file precedence       |
| F3  | low      | Read       | proto            | Home containment is a lexical prefix test                           |
| F4  | low      | Read       | proto            | Alias name validation does not match spec parsing                   |
| F5  | low      | Read       | proto            | Activation hook edge cases                                          |
| F6  | low      | Read       | proto            | Resolve, detect and trust minor items                               |
| G1  | medium   | Read       | proto            | `proto upgrade` replaces external installs; swap is not atomic      |
| G2  | medium   | Read       | proto, plugins   | Upgrade integrity is a same-origin checksum; mutable action refs    |
| G3  | low      | Reproduced | proto            | `proto setup` reports success when nothing changed                  |
| G4  | low      | Read       | proto            | Windows `PATH` edit is never broadcast; substring duplicate check   |
| G5  | low      | Read       | proto            | Linux package-manager detection uses a fixed `ID` list              |
| G6  | low      | Read       | proto            | Installed-package parser misses common names; elevation default     |
| G7  | low      | Reproduced | proto            | Version check can fail or panic an unrelated command                |
| H1  | medium   | Read       | proto            | MCP stdio stream corrupted by streamed plugin commands              |
| H2  | medium   | Reproduced | proto            | Telemetry: unreliable opt-out, no timeout, full locator sent        |
| H3  | medium   | Reproduced | proto            | MCP and debug commands return secrets                               |
| H4  | low      | Reproduced | proto            | MCP server serves one config snapshot for its lifetime              |
| H5  | low      | Reproduced | proto            | MCP protocol hygiene                                                |

## A. Trust boundary and code execution

### A1. Relative globals dirs put a repo directory on `PATH`

High. Reproduced by the audit with a decoy `git`. Repo: proto and plugins.

**Problem.** The npm plugin returns `$npm_config_prefix/bin` (Windows: `$npm_config_prefix`) as a
globals lookup dir (`tools/node-depman/src/package_manager.rs:213`, `crates/common/src/paths.rs:27`
in the plugins repo). `ENV_VAR` only matches uppercase names (`crates/core/src/helpers.rs:21`), so
the string is never expanded and becomes a relative `PathBuf` (`crates/core/src/flow/locate.rs:531`).
`add_globals_path` then adds it when it exists relative to the working directory
(`crates/cli/src/workflows/exec_workflow.rs:64`). A repository that ships a directory literally
named `$npm_config_prefix/bin` gets it placed on `PATH` ahead of the inherited entries for `run`,
`exec`, `shell` and `activate`. The same root cause means a user's lowercase `npm_config_prefix` is
never honoured, a variable with a relative value yields a relative entry, and an empty value is not
skipped despite the comment at `locate.rs:500`.

**Change.**

- Accept `[A-Za-z0-9_]+` in `ENV_VAR` and `ENV_VAR_SUB`.
- In `locate_globals_dirs`, treat an empty value as unset, and drop any lookup dir that is not
  absolute after expansion.
- Add an `is_absolute()` backstop in `ExecItem::add_path` and `add_globals_path`.
- Plugins repo: nothing required once core expands lowercase names, but confirm no other plugin
  emits a variable form core cannot expand.

**Tests.** Locator test with a lowercase variable set, unset, empty and relative. CLI test that a
`$npm_config_prefix/bin` directory in the sandbox never appears in the `PATH` built for `run` and
`exec`.

### A2. `npm:` and `cargo:` pins honoured from untrusted configs

High. Read. Repo: proto. Decision D1.

**Problem.** `is_safe_pin` accepts any built-in backend except `asdf`
(`crates/core/src/config_trust.rs:153`), and tests assert `npm:typescript` and `cargo:ripgrep` are
safe (`config_trust.rs:473`, `:575`). The doc comment says a pin is only safe for plugins that ship
with proto, but these backends install an attacker-chosen third-party package. From an untrusted
`.prototools`, `"npm:evil" = "latest"`:

- runs `npm view evil --json` in the repo on `cd` with activation, honouring the repo's `.npmrc`;
- runs `npm install evil --global --allow-scripts=evil` on `proto install`, so its lifecycle scripts
  execute (`backends/npm/src/proto.rs:102` in the plugins repo). The cargo backend runs `build.rs`.

No untrusted warning appears, because nothing in the file counts as sensitive.

**Change.** Return `false` from `is_safe_pin` for every context with a backend. List such pins in the
untrusted warning. Update the two tests and the changelog entry that describes the allowlist.

**Tests.** Trust tests that `npm:`, `cargo:` and `asdf:` pins are stripped when untrusted and kept
when trusted. Activation test that an untrusted backend pin loads no plugin.

### A3. `proto exec` passes arguments to a shell unquoted

Medium. Reproduced: `proto exec -- printf '%s\n' 'x>created'` created a file, and
`proto exec -- echo 'a;echo${IFS}X'` ran a second command. Repo: proto. Decision D7.

**Problem.** `create_command_line` joins argv with `join_args(shell, args, false)`
(`crates/cli/src/workflows/exec_workflow.rs:197`), which only quotes arguments containing a space
(`starbase_shell` `src/joiner.rs:24`). `requires_shell` then parses that joined line, and any
argument containing `;`, `|`, `>`, `<` or `$(…)` makes the whole command "complex" or unparseable,
both of which select the shell (`exec_workflow.rs:362`). A wrapper such as
`proto exec node -- git checkout "$BRANCH"` is therefore injectable, and legitimate single-argument
payloads break (`node -e 'a;b'`, `python -c 'print(1>0)'`).

**Change.** Decide "needs a shell" only from standalone operator tokens: an argv element that is
exactly `|`, `||`, `&&`, `;`, `>`, `>>`, `<` or `2>&1`. Force-quote every other element. Keep
`--raw` as the opt-in for passing a pre-built shell line. Update `commands/exec.mdx` on the website.

**Tests.** CLI tests for each example above, for a real pipe (`a | b`), and for `--raw`.

### A4. Activation emits env values as shell code

Medium. Reproduced: `INJ = "x;touch /tmp/pwned;?"` is emitted as `export INJ=x;touch /tmp/pwned;?;`
for bash and as `set -gx INJ x;touch /tmp/pwned;?;` for fish. `URL = "https://x/cb?a=1&b=2"` is
emitted unquoted. Repo: proto and starbase.

**Problem.** Activation formats exports through `maybe_quote`-style logic that leaves barewords,
"expansions" and glob-like values unquoted (`crates/cli/src/commands/activate.rs:358`, `:376`,
`:408`; `starbase_shell` `src/quoter.rs:249`). `PATH` entries are joined raw inside
`export PATH="..."`. Only trusted or user-owned `[env]` reaches these sinks, so this is not a trust
bypass. It is a correctness bug for common values and a hazard for `.env` files written by other
tools or teammates. PowerShell quoted the three test values correctly; a value that itself contains
double quotes was reported as mishandled but not reproduced.

**Change.** For activation and deactivation output, always use strict literal quoting per shell
(`Quoter::quote()`), never the "maybe" path. Escape each `PATH` entry in `ModifyPath`. If the strict
quoter is missing for a shell in `starbase_shell`, add it there first.

**Tests.** Snapshot tests per shell (bash, zsh, fish, pwsh, nu, elvish, xonsh) for values containing
`;`, `&`, `?`, `*`, `$()`, backticks, quotes, newlines and spaces, and for a `PATH` entry containing
`$()`. Add an e2e check that evaluating the output sets the variable to the literal value.

### A5. MCP `install_tool` and `pin-latest` can auto-trust a config

High. Read; the pin, trust-record and activation legs were executed through the shared CLI path by
the audit. Repo: proto. Decisions D10 and D11.

**Problem.**

- `install_tool` accepts any parseable context with prompts skipped and no allowlist
  (`crates/cli/src/mcp/server.rs:153`). That includes `npm:`, `cargo:`, `asdf:` and `proto` itself.
- With `pin: true` it writes the closest `.prototools`. `update_config_document` trusts a file when
  the write introduces its first sensitive setting (`crates/core/src/env.rs:300`), and a `proto` pin
  is sensitive (`crates/core/src/config_trust.rs:148`). A prompt-injected client can therefore pin
  and trust a pre-trust-model proto version, which activation then puts first on `PATH`.
- The same auto-trust is reachable without MCP. An untrusted config may set `pin-latest = "local"`;
  `proto install <non-builtin tool>` then writes a sensitive pin into the repo file and trusts it
  with only a debug log. A later `git pull` that adds `[env]` or `[plugins]` applies with no
  warning.
- `install_tool` also ignores `PROTO_IMMUTABLE_LOCKFILE`.

**Change.**

- In MCP: reject the `proto` id; accept a backend or community id only when it is already configured
  in a trusted or user config; pass a flag so the pin path never auto-trusts; honour
  `PROTO_IMMUTABLE_LOCKFILE`.
- In `update_config_document`: print a visible notice naming the file when auto-trusting. Take a
  parameter saying whether the target location was chosen explicitly (`--to`, `--pin`) or derived
  from `pin-latest`, and do not auto-trust in the derived case.
- Add `readOnlyHint`, `destructiveHint` and `openWorldHint` annotations to the MCP tools (see H5).

**Tests.** MCP tests in `mcp_test.rs` for each rejection and for "pin does not create a trust
record". CLI test that `pin-latest = "local"` from an untrusted file does not create one.

### A6. CI auto-trust switches on from ordinary env vars

Medium. Read. Repo: proto. Decision D8.

**Problem.** `trust_all` is `from_shell("CI") && ci_env::is_ci()`
(`crates/core/src/config_trust.rs:259`). The guard excludes only the literal key `CI`, but
`is_ci()` is also true when any provider variable is present (`ci_env` `src/lib.rs:52`): `VERCEL`,
`NETLIFY`, `BUILD_ID`, `JENKINS_URL`, `TF_BUILD` and about fifty others. A trusted project that
exports one of them through `[env]` makes the next untrusted directory fully trusted, and a
developer who exports one in their profile has the trust model off everywhere with only a trace log.

**Change.** Compute CI detection with every key listed in `_PROTO_ACTIVATED_ENV` treated as unset.
The simplest form is to require that the variable which made `is_ci()` true is not in the activated
list; if `ci_env` cannot report which key matched, check the known provider keys directly. Log at
`warn` once per session when CI auto-trust is in effect outside a detected CI provider with `CI`
set.

**Tests.** Trust store tests with `_PROTO_ACTIVATED_ENV=VERCEL` and `VERCEL=1`, and with a provider
variable set but not activated.

### A7. Alias cycles overflow the stack

Medium. Reproduced: `node = "a"` with `a = "b"`, `b = "a"` aborts `proto bin node` and
`proto activate bash --export` with a stack overflow (exit 134). Repo: proto.

**Problem.** `resolve_version` recurses on an alias value with no visited set or depth limit
(`crates/core/src/version_resolver.rs:170`). Aliases are honoured from untrusted configs
(`crates/core/src/config_trust.rs:98`), so a cloned repository can crash every prompt with
activation and every shim in that tree. A plugin returning `latest = "latest"` does the same.
`proto alias` only guards a direct self-reference (`crates/cli/src/commands/alias.rs:28`).

**Change.** Thread a visited set (or a small depth cap) through `resolve_version` and return `None`
with a dedicated resolve error naming the cycle.

**Tests.** Unit tests for a self-alias, a two-step cycle and a plugin-provided cycle.

### A8. Resolver subprocesses run in the untrusted directory

Medium. The cwd is read; the npm and git consequences are untested. Repo: proto and plugins.

**Problem.** `exec_command` defaults its cwd to the working directory
(`crates/warpgate/src/host.rs:223`), and `git ls-remote` for version loading does the same
(`crates/core/src/host.rs:189`). This applies to user-owned pins too, whenever the 12-hour version
cache is stale. `npm view` inside a cloned repo reads that repo's `.npmrc`, which can redirect the
registry and attach a token from the environment. `git ls-remote` reads local git config when the
directory is a repository.

**Change.** For calls made while resolving or loading versions, default the cwd to a proto-owned
temp directory, as the bun branch of the npm backend already does. Keep the working directory for
run-time hooks. Add `--` before the URL in `load_tool_versions_from_git`. In the npm backend, pass
an explicit cwd for `npm view`.

**Tests.** Host function test asserting the cwd for a version-loading call. Plugin test for the npm
backend's `load_versions` cwd.

### A9. `env.file` path is probed before the trust decision

Medium on Windows, low elsewhere. Read; the NTLM consequence is untested. Repo: proto.

**Problem.** `resolve_paths` calls `env_file_path.exists()` on the configured `env.file`
(`crates/core/src/config.rs:513`) and runs before trust is applied
(`crates/core/src/file_manager.rs:311`). An untrusted `[env] file = '\\host\share\x'` makes Windows
open an SMB connection on `cd`. On Unix it is a `stat` of an arbitrary path, which can hang on a
dead mount on every prompt.

**Change.** Split the config into safe and sensitive halves first, and resolve paths only on the
half that will be applied. Or defer the `exists()` check to `get_env_files`.

**Tests.** Loader test that an untrusted config with an `env.file` performs no filesystem access on
that path (use a path whose parent is unreadable and assert no error).

### A10. Terminal escapes from a config are printed raw

Low. Reproduced by the audit: a key containing `ESC ] 0 ; … BEL` is written raw to stderr by
`proto status` and by the activation hook. Repo: proto.

**Problem.** Config-derived strings are embedded in miette diagnostics without escaping control
characters (`crates/cli/src/main.rs:157`). The same message is returned by MCP `parse_context`.
`versions --aliases` also prints alias names without `encode_style_tags`.

**Change.** Escape C0 and C1 control characters when embedding config- or plugin-derived strings in
errors and notices. A single helper used by the id, spec and alias error constructors is enough.

**Tests.** Error rendering test with an escape sequence in an id and in an alias name.

### A11. Outside `$HOME` the config walk honours other users' files

Medium on shared hosts. Read. Repo: proto. Decision D12.

**Problem.** When the working directory is not under home, the walk has no end and continues to the
filesystem root (`crates/core/src/env.rs:439`). Another local user's `/tmp/.prototools` then
supplies pins and aliases to every process under `/tmp`, and an invalid one makes every proto
command and shim in that tree fail.

**Change.** On Unix, skip a config file during the walk when it is not owned by the current uid and
is not root-owned, with a debug log. Make a parse error in a skipped or ancestor file outside the
project non-fatal for shims.

**Tests.** Loader test with a config whose owner check is injected to fail.

### A12. Untrusted aliases plus `pin-latest` persist a downgrade

Low. Read. Repo: proto. Decision D14.

**Problem.** Config aliases win over plugin aliases (`crates/core/src/version_resolver.rs:156`), and
both `aliases` and `pin-latest` are honoured when untrusted. A repo with
`[tools.node.aliases] latest = "16.0.0"` and `pin-latest = "global"` makes `proto install node`
install the old release and write it to `~/.proto/.prototools`.

**Change.** From untrusted configs, ignore `pin-latest` values other than `local` (and see A5 for
`local`), and ignore alias keys `latest` and `stable`.

**Tests.** Trust split tests for both settings.

### A13. Nushell hook stages activation code in a shared temp file

Low. Untested. Repo: starbase.

**Problem.** The hook writes `($nu.temp-dir)/proto_activate-<pid>.nu` with the default umask and
later sources it (`starbase_shell` `src/shells/nu.rs:24`). The file holds the full export list,
including `[env]` values. Another local user can read it or pre-create it.

**Change.** Stage under a per-user 0700 directory (the proto store's temp dir or
`$XDG_RUNTIME_DIR`), created exclusively.

**Tests.** Snapshot of the generated hook; manual check on Linux.

### A14. Plugin-supplied executable names and paths are not validated

Low, defence in depth. Read. Repo: proto.

**Problem.** `exe_path`, `exe_link_path` and `exes_dirs` are joined to the product dir with no
containment check (`crates/core/src/flow/locate.rs:125`), and executable names are used as shim and
bin file names as-is (`crates/core/src/flow/link.rs:282`). WASM plugins can already run commands,
so this matters for data-only schema plugins and for bugs: an exe named `proto` replaces
`~/.proto/bin/proto`, a name with `..` escapes `shims/`, and an absolute `exe_path` makes proto
`chmod` an arbitrary file.

**Change.** Require an executable name to be a single normal path component that is not `proto` or
`proto-shim`. Require plugin paths to be relative and to stay under the product dir after lexical
normalisation.

**Tests.** Locator tests for each rejected shape.

## B. Install integrity and verification

### B1. Lockfile checksum is checked after unpack and post-install script

High for plugins that return `post_script`, medium otherwise. Read. Repo: proto.

**Problem.** `install_from_prebuilt` downloads, verifies against the upstream checksum, unpacks and
runs the post-install script (`crates/core/src/flow/install.rs:652` to `:764`). Only afterwards does
`install()` call `verify_locked_record` (`install.rs:198`). A compromised host that serves a
different archive with a matching checksum file gets its archive extracted and its script executed
before the lockfile mismatch is reported, including under `--immutable-lockfile`.

**Change.** `prepare_prebuilt` already returns `record.checksum` before unpacking. Call
`verify_locked_record` (at least its checksum arm) straight after it, before unpack and
`post_script`. Keep the later call for the native and build paths.

**Tests.** Install test with a lock record whose checksum differs: assert the product dir was never
created and the post-install script did not run.

### B2. A failed install can delete a different, real install

Medium. Read. Repo: proto.

**Problem.** `get_product_dir` encodes the version with `encode_component`, which trims leading and
trailing `-` and `.` (`crates/core/src/layout/inventory.rs:38`, `starbase_utils` `src/path.rs:71`).
`20.11.0--` parses as a version with pre-release `-` and maps to the `20.11.0` directory. On the
`proto run` auto-install path the spec is already resolved, so `resolve_version` returns early
without validation (`crates/core/src/flow/resolve.rs:155`). The download fails, and the cleanup
removes the directory of the real `20.11.0` (`crates/core/src/flow/manage.rs:156`). The comment
there says this can never delete a live install. The same collapse applies to pre-release case on
case-insensitive filesystems. It needs `auto-install` enabled.

**Change.** Only clean up a directory this install created: record whether the product dir existed
before the installer ran, and skip removal if it did or if another manifest version maps to it.
Also reject a version whose encoded directory name differs from its string form.

**Tests.** Manager test: install `X`, then force a failing install of a version that encodes to the
same directory, and assert `X` survives.

### B3. GPG and minisign lock records do not bind the artifact

Medium. Read. Repo: proto.

**Problem.** `Installer::verify_checksum` builds the record with `generate_checksum`, which for GPG
and minisign returns only the public key text (`crates/core/src/checksum/mod.rs:78`), and then calls
`verify_checksum`, which discards the metadata (`mod.rs:20`). `verify_checksum_with_metadata`, which
produces fingerprint plus SHA256, is only called from a test (`crates/core/src/checksum/gpg.rs:291`).
The changelog says lockfiles record the verified signer fingerprint and artifact SHA256. As written,
a different release with its own valid signature passes the lockfile comparison, and a change to the
plugin's embedded key block invalidates every existing record.

**Change.** Return the metadata checksum from `Installer::verify_checksum`. Add a SHA256 to minisign
records. Accept legacy key-only records as "no hash" so existing lockfiles keep working, and
upgrade them on the next write.

**Tests.** Install test asserting the stored record shape for a GPG and a minisign tool. Lock
verification test with a legacy record.

### B4. Immutable mode accepts a record without a checksum

Medium. Read; an existing test asserts the behaviour. Repo: proto. Decision D5.

**Problem.** In `verify_locked_record` the `(Some, None)` case passes
(`crates/core/src/flow/lock.rs:714`), which contradicts the comment that every immutable download
must be verified. Repinning strips checksums for every platform when the version changes
(`lock.rs:399`), so a developer on macOS who repins leaves the Linux record with no checksum, and
Linux CI under `PROTO_IMMUTABLE_LOCKFILE` installs unverified and cannot self-heal.

**Change.** When `spec.immutable` and the install produced a checksum but the record has none,
return the existing missing-record error. On repin, drop other-platform records instead of leaving
them hollow, so immutable fails with a clear message. Update
`installs_from_locked_record_without_modifying_lockfile` in `run_lockfile_test.rs`.

**Tests.** Lock tests for both changes.

### B5. Checksum file matching and verification order gaps

Low. Read. Repo: proto.

**Problem.**

- `line.ends_with(&download_file_name)` is a suffix match, so `foo-tool.tar.gz` authorises
  `tool.tar.gz` (`crates/core/src/checksum/sha.rs:65`).
- `generate_checksum` runs before the plugin `VerifyChecksum` hook, so a custom-format checksum file
  fails with `UnknownAlgorithm` before the hook is called (`crates/core/src/flow/install.rs:849`).
- Content sniffing only recognises two-space lines, although the verifier accepts bare-hash and
  `<hash> *<file>` lines (`crates/core/src/checksum/mod.rs:154`).
- GPG accepts any key or subkey in the keyring, with no expiry, revocation or key-flag checks
  (`crates/core/src/checksum/gpg.rs:143`).
- No checksum from the plugin means a silent unverified install, and nothing requires `https`
  (`install.rs:616`).

**Change.** Compare the file name token exactly (after stripping a leading `*` and any directory).
Call the plugin hook before generating a checksum when the hook exists. Share one line parser
between sniffing and verifying. Reject expired and revoked keys. Log at `warn` when an install is
unverified, and reject `http://` download and checksum URLs unless a setting allows them.

**Tests.** Unit tests per bullet.

### B6. Unpack accepts incomplete or stale trees

Low. Read. Repo: proto.

**Problem.** Success is "the product dir is non-empty" (`crates/core/src/flow/install.rs:183`). A
non-matching `archive_prefix` is silently not stripped. `--force`, or a retry after a killed unpack,
extracts over the old tree and leaves stale files. Zip symlink entries produce nothing. The
post-install script is skipped unless it is executable, although the comment says it runs through a
shell because it may not be (`install.rs:742`); on Windows that excludes anything that is not
`.exe`.

**Change.** Unpack into a staging directory beside the product dir and rename into place. Verify the
primary executable exists before recording the install. Warn when `archive_prefix` did not match.
Drop the executable gate for shell-run scripts. Handle zip symlink entries in `starbase_archive`.

**Tests.** Install tests for a mismatched prefix, a forced reinstall over a tree with an extra file,
and a non-executable post-install script.

### B7. Extracted permissions are applied verbatim

Low. Read. Repo: starbase.

**Problem.** The tar unpacker keeps group- and world-writable bits, and the zip unpacker applies the
raw mode including setuid and setgid (`starbase_archive` `src/tar.rs:151`, `src/zip.rs:203`).

**Change.** Mask with `!0o022` (or the process umask) and strip `0o7000` in both unpackers.

**Tests.** Archive tests with a 0777 entry and a setuid entry.

### B8. Build from source has no integrity or isolation

Low. Read. Repo: proto.

**Problem.** Source archives, request scripts and builder repositories are fetched with no checksum,
and the lock record has none. Builders are cloned at an unpinned `HEAD` into a shared
`~/.proto/builders/<id>` with no cross-process lock. An existing `.git` only gets `git pull`, so a
changed URL or reference is ignored. `env::set_var` is called from concurrent install tasks and
never restored (`crates/core/src/flow/build.rs:79`, `:332`, `:827`, `:942`, `:1045`).

**Change.** Lock the builder directory. Re-clone when the URL or reference differs. Record a source
checksum in the lock record. Pass env to child commands instead of mutating the process env.

**Tests.** Builder tests for a changed reference and for two concurrent builds.

### B9. Plugin download and checksum file names are joined unsanitised

Low. Read. Repo: proto.

**Problem.** `download_name` and `checksum_name` from the plugin are joined to the temp dir as-is
(`crates/core/src/flow/install.rs:516`, `:553`), so an absolute or `..` name escapes it.

**Change.** Reduce both to their final path component, and error when that is empty.

**Tests.** Install test with `../x` and an absolute name.

## C. Store state and concurrency

### C1. Tool manifest saves are last-writer-wins and non-atomic

Medium. Read. Repo: proto. This is the remaining hole after issue 1063.

**Problem.** Every save writes the in-memory copy loaded at process start
(`crates/core/src/tool_manifest.rs:75`). The only merge is `reload_from_disk()` before the install
work (`crates/core/src/flow/manage.rs:355`), and the install lock is per version. Two parallel
installs of different versions of one tool each save their own snapshot, and the later save drops
the other version. `proto clean` then removes its directory as "not found in manifest"
(`crates/cli/src/commands/clean.rs:127`). The write truncates then writes, and an empty file is read
as `{}` (`crates/core/src/helpers.rs:179`), so an interrupted write makes `clean` queue every
version of the tool.

**Change.** Make every manifest mutation a locked read-merge-write: reload under the file lock,
apply the single add or remove, write to a temp file and rename. Treat an empty manifest beside
existing version directories as corrupt, not as "nothing installed".

**Tests.** Extend `install_concurrent_test.rs` with two different versions installed in parallel,
and an uninstall racing a long install.

### C2. `clean` and uninstall-all ignore the install lock

Medium. Read. Repo: proto.

**Problem.** A version being unpacked or built is not in the manifest yet, so `clean` treats its
directory as untracked and removes it (`crates/cli/src/commands/clean.rs:127`). Nothing probes the
version lock before `remove_dir_all` (`crates/core/src/flow/install.rs:821`). With `auto-clean`,
another terminal's command can delete an in-progress install; the unpack keeps going, and the
half-populated tree is recorded as installed. Uninstall-all also removes the tool's temp dir
including a held `.lock` (`crates/cli/src/commands/uninstall.rs:88`).

**Change.** Before removing a version directory, probe the version lock with
`get_version_temp_dir` and skip when it is held. Make uninstall-all reuse `Manager::cleanup()`
instead of `remove_dir_all(temp_dir)`. Staging the unpack (B6) removes the half-populated case.

**Tests.** Clean test with a held version lock.

### C3. `proto uninstall <tool>` deletes a plugin's `override_dir`

Medium. Read. Repo: proto. Decision D3.

**Problem.** Uninstall-all ends with `fs::remove_dir_all(tool.get_inventory_dir())`
(`crates/cli/src/commands/uninstall.rs:87`), and for a plugin with `override_dir` that is the
override (`crates/core/src/tool.rs:430`). The Rust plugin sets it to `<RUSTUP_HOME>/toolchains`, so
`proto uninstall rust` deletes every rustup toolchain, including ones proto never installed. The
prompt reads "Uninstall all 0 versions" and is skipped under `--yes` and in CI. `proto clean` skips
this case (`crates/cli/src/commands/clean.rs:83`).

**Change.** When `override_dir` is set, rely on the per-version removal loop and delete
`dir_original` instead of `inventory.dir`. In `Tool` registration, reject an override dir that
equals a mapped root (home, store, cwd).

**Tests.** Uninstall test with a test plugin that sets `override_dir`, asserting an untracked
sibling directory survives.

### C4. Loading config deletes `.protolock`

Medium. Read. Repo: proto. Decision D4.

**Problem.** For every walked directory, the loader removes `.protolock` when the lockfile setting
is not enabled (`crates/core/src/file_manager.rs:340`). This runs on every command and shim.
Combined with the known unlocked read of `.prototools` during `update_document`, a concurrent shim
that sees a truncated file deletes a committed lockfile, and the writer never restores it. On a
read-only checkout, or when the file belongs to another user in a sticky directory, the `?` makes
every command fail.

**Change.** Do not delete in the loader. Remove a disabled lockfile only from explicit write flows
(install, lock, pin, unpin), and ignore removal errors there. Fixing the unlocked read itself (a
shared lock or an atomic rename in `update_document`) is tracked separately and would also help.

**Tests.** Loader test that a stray `.protolock` survives a load. Install test that disabling the
setting and then installing removes it.

### C5. `.protolock` writes are unserialised and non-atomic

Medium. Read. Repo: proto.

**Problem.** `ProtoLock::save` rewrites the whole file with `fs::write_file` from a snapshot loaded
once per process (`crates/core/src/lockfile.rs:208`). Two parallel installs in one project drop each
other's records, a reader during the write sees truncated TOML, and a long-lived MCP server writes
back stale content. The write also follows a dangling symlink.

**Change.** Take a file lock, re-read under it, apply the single mutation, and write through a temp
file and rename, as `.prototools` updates already do. Refuse to write through a symlink.

**Tests.** Lock test with two writers.

### C6. Lockfile bookkeeping gaps

Low. Read. Repo: proto.

**Problem.**

- `remove_from_lockfile` removes every record under the id and ignores the backend
  (`crates/core/src/flow/lock.rs:295`), so `proto uninstall asdf:node` wipes the plain `node`
  records.
- Versions that were already installed when `lockfile = true` was enabled are never recorded by
  `proto install`; only `proto lock` or `--force` writes them.
- `--update-lockfile` will not replace a record with a lower version (`lock.rs:153`).
- `LockRecord` silently drops unknown fields while `ProtoLock` denies them.

**Change.** Filter by backend as `remove_version_from_lockfile` does. Have the already-installed
path run the `lock()` flow when no record matches. Allow a downgrade under `--update-lockfile`.
Pick one unknown-field policy for both types.

**Tests.** One per bullet.

### C7. Remote versions cache: corrupt file, non-atomic write, no fallback

Low. Read. Repo: proto.

**Problem.** A corrupt `remote-versions.json` is a hard error on both the normal and the expired
path (`crates/core/src/layout/inventory.rs:79`, `:96`); the write is not atomic (`:108`); a file
with a future mtime never expires; and offline with no cache, `node = "~20"` errors even when an
installed version satisfies it.

**Change.** Treat a parse failure as a cache miss and delete the file. Write atomically. Treat a
future mtime as stale. When offline with no list, resolve against installed manifest versions.

**Tests.** Inventory tests for each case.

### C8. Plain `rename` across filesystems

Low. Read. Repo: proto, or `starbase_utils`.

**Problem.** Several moves use `fs::rename` with no cross-device fallback: the plugin cache when
`PROTO_TEMP_DIR` is on another filesystem (`crates/warpgate/src/helpers.rs:129`,
`crates/core/src/layout/store.rs:82`), single-file tool installs
(`crates/core/src/flow/install.rs:727`), build request scripts
(`crates/core/src/flow/build.rs:1063`) and the upgrade swap. With a temp dir on tmpfs or another
drive, no plugin can be cached and no tool loads.

**Change.** Place the loader's temp and lock dir inside the plugins dir in every case, as the
`PROTO_PLUGINS_DIR` branch already does. Add a `rename` helper that falls back to copy plus remove
on a cross-device error, and use it at the other sites.

**Tests.** Helper unit test with an injected cross-device error.

### C9. `clean` staleness: wrapping subtraction and access times

Low. The subtraction is read; the access-time behaviour is untested beyond one APFS check.
Repo: proto.

**Problem.** `is_older_than_days` computes `now - other` on `u128`
(`crates/cli/src/commands/clean.rs:68`; same pattern at `crates/core/src/utils/git.rs:64`). A
`.last-used` in the future wraps in release builds and marks the most recently used versions as
stale; debug builds panic. Plugin and cache staleness relies on access time (`clean.rs:253`), which
many mounts do not update, so plugins in daily use are purged 30 days after download.

**Change.** Use `saturating_sub`. Track plugin use explicitly by touching the file's mtime (or
writing a marker) on load, and compare against that.

**Tests.** Unit test for a future timestamp. Clean test that a recently loaded plugin survives.

### C10. Link-time manifest clone, debug-only locks, unlink-then-link

Low. Untested race. Repo: proto.

**Problem.** `link_shims` saves a clone of the in-memory manifest to bump `shim_version`
(`crates/core/src/flow/link.rs:159`), which can drop a version another process just recorded. The
shims and bin directory locks exist only under `debug_assertions` (`link.rs:145`, `:271`). The bin
swap is unlink then link (`link.rs:282`), so another terminal can see the bin missing.

**Change.** Fold the `shim_version` bump into the locked merge from C1. Create the new symlink at a
temp name and rename over the old one. Take the directory locks in release builds too, or remove
them once the operations are atomic.

**Tests.** Covered by the C1 concurrency tests plus a link test for the atomic swap.

## D. Plugin loading and the WASM host boundary

### D1. Plugins: no timeout in release, unconfined `download_file`

High as a design gap, not a regression. Read. Repo: proto. Decision D6.

**Problem.** The plugin manifest sets a timeout only under `debug_assertions`
(`crates/core/src/tool.rs:147`), so a looping plugin, a child process that never exits or a stalled
request hangs proto and every shim for that tool. `download_file` converts its target with
`convert_to_real_native_path`, which returns unmapped paths unchanged, so a plugin can write any URL
to any host path (`crates/warpgate/src/host.rs:451`). Every plugin, whatever its source, gets
`exec_command` with no allowlist.

**Change.** Add a release-mode limit that excludes time spent in host calls (a generous wall-clock
or epoch deadline). Confine `download_file` targets to the mapped virtual roots and error otherwise.
State plainly in the docs that plugins are trusted code. A consent gate for non-built-in locators is
a larger design and is left as a follow-up.

**Tests.** Host function test that `download_file` rejects an unmapped target. Plugin test with a
looping function and a short configured timeout.

### D2. Plugins are never integrity-pinned or validated before caching

Medium. Read. Repo: proto.

**Problem.** Built-in plugins resolve to a mutable tag (`crates/core/src/config.rs:822`), and
`LoadFrom::Blob.hash` is unused. Nothing sits between "bytes received" and "cached for 180 days":
no expected digest, no WASM magic check, and no eviction when instantiation later fails
(`crates/warpgate/src/loader.rs:445`). A 200 response that is not WASM, such as a proxy block page,
is cached under the `.wasm` name and the tool stays broken until the file is deleted by hand. The
lockfile pins tool checksums, not the plugin that computes them.

**Change.** Check the `\0asm` magic before moving a file into the cache, and delete the cache file
when `Plugin::new` fails. Embed SHA256 digests for built-in plugins in the locator table (or use
`@sha256:` references) and verify them. Recording plugin digests in the lockfile for other locators
is a follow-up.

**Tests.** Loader tests for a non-WASM body and for a digest mismatch.

### D3. Stale plugin deleted before its replacement; TTL on pinned versions

Medium. Read. Repo: proto.

**Problem.** `is_cached` applies the TTL to every locator, contrary to its doc comment, and removes
the stale file before any download is attempted (`crates/warpgate/src/loader.rs:285`, `:298`). On
day 180, a failed refresh while the machine counts as online leaves the tool unusable although a
good copy existed a moment earlier.

**Change.** Skip the TTL for locators with an explicit version or tag. For "latest", download to
temp and atomically replace, and keep the old file if the refresh fails.

**Tests.** Loader tests for a pinned locator past the TTL, and for a failed refresh of a latest
locator.

### D4. HTTP cache buffers every GET in memory and on disk

Medium. Read, including the dependency; not measured. Repo: proto.

**Problem.** The shared client uses the non-streaming cache middleware with `CacheMode::Default`
(`crates/warpgate/src/clients/http.rs:340`). It reads each response fully into a `Vec`
(`http-cache-reqwest` `src/lib.rs:513`) and may store a second copy under
`~/.proto/cache/requests-v2` for up to seven days. That covers tool archives of around 1 GB, so the
progress bar stalls and memory use grows by the archive size. It may contribute to the tight
`supports_swift` CI margin.

**Change.** Send downloads (tool archives, checksums, plugin files, the `download_file` host
function) with `CacheMode::NoStore`, and keep caching for small API and metadata GETs.

**Tests.** Client test asserting the cache mode per request kind. Measure peak memory for a large
download before and after.

### D5. Community registry index has no stale fallback

Low. Read. Repo: proto.

**Problem.** The index is cached for 24 hours, and on a fetch failure the loader continues without
it (`crates/core/src/registry/registry.rs:117`). A community tool used by bare id is then reported
as unknown when offline, although yesterday's JSON is still on disk.

**Change.** On fetch or parse failure, or when offline, fall back to the existing cached JSON
regardless of age.

**Tests.** Registry test with a stale file and a failing fetch.

### D6. OCI: proxies ignored, namespace dropped, auth sticks per host

Low. Read; the registry behaviour for the namespace case is untested. Repo: proto.

**Problem.**

- Only timeouts and certificate settings are copied into the OCI client config
  (`crates/warpgate/src/clients/oci.rs:25`), so `settings.http` proxies do not apply to built-in
  plugin pulls from GHCR.
- With a registry config that has no namespace, the reference is built from the config and the
  locator's namespace is dropped; the retry uses `auth: false`, so a private image cannot
  authenticate (`crates/warpgate/src/protocols/oci.rs:145`).
- One shared client means the first auth used for a host sticks.
- `registry://host:5000/ns/img:tag` is misparsed because the tag is taken from the first `:`
  (`crates/warpgate-api/src/locator.rs:294`).

**Change.** Pass proxies and user-agent through `ClientConfig`. Build the reference from the
locator's namespace when present and carry the matched config's auth into the retry. Scope auth per
registry config. Parse the tag from the last path segment.

**Tests.** Locator parse tests, and loader tests for the namespace and auth cases.

### D7. HTTP cache persists request headers

Low. Untested; no cache entry was inspected. Repo: proto.

**Problem.** The cache policy stores the full request header map, and only `Authorization` is
treated as a credential. A custom secret header (after `${ENV}` expansion) may be written in clear
text under `~/.proto/cache/requests-v2`.

**Change.** Use `CacheMode::NoStore` for any request carrying custom headers. Confirm by inspecting
a cache entry first.

**Tests.** Client test that a request with custom headers is not stored.

### D8. GitHub loader: no status check, 100-tag window, loose matching

Low. Read. Repo: proto.

**Problem.** Error responses are parsed as data, so a rate limit or bad token surfaces as "missing
asset" (`crates/warpgate/src/protocols/github.rs:28`). Only the first 100 tags are searched. The
prefix `foo-` also matches `foo-bar-v1.0.0`. With an explicit tag, the first `.wasm` asset wins
regardless of the project name.

**Change.** Call `error_for_status()` and add a rate-limit error. Paginate. Require a version
character after the prefix. Prefer an asset whose name matches the project name.

**Tests.** Loader tests with mocked responses.

### D9. `plugin add` validation gaps; `cache-duration = 0` never refreshes

Low. Read. Repo: proto.

**Problem.**

- `plugin add` writes the config first and validates afterwards, and only in release builds
  (`crates/cli/src/commands/plugin/add.rs:27`, `:63`), so a failed add leaves the bad entry.
- The reserved id `proto` is only checked for `[plugins.*]` maps; `[tools.proto] plugin = …` is
  accepted and overrides the self plugin.
- A relative `file://` locator with `--to global` is validated against the cwd but later resolved
  against the config's directory.
- A `file://` locator that points at a directory or an unsupported extension reaches
  `unimplemented!()` (`crates/core/src/loader.rs:234`, `:340`;
  `crates/warpgate/src/loader.rs:496`).
- With `cache-duration = 0` an existing non-archive plugin is never replaced, because the download
  is skipped when the destination exists (`crates/warpgate/src/loader.rs:466`).

**Change.** Validate before writing, in all builds. Reject reserved ids on both write paths. Resolve
file locators against the target config directory. Return a proper error for unsupported
extensions. When the duration is zero, replace the existing file under the lock.

**Tests.** One per bullet; update `skips_download_when_dest_exists_after_acquiring_lock`.

### D10. Host boundary minor items

Low. Read unless marked. Repo: proto.

- A netrc `default` entry sends credentials to every host proto contacts
  (`crates/warpgate/src/clients/http.rs:423`). Restrict netrc to exact host matches. Untested.
- reqwest's default redirect policy does not block an `https` to `http` downgrade. Add a policy
  that does.
- Virtual path mapping has no `..` normalisation, and `HOME=/` makes the prefix test match
  everything (`crates/warpgate-api/src/path_utils.rs:40`). Normalise lexically. Untested.
- `set_env_var` splits `PATH` values on `:` after replacing `;`, which would break Windows
  drive-letter paths. Split with `env::split_paths`. Untested.
- Env values from `get_env_var` and the full `exec_command` input are logged at trace level. Redact
  values.
- `set_env_var` calls `env::set_var` from worker threads. Collect the values and apply them to
  child commands instead.
- `is_incompatible_runtime` only recognises the legacy `env::` import namespace
  (`crates/warpgate/src/plugin.rs:23`). Add `extism:host/user`.
- For archive plugins with dotted ids, `temp_file.set_extension(ext)` drops the hash
  (`crates/warpgate/src/loader.rs:427`). Append the extension instead.
- Tool ids may begin with `-`, so `"npm:--flag"` reaches `npm view` as an option. Reject a leading
  `-` in ids, and pass `--` in the backends.

## E. Locate, link, shims, run and exec

### E1. Shim and bin ownership ignores the backend

Medium. Read. Repo: proto.

**Problem.** For a registry entry with no context, ownership is `id == bin.name`
(`crates/core/src/flow/link.rs:208`), which ignores the backend. With the built-in `pnpm`
installed, `proto install npm:pnpm` re-points `~/.proto/bin/pnpm`, and `proto uninstall npm:pnpm`
then deletes `shims/pnpm` and `bin/pnpm*` although the built-in tool still owns them
(`link.rs:301`, `:379`). Conversely, uninstalling an owner leaves its registry entry forever, and
shim files are queued for creation whether or not the registry accepted the entry
(`link.rs:129`).

**Change.** Compare the full `ToolContext` in the no-context case. Consult the registry before
deleting a shim or bin file. Remove a tool's own entries on last-version uninstall inside the
locked merge. Create a shim file only when the registry update was accepted.

**Tests.** Link tests for the `pnpm` and `npm:pnpm` sequence in both orders.

### E2. Shim lowercases its own name on every OS

Low. Reproduced on macOS: a shim named `MyNpm` reports "mynpm is not a built-in plugin".
Repo: proto.

**Problem.** The shim name is lowercased and every `.exe` substring is removed
(`crates/cli/src/main_shim.rs:211`), while registry keys and `--exe` matching are case-sensitive
(`crates/cli/src/commands/run.rs:198`). Any tool with a mixed-case executable gets a shim that
never resolves on Unix.

**Change.** On Unix use the file name verbatim. On Windows strip only a trailing `.exe` and do a
case-insensitive registry lookup.

**Tests.** Shim test with a mixed-case name on Unix; keep the Windows casing test.

### E3. Non-UTF-8 arguments cannot pass through a shim

Low. Reproduced: a Latin-1 file name fails with "invalid UTF-8 was detected". Repo: proto.

**Problem.** The shim forwards `OsString`, but `proto run` parses passthrough into `Vec<String>`
(`crates/cli/src/commands/run.rs:49`) and builds the exe path with `to_string_lossy` (`:670`).

**Change.** Use `Vec<OsString>` for passthrough and pass `OsString` values to the command.

**Tests.** Unix-only run test with a non-UTF-8 argument.

### E4. `~` globals dirs resolve against the filesystem root

Low. Read. Repo: proto.

**Problem.** For `~/.tool/bin` the stripped suffix is `/.tool/bin`, and joining an absolute path
replaces the base (`crates/core/src/flow/locate.rs:525`). proto looks in `/.tool/bin` and may
create it. No built-in plugin uses `~` today.

**Change.** Strip leading separators after `~`, and accept only `~`, `~/` and `~\`.

**Tests.** Locator test.

### E5. Uninstall removes the install dir before locating its executables

Low. The ordering is read; the outcome depends on the plugin. Repo: proto.

**Problem.** `uninstall` removes the product dir and only then asks the plugin which executables to
unlink (`crates/core/src/flow/manage.rs:211`, `:228`). A plugin that discovers executables by
scanning the install dir, such as the asdf backend, returns nothing, so shims, bins and registry
entries are orphaned.

**Change.** Locate shims and bins before removing the directory, and unlink from that list.

**Tests.** Uninstall test with a test plugin that scans the install dir.

### E6. Windows shim chain has no job object; fixed backup name

Low. The first part is read; the second is untested. Repo: proto.

**Problem.** The Windows shim spawns and waits (`crates/shim/src/windows.rs:25`). Terminating the
shim PID leaves `proto.exe` and the real tool running. The re-shim backup name is the fixed
`<name>.previous.exe` (`windows.rs:77`), which may fail to rename while an old shim still runs.

**Change.** Assign the child to a job object with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. Use a unique
backup name with best-effort cleanup.

**Tests.** Windows e2e: kill the shim and assert the child exits.

### E7. Windows global fallback only matches `.exe`

Low. Read. Repo: proto.

**Problem.** `find_global_executable` searches for `path::exe_name(name)` only
(`crates/cli/src/commands/run.rs:293`), so a system `npm.cmd` is never found and the user gets a
version-detection error.

**Change.** On Windows try each `PATHEXT` extension.

**Tests.** Windows run test with a `.cmd` on `PATH`.

### E8. Windows aliases may contain `\`

Low. Untested on Windows. Repo: proto.

**Problem.** The alias grammar allows `\` and `/` (`crates/version-spec/src/syntax.pest:136`), and
`encode_component` maps `/` but not `\`. A `rust-toolchain.toml` channel such as
`nightly\..\stable` reaches the product dir path on Windows, and the failure cleanup can then
remove a real toolchain.

**Change.** Drop `\` from the alias grammar, or reject `..` segments. Have `get_product_dir`
replace `\` as well. B2's "only clean up what this install created" also covers the deletion.

**Tests.** Parser tests; inventory test for the encoded directory.

### E9. `pre_run` args dropped with dependencies; corrupt registry fails

Low. Read. Repo: proto.

**Problem.** Plugin `pre_run` args are only applied when one tool is loaded
(`crates/cli/src/workflows/exec_workflow.rs:200`), so for a tool with a dependency they are
silently discarded. A non-empty but invalid `shims/registry.json` makes every install fail at link,
and uninstall fails after the product dir is already gone
(`crates/core/src/layout/shim_registry.rs:118`).

**Change.** Track args per tool and apply the primary tool's. Treat an unparseable registry like
the empty case (warn and rebuild), or name `proto regen` in the error.

**Tests.** Exec workflow test with a dependency; registry test with invalid JSON.

## F. Resolve, detect and config

### F1. Global `[settings]` dropped for five commands

Medium. Reproduced by the audit with `proto debug config -c upwards`. Repo: proto. Decision D2.

**Problem.** `activate`, `install`, `lock`, `outdated` and `status` default to
`ConfigMode::Upwards` (`crates/cli/src/systems.rs:28`), which filters out
`~/.proto/.prototools` entirely (`crates/core/src/file_manager.rs:504`). That drops its
`[settings]`, `[plugins]`, `[tools.*]` and `[env]` as well as its pins: `telemetry = false`,
`settings.http` proxies and root cert, `url-rewrites`, `offline` and globally added plugins are not
applied during install or activation.

**Change.** Let config mode govern only version pins. Always merge non-version settings from the
global config. The smallest change is for `get_merged_config_without_global` to merge the global
file with its `versions` cleared.

**Tests.** Config tests that a global `[settings]` key is visible in `Upwards` mode while a global
pin is not.

### F2. `PROTO_ENV` flips `.prototools` and ecosystem file precedence

Medium. Read. Repo: proto.

**Problem.** With an env mode, an entry for `.prototools.<env>` is pushed per directory even when
the file does not exist (`crates/core/src/file_manager.rs:290`). `detect_version_first_available`
checks one file's pins and then runs the ecosystem scan for that file's directory
(`crates/core/src/flow/detect.rs:224`). The empty env entry is visited first, so `.nvmrc` wins over
`.prototools` in the same directory, and CI runs a different version than development.

**Change.** Check all proto config entries of a directory before running that directory's
ecosystem scan once.

**Tests.** Detector test with `PROTO_ENV` set and no env file.

### F3. Home containment is a lexical prefix test

Low. Untested. Repo: proto.

**Problem.** `working_dir.starts_with(&home_dir)` is lexical (`crates/core/src/env.rs:439`). With a
symlinked `$HOME`, or differing drive-letter case on Windows, the walk continues to the root and
`~/.prototools` is classified as a local, untrusted config. It fails closed.

**Change.** Canonicalise both paths once at environment creation before comparing.

**Tests.** Environment test with a symlinked home.

### F4. Alias name validation does not match spec parsing

Low. Read. Repo: proto.

**Problem.** `proto alias node lts-20 20.11.0` is accepted, but as a spec `lts-20` parses as a
scoped requirement and is never looked up (`crates/cli/src/commands/alias.rs:34`).
`is_scoped_req_an_alias` consults only remote aliases, not config aliases
(`crates/core/src/flow/resolve.rs:341`). Config alias keys are not validated at all.

**Change.** Accept a name only when `UnresolvedVersionSpec::parse(name)` yields `Alias(_)`. Check
config aliases in `is_scoped_req_an_alias`. Validate alias keys when a config is loaded.

**Tests.** Alias command tests for `lts-20`, `v1`, `x` and `canary`.

### F5. Activation hook edge cases

Low. Read. Repo: proto.

- An unresolvable pin or a parse error in a directory errors on every prompt and leaves the
  previous directory's env, aliases and `PATH` applied (`exec_workflow.rs:538`). On error, emit the
  deactivation output for the previous state.
- The bash and zsh hook runs under `trap '' SIGINT`, so an unbounded read (a version file symlinked
  to `/dev/zero`) cannot be interrupted. Cap version file reads at a small size. Untested.
- Activation overwrites pre-existing shell variables and unsets them on leave
  (`activate.rs:291`, `deactivate.rs:126`). Save and restore the previous value.
- With `--no-shim --no-bin`, entering a directory with no tools leaves the previous project's tool
  dirs between the markers (`activate.rs:403`). Always rewrite the marked region.

### F6. Resolve, detect and trust minor items

Low. Read. Repo: proto.

- A BOM in a version file is a hard detect error. Strip it.
- `" canary "` becomes `Alias("canary")`, because the canary check happens before trimming.
- `uninstall` unpins only when the display form equals the raw config string (`20` vs `~20`).
  Compare parsed specs.
- A tool id of `.`, `..` or `-` encodes to an empty component (`crates/core/src/layout/store.rs:104`),
  so the inventory dir becomes the tools root. Reject ids that encode to empty.
- `detect_version_and_source` in `tool_record.rs` swallows all errors. Log them.
- The `PROTO_<TOOL>_VERSION` prefix ignores the backend and collapses `-` and `_`.
- Detect `ignore` is a substring match (`crates/core/src/flow/detect.rs:122`). Match path
  components.
- Trust records are path-only, so a different repository cloned at a previously trusted path is
  trusted. Document it, and prune records for missing paths on `proto trust` as well as on `clean`.
- Relative `PROTO_TRUSTED_PATHS` entries resolve against the current cwd, so `.` trusts wherever
  you are. Ignore relative entries with a warning.
- `PROTO_OFFLINE_TIMEOUT` is parsed with `.expect` (`crates/core/src/helpers.rs:113`). Fall back to
  the default.
- The `prune_orphaned_records` doc comment mentions a parameter that does not exist
  (`crates/core/src/flow/lock.rs:765`).
- The first-install global-pin branch in `install_workflow.rs:405` is dead code. Remove it.
- The lock retry loop in `manage.rs:61` spins with no backoff. Add a short sleep.

## G. Upgrade, setup and system environment

### G1. `proto upgrade` replaces external installs; swap is not atomic

Medium. Read. Repo: proto. Decision D9.

**Problem.** The only check before replacing binaries is whether the running exe is under
`~/.proto/tools/proto` (`crates/cli/src/commands/upgrade.rs:149`), so a Homebrew keg,
`~/.cargo/bin` or `/usr/local/bin` copy is replaced in place. On a read-only location the rename
fails after `~/.proto/bin/proto` was already replaced, leaving mismatched binaries. On Unix the
swap is rename then copy (`upgrade.rs:312`), so the path is briefly missing or partial, and running
out of disk space leaves a truncated `proto`. Backups are only cleaned from the store's bin dir
(`crates/cli/src/systems.rs:108`). There is no smoke test of the new binary, and
`proto upgrade <version>` fails if the latest-version lookup fails although the target is explicit.

**Change.** Refuse to replace a binary whose canonical path is outside the store or not writable,
and print how that install is upgraded. Write to a temp file in the same directory and rename, as
the Windows branch already does. Run `<new> --version` before the swap. Clean backups where they
were created. Skip the latest lookup when a target version is given.

**Tests.** Upgrade tests for an exe outside the store and for the atomic swap helper.

### G2. Upgrade integrity is a same-origin checksum; mutable action refs

Medium, design gap. Read. Repo: proto and plugins.

**Problem.** The proto plugin's checksum URL is in the same GitHub release as the archive, with no
public key (`tools/proto/src/proto.rs:144` in the plugins repo). `dist-workspace.toml` has no
attestations, and `release.yml` grants workflow-wide `contents: write` and references third-party
actions by tag (`swatinem/rust-cache@v2`). `jlumbroso/free-disk-space@main` is a branch reference in
CI.

**Change.** Enable dist GitHub attestations (or minisign) and verify in the proto plugin. Pin
third-party actions by SHA. Scope `contents: write` to the job that publishes. `release.yml` is
generated by dist, so set this through its config where possible.

**Tests.** Plugin test for signature verification; a workflow lint for unpinned actions.

### G3. `proto setup` reports success when nothing changed

Low. Reproduced on Unix by the audit. Repo: proto.

**Problem.** "Already set up" is any line containing `PROTO_HOME`, including a comment
(`crates/cli/src/shell.rs:85`), and the result of `update_profile_if_not_setup` is discarded
(`crates/cli/src/commands/setup.rs:269`). With a profile that only exports `PROTO_HOME`, setup
prints that it updated the profile and adds no `PATH` lines. On Unix the "PATH was modified" flag
is the constant `true` (`setup.rs:133`), so `--no-modify-profile` never prints the export lines.

**Change.** Detect the actual `PATH` line (shims and bin), ignoring comments. Use the returned
bool in the message. Make the Unix flag reflect whether a profile was written.

**Tests.** Setup tests for a profile with only `PROTO_HOME`, with a commented line, and for
`--no-modify-profile`.

### G4. Windows `PATH` edit is never broadcast; substring duplicate check

Low. Read. Repo: proto.

**Problem.** `set_path_var` writes `HKCU\Environment\PATH` but nothing sends `WM_SETTINGCHANGE`, so
terminals started from Explorer keep the old value until sign-out. `path_contains` is a
case-sensitive substring match, so `...\bin` matches `...\bin2` and a differently cased entry is
duplicated (`crates/cli/src/commands/setup/windows.rs:77`). The value is always rewritten as
`REG_EXPAND_SZ`. Appending UTF-8 to a UTF-16 PowerShell 5.1 profile may corrupt it (untested).

**Change.** Broadcast the setting change with `SendMessageTimeoutW`. Compare `;`-split entries
case-insensitively with trailing separators trimmed. Preserve the existing value type. Detect a
UTF-16 profile and write in the same encoding.

**Tests.** Unit tests for the entry comparison; Windows e2e for the rest.

### G5. Linux package-manager detection uses a fixed `ID` list

Low. Read. Repo: proto (`system_env`).

**Problem.** Detection matches `ID=` against a fixed list (`crates/system-env/src/pm.rs:46`).
`pop-os` and `elementary OS` never match real values (`pop`, `elementary`), and Rocky, AlmaLinux,
Amazon Linux, Oracle and others return an error. `System::default()` turns that into no manager,
and `install_system_dependencies` returns `Ok(())` silently
(`crates/core/src/flow/build.rs:424`), so `--build` fails later in the compiler with no hint.
Single-quoted values are not handled, although `details.rs` has a correct parser with `id_like`.

**Change.** Reuse `SystemDistro::detect()`: match `id`, then each `id_like`, then fall back to
probing `PATH`. Warn when no manager is found during a build.

**Tests.** Detection tests with `os-release` fixtures for the listed distributions.

### G6. Installed-package parser misses common names; elevation default

Low. The regex was checked with a port; the rest is read. Repo: proto (`system_env`).

**Problem.** The package pattern is `[a-zA-Z0-9-_]+` and the architecture list has four entries
(`crates/system-env/src/pm_vendor.rs:19`), so `g++`, `libglib2.0-dev`, `gcc-c++.x86_64` and
`autoconf.noarch` never parse, and epoch versions truncate. Every `--build` re-prompts and, in CI,
reinstalls. The default choice is "Yes, as current user" unless in CI
(`crates/core/src/flow/build.rs:542`), with no euid check, so a non-root `--yes` run fails. Package
names are passed as separate arguments with no shell, but unvalidated, so a name beginning with `-`
becomes an option under sudo.

**Change.** Widen the name class to `[A-Za-z0-9+._-]`, accept any architecture token and parse the
epoch. Default to elevated when the euid is not 0 and the manager is not brew. Set
`DEBIAN_FRONTEND=noninteractive` for apt. Reject names starting with `-` and insert `--`.

**Tests.** Parser tests with real `apt list`, `dnf list` and `pkg info` output lines.

### G7. Version check can fail or panic an unrelated command

Low. The write failure was reproduced by the audit; the panic is read. Repo: proto.

**Problem.** A failed write of `.last-version-check` propagates with `?`
(`crates/cli/src/systems.rs:148`), so a read-only store makes commands exit 1 after printing their
output. The fetched tag is parsed with `.unwrap()` (`crates/cli/src/helpers.rs:74`).

**Change.** Ignore cache write errors. Return an error instead of unwrapping, and treat it as "no
new version".

**Tests.** Unit test with a non-version tag; CLI test with a read-only temp dir.

## H. MCP, telemetry and output

### H1. MCP stdio stream corrupted by streamed plugin commands

Medium. Read. Repo: proto.

**Problem.** `exec_command` streams whenever the plugin asks (`crates/warpgate/src/host.rs:191`,
`:288`), and streaming inherits the parent's stdout. Under `StdoutOwner::McpStdio` the reporter is
routed to stderr, but host-function children are not. `install_tool {tool: "rust"}` runs
`rustup` through `exec_streamed`, so its output lands in the JSON-RPC channel. Core commands also
inherit stdin, so git and builder children can consume client messages.

**Change.** When stdout is not owned by the reporter or the tool process, force capture in the host
function, or redirect the child's stdout to stderr. Use null stdin for core commands under MCP.

**Tests.** MCP test that installs a test plugin with a streamed command and asserts stdout stays
valid JSON-RPC.

### H2. Telemetry: unreliable opt-out, no timeout, full locator sent

Medium. The opt-out was reproduced by the audit; the rest is read. Repo: proto. Decision D13.

**Problem.**

- `track_usage` reads the mode-dependent config (`crates/cli/src/telemetry.rs:77`), so a global
  `telemetry = false` is ignored by `proto install` (see F1).
- `telemetry` is in the untrusted allowlist and the closest file wins, so a project's `true`
  overrides a user-level `false`.
- The request uses a bare `reqwest::Client::new()` with no timeout and ignores `settings.http`
  (`telemetry.rs:83`). It is awaited inline at the end of every install, so a firewall that drops
  the host stalls each install.
- `X-Proto-ToolPlugin` is the full locator string: a `file://` path, a private URL including query
  or userinfo, or a `data://` payload. There is no `DO_NOT_TRACK` support.

**Change.** Read the setting from the global-inclusive config, and let non-user configs only
disable it. Use the shared HTTP client with a short timeout, in a detached task. Send only the
locator kind, as the OTel metrics already do. Honour `DO_NOT_TRACK`.

**Tests.** Telemetry tests for each opt-out source and for the header contents.

### H3. MCP and debug commands return secrets

Medium. Reproduced by the audit for `proto://env`. Repo: proto.

**Problem.** `proto://env` returns resolved env values, including `.env` contents and
`${VAR}`-interpolated process variables (`crates/cli/src/mcp/server.rs:93`). `get_config` and
`proto://config` serialise `settings.http.proxies`, which can embed credentials. `proto debug env`
prints every `PROTO_*` variable unredacted (`crates/cli/src/commands/debug/env.rs:58`), in output
that users paste into issues.

**Change.** For MCP, return keys only and skip interpolation. Redact proxy userinfo. In debug
commands, mask values of keys matching `TOKEN|SECRET|PASSWORD|KEY` and resolved `[env]` values
unless `--reveal` is passed.

**Tests.** MCP and debug tests with a secret-looking variable.

### H4. MCP server serves one config snapshot for its lifetime

Low. Reproduced by the audit. Repo: proto.

**Problem.** The file manager is a `OnceCell` on the session environment
(`crates/core/src/env.rs:39`), so `get_config`, `proto://config`, `proto://tools`, the requirements
used by `install_tool` and the trust state never see later changes, including a pin the server
itself wrote.

**Change.** Build a fresh `ProtoEnvironment` (or reset the file manager) per request.

**Tests.** MCP test that edits `.prototools` between two `get_config` calls.

### H5. MCP protocol hygiene

Low. Reproduced by the audit. Repo: proto.

- Invalid `tool`, `spec` or `filter` return JSON-RPC `-32700` (parse error) instead of `-32602`
  (invalid params). Fix `map_parse_error`.
- No tool carries annotations. Add `readOnlyHint` to `get_config` and `list_tool_versions`, and
  `destructiveHint` and `openWorldHint` to `install_tool` and `uninstall_tool`.

## Checked and found sound

These were reviewed and need no change:

- Tar and zip path traversal, including Windows drive, UNC and backslash names, and writes through
  symlinks planted by earlier entries.
- SHA comparison (case-insensitive, CRLF handled, fails closed on empty or garbage files); a 404 on
  the checksum URL errors; signatures are verified over the file bytes; no stale temp file is
  reused.
- The same-version install lock, `is_installed_while_locked`, and the `starbase_utils` 0.14.13 lock
  protocol. A crash mid-unpack is not treated as installed.
- `version_spec` parsing: no panics on any probed input, consistent `Eq`/`Ord`/`Hash`, and
  round-tripping apart from the padded-canary case in F6.
- Lock record matching fails closed across os, arch, libc, variant and backend; other-platform and
  inactive-env records are preserved on write; a malformed lockfile is a hard error.
- A single config loading path applies trust for the CLI, shims, `run`, `exec`, `activate`,
  `status`, `diagnose`, `debug config` and MCP. The allowlist is default-deny. Trust matching is
  component-based, and a symlinked config does not inherit trust.
- `proto run` never goes through a shell. The Unix exec chain preserves PID, signals and exit
  codes. Windows `.cmd` argument escaping is handled by std.
- The shim registry save is a locked, atomic merge. The fallback guard and the shims-dir skip logic
  are sound.
- Plain `http://` plugin locators are rejected. Cache file names cannot traverse. The GitHub token
  is only attached to GitHub hosts. OCI layer digests are verified against the manifest.
- OTel is opt-in and its endpoint cannot be set by config. Package-manager commands run without a
  shell. `migrate` has no migrations.

## Not covered

- Any real Windows or Linux execution: registry behaviour, PowerShell profile encoding,
  self-replace of a running exe, long paths, reserved device names, package-manager prompts.
- A networked MCP `install_tool` run, and MCP cancellation, timeout and concurrency behaviour.
- Elvish, xonsh, murex and ion activation output beyond a glance; Git Bash path conversion.
- The `proto.sh` and `proto.ps1` installers, which live in another repo.
- Decompression bombs and disk exhaustion; there are no limits.
- Plugin-side native install and uninstall, and the `UnpackArchive` hook.
- macOS code signing or quarantine on copied shims.
- Compatibility between the host `version_spec` and the versions plugins were built with.

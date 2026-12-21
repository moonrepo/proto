# proto syscall audit: reduction plan

Plan for the findings of the syscall audit run on 2026-12-19 against `deps-1219` at `9555eff2d`,
plus the uncommitted `Cargo.toml` and `Cargo.lock` changes (`starbase_utils` 0.14.16,
`starbase_process` 0.4.5, `extism` 1.42.0, `wasmtime` 50.0.5, `reqwest` 0.13.5, `oci-client`
0.20.0).

Each item has an evidence label:

- _Measured_: counted in a trace of a release build on macOS.
- _Modelled_: the same dependency function was run on macOS over a Linux-style file layout.
- _Read_: follows from the code, but was not counted. Every Linux-only item is _Read_ or _Modelled_,
  as nothing was run on Linux.

## Baseline

File, socket and process calls made by proto itself on macOS, excluding memory calls (`mmap`,
`mprotect`, `munmap`, `madvise`) and the calls of the tool it executes. Warm caches, 10 cores, a
project nested 2 directories below its `.prototools`.

| Command                                            | Plugins loaded |  Calls |
| -------------------------------------------------- | -------------: | -----: |
| `proto bin node`                                   |              1 |    201 |
| `proto run node`                                   |              1 |    206 |
| `proto run node` in the trust scenario (see B2)    |              1 |    343 |
| `proto run npm`                                    |              2 |    361 |
| `proto install node` (already installed)           |              1 |    377 |
| `proto activate zsh --export`                      |              4 |    589 |
| `proto exec --tools-from-config`                   |              4 |    641 |
| `proto status`                                     |             23 |  2,302 |

Where the calls of `proto run node` go, including memory calls:

| Source                                                    | Calls |
| --------------------------------------------------------- | ----: |
| Creating the Extism plugin, mostly Wasmtime cache setup   |    58 |
| Finding and reading `.prototools`                         |    42 |
| Threads                                                   |    35 |
| macOS process startup                                     |   ~23 |
| Wasmtime cache hits, which rewrite 2 `.stats` files       |    18 |
| WASI file access by the plugin                            |    14 |
| Reading the tool manifest                                 |    11 |
| Everything else                                           |   ~70 |

Every `proto run` writes 3 files: 2 Wasmtime `.stats` files and 1 `.last-used` file.

## Phase 1: work that is never needed

Small changes, and most of the total win. On Linux, A1 to A3 cost far more than everything in the
baseline table.

| Item | Status                                                                          |
| ---- | ------------------------------------------------------------------------------- |
| A1   | Not started                                                                     |
| A2   | Done. A cached plugin creates no OCI client, checked on macOS                   |
| A3   | Done. Only unit tested, as nothing was run on Linux                             |
| A4   | Done. `status` went from 8 sockets to 0 when no check is due, measured on macOS |

### A1. Every command loads the system certificates on Linux

High. Modelled. Every command that loads a plugin, so every shim too.

**Problem.** `Tool::load_from_manifest` builds the HTTP client for `HostData`
(`crates/core/src/tool.rs:117`), even when nothing is requested. On Linux, reqwest's rustls backend
creates its verifier while building, which reads the CA bundle, then stats and reads every file in
the certificate directory. With 151 certificates laid out like Debian's `/etc/ssl/certs`, that was
**962 calls**, and 10 ms with tracing attached. The rest of `proto run node` is 206 calls. macOS
doesn't do this, which is why it's easy to miss. The verifier also fails to build when it finds no
certificates, so in a container without `ca-certificates`, commands that never use the network
should fail too (_Read_).

**Change.** Give `HostData` a lazy handle that builds the client on first use. There are only 5
uses: `crates/warpgate/src/host.rs:405`, `:406`, `:410`, `:507` and `crates/core/src/host.rs:267`.
`expand_env_vars` (`:410`) doesn't need a client at all.

**Risk.** `HostData` is public, so this breaks the `warpgate` API for moon. An invalid proxy or root
certificate would be reported on the first request, instead of on every command.

**Tests.** Load a plugin with an unparsable `http.root-cert`, and assert that it only fails once a
request is made.

### A2. Cached plugins still build 4 OCI HTTP clients

High. Read. Same commands as A1, for registry plugins, which includes every built-in.

**Problem.** `check_cache_or_save` calls `get_loader()` before it looks in the cache, only to ask
`is_latest` (`crates/warpgate/src/loader.rs:375`). For registry plugins that creates an anonymous
and an authenticated client (`crates/warpgate/src/clients/oci.rs:76`), and each creates 2 reqwest
clients. These use reqwest's default TLS backend, which is OpenSSL as `native-tls-vendored` is
enabled, so each of the 4 parses the CA bundle on Linux.

**Change.** Answer `is_latest` from the locator, without a loader, and only call `get_loader()` on a
cache miss. It's already a closure, so the call only has to move.

**Tests.** Load a cached registry plugin, and assert that `oci_client` was never initialized.

### A3. Every command spawns `ldd --version` on Linux

High. Read. Every command that loads a plugin.

**Problem.** `SystemLibc::is_musl` (`crates/system-env/src/env.rs:259`) scans `PATH` for `ldd` and
runs it. On glibc systems `ldd` is a shell script, so this starts a shell. It's reached from
`inject_proto_manifest_config` (`crates/core/src/loader.rs:33`), once per process.

**Change.** Check for the musl loader (`/lib/ld-musl-<arch>.so.1`) and the glibc loader first, and
only run `ldd` when neither or both exist, or the architecture isn't known (like PowerPC, MIPS and
SPARC).

**Risk.** A glibc system with the `musl` package installed has both loaders, which is why "both"
must keep the current behavior. NixOS has neither.

**Tests.** Unit tests for glibc only, musl only, both and neither. Still to do: run in Alpine,
Debian and Nix containers.

### A4. The version check probes the network before reading its cache

Medium. Measured: 8 threads, 8 sockets and 8 connects per command.

**Problem.** `check_for_new_version` calls `is_offline()` (`crates/cli/src/systems.rs:157`) before
it reads `.last-version-check`, which limits the check to every 12 hours (`:163`). So `status`,
`install`, `outdated` and others open 8 connections each time, only to find that no check is due.
The time saved was within noise on a fast network. Slow or filtered networks should gain more.

**Change.** Read the cache file first, and only then check `is_offline()`. Keep writing the
timestamp after the offline check, so that being offline doesn't postpone the next check.

## Phase 2: repeated file checks

All _Measured_. Each is small, but they add up per tool and per prompt.

Done, with these differences from the items below:

- **B1**: `remove_disabled_lockfiles` counted missing files as removed, so it checks for them itself.
  A config or manifest that can't be accessed is still treated as missing, like `exists()` did.
- **B2**: directories are resolved once per load instead of once per `ProtoEnvironment`, as its
  fields are public, and can be changed after it was created.
- **B3**: the time is kept for an hour, not a day. With a day, `proto clean --days 1` could remove a
  tool that was used 2 hours ago.
- **B4**: executables are still checked twice per command, with 1 call each time instead of 2.
  Keeping the result would skip the check after a reinstall in a long-lived process.
- **B5**: leftovers are still removed by every command, except for `activate`, `bin`, `exec` and
  `run`.

Measured on macOS, from after phase 1 to after phase 2. Wasmtime's cache files are excluded, as it
scans its cache from time to time, which varies by up to 100 calls.

| Command                             | Before | After | Saved |
| ----------------------------------- | -----: | ----: | ----: |
| `proto bin node`                    |    164 |   146 |    18 |
| `proto run node`                    |    169 |   141 |    28 |
| `proto run node`, trust scenario    |    296 |   193 |   103 |
| `proto run npm`                     |    288 |   243 |    45 |
| `proto install node`                |    274 |   252 |    22 |
| `proto activate zsh --export`       |    450 |   386 |    64 |
| `proto exec --tools-from-config`    |    459 |   382 |    77 |
| `proto status`                      |  1,485 | 1,394 |    91 |

### B1. Config discovery stats each path up to 3 times

42 calls to about 29, for 5 directories and the global config. `PROTO_ENV` adds a second set of
paths.

- `ProtoConfig::parse` checks `exists()` (`crates/core/src/config.rs:410`), the locked read stats it
  again, then the file manager checks `exists()` again (`crates/core/src/file_manager.rs:367`). Open
  the file once, treat "not found" as missing, and return whether it existed.
- The loader stats `.protolock` in every directory (`file_manager.rs:404`) for `disabled_locks`,
  which only `remove_disabled_lockfiles` uses. That already handles missing files, so drop the
  check.

Keep `is_shared_dir` and the shared lock. The first is a security check, and the second fixed the
empty `.prototools` race.

### B2. Trust checks resolve the same directories repeatedly

The scenario is 2 configs that set `[env]`, outside of home, with `PROTO_ENV` set. Trust caused 7
canonicalize calls, which are 53 file calls at the test path's depth, and 20 record checks. The rest
of the increase over a plain `run` is the second set of config paths and a longer walk up to `/`.

- `is_config_owned_by_user` canonicalizes home and the store for every config
  (`crates/core/src/env.rs:268`). Resolve each once per `ProtoEnvironment`.
- `get_trust_source` checks for a record in every parent directory, up to `/`
  (`crates/core/src/config_trust.rs:394`). List the trust directory once and look up names in
  memory, which costs 1 call when nothing has been trusted.

### B3. `.last-used` is written on every run and every prompt

6 calls per tool, including a write, down to 1 on most runs.

`track_used_at` (`crates/core/src/layout/product.rs:30`) rewrites the file each time. Skip it when
the file is under a day old, like `mark_cache_file_used` does for plugins
(`crates/warpgate/src/loader.rs:645`). Auto-clean uses 30 days, so a day of error is harmless there,
but `proto clean --days 1` would become less exact.

### B4. Executables are checked for permissions on every run

8 of the 361 calls in `proto run npm`, down to 2.

`locate_primary_exe` stats every executable twice (`crates/core/src/flow/locate.rs:131`), and runs
twice per command (`locate.rs:329` and `crates/cli/src/commands/run.rs:228`). Reuse the first
result, and replace `exists()` plus `is_executable()` with 1 metadata call.

### B5. Smaller repeats

| Where                                                         | Change                                                     | Saves          |
| ------------------------------------------------------------- | ---------------------------------------------------------- | -------------- |
| `crates/core/src/tool.rs:142`                                 | Create the virtual path directories once per process       | 3 per plugin after the first |
| `crates/cli/src/systems.rs:43` and `:133`                     | Only clean up old shims and backups in `install`, `regen`, `setup` and `upgrade` | 4 per command |
| `crates/core/src/flow/locate.rs:427` to `:460`                | Open the globals directory directly, use `file_type()`, and only create it when missing | 2 or more per tool |
| `run.rs:512` and `exec_workflow.rs:598`                       | Check `is_installed` once, and pass the result on          | 2 per run      |
| `crates/cli/src/workflows/exec_workflow.rs:75`                | Skip `exists()` for a path that was already added          | 1 per tool     |
| `crates/core/src/tool_manifest.rs:144`                        | Drop `exists()`, and treat "not found" as an empty manifest | 1 per tool    |

## Phase 3: larger changes

### C1. Skip activation when nothing changed

High for daily use. Measured: 589 calls and 36 to 50 ms with 4 tools. Decision D1.

**Problem.** The shell hook runs on every prompt, and redoes all the work each time: 4 plugins, 4
manifests, 4 `.last-used` writes.

**Change.** Export a fingerprint of what the last activation depended on, and print nothing when it
still matches. Estimated at under 50 calls for an unchanged prompt. It must cover:

- The working directory, config mode, `PROTO_*` variables and `PATH`.
- Path, modified time and size of every config, lockfile and version file that was checked,
  including those that didn't exist.
- The trust store, tool manifests and proto's version.

**Risk.** A missing input leaves a stale environment, which is worse than a slow prompt. Ship it
behind a setting first.

### C2. Share one Wasmtime cache between plugins

Medium. Measured: about 62 calls per plugin, excluding memory calls. Repo: extism. Decision D2.

**Problem.** Extism calls `Cache::from_file(None)` for every plugin. Each call looks for a config
file, creates and canonicalizes the cache directory twice, and starts a worker thread.
`PluginBuilder` only accepts a config path and always overrides the cache of a custom
`wasmtime::Config`, so proto can't fix this alone.

**Change.** Propose a `PluginBuilder` option that accepts a `wasmtime::Cache`, which is cheap to
clone, then create 1 per process in `warpgate`. Estimated to save about 27 calls (17 in a normal
home directory) and 1 thread for every plugin after the first. `run` with a single tool gains
nothing.

### C3. Don't create plugins only to ask which files they detect

Medium. Measured: 19 of the 23 plugins that `status` loads have no version in use. Decision D3.

**Problem.** `status`, `outdated`, `install` and `lock` load every built-in, as any could detect a
version file. Creating plugins is about 1,400 of the 2,302 calls in `status`.

**Change.** Cache the output of `detect_version_files` by plugin file hash, and only create plugins
whose files exist. Estimated to remove about 1,200 calls. Then list each directory once per process,
instead of checking each file for each tool (185 checks, `crates/core/src/flow/detect.rs:140`).

**Risk.** The plugin receives a context, so its output could vary. This needs a rule that it
doesn't.

## Considered and rejected

- **Fewer Tokio workers.** Each costs 2 calls on macOS, and more on Linux. `activate` took about as
  long with 4, 8, 10 and 64 workers, but with 2 it never reached the fastest times. A cap of 8 is
  safe on large machines, but isn't a priority.
- **Disabling the Wasmtime cache.** Every command would compile its plugins again.
- **Dropping config or manifest locks.** They fixed real races.
- **Not reading version files before the plugin does.** Older plugins still use the deprecated
  `content` field.

## Decisions needed

- **D1**: is a stale activation risk acceptable behind a setting, or should C1 be dropped?
- **D2**: propose the cache option to Extism, or leave C2?
- **D3**: can `detect_version_files` be defined as constant for a plugin version?

## Verifying

Count on Linux before and after phase 1, as that's where most of the win is and it was not measured.
`bin` loads a plugin like `run` does, but doesn't execute the tool, so only proto is counted:

```bash
strace -f -c -o proto-syscalls.txt proto bin node
```

Once phase 1 lands, add a CI test on Ubuntu that runs this and fails above a budget. It should also
assert that `bin` never spawns `ldd` and never opens a file in `/etc/ssl`.

The macOS numbers count libc calls through an interposed library, so they're approximate, and calls
made by dyld are missing. They're also inflated by the test store's deep path:
canonicalizing costs 1 call per path component, so a normal home directory saves about 10 calls per
plugin.

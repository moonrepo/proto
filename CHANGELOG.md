# Changelog

## Plugin changelogs

- [Bun](https://github.com/titon/plugins/blob/master/tools/bun/CHANGELOG.md)
- [Deno](https://github.com/titon/plugins/blob/master/tools/deno/CHANGELOG.md)
- [.NET](https://github.com/titon/plugins/blob/master/tools/dotnet/CHANGELOG.md)
- [Go](https://github.com/titon/plugins/blob/master/tools/go/CHANGELOG.md)
- [moon](https://github.com/titon/plugins/blob/master/tools/moon/CHANGELOG.md)
- [Java](https://github.com/titon/plugins/blob/master/tools/java/CHANGELOG.md)
- [Kotlin](https://github.com/titon/plugins/blob/master/tools/kotlin/CHANGELOG.md)
- [Node](https://github.com/titon/plugins/blob/master/tools/node/CHANGELOG.md)
- [npm, pnpm, yarn](https://github.com/titon/plugins/blob/master/tools/node-depman/CHANGELOG.md)
- [Nub](https://github.com/titon/plugins/blob/master/tools/node-depman/CHANGELOG.md)
- [Poetry](https://github.com/titon/plugins/blob/master/tools/python-poetry/CHANGELOG.md)
- [Python](https://github.com/titon/plugins/blob/master/tools/python/CHANGELOG.md)
- [uv](https://github.com/titon/plugins/blob/master/tools/python-uv/CHANGELOG.md)
- [Ruby](https://github.com/titon/plugins/blob/master/tools/ruby/CHANGELOG.md)
- [Rust](https://github.com/titon/plugins/blob/master/tools/rust/CHANGELOG.md)
- [Swift](https://github.com/titon/plugins/blob/master/tools/swift/CHANGELOG.md)
- [Schema (TOML, JSON, YAML)](https://github.com/titon/plugins/blob/master/tools/internal-schema/CHANGELOG.md)
- [Zig](https://github.com/titon/plugins/blob/master/tools/zig/CHANGELOG.md)
- [ZLS](https://github.com/titon/plugins/blob/master/tools/zig-ls/CHANGELOG.md)

## Unreleased

#### 🐞 Fixes

- Fixed environment variables that extend themselves, like `NODE_OPTIONS = "--foo ${NODE_OPTIONS}"`, growing each time that `proto activate` runs, which is on every prompt. They're now resolved from the value that the variable had before activation. If you change the variable in the shell afterwards, the new value is extended instead.
- Fixed `proto activate` using the `proto` version pinned in the global config (`~/.proto/.prototools`) when the working directory is `~/.proto`, or inside it. It's now ignored there too, like in any other directory.

## 0.66.0

#### 💥 Breaking

- **Checksums**
  - A file name in a checksum file must now match the name of the download exactly, or be a path whose last part does (like `./dist/tool.tar.gz`). Previously, it only had to end with it, so the hash listed for `foo-tool.tar.gz` was also accepted for `tool.tar.gz`. If the file is listed with another name, a plugin can set `file_name` with the new `verify` field (see below). PowerShell's `Get-FileHash` output is also matched by name, unless it's for a single file and nothing else in the checksum file has a name.
  - GPG signatures are now rejected when they use a weak digest (MD5, SHA-1, or RIPEMD-160), or when the key has been revoked, or isn't for signing. A subkey must also have signed its primary key (a back-signature). Expired keys are still accepted by default. This also applies to signatures from `checksum_url`. When possible, the error names the `gpg` verifier option that allows the signature. Of the built-in tools, only Swift on Linux uses GPG.
  - Minisign signatures are now rejected when their trusted comment has a `file:` field that isn't the name of the download, as the signature is for another file. A plugin can set `file_name` or `ignore_file_name` with the new `verify` field.
- **Config**
  - The `upwards` config mode now inherits everything from the global config (`~/.proto/.prototools`), except for the versions pinned in it. Previously, only its `[settings.trust]` applied. This is the default mode of `proto activate`, `install`, `lock`, `outdated`, and `status`, which now use the same settings as `proto run`.
    - `proto activate` now exports the global `[env]`, and sets the global `[shell.aliases]`. A variable that extends itself, like `NODE_OPTIONS = "--foo ${NODE_OPTIONS}"`, grows each time that activation runs, as is already the case for project configs.
    - The global `auto-clean`, `pin-latest`, and `telemetry` settings, and version aliases (`[tools.*.aliases]`), now apply to `proto install`. With `auto-clean`, versions that haven't been used in 30 days are removed without prompting, also after `proto outdated` and `proto status`.
    - The global `builtin-tools` and `builtin-backends` settings now apply to all of these commands, so they fail in a project that pins a tool that isn't allowed, including activation. To fix this, allow the tool in the global config.
    - A global plugin that fails to load now also fails `proto install`, `lock`, `outdated`, and `status`. To fix this, remove the plugin from the global config.
- **Lockfile**
  - Downloads that are verified with a GPG or Minisign signature are now locked with a SHA-256 checksum of the download. Previously, the public key was locked, which didn't detect a download that had changed.
    - Existing `gpg:` and `minisign:` checksums are read as if there's no checksum, and are removed the next time that the lockfile is written. Run `proto lock` to record new ones for every locked platform. An install that downloads the tool also records one, but only for the current platform.
    - Until then, installs that download the tool with `--immutable-lockfile` fail.
    - proto v0.65 reports a checksum mismatch for these tools once they've been locked by this version, so upgrade every machine that shares the lockfile.
  - Native installs whose plugin returns an md5 or sha1 checksum are now locked with it. proto v0.65 fails to load a lockfile that contains one.
  - A checksum with an empty hash, like `sha256:`, is now an error, in a lockfile and when returned by a plugin. Two of them were considered equal, so a native install could match its record without a hash.
- **WASM API**
  - Removed `Checksum.key`, `Checksum::gpg`, `Checksum::gpg_verified`, `Checksum::minisign`, and the `Gpg` and `Minisign` variants of `ChecksumAlgorithm`. An install now fails when its plugin returns a `gpg:` or `minisign:` checksum. For downloads, use a `gpg` or `minisign` verifier instead.
  - Updated `Checksum.hash` to be a `String`, instead of an `Option<String>`.
  - The `verify_checksum` plugin function is only called for the deprecated `checksum*` fields, and not when `verify` is set. For a signature file, `download_checksum` is now a SHA-256 of the download, instead of the public key.

#### 🚀 Updates

- **Checksums**
  - Added support for md5 and sha1 checksums, for tools that don't publish anything stronger. The download is still locked with a SHA-256 checksum.
  - Added support for checksum files in the BSD format, like `SHA256 (tool.tar.gz) = <hash>`.
  - Added support for `.minisig2` signature files, which are created by Minisign 2.
  - Improved how the algorithm of a checksum file is detected. When its name doesn't include the algorithm, it's based on the length of the hashes, including in a file with only a hash. If the download is listed with multiple algorithms, only the strongest is compared.
  - Improved the errors for a failed verification. A mismatch now includes the received and expected hash, and a download that isn't listed in its checksum file has its own error.
- **CLI**
  - Updated `proto outdated --update` to update config files without asking when stdin is piped, or with `TERM=dumb`, as the prompt can't be answered there. The flag is the confirmation. Previously, it waited forever or aborted.
  - Updated `proto run` to fail when stdin is piped and the command is a tool's own upgrade, like `bun upgrade`, and to suggest the `proto install` command to use. Previously, it asked, and waited forever.
- **Installer**
  - Updated `proto install` to accept a version pinned in the global config as meeting a tool's requirement, as `proto install <tool>` already did. The required tool itself isn't installed.
- **Setup**
  - Updated `proto setup` to use the profile that new terminals read when it doesn't prompt. A profile that already adds proto to `PATH` is still kept.
    - Zsh now uses `.zshrc`, even when it doesn't exist but `.zprofile` or `.zshenv` does, or when one of those only sets `PROTO_HOME`. Shells that don't read it, like `zsh -c` in a script, won't find proto. To use another profile, set `PROTO_SHELL_PROFILE`, for example, to `~/.zshenv`.
    - When `~/.zshenv` sets `ZDOTDIR`, but the variable isn't in the environment, like when it isn't exported, Zsh uses `~/.zshenv`, as proto can't tell which `.zshrc` is read.
    - Bash now uses `.bashrc` when it exists, also when there's a `.bash_profile`. On macOS, where terminals open login shells, it uses `.bash_profile`, or `.profile` if that doesn't exist, instead of `.bashrc`.
  - Updated `proto setup` to not prompt with JSON output, with `TERM=dumb`, or when stdin or stdout isn't a terminal. Previously, it used the first option of each prompt, or waited for an answer.
  - Updated `proto setup` to prompt when proto is already on `PATH`, so that you can run it again to choose another shell profile. Previously, it did nothing. It still does nothing when it doesn't prompt, which is also with `--yes` and in CI.
  - Updated `proto setup` to name the previous shell profile when you choose another one. It isn't changed, as another shell may still use it, so remove proto's lines from it if you no longer need them.
- **WASM API**
  - Added a `DownloadPrebuiltOutput.verify` field, a list of verifiers for the download, all of which must pass. Every verifier and its URLs are checked before anything is downloaded.
    - `checksum` compares a `hash`, or a checksum file from a `url`. Supports `algorithm`, `file_name` (the name to look up in the checksum file), and `name` (the name to save the checksum file as).
    - `gpg` verifies a signature from a `url`, or an inline `signature`, with a list of `public_keys`. Supports `fingerprints` (accepted signers), `expiry` (`ignore` by default, `when-signed`, or `now`), `allow_revoked`, `allow_weak_digests`, `format`, and `name`.
    - `minisign` verifies a signature from a `url`, or an inline `signature`, with a list of `public_keys`. Supports `file_name` (the name expected in the trusted comment), `ignore_file_name`, `allow_legacy` (for signatures that aren't pre-hashed), and `name`.
    - A `checksum` verifier with a `url` has a `verify` field of its own, for when the checksum file is signed instead of the download, like Node.js' `SHASUMS256.txt.sig`. When the checksum file contains its own signature, use a `gpg` verifier with the `cleartext` format, and only the signed text is read.
    - In Rust, use the constructors of `Verifier`, for example, `Verifier::checksum_url(url)`, or `Verifier::Checksum(ChecksumVerifier::from_url(url).signed_by(Verifier::gpg(signature_url, public_key)))` for a signed checksum file.
    - Older versions of proto ignore this field, and install the download **without verifying it**. A plugin that only returns `verify` must set `minimum_proto_version` to this release.
  - Added `Md5` and `Sha1` variants to `ChecksumAlgorithm`, and `Checksum::md5` and `Checksum::sha1`.
  - Deprecated `DownloadPrebuiltOutput.checksum`, `checksum_name`, `checksum_public_key`, and `checksum_url` in favor of `verify`. They still work, but are ignored when `verify` is set.

#### 🐞 Fixes

- Fixed proto sometimes crashing without an error on its first HTTPS request, mostly in Windows VMs (exit code `0xC0000409`). The TLS library aborted when the CPU's clock was unreliable, and now uses the operating system's random number generator instead. [#1206](https://github.com/titon/proto/issues/1206)
- **Checksums**
  - Fixed a GPG key being rejected when it's also signed by other people's keys, which is common for keys from a keyserver.
  - Fixed one GPG key with an invalid self-signature failing the verification when a plugin provides multiple keys. It's now skipped, and the other keys are still tried. A damaged key or subkey is an error, and so is an armored block that doesn't start with a key, like a separate revocation certificate. A key with an unsupported version is skipped, unless there are no other keys.
  - Fixed a checksum file whose algorithm can't be detected failing the install before the plugin's `verify_checksum` function was called.
  - Fixed Minisign verification reading the entire download into memory. This is now only required for legacy signatures, which must be allowed with `allow_legacy`.
  - Fixed hashing and verifying a download blocking a thread that's shared with other installs. It now runs on a background thread.
- **Config**
  - Fixed the `.env` file of a config (`file` in `[env]`) overriding the one of a closer config when the path of the closer config is shorter. For example, the global config's `.env` file won over the project's in `~/app`, as `~/.proto` is longer. The files are now ordered by the precedence of their configs.
- **Installer**
  - Fixed `proto install <tool>` in the `local` or `global` config mode using the `[settings.offline]` of configs outside of that mode, so it could fail with "Internet connection required".
- **Lockfile**
  - Fixed a download being reported as a checksum mismatch when it's locked with another algorithm than the plugin uses, like after a plugin switches from sha256 to sha512. The download is now also hashed with the locked algorithm, and when it matches, the locked checksum is kept, also with `proto lock --force`. A locked md5 or sha1 checksum that matches is replaced with the stronger one, unless the lockfile is immutable. Native installs still report a mismatch, as there's no download to hash.
- **Setup**
  - Fixed system tools taking precedence over proto's on macOS when `proto setup` created a `.zshenv` for Zsh, like `/usr/bin/python3` over the Python shim. macOS moves the system directories to the front of `PATH` after that file is read. If you're affected, move proto's lines from `.zshenv` to `.zshrc`.
  - Fixed proto not being found in new terminals on Linux when `proto setup` updated `.bash_profile` instead of `.bashrc`, as most terminals only read the latter.
  - Fixed `proto diagnose` naming another shell profile than the one that `proto setup` would use, when it hasn't been run yet.
  - Fixed `proto setup` writing the full path of the default `PROTO_HOME` to a shell profile when the variable is already set, like `/Users/me/.proto`, so the profile didn't work for another user or machine. It's now written as `$HOME/.proto`. Any other path is written as a full path, including a relative `PROTO_HOME`, and `$XDG_DATA_HOME/proto`, as another shell may not set that variable.

#### ⚙️ Internal

- Replaced the `proto_core::checksum` module with `proto_core::verify`, and removed `Installer::verify_checksum`.
- Replaced `ProtoInstallError::Checksum` with `ProtoInstallError::Verify`, and removed `ProtoInstallError::Hash`. Error codes that started with `proto::checksum` now start with `proto::verify`, and a checksum mismatch is now `proto::verify::mismatched_hash` instead of `proto::install::invalid_checksum`, except when reported by a plugin's `verify_checksum` function.
- Renamed `ConfigMode::includes_global` to `includes_global_versions`, and `ProtoFileManager::get_merged_config_without_global` to `get_merged_config_without_global_versions`.
- Updated `ProtoEnvironment::load_config_files` to include the global config in the `upwards` config mode. Use the new `load_version_config_files` to read versions.
- The config getters of `ProtoFileManager` no longer apply `[settings.offline]` to the process. Call `ProtoEnvironment::load_config` before `is_offline`.

## 0.65.3

#### ⚙️ Internal

- Initial changes for the moonrepo -> Titon rebrand.

## 0.65.2

#### 🐞 Fixes

- Fixed environment variables (`${VAR}`) in HTTP headers not being expanded when a plugin loads versions, a regression in v0.64. For example, a private `registry-url` for npm, pnpm, or yarn, with `_authToken=${NPM_TOKEN}` in `.npmrc`, failed with a 401. [#1204](https://github.com/moonrepo/proto/issues/1204)
- Fixed credentials in HTTP headers being included in trace logs when a plugin loads versions.

## 0.65.1

#### 🚀 Updates

- Improved the performance of commands that load a plugin on Linux, including every shim.
  - The HTTP clients for downloading plugins from a registry are no longer created when the plugin is already cached. Creating them loaded the system's certificates each time.
  - glibc and musl are now detected by looking for their dynamic loader, instead of running `ldd --version`, which is a shell script on glibc systems. `ldd` is still used when neither, or both, are found.
- Reduced the amount of file system calls for every command, especially `proto activate`, `proto run`, and shims.
  - Config files are only opened, instead of also being checked for up to 2 times in every parent directory. Lockfiles that a config doesn't enable are no longer checked for either.
  - Checking whether a config is trusted lists the trust records once, instead of checking for a record in every parent directory, and for every config.
  - When a tool was last used (for `proto clean`) is now written at most once per hour, instead of every time it runs, and on every prompt.
  - Files left behind by previous versions of proto are no longer looked for by `proto activate`, `proto bin`, `proto exec`, `proto run`, and shims. Other commands still remove them.
- Commands that check for a new version of proto (like `status` and `install`) now only test for an internet connection when a check is due, which is every 12 hours, instead of every time.

#### 🐞 Fixes

- Fixed a semantic version with a numeric or date-like pre-release being parsed as a calendar version, with the semantic version as its scope. For example, `^0.0.46-51` was read as the year 2051 and displayed as `^0.0.46-2051`, and `19.0.0-rc-2024-01-15` as the date 2024-01-15. These are now semantic versions, with everything after the first `-` as the pre-release. Such versions are published to npm, and can appear in lockfiles.
  - This also applies to a pre-release that looks like a semantic version, when the version has a `v` prefix, like `v1.2.3-4.5.6`.

#### ⚙️ Internal

- Updated dependencies.

## 0.65.0

#### 💥 Breaking

- **Config**
  - A `plugin` for proto itself, in `[tools.proto]` or `[backends.proto]`, now fails to load the config, like `proto` in `[plugins]` already did. It replaced the plugin that proto installs and upgrades itself with, and `proto plugin add proto <locator>` wrote one. Other settings in `[tools.proto]` are still allowed.
- **Detector**
  - With an environment (`PROTO_ENV`), a version pinned in a directory's `.prototools` now takes precedence over an ecosystem file (like `.nvmrc`) in the same directory, as it does without an environment. Previously, the ecosystem file won when that directory's `.prototools.<env>` didn't exist or didn't pin the tool, so CI could run a different version than development.
- **HTTP**
  - Tools are no longer downloaded from insecure `http://` URLs (the download and checksum URLs, after `url-rewrites` are applied), as a download and its checksum can be replaced in transit. The same applies to builds from source (source archives and repositories, builder repositories and request scripts, checked before the build starts), backend sources, plugin URLs rewritten to `http://`, and redirects from a secure URL to an insecure one. Loopback hosts (like `localhost` and `127.0.0.1`) are still allowed. To allow insecure URLs (like for a mirror without TLS), set `allow-insecure-urls = true` in `[settings.http]`.
- **Installer**
  - `proto install <tool> <alias> --pin` now pins the alias, like `lts`, or `bundled` for npm, instead of the version it resolved to, as `proto pin` does. This also applies to aliases detected from a config when installing without a version, and to the MCP `install_tool` tool. `latest` and requirements (like `24`) still pin the version they resolved to. To pin the version that an alias resolves to, run `proto pin <tool> <alias> --resolve` after installing.
- **MCP**
  - The MCP `proto://env` resource now lists the names of the environment variables that proto sets in `envVars`, instead of a map of their values. The values included the contents of `.env` files and variables interpolated from the environment, like tokens, which a client acting on untrusted input could pass on.
- **Trust**
  - All backends are now considered untrusted, which means `npm` and `cargo` backends in a config must now be trusted explicitly.
  - All configs are now only trusted in CI when the `CI` environment variable is set, and no longer when only a CI provider's variable is (like `VERCEL`, `BUILD_ID` or `JENKINS_URL`). A trusted config could set one through `[env]`, or a shell profile could, which trusted every directory entered afterwards. On a CI provider that doesn't set `CI` (like Jenkins), set `CI=true` or `PROTO_TRUSTED_PATHS`.
  - Relative paths in `PROTO_TRUSTED_PATHS` (like `.`) are now ignored with a warning. They were resolved against the current directory, so `.` trusted every directory that a command ran in, including repositories cloned later. Use absolute paths instead.
- **Upgrade**
  - `proto upgrade` now fails when proto runs from outside of `~/.proto/bin` (or `PROTO_HOME`), like when installed with Homebrew, Cargo or Nix, and says to upgrade it with what installed it instead. It replaced the running executable wherever it was, after already replacing those in `~/.proto/bin`, which left the binaries of a package manager modified, `.backup` files that were never removed, and, in a read-only location, a new `proto` in `~/.proto/bin` without its `proto-shim`. A version of proto that a repository pins is still upgraded in `~/.proto/bin`.
- **WASM API**
  - Removed the `pre_run` plugin hook, and its `HookFunction::PreRun`, `RunHook` and `RunHookResult` types. No built-in plugin used it, and the arguments it returned were dropped for a tool with a dependency (like npm). A plugin that still exports `pre_run` loads, but it's no longer called. Use `activate_environment` to set environment variables and paths instead.

#### 🚀 Updates

- **Tools**
  - Added unstable .NET support: `proto install dotnet`. Installs .NET SDKs, and detects versions from `global.json`, honoring its `rollForward`.
- **Trust**
  - Added a `[settings.trust]` setting, for trusting configs without running `proto trust` in each repository, or setting `PROTO_TRUSTED_PATHS`. Set it once per machine, for example from an onboarding script, dotfiles, or a container image.
    - `paths` is a list of directories, and every config within them is trusted, like the repositories cloned into `~/work`. Paths must be absolute, or start with `~` for the home directory. Relative paths are ignored with a warning.
    - `dangerously-allow-all` trusts every config on the machine, including those in repositories cloned in the future, which can then execute code. Only enable it where everything is already trusted, like a dev container or a throwaway VM.
    - Both are only applied from the user (`~/.prototools`) and global (`~/.proto/.prototools`) configs, regardless of the config mode. The user config is only read when the current directory is within the home directory, after symlinks are resolved, so use the global config for directories outside of it. That includes a dev container's `/workspaces`, and a directory that's symlinked into the home directory from elsewhere, like a `~/work` that links to another disk.
    - They're ignored in every other config, even a trusted one, as a cloned repository would otherwise trust itself. Commands warn when a config sets them, except tool commands and activation.
    - Updated `proto untrust` to report when a config is still trusted through these settings, and `proto diagnose` to warn when `dangerously-allow-all` is enabled, when `paths` includes the home directory (like `~` or `/`), or when a config's trust settings are ignored.

#### 🐞 Fixes

- **Build from source**
  - Fixed building from source with a builder (like Python's `python-build` or Ruby's `ruby-build`) reusing one clone in `~/.proto/builders` for every build.
    - The clone was only ever updated with `git pull`, so a changed URL or reference was ignored, and two builds cloning it at once (like when installing two Python versions) failed. Every build now clones the builder into its own temporary directory, which is removed after installing. `~/.proto/builders` is no longer used, and can be deleted.
    - Environment variables for a build (`PROTO_<TOOL>_VERSION=*`, and those set by the plugin's instructions) were set on the proto process, so they leaked into tools installed or run afterwards, and into other builds running at the same time. They're now only passed to the build's commands.
  - Fixed building from source (`--build`) not detecting the system package manager on Linux distributions that are derived from another one, like Rocky Linux, AlmaLinux, Oracle Linux, Amazon Linux, and Pop!\_OS, so system dependencies were silently not installed, and the build failed later. It now also checks the distributions in the `ID_LIKE` field of `os-release`, then the package managers on `PATH`, and warns when none was detected.
  - Fixed building from source (`--build`) not finding installed system packages whose name contains `+`, `.`, or `@`, like `g++`, `libstdc++6`, `libglib2.0-dev`, and `openssl@3`, or whose architecture isn't one of 4, like `noarch`, so they were installed again on every build. Installed versions are also compared without their epoch and distribution revision, which made `1:2.38.1-5` count as `1`, and `2.38.1-5` as a pre-release that doesn't satisfy `>=2.38.1`. Scoop's list of installed packages is now parsed too.
  - Fixed building from source (`--build`) installing missing system packages as the current user by default, which fails unless root, like with `--yes`. It now defaults to elevated privileges (`sudo` or `doas`) when not root, and to the current user when root, also in CI.
    - With apt, when its prompts can't be answered, packages are now installed with `DEBIAN_FRONTEND=noninteractive`, so that packages like `tzdata` don't wait for input.
    - A system package name or version that starts with `-` is now an error, instead of being passed to the package manager as an option.
- **CLI**
  - Fixed `proto exec` interpreting shell syntax within an argument. An argument containing `;`, `|`, `>` or `$(...)` (like a branch name passed by a wrapper script) ran the command through a shell without quoting, so it could run other commands or create files, and arguments like `node -e 'a;b'` broke. A shell is now only used when an argument is exactly an operator (`|`, `||`, `&&`, `;`, `>`, `>>`, `<`, `2>`, `2>>` or `2>&1`), or with `--raw`, and every other argument is quoted, including with `--shell`.
    - `--shell` no longer expands variables or globs in arguments. Use `--raw` to pass a command line to the shell as-is, which now always runs through the shell.
    - A redirect must be a separate argument (`>` `out.txt`, not `>out.txt`), or use `--raw`.
  - Fixed `proto debug config` and `proto debug env` printing credentials, in output that's often pasted into issues: the user and password of proxy URLs, and the values of environment variables (in `[env]`, or `PROTO_*` variables) whose names suggest a secret. They're now replaced with `<redacted>`, also with `--json`, unless the new `--reveal` option is passed. `proto debug config --raw` still prints everything.
- **Clean**
  - Fixed `proto clean` (and the `auto-clean` setting) and `proto uninstall <tool>` removing the files of an install that's in progress in another process.
    - A version being installed (or built from source) isn't in the manifest until the install finishes, so `proto clean` removed its directory as untracked, and the install was then recorded as installed with files missing. A stale version being reinstalled with `--force` could be removed too. `proto clean` and the MCP `uninstall_tool` tool now skip versions that are being installed.
    - `proto uninstall <tool>` removed every install directory and temporary file of the tool, including the lock and download of another install. It now fails while a version of the tool is being installed.
  - Fixed `proto clean` (and the `auto-clean` setting) removing tools and plugins that are in use.
    - A version whose last used time is in the future (written before the clock was moved back) was removed as the least recently used, and debug builds panicked. It now counts as just used.
    - Plugins were removed when their file hadn't been accessed recently, but loading a plugin doesn't reliably update that, as macOS (APFS) only does when it's older than the file's modified time, and `noatime` mounts never do. A plugin used every day was removed about 30 days after it was downloaded, and downloaded again. Loading a plugin from the cache now updates its access time.
    - A proto version was removed when its binary hadn't been accessed recently, for the same reason, even when run through `proto run proto`. It's now kept when either it or its binary was used recently.
  - Fixed the `auto-clean` setting running a full clean (which loads every installed tool) after each `proto activate`, so on every prompt with activation. It now only runs after `proto install`, `outdated`, `regen` and `status`.
- **Config**
  - Fixed errors printing control characters from a config raw, which the terminal interpreted as escape sequences (that change its title or clipboard, for example), including on every prompt with activation. They're now escaped, like `\u{1b}`.
  - Fixed configs and lockfiles created by another user in a directory that anyone can write to (like `/tmp`) applying to every directory below it. Their pins and aliases were used, an invalid config made every proto command and shim fail, and proto failed trying to remove such a lockfile. On Unix, these files are now ignored.
  - Fixed commands and shims reading a `.prototools` while another command (like `proto pin` or `proto install --pin`) was rewriting it, which made them see an empty config, and use another version of a tool (or none), or ignore its settings. Configs are now read within a shared lock, which waits for the rewrite to finish.
  - Fixed an invalid `PROTO_OFFLINE_TIMEOUT` (like `1s`) crashing proto. It now warns and uses the default of 750 milliseconds.
  - Fixed a home directory reached through a symlink (like `HOME=/home/me` where `/home` links to `/data/home`) not being recognized on Unix. `~/.prototools` was treated as a project config, so it had to be trusted before its `[env]`, plugins, and most settings applied (with a warning on every command, and every prompt with activation), configs in the directories above the home directory were loaded, and `proto pin` could write to it. The same applied to a symlinked `PROTO_HOME`.
- **Detector**
  - Fixed a byte order mark (BOM) at the start of a version file (like `.python-version`), which some Windows editors write, failing version detection. proto skips it when it reads a version file itself, and so do the PDK's `extract_version_from_text` and `extract_version_from_file` functions, which plugins use once they update the PDK.
  - Fixed a version that couldn't be detected, like from an invalid `.nvmrc`, silently skipping the tool in commands that detect the versions of every tool, like `proto activate`, `proto status`, and `proto outdated`. They now warn with the error.
  - Fixed version files being ignored in directories whose name only contains a plugin's ignored directory, like `node_modules_backup` (for `node_modules`) or `.buildkite` (for Swift's `.build`). Only directories with exactly that name, and their sub-directories, are now ignored.
- **Environment**
  - Fixed a globals directory that a plugin builds from a lowercase environment variable, like npm's `$npm_config_prefix/bin`, never being expanded. A directory with that literal name in the current directory, like one in a cloned repository, was added to `PATH` by `proto run`, `proto exec`, `proto activate` and shims. Lowercase variables are now expanded, and a globals directory whose variable is empty, or that isn't an absolute path after expansion, is skipped.
  - Fixed shell activation emitting `[env]` names and values as shell code.
    - A value like `x;touch file;?` ran `touch` in bash, zsh and fish, and a URL containing `&` wasn't set as-is. Values are now always a single word in every shell, while `$VAR` references still expand.
    - fish, nu and xonsh evaluated a name like `"A;touch file;set B"` as code. Names that aren't valid shell variable names (letters, numbers and underscores, not starting with a number) are now skipped by activation and deactivation with a warning.
  - Fixed a plugin adding a Windows path with a drive letter (like `C:\Users\me\.cargo\bin`) to `PATH`, which was split at the drive letter. Empty paths are now skipped too, as they added the current directory to `PATH`.
  - Fixed a globals directory from a plugin that starts with `~/` (like `~/.tool/bin`) resolving against the root of the file system (like `/.tool/bin`, or `C:\.tool\bin` on Windows), which proto could create and add to `PATH`. Only `~`, `~/` and `~\` are expanded to the home directory, and other forms (like `~user/bin`) are skipped.
  - Fixed `proto activate`, `proto exec`, `proto run` and shims prepending a globals directory that's already on `PATH`, like `~/.local/bin` for uv and Python, which many other programs install into. It then shadowed every directory that came before it on `PATH`, so a command could resolve to a different executable inside a project than outside of it. A globals directory that's already on `PATH` now keeps its position, and only those that aren't are prepended, after the executable directories of every tool. Directories added by a previous activation aren't considered to be on `PATH`.
- **HTTP**
  - Fixed HTTP request errors only stating that a request failed (like "error sending request"), without the cause. They now include it, like a DNS or connection failure, or a redirect that was refused.
  - Fixed downloads (like tool archives) being read entirely into memory before they were written to disk, with a copy kept in `~/.proto/cache/requests-v2` for up to 7 days, as they passed through the HTTP request cache. Installing a 1 GB tool used about 1.4 GB of memory (now about 100 MB), and its download progress didn't move until it was complete.
    - Downloads are no longer cached, so installing a version again (like after `proto uninstall`, or after `proto lock`) downloads it again. Other requests (like for versions) are still cached.
  - Fixed the headers of a request, including credentials, being written in clear text to `~/.proto/cache/requests-v2`, as the HTTP request cache stores them alongside the response. For example, the npm token in `.npmrc` that npm, pnpm, and yarn send when loading versions, as the npm registry allows its responses to be cached. Credentials from `.netrc`, and headers sent by plugins (with environment variables expanded), were also cached.
    - Requests with headers are no longer cached. To remove any that were cached before, delete the `~/.proto/cache/requests-v2` directory.
- **Installer**
  - Fixed `proto install <tool> latest --pin <location>` pinning to the location from the `pin-latest` setting instead of the one passed to `--pin`. An explicit `--pin` now takes precedence.
  - Fixed a download being unpacked, and the plugin's post-install script run, before the download was compared against the checksum in `.protolock`. A host serving a different archive alongside a matching checksum file had its archive extracted and its script executed before the mismatch was reported, including with `--immutable-lockfile`. The download is now compared first.
  - Fixed a failed install removing the directory of an existing install.
    - A version that only differed by a trailing `-` or `.` (like `20.11.0--`) used the directory of another version (like `20.11.0`). As shims and `proto run` use a pinned version without checking that it exists, a config that pinned `20.11.0--` with `auto-install` enabled installed into `20.11.0`, or removed it when the download failed. Every version now has a directory of its own, and typical versions keep their directory names.
    - A failed install now only removes the directory when it created it, so a failed `--force` reinstall keeps the existing install.
  - Fixed an install unpacking a pre-built over the files of an existing install.
    - A forced reinstall (`--force`), or an install after one was killed while unpacking, kept files that the new version no longer has. Pre-builts are now unpacked into a temporary directory, and moved into place once complete. A failed forced reinstall restores the previous install.
    - An install now fails when the tool's primary executable doesn't exist, like when the archive's directory doesn't match the plugin's `archive_prefix`, instead of succeeding with an install that can't run.
    - A post-install script that isn't executable is now made executable and run, instead of being skipped. On Windows, every script that wasn't an `.exe` (like `.ps1` or `.cmd`) was skipped.
  - Fixed a download or checksum file name from a plugin (`download_name` or `checksum_name`) with parent directories (`../`) or an absolute path being saved outside of proto's temporary directory. Names are now reduced to their file name, and an install fails when there's none (like `..`).
  - Fixed archives (of tools, build sources, backends and plugins) being unpacked with the permissions and links they store.
    - Group and other write access was kept, so a file stored as `0777` was installed world-writable, and another user could replace a tool's executables. It's now removed.
    - Symlinks that point outside of the unpacked directory (an absolute path, or one that climbs above it with `..`) are now skipped. Symlinks in zip archives are now created on Unix, instead of being dropped.
    - Hard links in tar archives were resolved against proto's current directory, so an archive could link any file on the same file system into an install, and archives with ordinary hard links failed to unpack. They're now only created to files within the unpacked directory.
  - Fixed installs and uninstalls of a tool running at the same time (like installing two Node.js versions in different terminals) overwriting each other's changes to the tool's manifest (`~/.proto/tools/<tool>/manifest.json`).
    - A version installed while another install was downloading was dropped from the manifest, so proto no longer saw it as installed, and `proto clean` removed it. A version uninstalled during an install was added back, though its files were gone. Each change is now applied to the latest manifest on disk, while holding a lock.
    - An interrupted write could leave the manifest empty, which forgot every installed version (and `proto clean` then removed them all), or invalid, which made every command for the tool fail. The manifest is now replaced atomically.
  - Fixed `proto uninstall <tool>` deleting the directory that a plugin installs versions into, when it isn't in `~/.proto` (like Rust's `~/.rustup/toolchains`), including everything proto didn't install there. `proto uninstall rust` deleted every rustup toolchain, even when Rust was never installed with proto. Only the versions proto tracks are now uninstalled, and the tool's directory in `~/.proto/tools` is deleted instead.
  - Fixed install messages in non-interactive output (like CI logs) stopping after "Downloading", when the download reported progress faster than it was printed. Later steps and the "installed" message are now printed.
  - Fixed an install retrying forever, using a full CPU core, when its temporary directory couldn't be created. It now pauses between attempts, and fails after 5 seconds.
  - Fixed `proto uninstall <tool> <version>` not unpinning the version from a config that wrote it differently, like `20` in the config and `~20` on the command line.
- **Linker**
  - Fixed plugins (including TOML schema plugins) being able to name an executable `proto` or `proto-shim`, which replaced proto's own binary, or use `..` in a name to create files outside of `~/.proto/bin` and `~/.proto/shims`. Executable names must now be a single file name that isn't reserved by proto, and executable paths must be relative to, and within, the tool's install directory.
  - Fixed a tool's executables in `~/.proto/bin` being missing while they were relinked (like when installing or uninstalling a version), so a command run in another terminal at the same time failed or ran another version from `PATH`. Relinking an executable at the same time as another process (like 2 installs of a tool) also failed the install. Executables are now replaced atomically.
  - Fixed a tool and a backend tool with the same name (like `pnpm` and `npm:pnpm`) replacing or deleting each other's shims and bins. Installing the backend tool re-pointed the tool's bin (like `~/.proto/bin/pnpm`) to itself, and uninstalling either one deleted the shims and bins that both provide, including those the other one owns (like `pnpx`). Shims and bins owned by another tool are now kept.
  - Fixed shims for an executable or tool with uppercase letters in its name (like `Rscript`) failing with "is not a built-in plugin" on macOS and Linux, as shims lowercased their own name. A shim now uses its name as is, and only falls back to a name that differs in case (like running `NODE` on a case-insensitive file system). On Windows, only a trailing `.exe` is removed from the name, instead of every `.exe` within it. Existing shims are recreated with the fix the next time their tool is installed, or with `proto regen`.
  - Fixed uninstalling a version of a tool that finds its executables in the install directory (like `npm:` and `cargo:` tools) leaving its shims and bins behind, as the directory was removed before they were located. If they can't be located, a warning is shown, and the version is still uninstalled.
  - Fixed terminating a shim on Windows (like with `taskkill /F`, or when a tool like nodemon restarts it) leaving proto and the tool running. The tool is now terminated with the shim, while processes that the tool starts in the background keep running.
  - Fixed recreating a shim on Windows failing when a previous copy of it was still running, as the copy was renamed to the same file name every time.
  - Fixed an invalid `~/.proto/shims/registry.json` failing every install (after the version was recorded as installed, so it had no shims or bins) and uninstall. It's now treated as an empty registry with a warning, and rewritten. Run `proto regen` to recreate the shims of the other tools.
- **Lockfile**
  - Fixed `--immutable-lockfile` installing a download that couldn't be verified, when its record in `.protolock` has no checksum. Repinning a version (with `proto pin` or `proto outdated --update`) removes the checksums of every platform's record, so a lockfile repinned on one machine installed unverified downloads in CI on others. These installs now fail, and `proto lock` records the missing checksums of every locked platform.
  - Fixed every command and shim deleting a `.protolock` whose config doesn't enable the lockfile.
    - A shim that read `.prototools` while another command was rewriting it saw an empty config, and deleted the project's committed lockfile. In a read-only checkout (or when the lockfile belonged to another user), every command failed instead.
    - A lockfile that isn't enabled is now only removed by `proto install` (not when auto-installing, or with `--immutable-lockfile`), `proto lock`, `proto pin`, `proto unpin`, and `proto uninstall`, and a lockfile that can't be removed is skipped.
  - Fixed changes to a `.protolock` being lost, or read half-written.
    - Each command wrote back the copy it loaded when it started, so installs running at the same time in a project dropped each other's records, and the MCP server undid changes made since it started. Each change is now applied to the latest lockfile on disk, while holding a lock.
    - A command reading the lockfile while it was being written could see it partially written, and fail. It's now replaced atomically.
    - A lockfile that's a symbolic link was written through, which created or replaced the file that it points to. Writing one now fails instead.
  - Fixed `.protolock` records being missing, outdated, or removed.
    - `proto install` didn't record a version that was already installed (before the lockfile was enabled, or by another project), and `--update-lockfile` didn't update a record to a version that was already installed. These are now recorded with the checksum that was verified when the version was installed, without downloading it again.
    - `proto install --update-lockfile` didn't update a record to a lower version, like when the locked version was removed from the tool's releases, which left the lockfile pinned to a version that can't be installed.
    - `proto uninstall <tool>` (all versions) removed the tool's records of every backend, like those of `node` when uninstalling `asdf:node`. Only the records of the uninstalled backend are now removed.
    - A lockfile containing a setting that proto doesn't know (like one written by a newer version) failed to load, while unknown fields in records were ignored. Both are now ignored.
- **MCP**
  - Fixed the MCP `install_tool` tool installing any tool. As a client may act on untrusted input, it now refuses `proto`, and refuses a backend package or a tool that isn't built in, unless a trusted config has configured it.
    - It no longer trusts the config it pins to, and honours `PROTO_IMMUTABLE_LOCKFILE`.
    - The MCP tools now declare whether they're read-only or destructive.
  - Fixed the MCP server's JSON-RPC messages being corrupted by commands that a plugin streams while installing a tool, like `rustup` for Rust, and by post-install scripts, which wrote to the server's stdout. Child processes also inherited the server's stdin, so a build step could read the client's messages. While the server runs, anything else written to stdout now goes to stderr, and child processes read from the null device.
  - Fixed the MCP `get_config` tool and `proto://config` resource returning credentials from the config: the user and password of proxy URLs in `[settings.http]`, and the values in `[env]` (and a tool's or backend's `env`) of variables whose names suggest a secret, like `API_TOKEN` or `DB_PASSWORD`. They're now replaced with `<redacted>`, as are credentials within URLs in other values.
  - Fixed the MCP server serving the configuration it loaded when it started, for as long as it ran. Changes to configs, including the server's own pins, and `proto trust`/`proto untrust` now apply from the next request. A config that becomes invalid now fails the request, instead of the old configuration being served.
  - Fixed the MCP tools returning an invalid tool, version specification, or version filter as a JSON-RPC parse error (`-32700`). As the MCP specification requires, they're now returned as tool errors (`isError: true`), like other invalid arguments, so that the model sees the message and can correct them.
  - Fixed MCP clients of protocol version 2026-07-28, which discover the server instead of initializing a session, along with other protocol issues:
    - `proto mcp` exited with an error when a client disconnected before its first request, like a client that only discovered the server.
    - The server identified itself as rmcp (the MCP library), with its version, instead of proto, also as the CLI version in `proto mcp --info`.
    - The `get_config` tool now declares that it has no parameters, as the specification recommends.
  - Fixed the MCP `proto://tools` resource listing the tools that have a version in the configuration of the working directory, including those that aren't installed, instead of the installed tools. It loaded the plugins of those tools to do so, so it failed when offline, as the schema plugin had to be downloaded. It now reads the manifests in the store, and lists every installed tool by its directory in the store, which is its identifier, apart from tools of backends that scope it (like `npm__typescript`).
  - Fixed the MCP resources only having a name, which was a title. They now have a name that's an identifier (`config`, `env` and `tools`), a title, a description, and a MIME type, which clients use to show them, and to decide which to include.
- **Plugins**
  - Fixed plugins being able to download a file (with the `download_file` host function) to any path on the machine. A path outside of the directories that plugins can access was used as-is, and one containing `..` (like `/proto/../`) could leave them. Downloads are now limited to those directories (like proto's store, the home directory, and the current directory), the same that plugins can write to otherwise. Plugins can still run any command, so only use plugins that you trust.
  - Fixed a download that isn't a plugin, like a page from a proxy or firewall returned in its place, being cached as the plugin. The tool then failed with a confusing error (like "expected `(`") until the file was deleted from `~/.proto/plugins`, as plugins are cached for 180 days by default.
    - WASM plugins are now checked before they're cached, and fail with an error that says so. A cached file that isn't WASM (like one cached before this fix) is downloaded again.
    - A downloaded plugin that can't be loaded (like a corrupt download) is now removed, so that it's downloaded again next time.
  - Fixed a cached plugin being deleted before it was downloaded again (once older than the cache duration, 180 days by default), so a failed download left the tool unusable until it succeeded.
    - The cached plugin is now replaced only once the new download has succeeded, and if it fails, the cached plugin is used instead (with a warning).
    - A plugin with an explicit version or tag (like `registry://ghcr.io/org/plugin:1.2.3` or `github://org/repo@v1.2.3`, including built-in plugins) is no longer downloaded again, as it can't change. Plugins from a URL are only downloaded again when the URL contains `latest`, or a `master` or `main` branch on a git host (a host name that contains `git`, like `https://raw.githubusercontent.com/org/repo/master/plugin.toml`).
    - A plugin unpacked from an archive is no longer downloaded again on every load, on macOS and Windows, when the archived file was older than the cache duration.
    - When `cache-duration` (or `PROTO_CACHE_DURATION`) is `0`, plugins are now replaced when downloaded on every load. Before, they were downloaded but never replaced (or not downloaded at all from a URL).
  - Fixed a community tool used by its id (without `[plugins]`) being reported as unknown when the community plugins registry couldn't be refreshed (it's refreshed every 24 hours), like when offline or when GitHub is unreachable, although the registry downloaded before was still cached. The cached registry is now used instead (with a warning), and when offline, it's used without trying to refresh it.
  - Fixed plugins from OCI registries (`registry://`, including built-in plugins, which are pulled from GHCR by default):
    - Not being pulled through the proxies in `[settings.http]` (`proxies` and `secure-proxies`), or with its `user-agent`.
    - Being pulled from the wrong image when the locator had a namespace (like `registry://ghcr.io/org/plugin`) and the matching registry in `[settings.registries]` didn't, or when the locator had no host. A private image was then pulled without credentials.
    - Being pulled without credentials after another plugin was pulled without them from the same registry host (like a private plugin from `ghcr.io` after a built-in plugin), as the first credentials used for a host were kept.
    - Failing to load when the registry host had a port (like `registry://localhost:5000/org/plugin:1.0`).
  - Fixed plugins from GitHub releases (`github://`):
    - Failing with "no applicable asset found" when the GitHub API returned an error, like when rate limited, with an invalid token, or when the release or repository doesn't exist. The error now says what happened, and when rate limited, to set a `GITHUB_TOKEN`.
    - Not finding the tag of a project (like `github://org/repo/project`) when it wasn't within the first 100 tags of the repository. Up to 1,000 tags are now searched.
    - Matching the tags of another project with the same prefix, like `project-other-v1.0.0` for `project`.
    - Using the first WASM file or archive of a release, instead of the project's (like `project.wasm` or `project.tar.gz`), when a release has multiple.
  - Fixed `proto plugin add`:
    - Adding the plugin to the config before checking that it loads, so a plugin that failed to load was added anyway. It's now only added once it loads.
    - Adding a plugin with the reserved `proto` id, which made the config invalid (with a `[plugins]` table), or replaced proto's own plugin (without one). It now fails without changing the config.
    - Checking a relative file (like `file://./plugin.wasm`) from the current directory, though it's loaded from the directory of the config it's written to. These differ with `--to`, or when the closest config is in a parent directory. It's now checked from the config's directory.
    - Checking a URL without applying `url-rewrites`, so it failed behind a mirror, though the plugin loads once configured.
  - Fixed a `file://` plugin that's a directory, or a file that isn't a plugin (like `plugin.txt`), crashing proto. It now fails with an error that lists the supported extensions.
  - Fixed plugin paths being converted wrongly between the paths that plugins see (like `/userhome`) and real paths:
    - When the home directory is the root (`HOME=/`, like in a container that runs as a user without a home directory), a path within the home directory from a plugin (like `/userhome/.rustup`) was used as-is, instead of being converted to the real path (`/.rustup`).
    - A path with `..` (like `/userhome/../../etc`) was treated as within the directories that plugins can access, though it's outside of them. Paths are now resolved before they're converted.
  - Fixed trace logs (`--log trace`) of the host functions that plugins call including the values of environment variables and headers that are likely credentials (like `GITHUB_TOKEN` or `Authorization`). Values are now redacted when their name contains `auth`, `cookie`, `credential`, `key`, `pass`, `private`, `secret`, `session`, `signature` or `token` (or `bearer` or `jwt`).
  - Fixed a plugin that requires host functions proto doesn't have (like one built for a newer version of proto) failing to load with a WebAssembly error ("unknown import"), instead of an error that says the plugin is incompatible.
  - Fixed plugins from archives (like `.tar.gz` URLs or GitHub release assets) sharing temporary files when their IDs contained a dot (like `my.tool` and `my.other`), including the versions of a plugin, which could corrupt them when loaded at the same time.
  - Fixed a tool or backend with an identifier like `.`, `..`, or `-` (or a plugin that chose one as its directory name) using `~/.proto/tools` or `~/.proto/backends/<backend>` itself as its directory, which holds the installs of every other tool. These identifiers now fail with an error when the tool is loaded.
- **Setup**
  - Fixed `proto setup` treating any line that contains `PROTO_HOME` as the profile already being set up, including a comment, or a profile that only sets `PROTO_HOME`, so proto was never added to `PATH`. It now looks for the `PATH` line, ignoring comments, and when the profile already sets `PROTO_HOME`, only adds the `PATH` line, which keeps a custom `PROTO_HOME`.
    - It no longer says it updated the profile when nothing was added, but that the profile is already set up.
    - With `--no-modify-profile` on Unix, it now prints the lines to add to a profile, instead of only saying to launch a new terminal.
    - Comments are also ignored when a plugin adds its environment variables to the profile when installing a tool.
  - Fixed `proto setup` on Windows not adding `~\.proto\shims` or `~\.proto\bin` to the user's `PATH` when an entry only contained it, like `~\.proto\bin\old`, and adding it again when an existing entry differed in case or by a trailing `\`. Entries are now compared whole, case-insensitively, regardless of quotes and a trailing separator, and with variables like `%USERPROFILE%` expanded.
  - Fixed `proto setup` on Windows changing the type of the user's `PATH` registry value to one that expands variables (`REG_EXPAND_SZ`). Its type is now kept.
  - Fixed `proto setup` on Windows not notifying other programs that the user's `PATH` changed, so terminals started from Explorer (like from the Start menu or taskbar) didn't have proto on `PATH` until signing out. It now broadcasts the change, like the environment variables dialog does.
- **Telemetry**
  - Fixed installs, uninstalls and upgrades stalling at the end when the usage telemetry request got no response, like behind a firewall that drops it. The request now times out after 2 seconds, uses the `http` settings (like proxies and certificates), and a failure, like a read-only `~/.proto`, no longer fails the command.
  - Fixed the `DO_NOT_TRACK` environment variable being ignored. Usage telemetry is now disabled when it's set to anything but an empty value, `0` or `false`, like with `telemetry = false` or `PROTO_TELEMETRY=false`.
  - Fixed usage telemetry sending the full path of a plugin loaded from a file, which can contain the user's name, and the contents of a plugin loaded from data. Only the file's name, and the `data://` prefix, are sent now.
- **Trust**
  - Fixed version pins for the `npm` and `cargo` backends (like `"npm:typescript"`) being applied from untrusted configs. As the config chooses the package, installing it runs the package's install scripts (or build script), and resolving its version runs `npm` in the config's directory. Pins for any backend now require trust, and are listed in the untrusted config warning.
  - Fixed proto trusting the config it pinned a version to when the `pin-latest` setting chose that config, which an untrusted config may set. Installing a backend package or a tool that isn't built in at `latest`, in a repository whose config set `pin-latest = "local"`, trusted the config, so settings added to it later, like `[env]` or `[plugins]`, applied without a review.
    - A config is now only trusted when the location was chosen explicitly (like `proto pin` or `--pin`), and proto warns whenever it trusts a config this way, including for `proto plugin add`.
  - Fixed an untrusted config's `[env] file` path being accessed to check that it exists. A path on a network share (like `\\host\share\.env` on Windows) made every proto command and shim contact that host. The path is now only accessed once the config is trusted.
  - Fixed trust for a path that no longer exists only being removed by `proto clean`, so a different repository cloned at that path later was trusted. `proto trust` now removes it too, and its help explains that trust is recorded by path.
- **Upgrade**
  - Fixed `proto upgrade <version>` failing when the latest version of proto couldn't be looked up (like when the GitHub API's rate limit was reached), although the version to install was given. The latest version is now only looked up without a version, or for JSON output, which includes it.
  - Fixed `proto upgrade` replacing `proto` and `proto-shim` in `~/.proto/bin` one at a time, by moving each aside and then copying the new one in. A failure, like a full disk, left a truncated `proto`, or a new `proto` without its `proto-shim`, and on Unix `proto` was briefly missing. Both are now copied next to the current ones first, and only then moved into place. On Unix, that replaces them atomically, and no longer leaves `.backup` files.
  - Fixed `proto upgrade` replacing proto with a binary that can't run on the machine, like a Linux build that requires a newer glibc. It now runs `proto --version` of the new version first, and keeps the current binaries when that fails, or prints another version.
  - Fixed commands failing after they ran when the time of the new version check couldn't be saved in `~/.proto/temp`, like in a read-only store. It's now only logged.
  - Fixed a panic when the latest version of proto, fetched from GitHub, isn't a valid version, like a page from a proxy. The new version check ignores it, and `proto upgrade` and `proto diagnose` return an error.
- **Versions**
  - Fixed version aliases that refer back to themselves (like `a = "b"` and `b = "a"`) overflowing the stack, which crashed shims and every prompt with activation in a repository whose config defined them. They now fail with an error that names the aliases.
  - Fixed the cache of a tool's available versions (`remote-versions.json`) breaking version resolution.
    - A cache that couldn't be read or parsed, like one left empty or truncated by a process that was killed while writing it, failed every resolution of the tool until it was deleted. It's now ignored, and replaced when invalid.
    - The cache was rewritten in place, so a process reading it at the same time could see it partially written. It's now replaced atomically.
    - A cache modified in the future (written before the clock was moved back) was never refreshed. It's now treated as expired.
  - Fixed a requirement (like `~20`) failing to resolve when the available versions couldn't be loaded (offline, or the remote failed, without a cache), even though an installed version satisfies it. It now resolves to the installed version, so shims and `proto run` keep working, and `proto install` reports it as installed.
  - Fixed `proto alias` accepting names that are never used as an alias, as a version with that name is read as a version instead. Pinning `x` or `v1` resolved the newest version or `~1`, and `canary` a canary build, ignoring the alias. These names now fail, and `proto diagnose` warns about existing aliases with such names.
    - Fixed config aliases named with a scope and a major version (like `lts-20` or `lts-20.1`) being ignored. These names are read as a version requirement, which was only resolved to the plugin's aliases of the same name, so it failed or resolved another version.
  - Fixed a version with surrounding whitespace, like `" canary "`, being read as an alias named `canary` instead of a canary release.

#### ⚙️ Internal

- Updated dependencies.

## 0.64.2

#### 🚀 Updates

- We now pass an applicable GitHub token to all github.com or githubusercontent.com requests. To scope it to proto, use `PROTO_GITHUB_TOKEN`, otherwise we inherit `GITHUB_TOKEN`.
- Updated the plugin registry and new version check requests to use the same HTTP client as downloads, so they now respect `settings.http` (proxies, certificates, user agent) and `.netrc`, and retry transient failures.

#### 🛠️ Tools

- **Bun**
  - Fixed a `package.json` with a field that can't be parsed, like `"version": "1.0"` or an unusual
    dependency range, losing its `engines.bun`, `devEngines.runtime` or `packageManager` pin. Those
    fields are now skipped.
  - Fixed a cycle in `volta.extends` overflowing the stack.
  - Fixed pinning a version to `package.json` replacing a `devEngines.runtime` list, like one for
    Node.js and Bun, with only the pinned tool's entry.
  - Fixed a `packageManager` URL, which Corepack accepts, being cut off at its first `@`.
- **Deno**
  - Fixed a `package.json` with a field that can't be parsed, like `"version": "1.0"` or an unusual
    dependency range, losing its `devEngines.runtime` pin. Those fields are now skipped.
  - Removed `DENO_HOME` from the globals directories, as Deno doesn't read it.
  - Fixed pinning a version to `package.json` replacing a `devEngines.runtime` list, like one for
    Node.js and Bun, with only the pinned tool's entry.
- **Node**
  - Fixed a `package.json` with a field that can't be parsed, like `"version": "1.0"` or an unusual
    dependency range, losing its `engines.node`, `devEngines.runtime` or `volta.node` pin. Those
    fields are now skipped.
  - Fixed a cycle in `volta.extends` overflowing the stack.
  - Fixed pinning a version to `package.json` replacing a `devEngines.runtime` list, like one for
    Node.js and Bun, with only the pinned tool's entry.
  - Fixed an entry in nodejs.org's index that can't be parsed failing version loading and canary
    installs. It's now skipped.
- **Node package managers**
  - Nub globals are now also found in its `globalBinDir` setting (`NPM_CONFIG_GLOBAL_BIN_DIR`) and
    `$XDG_DATA_HOME/../bin`, where nub v0.9+ links them.
  - Yarn now runs with `YARN_IGNORE_PATH=1`, so the configured version wins over a committed
    `yarnPath`, which `yarn set version` writes. Repos whose `yarnPath` disagrees with their Yarn
    version now run a different Yarn.
  - Yarn 1–5's executable directory now comes first on `PATH`, ahead of globals directories like
    `~/.yarn/bin` and Node.js's `bin`, which can hold another Yarn, like Corepack's.
  - Fixed Yarn 6 running Yarn Switch, which runs the Yarn that `packageManager` asks for, and Yarn 1
    without one, instead of the installed Yarn. The switch is now removed from the install directory.
  - Fixed a `package.json` with a field that can't be parsed, like `"version": "1.0"` or an unusual
    dependency range, losing its `packageManager` or `devEngines.packageManager` pin. Those fields are
    now skipped.
  - Fixed a cycle in `volta.extends` overflowing the stack.
  - Fixed pinning a version to `package.json` replacing a `devEngines.packageManager` list, like one
    for npm and pnpm, with only the pinned package manager's entry.
  - Fixed a `packageManager` URL, which Corepack accepts, being cut off at its first `@`.
  - Fixed an entry in nodejs.org's index that can't be parsed failing the npm `bundled` alias. It's
    now skipped.
- **Rust**
  - Fixed a toolchain without `rustc` and `cargo` counting as installed. In a folder with a
    `rust-toolchain.toml`, `rustup toolchain list` filled the folder that proto creates with only that
    file's components and targets.

#### 🐞 Fixes

- Fixed the globals directories of a tool taking precedence over the executable directories of other tools in `proto activate`, `proto exec`, `proto run`, and shims, when multiple tools are active. For example, a package installed into the globals directory that npm shares with Node.js could shadow Node.js itself. The executable directories of every tool now come before any globals directories.
- Fixed the directory of a tool's primary executable being added to `PATH` by `proto activate`, `proto exec`, `proto run`, and shims, when the plugin doesn't create a bin or shim for it (like proto itself).
- Fixed HTTP responses with a non-standard status code (600 or higher) failing immediately instead of being retried. For example, GitHub release downloads may intermittently respond with a 618 when they redirect to an already expired URL, which a retry resolves.

#### ⚙️ Internal

- Updated dependencies.
- Added `LocatorResponse.use_exe_file_dir`, which is true when the primary executable provides a bin or shim.

## 0.64.1

#### 🚀 Updates

- **CLI**
  - Added `~/.config/fish/conf.d/proto.fish` (or `$XDG_CONFIG_HOME/fish/conf.d/proto.fish`) as a shell profile option for fish in `proto setup`, so proto can be set up in a file of its own instead of `config.fish`. It isn't the default, because fish loads `conf.d` before `config.fish`, so paths that `config.fish` prepends to `PATH` (like Homebrew's `brew shellenv`) come before proto's shims.
  - Updated `proto setup --yes` to create the profile from `PROTO_SHELL_PROFILE` when it doesn't exist yet, instead of ignoring it and setting up the shell's default profile.
- **Config**
  - Updated boolean settings that are read from environment variables (like `PROTO_AUTO_INSTALL` and `PROTO_TELEMETRY`) to error on a value that isn't recognized, instead of treating it as `false`. An empty value is now treated as unset, so the setting's default applies. `0`, `false`, `no`, `off`, `disable`, and `disabled` are accepted as `false`.
- **WASM API**
  - Added `HostEnvironment.container` to indicate if the host environment is running inside a container (Docker or Podman).

#### 🐞 Fixes

- Fixed `proto setup --yes` setting up a second shell profile when proto had already been set up in another one, like `.zshenv` when `.zshrc` also exists. The profile that is already set up is now kept.
- Fixed `proto install` failing with "Too many open files" when many tools are configured, on systems with a low soft limit for open file descriptors (like macOS's default of 256). proto now raises its soft limit towards the hard limit on startup, and restores the original limit for the tools it executes. When the limit is still reached, `proto install` now suggests raising it.
- Fixed building from source on Fedora, CentOS, and RHEL failing while updating the package manager index when system updates are available. The index is now refreshed with `dnf makecache` / `yum makecache`, instead of `check-update`, which exits with code 100 when updates are available.
- Fixed `proto mcp`'s uninstall tool only deleting the version's directory. It now uninstalls with the same flow as `proto uninstall <tool> <version>`, which also removes the version from the tool's manifest and lockfiles, unlinks or re-points its bins and shims, and tracks the uninstall.
- Fixed OpenTelemetry data (`--otel` and `--otel-logs`) not being exported for `proto run`, `proto exec`, `proto shell`, and shims, like the install metrics of an auto-install. These commands now replace the proto process with the tool once the command has completed, after its spans have closed and the exporters have been flushed.
  - Spans are only recorded at the active log level, and these commands default to `warn`, so pass `--log info` (or set `PROTO_LOG=info`) to export their traces as well.
- Fixed auto-installs (by shims and `proto run`) not verifying the download against the checksum in the lockfile, and ignoring `PROTO_IMMUTABLE_LOCKFILE`. Like `proto install --immutable-lockfile`, an auto-install with an immutable lockfile now fails when the lockfile doesn't have a record for the version on the current platform.
- Fixed commands that a person runs in Cursor's integrated terminal (or Replit) printing NDJSON instead of human-readable output, as these environments are detected as an AI agent for every command. Agents that run in these environments (like Claude Code, Codex, and Cursor's own agent) are now detected by their own markers, and otherwise, proto only defaults to the NDJSON reporter when no terminal is attached to stdout and stderr, as agents capture output.
- Fixed `settings.offline.override-default-hosts` (or `PROTO_OFFLINE_OVERRIDE_HOSTS`) without `custom-hosts` always reporting offline, which failed every install with "Internet connection required". With no hosts to check, offline detection is now skipped, and the connection is assumed to be online. Empty entries in `PROTO_OFFLINE_HOSTS` are also ignored.
- Fixed the error for a version that hasn't been installed suggesting `proto install` with the version that the requirement resolved to (like `proto install npm 11.20.0` for `npm = "bundled"`). It now suggests the configured requirement (like `proto install npm bundled`), which also installs with the same lockfile record.
- Fixed commands that resolve a version (like a shim for a tool pinned to `latest`) failing with "Failed to write ... remote-versions.json" when the proto store can't be written to, like in a sandboxed AI agent or a read-only home directory. The loaded versions are now used, and a warning is logged for the failed write.

#### ⚙️ Internal

- Migrated child process execution to `starbase_process`.
- Updated `ai_env` to v0.1.4.

## 0.64.0

#### 🚀 Updates

- **CLI**
  - Added a `proto lock [tool] [spec]` command, which resolves versions, and records the checksum of each tool's pre-built in the lockfile, without installing them. (#1129)
    - Supports locking other platforms with `--platform` (for example, `--platform x64-linux,arm64-macos`), so that a lockfile created on one machine can verify installs on CI and other machines, including with `--immutable-lockfile`. The plugin receives the platform as its host environment, and downloads that platform's pre-built.
    - Without `--platform`, locks the current platform, and every platform that already has a record for the tool, for example, to fill in the checksums that `proto outdated --update` removes from other platforms.
    - Platforms that have already been locked are not downloaded again, unless `--force` is passed, which downloads them and verifies the lockfile's checksums.
    - Tools that install natively (like backends) or build from source can only be verified by installing them, so are skipped. A warning is logged when a plugin executes a command while locking another platform, as the command's output reflects the current machine.
  - Updated `proto install --force` to download the pre-built archive and its checksum file as they currently exist upstream, instead of copies from the HTTP request cache, which are kept for up to 7 days.
  - Updated `proto diagnose` to warn on Windows when symlinks can't be created in `~/.proto/bin`, as copies use more disk space.
  - Updated `proto plugin info` and `proto diagnose` to now show plugin overrides that were ignored because their config isn't trusted.
  - Updated running a tool's self-upgrade command (for example, `bun upgrade`) through proto to offer to upgrade with `proto install` in an interactive terminal, instead of only erroring. Non-interactive runs (like CI or JSON output) still error.
- **Config**
  - Added a `[tools.*].requires` setting, which declares other tools that the tool depends on, in addition to those required by its plugin. For example, `requires = ["node"]`.
    - When installing, the required tools must have a configured version, and are installed first.
    - When running (including shims), the required tools are added to the environment.
    - Requirements that form a cycle now error, instead of waiting forever when installing.
    - `proto diagnose` warns about requirements without a configured version, and cycles.
    - This setting is security-sensitive, and is ignored in untrusted configs.
- **Detector**
  - Updated version files for plugins without a `parse_version_file` function to use the first line with content, skipping blank lines and comments (everything after a `#` or `//`). Files without a version are now skipped, instead of failing detection.
- **Installer**
  - Added support for tools that distribute more than one pre-built for the same platform, like Bun's `baseline` builds for CPUs without AVX2. Each build (variant) has its own record in the lockfile, so a lockfile created on one machine no longer fails checksum verification on a machine that downloads another build. Instead, that machine adds a record for its build, and `--immutable-lockfile` errors with the name of the build that hasn't been locked.
  - Plugins now receive their host environment from the platform proto has detected, instead of detecting it again for every plugin. On Linux, this avoids running `ldd --version` each time a plugin is loaded.
- **Linker**
  - Updated shims in `~/.proto/shims` to be hard links to the `proto-shim` executable, instead of a copy for each shim, which greatly reduces their disk usage. Shims are still copied when a hard link can't be created, for example, when `proto-shim` is on a different drive.
  - Updated executables in `~/.proto/bin` on Windows to be symlinks to the installed tool's executable, instead of copies, matching other platforms. Symlinks require Developer Mode or administrator privileges. Without them, executables are copied, as before.
- **Versions**
  - Added support for `!=` (not equal) version requirements, which match every version except the one defined, and are typically combined with other requirements, for example, `>=1.2, !=1.2.3`.
    - A partial requirement excludes every version with the defined parts, for example, `!=1.2` excludes both `1.2.0` and `1.2.9`.
    - Unlike other requirements, a `!=` requirement never allows pre-releases to match, even when it excludes a pre-release.
  - Added support for a 4th number (a revision) in semantic versions, requirements, and ranges, for example, `18.0.2.1`, `>=18.0.2.1`, and `18.0.2.*`. Calendar versions do not support a revision.
    - A version without a revision matches and orders like a revision of 0, but is not equal to one, so that `1.2.3` and `1.2.3.0` both remain as written.
    - A requirement without a revision matches any revision, for example, `=18.0.2`, `~18.0.2`, and `<=18.0.2` all match `18.0.2.1`, while `>18.0.2` does not. A version like `18.0.2` is still resolved exactly, so use `~18.0.2` or `18.0.2.*` to resolve the latest revision.
    - A caret requirement with a major, minor, and patch of 0 locks the revision, for example, `^0.0.0.4` only matches `0.0.0.4`, while `^0.0.3` matches `0.0.3.7`.
- **WASM API**
  - Added `Version.revision` and `Requirement.revision` fields, and `FormatOptions.include_revision` and `FormatOptions.pad_revision` fields.
  - Added a `FormatOptions.attach_prerelease` field, which formats the pre-release without separators (for example, `3.15.0rc2`), to convert a normalized version back into the tool's format.
  - Added a `MatchesRange` trait, implemented for `Range`, `Clause`, and `Requirement`, whose `matches_range` method returns true if two ranges share at least one version. Unlike checking each requirement of a clause with `matches_req`, all of them must be satisfied by the same version, so `>=1.2.3 !=1.2.3` does not overlap `<=1.2.3`.
  - Added a `HostEnvironment.details` field, with details about the host machine that further distinguish it from others with the same platform: the x86-64 microarchitecture level (`x64_level`, 1 to 4), the 32-bit ARM version (`arm_version`), and the Linux distribution (`distro`, from `/etc/os-release`, with its `id`, `id_like`, and `version_id`). The `id_like` list names the distributions it's derived from (for example, `rhel`, `centos`, and `fedora` on Rocky Linux), so plugins can match a derivative to a parent's build. Plugins can use these to choose a build without executing commands. It's `None` when `foreign` is true, or with older versions of proto, so plugins must fall back to a default build.
  - Added a `DownloadPrebuiltOutput.variant` field, which names the build that was chosen when a tool distributes more than one for the same platform (for example, `baseline`), and is recorded in the lockfile. The default build should not have a variant.
  - Added a `HostEnvironment.foreign` field, which is true when the plugin is targeting a platform other than the machine it's running on, like when locking other platforms with `proto lock --platform`. The `arch`, `os`, and `libc` fields describe the targeted platform, but executed commands (including PDK functions like `command_exists`) and environment variables still reflect the machine, so plugins should not use them to inspect the platform when `foreign` is true.
  - Added a `ParseVersionFileOutput.stop` field. When true and no version is returned, the plugin's remaining files in that directory are skipped, while parent directories are still checked. This is useful for tools where one config file takes precedence over another, even when it doesn't define a version.
  - Added an `ExecCommandInput.error_on_nonzero` field. When true, `exec` returns an error if the command exits with a non-zero code, which includes the exit code and stderr, instead of returning the output. Defaults to false, and `exec_captured` and `exec_streamed` still return the exit code in the output.
  - Added a `SendRequestInput.error_on_failure` field, which defaults to true, so `fetch` still returns an error if the response has a non-2xx status (like 404 or 500) or an empty body. When false, `fetch` returns the response instead, so plugins can check `status` themselves. `fetch_bytes`, `fetch_json`, and `fetch_text` still return an error.
  - Added `get_env_vars` and `set_env_vars` host functions, which get or set multiple environment variables on the host machine with a single call.
    - `get_env_vars` omits variables that are not set, so unlike `get_env_var`, a variable set to an empty value can be told apart from one that is not set.
    - `set_env_vars` appends to `PATH` instead of overwriting it, like `set_env_var`.
    - Added `get_host_env_vars` and `set_host_env_vars` functions to the PDK.
  - Added `BuildInstructionsInput.temp_dir`, `DownloadPrebuiltInput.temp_dir`, and `NativeInstallInput.temp_dir` fields, a temporary directory unique to the install (or download when locking), which is removed once it finishes. Pre-builts are also downloaded to this directory.
  - Added `headers` and `include_body` fields to the `LoadToolVersionsInput::Index` source. Headers are sent with the request, for example, to authenticate with a private registry. `include_body` returns the response body in a new `LoadToolVersionsOutput.body` field, for data other than versions, like aliases.
  - Updated `UnresolvedVersionSpec.to_partial_string` to return "latest" for `!=` requirements.
  - Updated `HostPlatform` to also parse the operating system first, in the format of `<os>-<arch>` or `<os>-<arch>-<libc>` (for example, `linux-x64-musl`). Platforms are still formatted with the architecture first.
  - Deprecated `ParseVersionFileInput.content` in favor of `path`, which plugins can use to read the file contents.

#### 🧩 Plugins

- Panics now report their message, instead of an `unreachable` WASM trap error.
- Version files are now read from their path, as the `content` input is deprecated.
- Versions are now loaded with proto's `load_tool_versions` host function, so another Git
  repository or index can be configured with `[tools.*.versions-source]`.

#### 🔩 Backends

- **asdf**
  - Versions with a 4th number, like `1.2.3.4`, are now listed, as proto supports a revision. They
    were skipped.
  - Improved the error when a tool is not in the asdf shortname index, to point to the `shortname` and `repository` settings.
  - Fixed the `latest` version resolving to a pre-release, as it was not set and proto used the highest version.
  - Fixed `bin/latest-stable` not receiving an (empty) filter query argument like asdf, which failed scripts that read `$1` (asdf-golang).
  - Fixed only the first `bin/list-bin-paths` directory being scanned for executables (asdf-golang's `go` was missing), and directories being returned as executables.
  - Fixed `.tool-versions` lines with fallback versions or extra whitespace failing to parse. The first version is used, and lines are also matched by the `shortname` setting.
  - Fixed `bin/exec-env` multi-line variables being split into bogus variables. The script is now always sourced with bash, like asdf.
  - Fixed `ASDF_CONCURRENCY` overriding the variable when already set in the environment.
  - Fixed a version file outside of the directories that proto can access panicking instead of returning an error.
  - Fixed a failed `nproc` or `sysctl` setting an empty `ASDF_CONCURRENCY`. It now falls back to 1.
- **cargo**
  - Updated `cargo-binstall` detection to also find the executable on `PATH`, not just in `CARGO_HOME/bin`.
  - Fixed the `latest` version resolving to a pre-release, as it was not set and proto used the highest version.
- **npm**
  - Fixed the `latest` version resolving to a pre-release when the `latest` dist-tag points to one. It now falls back to the highest stable version.
  - Fixed extensionless bins that are native binaries or non-Node scripts (like `esbuild` after its postinstall) being run with `node`/`bun`. The shebang is now checked.
  - Fixed the package's install scripts not running with npm v12, which blocks them by default. The package is now passed to `--allow-scripts`.
  - Fixed a cryptic JSON error when loading versions fails (for example, an unknown package). The npm/bun error is now shown.

#### 🛠️ Tools

- **bun**
  - `packageManager` (`bun@x`) in `package.json` now takes precedence over `engines.bun`, like
    setup-bun, as an exact version should win over a range.
  - The baseline build, for x64 CPUs without AVX2, is now chosen from the CPU level that proto
    provides, instead of running `grep` or `sysctl`, and is now also used on Windows and FreeBSD.
    It's recorded as the `baseline` variant in the lockfile, so machines with different CPUs no
    longer fail checksum verification. Locking another platform uses the default build.
  - `$BUN_INSTALL` is now used as-is for the globals directory when it already is a `bin` directory,
    instead of appending another `bin`.
  - Added support for FreeBSD (x64 and arm64), which Bun added in v1.3.14.
  - Fixed pinning when `.bumrc` or `.bun-version` exists, which overrode the `package.json` it wrote
    to. The existing version file is now updated (and removed when unpinning). `package.json` pins now
    only write `devEngines.runtime`, as also writing `devEngines.packageManager` turned another package
    manager's entry into a list.
  - Fixed pinning an alias, like `lts` or `latest`, writing it to `devEngines` in `package.json`, which
    only supports versions and ranges. It now errors instead.
  - Fixed a comment after the version in `.bun-version` or `.bumrc`, like `1.3 # stable`, failing
    to parse. Everything after `#` is now ignored.
  - Fixed Intel macOS machines without AVX2 (and x64 under Rosetta) installing a Bun build that
    crashes on start. They now install the baseline build, like Bun's own installer. Only affects
    versions before v1.4, where every x64 build became baseline.
  - Fixed globals directories not including `$BUN_INSTALL_BIN`, `$BUN_INSTALL/bin`, and
    `$XDG_CACHE_HOME/.bun/bin`, which `bun add --global` uses when set.
- **deno**
  - Installing on musl Linux (like Alpine) now errors, as Deno only publishes glibc builds. A glibc
    build was installed instead, which fails to run without a glibc compatibility layer.
  - Added `engines.deno` in `package.json` as a fallback for version detection, which Deno v2.9+
    also checks.
  - Added checksum verification for `canary` downloads.
  - Fixed pinning an alias, like `lts` or `latest`, writing it to `devEngines` in `package.json`, which
    only supports versions and ranges. It now errors instead.
  - Fixed building from source:
    - Linux always failed, as the `llvm.sh` script it ran must be run as root. `clang` and `lld` are
      now installed as system dependencies instead.
    - Python is no longer required, as Deno only uses it for running WPT tests.
    - The source is now the `deno_src.tar.gz` release asset, which includes the submodules that
      GitHub's tag archives lack.
  - Fixed a comment after the version in `.dvmrc`, like `2.9 # stable`, failing to parse.
    Everything after `#` is now ignored.
  - Fixed `.dvmrc` files written by dvm v1.8+ (`deno_version=<version>`) failing to parse.
  - Fixed the globals directory when `DENO_INSTALL_ROOT` ends with `bin`, which Deno v2.2.11+ uses
    as-is instead of its `bin` subdirectory. The same applies to `DENO_HOME`.
  - Fixed the build from source help links, which pointed to removed documentation pages.
- **go**
  - The `toolchain` line in `go.mod` and `go.work` now takes precedence over the `go` line when
    detecting a version, as Go runs at least that toolchain and would otherwise download it itself.
  - Added `activate_environment`, which sets `GOROOT` to the installed Go. An inherited `GOROOT` for
    another Go (set by goenv, for example) made builds fail with mismatched tool versions.
  - Removed `$GOROOT/bin` from the globals directories. It's a Go installation, not where `go install`
    writes, and was placed before this tool's `bin` on `PATH`, so moon ran that Go instead.
  - `$GOPATH` is now used as-is for the globals directory when it already is a `bin` directory,
    instead of appending another `bin`.
  - Added Linux riscv64, ppc64le and loong64, and FreeBSD arm64 support.
  - Fixed downloads of prereleases from 1.21 onward, like `1.27.0-rc1`, which used `go1.27.0-rc1`
    instead of Go's `go1.27rc1` file names.
  - Fixed building from source, which ran Go's entire test suite with `all.bash`, and then deleted
    everything except `bin`, which Go can't run without.
- **schema**
  - An `index-url` index of objects now fails when an object doesn't have the version key, instead
    of skipping it, as proto selects every object's version key.
  - `resolve.index_version_key` (format v2) and `resolve.manifest-version-key` (format v1) now accept
    a JSON path, like `releases[*].tag`, or `*~` for an index keyed by version. A plain key, like
    `version`, still selects that key of each object.
  - Added a `revision` group to version patterns, for a 4th version number. The default pattern now
    matches versions like `1.2.3.4`, which were skipped.
  - Fixed an override's `range` matching a requested range with a `!=` requirement, when no version
    satisfies both, for example `<=1.2.3` and `>=1.2.3, !=1.2.3`.
  - Fixed a version pattern without a capture group panicking, which surfaced as an unclear WASM
    error. It now errors with how to fix the pattern.
  - Fixed a format v1 canary with its own `download-url-canary` using the stable `checksum-url` (with
    `canary` as the version), which doesn't exist. The checksum is now skipped, unless
    `checksum-url-canary` is configured.
  - Fixed comments in version files, like `1.4 # stable`, failing to parse. The first line with a
    version is now used, and everything after `#` is ignored.
  - Fixed the `latest` version resolving to a pre-release or a version with build metadata, when configured as such. It now falls back to the highest stable version.
  - Fixed the `year`, `month`, and `day` version pattern groups being ignored, unless a `major` group was also matched.
  - Fixed a single version with leading zeros, like `2024.01.05`, failing to load all versions. Leading zeros are now removed, for example `2024.1.5`.
  - Fixed `{download_file}` not being replaced in the format v1 `checksum-url` setting.
  - Fixed the checksum file being named `CHECKSUM.txt` when the format v1 `checksum-file` setting is not configured, which failed to detect the algorithm of files like `.minisig` and `.sha256`. The name is now extracted from the checksum URL.
- **java**
  - Removed the `debian`, `graalvm-ce20`, and `zulu-prime` distributions, which foojay no longer
    lists or returns packages for.
  - The default distribution is now `temurin` instead of `openjdk`, which applies to versions without a
    vendor, like `21`. jdk.java.net's `openjdk` builds stop receiving updates 6 months after a release,
    so `21` resolved to 21.0.2 from January 2024. Use `openjdk-21` to keep the previous behavior.
  - Versions with a 4th number, like `18.0.2.1`, now use proto's revision support, instead of
    encoding it into the pre-release (`18.0.2-v1`), including those in `.sdkmanrc`. Existing pins
    with the encoding still resolve, to the revision.
  - Fixed Linux ppc64 requesting big-endian builds, which most vendors don't publish, instead of the
    little-endian (`ppc64le`) builds that Linux uses.
  - Fixed comments in `.java-version`, like `21 # LTS`, failing to parse. Everything after `#` is
    now ignored.
  - Fixed versions without build metadata, like `temurin-21.0.11` or `21.0.2` in `.java-version`,
    failing to resolve, as every listed version has one (`21.0.11+10`). They now match any build.
  - Fixed `.sdkmanrc` parsing:
    - Supports SDKMAN's newer identifiers, like `21.0.13.0+9-tem`, which failed to parse.
    - Supports the `jbr` (JetBrains) vendor.
    - Ignores comments and whitespace, like SDKMAN does.
  - Fixed legacy `1.x` versions in `.java-version`, like `1.8`, which never resolved.
  - Fixed installs of SapMachine and Tencent Kona failing checksum verification, as proto can't detect
    the algorithm of SapMachine's checksum files, nor verify Kona's md5 checksums.
  - Fixed versions that require a login to download, like Oracle JDK 17.0.13 and later, being listed
    and installed with an empty URL.
  - Removed `$JAVA_HOME/bin` from the globals directories. It's another JDK, not where globals are
    installed, and was added to `PATH`.
- **moon**
  - The `canary` version now errors. moon stopped publishing canary builds in v2, and the old `canary`
    release on GitHub only has a moon v1 build from December 2025, which was installed instead.
  - `moon upgrade` is no longer blocked by proto. moon v2.2.2+ detects that proto installed it, and
    upgrades with `proto install moon latest --pin local`.
  - Fixed building moon v1 from source, which tried to build a `moonx` binary that only exists in v2.
  - Fixed building moon v2.2+ from source without `protoc`, which it requires. It's now installed with
    apt or Homebrew when missing.
  - moon v2.0 and v2.1 now error as unsupported on macOS x64, instead of failing to download a build
    that was never published.
- **node**
  - Added Linux ARMv6 support (like the Raspberry Pi Zero and 1), which proto detects. It installs
    `armv6l` builds (unofficial builds from v12 to v22), instead of ARMv7 builds that can't run.
    v23 and later have no ARMv6 builds.
  - Added Linux riscv64 and loong64 support, using [unofficial builds](https://github.com/nodejs/unofficial-builds).
  - Windows arm64 now uses x64 builds (through emulation) for versions before v20, which have no arm64 builds.
  - Fixed pinning an alias, like `lts` or `latest`, writing it to `devEngines` in `package.json`, which
    only supports versions and ranges. It now errors instead.
  - Fixed building from source:
    - The built `node` was never found, as it stayed in the source's `out/Release` directory. Builds
      are now installed like the pre-built archives, including npm and corepack.
    - macOS forced GCC 12 (`CXX=g++-12`), while Node.js requires the Xcode toolchain. Linux now uses
      the default compiler (or `CXX` when set), as `g++-12` was only installed with apt, and failed
      elsewhere.
    - Python is now required as `python3`, which Node.js' `configure` uses.
  - Fixed a comment after the version in `.nvmrc` or `.node-version`, like `20 # LTS`, failing to
    parse. Like nvm, everything after `#` is now ignored.
  - Updated the `latest` version to never be a pre-release or contain build metadata.
  - Fixed `.nvmrc` and `.node-version` files containing `lts/*` or `lts-*` failing to parse. They now
    resolve to the latest LTS, like nvm and fnm.
  - Fixed Linux arm64 installing x64 builds for versions before v16, which can't run. Only macOS
    (through Rosetta) uses x64 builds for those versions.
  - Fixed musl Linux on architectures other than x64 and arm64 installing glibc builds, which can't
    run. It now errors, as no musl builds exist for them.
  - Fixed `canary` on musl Linux downloading from the unofficial builds host, which doesn't have the
    official nightly it resolved.
  - Fixed `bundled-npm` installing the npm bundled with the Node.js version configured in the working
    directory, instead of the version that was just installed.
  - Fixed an empty nightly index, or an empty version in an index, panicking instead of returning an error.
  - Fixed a failed install of the bundled npm being ignored. It now logs a warning.
- **npm, pnpm, yarn, nub**
  - Added Linux s390x, ppc64, and riscv64, and FreeBSD x64 support for pnpm v12.4+, which were only
    supported by pnpm v11 and below.
  - Added `$NPM_CONFIG_PREFIX` (npm) and `$YARN_PREFIX` (Yarn) to the globals directories.
  - `latest` for Yarn now follows `@yarnpkg/cli-dist`'s latest version, instead of being fixed to v4.
  - `$PREFIX`, and `$PNPM_HOME` for pnpm v11+, are now used as-is for the globals directories when
    they already are a `bin` directory, instead of appending another `bin`.
  - Added a `nubr` executable for Nub v0.9.3+.
  - Added Windows x64 support for Yarn v6 (from `6.0.0-rc.23`).
  - Fixed pinning an alias, like `latest`, writing it to `devEngines` in `package.json`, which only
    supports versions and ranges. It now errors instead.
  - Fixed the `latest` version resolving to a pre-release when the npm `latest` dist-tag points to one. It now falls back to the highest stable version.
  - Fixed the `nubx` shim running `nub` instead of `nubx`.
  - Fixed the `node-gyp` executable pointing to a non-existent `.cmd` file on Windows.
  - Fixed global directories for pnpm v11+, which links global bins into `$PNPM_HOME/bin`, and Nub v0.9+, which links them into `~/.local/bin` (or `$XDG_BIN_HOME`).
  - Fixed npm global directories on Windows, where bins are linked directly into the prefix.
  - Fixed `shared-globals-dir` for pnpm v10 and below, which ignore `pnpm_config_*` environment variables. They now receive `npm_config_global_dir` and `npm_config_global_bin_dir`.
  - Fixed Yarn v6 on macOS x64 attempting a download that doesn't exist, instead of failing as unsupported.
  - Fixed the archive prefix for Yarn v0 versions.
  - Fixed an empty version in the Node.js index panicking while inferring the npm version.
- **python**
  - Added uv's `.python-versions` file to version detection, after `.python-version`.
  - Added `$PYTHONUSERBASE/bin` as a globals directory on Unix, which is where `pip install --user`
    writes when the user base is overridden. When it already is a `bin` directory, it's used as-is.
  - Added `git`, `bash`, and `libzstd-dev` to the build from source system dependencies, as suggested
    by pyenv. Without them, Alpine couldn't run `python-build`, and Debian/Ubuntu built 3.14+ without
    the `compression.zstd` module.
  - Fixed free-threaded and debug builds in `.python-version`, like `3.13t` or `3.13+freethreaded`
    (written by `uv python pin`), installing the standard build or failing to parse. They're now
    ignored with a warning, as only standard builds are available.
  - Fixed 32-bit ARM Linux installing the soft-float (`gnueabi`) build, which hard-float distros,
    like Raspberry Pi OS, can't run. The hard-float (`gnueabihf`) build is now preferred.
  - Fixed a comment after the version in `.python-version`, like `3.13 # stable`, failing to
    parse. Everything after `#` is now ignored.
  - Fixed `.python-version` files failing to resolve when they contain comments or several versions
    (one per line, as written by pyenv), in which case the first is used, or a CPython prerelease,
    like `3.15.0rc2`. Files for other implementations, like `pypy3.10-7.3.12`, or `system`, are now
    ignored with a warning instead of failing.
- **poetry**
  - Git tags that aren't versions are now skipped when loading versions, instead of failing.
  - A `requires-poetry` in `pyproject.toml` that can't be parsed is now logged at the debug level,
    instead of with a warning.
  - Fixed the post-install hook writing `virtualenvs.use-poetry-python` to the global Poetry config
    for Poetry 2, overriding the user's own choice, when it's already the default. Only Poetry
    1.2-1.8 is still configured.
  - Fixed the installer script being reused until Poetry is uninstalled. It's now fetched for every
    install.
  - Fixed a `requires-poetry` that can't be translated, like `~=2`, failing version detection. It's now
    ignored with a warning.
  - Fixed comments in `.poetry-version`, like `2.1.1 # stable`, failing to parse. Everything
    after `#` is now ignored.
  - Fixed installing prereleases, like `1.2.0-rc2`, which the installer rejected as it only accepts
    PyPI's `1.2.0rc2` form.
  - Fixed the post-install hook running whichever `poetry` was on `PATH` instead of the version that
    was just installed. Without proto's bins on `PATH` (a fresh CI machine, for example) the install
    failed, and through a shim it configured another version, or nothing when no version was pinned.
  - Fixed `~=X.Y` in `requires-poetry` only allowing `X.Y.*`. Per PEP 440 it allows `X.*`, so `~=2.1`
    now resolves to the latest 2.x.
  - Fixed `==X.Y` in `requires-poetry` resolving to the latest `X.Y` patch, instead of `X.Y.0`. Short
    versions are now zero-padded, as PEP 440 compares them.
  - Fixed `!=` in `requires-poetry` failing version detection. It's now converted to a proto `!=`
    requirement, for example, `>=2.0, !=2.1.0`.
  - Install failures now include the installer's output, instead of an empty error.
  - Fixed a failed `poetry config` in the post-install hook being ignored. It now logs a warning.
- **uv**
  - `~=X.Y` in `required-version` now allows any `X.*` from `X.Y`, as PEP 440 and uv define it. For
    example, `~=0.5` resolves to the latest 0.x, instead of the latest 0.5.x.
  - A `uv.toml` without a `required-version` now stops detection in its directory, as uv ignores
    `[tool.uv]` in a `pyproject.toml` next to it.
  - Added Windows arm64 and x86, and Linux x86, arm, ppc64le, s390x, and riscv64 support.
  - Fixed `uv self update` not being blocked, as `uv self upgrade` was blocked instead.
  - Fixed exact versions in `required-version`, like `==0.5`, `0.5`, or `===0.5.0`, resolving to the
    latest 0.5 patch instead of 0.5.0, which uv then refused to run. Short versions are now
    zero-padded, as PEP 440 compares them, which also applies to `<=`.
  - Fixed `!=` in `required-version` failing version detection. It's now converted to a proto `!=`
    requirement, for example, `>=2.0, !=2.1.0`.
- **ruby**
  - Fixed `.ruby-version` files with the `ruby-` prefix (written by RVM, and accepted by rbenv and
    chruby) failing to resolve, like `ruby-3.4.5`. Files for other engines, like `jruby-9.4.5.0`, are
    now ignored with a warning instead of failing.
- **rust**
  - `$CARGO_INSTALL_ROOT` and `$CARGO_HOME` are now used as-is for the globals directories when they
    already are a `bin` directory, instead of appending another `bin`.
  - Added a warning when a toolchain file uses a partial version like `1.80`, which rustup installs as a
    separate toolchain from proto's.
  - Fixed comments in a legacy `rust-toolchain` file, like `1.80.0 # MSRV`, failing to parse.
    Everything after `#` is now ignored.
  - Fixed `rust-toolchain.toml` taking precedence over `rust-toolchain` when both exist. Rustup uses
    the legacy file, so proto now does too.
  - Fixed a legacy `rust-toolchain` file with TOML content failing to parse.
  - Fixed Windows ARM64 downloading the x64 `rustup-init`.
  - Fixed failed `rustup` commands being ignored, which reported toolchains as installed or
    uninstalled when they weren't. They now return an error.
- **swift**
  - The `swift-tools-version` in `Package.swift` is now a minimum requirement (`>=5.9`) instead of a
    caret range (`^5.9`), as it declares the oldest toolchain that can build the package, and newer
    toolchains build older manifests. Pin a version in `.swift-version` to stay on a major version.
  - When `linux-platform` isn't configured, the Linux distribution is now detected from
    `/etc/os-release`, like swiftly, instead of always using `ubuntu-24.04`. Other distributions were
    installing an Ubuntu toolchain that can fail with missing or mismatched libraries. Unsupported
    distributions still fall back to `ubuntu-24.04`, with a warning.
  - Added `debian-13`, `redhat-ubi-10`, and `ubuntu-26.04` Linux platforms, available from Swift 6.4.
  - Fixed a lockfile shared by machines with different Linux distributions failing checksum
    verification, as each downloads a different toolchain. Distributions other than `ubuntu-24.04`
    are now recorded as a variant in the lockfile (for example, `debian-12`).
  - Fixed comments in `.swift-version`, like `6.1.2 # stable`, failing to parse. Everything after
    `#` is now ignored.
  - Fixed downloads of 6.4.0 and later `.0` releases, which Swift.org names `swift-6.4.0-RELEASE`
    instead of `swift-6.4-RELEASE`.
  - Fixed the globals directory, which pointed at the toolchain's own `usr/bin` instead of
    `~/.swiftpm/bin`, where `swift package experimental-install` writes executables.
  - Fixed `Package.swift` version detection, which failed on trailing settings like
    `// swift-tools-version: 6.3;(experimentalCGen)`, and ignored the spacing and casing that SwiftPM
    allows, like `//swift-tools-version:5.10`.
- **zig**
  - `minimum_zig_version` in `build.zig.zon` now resolves within its minor version (`~0.14.0`) instead
    of to any newer version (`>=0.14.0`), as Zig changes APIs between minor versions. A 0.14 project
    was installing the latest Zig, which fails to build it. setup-zig, anyzig, and zvm install the
    exact version, while this also allows newer patches.
  - A `master` version that can't be parsed is now skipped, instead of failing to load versions.
  - Fixed comments in `.zig-version` and `.zigversion`, like `0.15.2 # stable`, failing to parse.
    Everything after `#` is now ignored.
  - Fixed the `master` alias (`proto install zig master`, or `master` in `.zig-version`) failing to
    resolve, as the master build wasn't in the version list.
  - No longer creates a `~/.proto/bin/zig.exe` on Windows. It's a copy of the executable, which can't
    find Zig's `lib` directory and fails on every run. Use the `zig` shim instead.
- **zls**
  - `minimum_zig_version` in `build.zig.zon` now resolves to a ZLS within the same minor version
    (`~0.14`) instead of any newer version (`>=0.14`), matching the Zig plugin.
  - Fixed comments in `.zig-version` and `.zigversion`, like `0.15.2 # stable`, failing to parse.
    Everything after `#` is now ignored.
  - Removed the archive prefix from downloads, as ZLS archives have no top-level directory.
  - Fixed partial versions and aliases in Zig version files, like `0.15` or `latest` in
    `.zig-version`, failing to parse and stopping ZLS from installing.

#### 🐞 Fixes

- Fixed the `latest` alias resolving to a pre-release when a plugin doesn't define it. It now resolves to the highest version that isn't a pre-release.
- Fixed aliases that point to an exact version that the plugin doesn't list in its versions (for example, Zig's `master` pointing to a dev build) failing to resolve. These versions are now added to the list, so they also appear in `proto versions`.
- Fixed version detection failing when a plugin reads a version file through `ParseVersionFileInput.path`, and the file is in a directory that plugins cannot access, like a parent of a working directory that's outside of the home directory. Plugins are no longer asked to parse these files, so they are skipped during detection.
- Fixed scoped requirements with an operator other than `~` or `=` (for example, `<next-12`) resolving to an alias of the same name (`next-12`), which could select a version that the requirement excludes.
- Fixed requirements with both an operator and a wildcard (for example, `>=*`) being formatted without the wildcard, which could not be parsed again.
- Fixed the built-in schema plugin (`internal-schema`), which powers TOML, JSON, and YAML plugins, ignoring an override in `[plugins.tools]`.
- Fixed tool requirements not being met by a `PROTO_<TOOL>_VERSION` environment variable, which failed the Node.js plugin's `bundled-npm` install when Node.js was only pinned in a version file like `.nvmrc`.
- Fixed requirements on backend tools (for example, `npm:tsx`) being ignored when ordering installs, as they were matched by identifier only.
- Fixed `proto mcp`'s install tool not checking requirements.
- Fixed tools without a primary executable (for example, `asdf:golang`, which provides `go` and `gofmt`) failing to run any of their executables with `proto run --exe`, shims, `proto exec`, and `proto activate`.
- Fixed `proto plugin info` not supporting tools with a backend (for example, `proto plugin info asdf:golang`), and not displaying their inventory. The JSON output includes a new `context` field.
- Fixed `proto run`, `proto exec`, `proto shell`, `proto bin`, and shims logging at the `info` level by default instead of `warn`, which wrote log lines to the stderr of the tool being executed. `proto completions` no longer logs by default. An explicit `--log` or `PROTO_LOG` still takes precedence.
- **WASM API**
  - Fixed paths on Windows hosts, as WASI only treats `/` as a separator. `to_real_path` returned mixed separators (for example, `C:\Users\me/.proto`), and `VirtualPath::create` failed for real paths within a virtual directory. Real paths in WASM now only use `/`.

#### ⚙️ Internal

- Updated wasmtime to v49 (from 43).
- Updated Rust to v1.100.0.
- Updated dependencies.

## 0.63.2

#### 🛡️ Security

- Distrusted the 8 compromised eMudhra intermediate CA keys, and removed the "emSign ECC Root CA - G3" root from our bundled root certificates. Previously, anyone in a position to intercept a connection could use these keys to forge a certificate for any host, and proto would accept it on Linux, and on all platforms for plugins that make requests through Extism's built-in HTTP functions.
  - Hosts with certificates that chain to "emSign ECC Root CA - G3" will now fail TLS verification.
  - Requests to OCI registries on Linux still rely on the system certificate bundle, so update your `ca-certificates` package.

#### 🚀 Updates

- Improved download throughput on high-latency connections by increasing the HTTP/2 flow-control windows. Previously, a single download over HTTP/2 was capped at about 2 MiB per round trip.
  - Over a local link with 200ms or 400ms of added latency, a 64 MB download is about 5x faster (from 9 to 47 MB/s at 200ms).

#### 🐞 Fixes

- Fixed Git sources (for backends and build from source) failing to check out a `reference` that is not the default branch, like a tag, as the shallow clone did not fetch it.

## 0.63.1

#### 🚀 Updates

- Improved our atomic file writing implementation.
- Improved the performance of concurrent plugin calls. Cached function outputs and function existence checks are now read with a shared lock, instead of an exclusive one, so many concurrent calls to the same plugin no longer serialize on the cache. Under heavy CPU contention, this serialization could stall all calls for seconds.
  - With 100 concurrent tasks calling the same plugin, cached calls are 45-76% faster (up to 4x the throughput). Under CPU contention, they are 31-66% faster, and the slowest samples dropped from up to 25ms to around 1ms.
  - In moon's 1000 project graph benchmark under CPU contention, the slowest builds dropped from up to 500ms to 310ms, and builds that took over 2x the median dropped from 11 to 1 (across 400 builds).

#### ⚙️ Internal

- Added benchmarks for concurrent plugin calls (`cargo bench -p warpgate`).
- Plugin loading and system dependency builds no longer hold an internal map lock while waiting for another load or build to finish, which blocked unrelated plugins or package managers that shared the same map bucket.
- Updated dependencies.

## 0.63.0

#### 🛡️ Security

- Local `.prototools` configs must now be trusted before their security-sensitive settings are applied. Previously, any config, for example one in a freshly cloned repository, could execute arbitrary code on the host as soon as its directory was entered with shell activation, through environment variables (like `BASH_ENV` or `PROMPT_COMMAND`), shell aliases, or plugins.
  - Security-sensitive settings are `[env]` (including `.env` files), `[shell]`, `[plugins]`, `[backends]`, `[tools.*]` (except `aliases`), the `proto` version pin, and all `[settings]` except `detect-strategy`, `lockfile`, `pin-latest`, and `telemetry`.
  - Version pins for built-in tools (and the `npm` and `cargo` backends), version aliases, and the remaining settings are always applied. Pins for other tools also require trust, as loading them downloads and executes a third-party plugin (from the community registry, or an asdf plugin).
  - User (`~/.prototools`) and global (`~/.proto/.prototools`) configs are always trusted.
  - All configs are trusted in CI, and within the directories listed in the `PROTO_TRUSTED_PATHS` environment variable. CI is detected from the `CI` environment variable (or a CI provider's variables), so avoid setting it in your shell profile.
- `proto install --immutable-lockfile` (and `PROTO_IMMUTABLE_LOCKFILE`) now errors when the lockfile only has a record for a version from other operating systems or architectures. Previously, the version was inherited from that record, and since the other platform's checksum is not valid here, the download was installed without being verified against the lockfile.
  - Run `proto install` without `--immutable-lockfile` on each platform to record its checksum. Installs without `--immutable-lockfile` still inherit the version locked by another platform.

#### 🚀 Updates

- Added unstable Kotlin support: `proto install kotlin`. Requires a Java runtime, which can be installed with `proto install java`.
- Added a `closest` pin location, which targets the closest directory with a `.prototools`, starting from the current directory and traversing upwards. When none is found, the current directory is used. Directories with only an environment config (`.prototools.<env>`), and the user (`~/.prototools`) and global (`~/.proto/.prototools`) configs, are never targeted.
  - This is now the default location for `proto pin`, `proto unpin`, `proto alias`, `proto unalias`, `proto plugin add`, `proto plugin remove`, and `proto install --pin`, instead of `local`. Pass `--to local` (or `--from local`) for the previous behavior.
  - The `install` MCP tool now pins to the closest config as well.
- Added `proto trust [path]` and `proto untrust [path]` commands, where the path is a config file, or a directory (including its sub-directories), either absolute or relative to the current directory. Defaults to the current directory.
  - Trust is not affected by changes to the configs.
  - When proto adds security-sensitive settings to a config that had none, like `proto plugin add`, the config is trusted.
- Added a `trust` target to `proto clean`, which removes trust records for config files and directories that no longer exist, so a repository cloned later at the same path is not trusted. Also included in the default `all` target.
- Updated `proto status` and `proto diagnose` to report untrusted configs, and `proto diagnose` to warn when every config is trusted because a CI environment was detected in an interactive terminal.
- Updated `proto activate` to warn about untrusted configs once per shell session. Other commands warn about them too, except tool commands (`run`, `exec`, `bin`, `shell`), which are executed by scripts and editors.
- Added a `libc` field to `.protolock` records created on Linux (`gnu` or `musl`), so that machines with different libcs (for example, Alpine and Debian) no longer share a record, and fail each other's checksum verification.
  - Existing records without a `libc` continue to match every libc, and are backfilled with the current libc on the next install that updates the record.
  - When only another libc has locked a version, the version is inherited like it is for other operating systems and architectures, or errors with `--immutable-lockfile`.
- **WASM API**
  - Updated the `load_git_tags` PDK function to return an error, which includes the exit code and stderr of `git ls-remote`, when the tags fail to load, instead of an empty list. Previously, the cause (like an unreachable remote, or an unaccepted Xcode license on macOS) was hidden behind a misleading "Failed to resolve version" error, and previously cached versions were not used as a fallback.
    - Plugins that should continue without the tags must now handle the error, for example with `.unwrap_or_default()`.
  - Added a `HostPlatform` type, which represents an architecture, operating system, and libc, and can be parsed from `<arch>-<os>[-<libc>]` (for example, `arm64-linux-musl`) or a Rust target triple (for example, `aarch64-unknown-linux-musl`).
  - Updated `HostLibc` to deserialize unsupported values as `unknown`, instead of failing, so that plugins built with this version continue to work when a future version of proto adds a libc.
  - Updated the `ConfigBuilder::host` test utility to require a `HostPlatform`, instead of an operating system and architecture, so that the libc can be configured. For example, `.host(HostPlatform::parse("x64-linux-musl")?)`. The libc is no longer detected from the current machine, and defaults to `gnu` for Linux.

#### 🧩 Plugins

- **Schema (config based)**
  - Added a new v2 schema format, enabled with `format = "2"`. Settings mirror proto's plugin API types, and support version specific `[[overrides]]`.
  - Secondary executable paths now support tokens (`{version}`, etc), like the primary executable.
  - Fixed a configured `latest` alias being replaced with the highest stable version.

#### 🐞 Fixes

- Fixed a regression where `proto outdated` would report an installed version as the newest, when it satisfied the configured version's range, instead of the newest available version.
- Fixed `proto install` failing to resolve version aliases defined in config (`[tools.*.aliases]`).
- Fixed plugin downloads (from OCI registries, GitHub, and URLs) failing with "An internet connection is required" when the hosts used to detect an internet connection were unreachable or slow, but the plugin's source was reachable. The download is now always attempted, and the internet connection check is only used to explain a failed download, which now also includes the underlying error.

#### ⚙️ Internal

- Updated `schema_tool` to v0.19.0.
- Updated Rust to v1.99.0.
- Updated dependencies.

## 0.62.3

#### 🚀 Updates

- Updated `proto versions` to accept any version specification as the filter, instead of only a requirement.
  - Ranges show every matching version, for example `proto versions node "^20 || ^22"`.
  - Fully-qualified versions and `canary` only show themselves. Previously a version like `20.1.0` was treated as the requirement `~20.1.0`.
  - Aliases only show the version they resolve to, for example `proto versions node latest`.
- Updated versions, requirements, and ranges to be ordered semantically across the board.
  - Calendar and semantic versions are now compared by their numbers, instead of all calendar versions ordering before semantic versions. This affects which version is the highest when a tool publishes both kinds.
  - Requirements and ranges are now compared by the versions they match, instead of by their string. This may reorder the records in `.protolock` files.

#### 🐞 Fixes

- Fixed a regression where `proto run` would not track usage, set version environment variables, or run pre-run hooks for a tool version it had just auto-installed, preventing that version from being cleaned when no longer used.
- Fixed scoped versions failing to parse as the bounds of a range, for example `temurin-17.0.1 - temurin-21.0.0`.

#### 🔩 Backends

- **npm**
  - Fixed loading versions failing with npm v12, as `npm view --json` now wraps objects in an array.

#### 🛠️ Tools

- **Deno**
  - Added `package.json` `devEngines.runtime` support for version detection, pinning, and unpinning.
- **yarn**
  - Fixed Yarn v6 downloads on glibc Linux by always using the musl build.

#### ⚙️ Internal

- Added a `MatchesRequirement` trait to `version_spec`, which checks whether a range overlaps a requirement.
- Updated dependencies.

## 0.62.2

#### 🚀 Updates

- Added a `--no-builds` option to `proto versions`, to hide build versions (trailing `+`) from the list.
- Added a `user-agent` setting to `[settings.http]`, which overrides the user agent that proto sends with each HTTP(S) request.

#### 🐞 Fixes

- Fixed lockfile records only applying to the operating system and architecture that created them. A resolved version applies to every machine, so when the lockfile has no record for the current platform, the version is now inherited from a record created by another platform, and only the platform specific data (like the checksum) is discarded.
  - This unblocks a version bump authored on one platform from passing an `--immutable-lockfile` install on another, which previously failed with "Lockfile is immutable, but is missing a record".
  - Pass `--update-lockfile` to resolve a fresh version instead of inheriting the locked one.
- Fixed an issue with Nu shell activation hooks where we would string match a non-string value.

#### 🛠️ Tools

- **Python, Ruby**
  - Updated pre-builts to reference our new APIs: https://registry.moonrepo.app/releases/python and https://registry.moonrepo.app/releases/ruby
  - Added a new config setting `use-latest-build`, that will resolve a version to use the latest available build (trailing `+`) when one exists, and no build was provided in the original version. Builds are unofficial.

#### ⚙️ Internal

- Updated dependencies.

## 0.62.1

> Release failed to create on GitHub, moved the changes above.

## 0.62.0

#### 💥 Breaking

- Renamed the functions that the `proto activate` hook defines, from `_proto_activate_hook` and `_proto_deactivate_hook`, to `proto_activate` and `proto_deactivate`.
- Updated the generated Nushell code to be consumed with `source` instead of `use`, as the appended `proto_activate` call stages the initial activation, which the first prompt applies. If you saved the output to a file, regenerate it and update your `config.nu`:

  ```nushell
  proto activate nu | save --force ($nu.default-config-dir | path join "proto-hook.nu")
  # In config.nu, replace `use proto-hook.nu` with:
  source proto-hook.nu
  ```

- Updated the JSON output of `proto activate` to return `PATH` as a `paths` list, instead of a pre-joined `path` string. Nushell models `PATH` as a list, and would otherwise lose its path semantics.

#### 🚀 Updates

- Added unstable Zig (and ZLS) support: `proto install zig`.
- Added automatic plugin resolution for tools in the official [community plugins](https://github.com/moonrepo/community-plugins) registry. Community tools can now be used by ID without first configuring a plugin locator.
  - Set `community-tools = false` in `[settings]`, or `PROTO_COMMUNITY_TOOLS=false`, to disable this behavior.
- Added `proto activate` support for the following shells: `ash`, `dash`, `sh`, `powershell` (5.1+), `xonsh`
- Added a new `proto deactivate` command, that turns off a previous activation for the current shell session, by unsetting environment variables, removing shell aliases, and removing the injected `PATH` entries.
  - The activation hook now also defines a `proto_deactivate` function, which runs the command, unregisters the hook, and removes both functions. Re-activate by evaluating `proto activate` again.
  - In Nushell, the teardown is staged like every other statement, so it applies on the trigger that follows the call, instead of immediately.
- Updated `proto activate` workflows to also trigger on prompt changes, so that configuration changes in the current directory are reflected.
  - Applied to the following shells: `elvish`, `fish`, `nu`, `pwsh`, `xonsh`, `zsh`
  - If you notice any performance regression, please report it to us!
- Updated `proto activate` to no longer remove `PATH` entries that were inherited from outside of the activation, even when the same directory is being activated. This keeps `~/.proto/shims` and `~/.proto/bin` on `PATH` after deactivating, when a shell profile had already added them.
- Updated `proto activate nu` to apply our shell syntax like every other shell, instead of a JSON payload. Nushell has no runtime `eval`, so its hook stages the statements in a file and applies them with `source`, which delays each application to the next prompt. The JSON output remains available for tooling.

#### 🐞 Fixes

- Fixed `[shell.aliases]` not being applied in Nushell and Elvish.
  - Nushell can only define an alias when code is parsed, which its previous hook had no way to reach.
  - Elvish evaluates our statements in a restricted namespace, so a defined alias was discarded as soon as it returned. Aliases now also receive arguments, but are only available in an interactive session.
- Fixed Elvish activation breaking for the rest of the session after leaving a directory that configured `[shell.aliases]`, as removing the alias failed to compile, which aborted every other statement alongside it.
- Fixed `[env]` variables failing to apply in Murex and PowerShell, as the values were not quoted, and both shells parse the right side of an assignment as an expression.
- Fixed Nushell not unsetting a previous directory's `[env]` variables when changing directories, as the activation was not tracking what it applied.

#### ⚙️ Internal

- Updated dependencies.

## 0.61.3

#### 🐞 Fixes

- Fixed `proto outdated --update` not writing any versions when the reporter format is JSON or NDJSON, which is enabled with `--json`/`--reporter`, and detected automatically within AI agent environments.
- Fixed `proto outdated --update` not writing any versions when not running in a terminal, as the confirmation prompt could never be answered. The `--update` flag is now the confirmation in this situation.
- Fixed `proto outdated --update` reporting a successful update when no versions were actually written. We now warn and list the tools that were skipped.
- Fixed `proto run`, `proto exec`, and `proto shell` writing proto's own output to stdout, which corrupts the output of the tool being ran. Errors (including the NDJSON error record in AI agent environments), auto-install messages, and install progress are now written to stderr, leaving stdout to the tool.

#### ⚙️ Internal

- Updated dependencies.

## 0.61.2

#### 🐞 Fixes

- Fixed the NDJSON output banner being displayed for tool executions.
- Fixed scoped version requirements, like `next-12`, not resolving to an alias of the same name, and instead being treated as a requirement, like `~next-12`.
- Fixed version resolving hard failing when a tool's available versions could not be loaded, typically from a transient network failure. We now fallback to the previously cached versions, even when they have expired, and log a warning.

#### 🛠️ Tools

- **Node**
  - Added a `dist-url-unofficial` setting, for downloading [unofficial builds](https://github.com/nodejs/unofficial-builds), like musl.
  - Added an `index-url` setting, for loading available versions from a mirror.
  - Updated `dist-url` and `index-url` to support a `{channel}` token, which is replaced with `release`, or `nightly` for canary versions.

## 0.61.1

#### 🛠️ Tools

- **Bun**
  - Added support for Windows arm64, which Bun added in v1.3.10.
  - Added support for musl based Linux, which Bun added in v1.1.35. Older versions
    will now error instead of installing a glibc build that can't run.
  - Fixed the Windows support check, which would exclude future major versions,
    like v2.0.

#### ⚙️ Internal

- Updated dependencies.

## 0.61.0

#### 💥 Breaking

- **Lockfiles**
  - Added support for environment scoped lockfiles. When `PROTO_ENV` is set, a `.prototools.<env>` config is now locked to a sibling `.protolock.<env>` lockfile, instead of sharing the directory's `.protolock` with the base `.prototools` config.
    - Each lockfile only tracks tools with versions defined in its own config. A version overridden by an environment config is tracked in `.protolock.<env>`, while versions inherited from `.prototools` remain in `.protolock`. Ad-hoc installs are tracked by the base `.prototools` config.
    - Environment configs inherit the `settings.lockfile` setting from the `.prototools` config in the same directory, but can override it. Lockfiles for inactive environments are never loaded or modified.
    - Records for environment specific versions that were previously written to `.protolock` are no longer used, and will be re-created in `.protolock.<env>` on the next install.

#### 🚀 Updates

- Added unstable Swift support: `proto install swift`.
- Increased the plugin cache duration from 30 days to 180 days (6 months) because of GitHub's unreliability.
- **Checksums**
  - Added support for verifying prebuilt downloads with GPG detached signatures (`.sig` and `.asc`) provided through `checksum_url`, using the plugin-provided `checksum_public_key`.
    - Public keyrings may contain multiple certificates in a single armored block or multiple concatenated armored blocks.
    - Signature files may contain multiple binary signatures, multiple signatures in one armored block, or multiple concatenated armored blocks. Verification succeeds when any signature matches a trusted key.
    - GPG verification streams the artifact from disk in a blocking worker and records only the verified signer fingerprint and artifact SHA256 in lockfiles, instead of the armored public keyring.
- **Lockfiles**
  - Added an `--immutable-lockfile` flag to `proto install` (and a `PROTO_IMMUTABLE_LOCKFILE` environment variable) that treats the lockfile as read-only. Versions are resolved from existing lockfile records, and the lockfile is never created, updated, or pruned.
    - If a tool being installed has no matching record, the install fails instead of resolving a fresh version, which is useful for reproducible installs in CI.
    - This flag cannot be combined with `--update-lockfile` or `--pin`.
  - Updated `proto pin` and `proto unpin` to always keep the lockfile of the modified config in sync, even when another config (like an environment config) takes precedence for the tool.
  - Updated `proto install --pin` to track the record of the installed version in the lockfile of the pinned config, even when another config (like an environment config) takes precedence for the tool.
  - Updated `proto uninstall` to remove records for the uninstalled version from all applicable lockfiles, as the version may be pinned in multiple configs (each of which is unpinned). When uninstalling all versions, the tool is removed from all applicable lockfiles.
  - Updated `proto outdated --update` to also update versions defined in environment scoped configs (`.prototools.<env>`), including the records in their lockfiles. Previously these versions were skipped with a warning.
  - Updated `proto install` and `proto uninstall` to prune orphaned records from lockfiles. A record is orphaned when its tool has a version defined in the config that owns the lockfile, but the record's spec no longer matches any of that config's specs, which typically happens when a config is modified outside of proto. Records for tools that the owning config does not define are ad-hoc installs, and are never pruned.
    - This is the same staleness that `proto diagnose` reports, so records it warns about are now removed by the next install or uninstall.
    - Only lockfiles that have been loaded are pruned, so lockfiles for inactive environments continue to be left untouched.
    - Pruning runs after the install or uninstall, against configs as they stand at that point. Installing an explicit version of a tool that is configured with a different version no longer leaves a record behind, unless the version is pinned with `--pin`.
- **WASM API**
  - Added a `download_file` host function, which downloads a file from a URL directly to a file on the host machine, without loading the contents into WASM memory. Requests are made with proto's HTTP client, respecting `[settings.http]` and `.netrc` configuration.
    - Added `download` and `download_from_url` functions, and a `download_file!` macro, to the PDK.
  - Added a `method` field to the `send_request` host function input (`SendRequestInput`), which supports `GET` (default) and `POST`.
  - Added a `SendRequestInput::post()` constructor for creating `POST` requests.
  - Added a `ToolLockOptions.metadata` field, which allows plugins to include additional metadata in lockfile records for the installed tool.

#### 🛠️ Tools

- **Ruby**
  - Fixed build from source returning a prebuilt archive.

#### 🐞 Fixes

- Fixed an issue where the internal fallback loop guard (`PROTO_INTERNAL_RUN_FALLBACK`) would leak into child processes and abort unrelated, nested invocations of the same tool (like npm scripts that spawn `node`) with a false `fallback_loop` error. The guard is now scoped to the process that performed the fallback, so only a genuine same-process re-entry is treated as a loop.
  - Proto now also skips any directory on `PATH` that contains a shims `registry.json`, so a foreign proto store (from a mismatched `PROTO_HOME`) is never selected as the global fallback and can't trigger a loop.
  - Reworded the `fallback_loop` error to describe the actual cause instead of incorrectly claiming the resolved binary is a proto shim.
- Fixed an issue where `proto uninstall` would fail when `PROTO_ENV` is set and an environment scoped `.prototools.<env>` config exists, as it would attempt to unpin the version from an invalid path.
- Fixed `proto install <tool>` not respecting the `detect-strategy` setting. It resolved a version by scanning the working directory for the tool's own version file before consulting `.prototools`, unlike `proto run`, `proto status` and a bare `proto install`, which all honour the setting. A repo pinning `go = "1.26.7"` with `detect-strategy = "prefer-prototools"` beside a `go.work` would install whatever the `go` directive's range resolved to, and `proto run go` would then fail with `missing_tool`. As a consequence, `install` now also detects ecosystem files by traversing the config file chain rather than only the working directory, and honours `PROTO_<TOOL>_VERSION`.
- Fixed virtual path conversion producing a path with a trailing separator when the path being converted is a virtual/real prefix itself (`Path::join("")` appends a separator). This surfaced in moon as `$env.PWD contains trailing slashes` errors from nushell when plugin commands ran at the workspace root.
- Fixed concurrent commands that write to a `.prototools` file erasing each other's changes. The config was read under a shared lock, the lock released, then an exclusive lock acquired to write, so 2 processes could both read the same content and the last writer would erase the entries added by the first. Running `proto install <tool> --pin` in parallel (or `pin`, `unpin`, `alias`, `unalias`, `uninstall`, `plugin add`, `plugin remove`) would silently drop tools from the config, surfacing much later as `proto run` failing to detect a version for a tool that had just installed successfully.
- Fixed an issue where an install that failed very early (before any progress output) could hang when not running in a TTY, as the non-TTY progress monitor could miss the exit signal.
- Fixed an issue where versions with a pre-release or build identifier that begins with a hyphen (like `1.0.6--canary.9.0c3f3b7.0`) would fail to parse, even though they are valid semver. Such versions can appear in `yarn.lock` files transitively through published npm packages.

#### ⚙️ Internal

- Updated Rust to v1.98.0.
- Updated dependencies.

## 0.60.2

#### 🚀 Updates

- Updated all HTTP requests to expand environment variables (`${VAR}`) in the request headers, so that you can use environment variables in your config for things like auth tokens and API keys.

## 0.60.1

#### 🚀 Updates

- Added experimental support for [Nub](https://nubjs.com/): `proto install nub`.
- Updated nushell activate output to use `get --optional` instead of `get -i`.

#### 🔩 Backends

- **Cargo**
  - Added a `locked` config setting, which will be passed to install commands as `--locked`.

#### 🛠️ Tools

- **Node (and package managers)**
  - Updated version detection to loop through all possible fields (`packageManager`, `engines`, etc) to find an applicable version, instead of failing on the first invalid version.
  - Fixed an issue where auth headers were not included in load version requests, which would cause failures for private registries.
- **pnpm**
  - Added experimental support for v12 (Rust based implementation).

#### ⚙️ Internal

- Updated dependencies.

## 0.60.0

#### 💥 Breaking

- **Configuration**
  - Split the `[settings.builtin-plugins]` table into `[settings.builtin-tools]` and `[settings.builtin-backends]` tables. The `builtin-plugins` table is now deprecated, but will remain an alias for `builtin-tools` for backwards compatibility.
- **Lockfiles**
  - Reworked the `settings.unstable-lockfile` setting to be scoped to the `.prototools` config in which it was enabled, instead of applying to all nested configs (the previous workspaces-like behavior).
    - A `.protolock` lockfile will only track tools with versions defined in its sibling `.prototools` (ad-hoc installed tools are tracked by the closest config).
    - Versions defined in nested `.prototools` configs are no longer included in a parent's lockfile. To lock a nested config, enable the setting in that config as well.
    - Nested lockfiles no longer trigger an error.
- **WASM API**
  - Reworked the `VirtualPath` type from the ground up. Is no longer an enum, but instead a newtype wrapper around `PathBuf`.
    - This allows for better interoperability with the Rust ecosystem, and makes it easier to work with virtual paths in general.
    - Additionally, because of this change, `VirtualPath` now has access to all `PathBuf` methods, which was not possible before.
  - Removed the `from_virtual_path` and `to_virtual_path` extism host functions, `into_real_path` and `into_virtual_path` wrapper functions, and `real_path!` and `virtual_path!` macros. Use the conversion utils instead (below).
  - Removed `PluginUnresolvedContext.tool_dir` and `version` fields.
  - Removed `LocateExecutablesOutput.exes_dir` field, use `exes_dirs` instead.
  - Updated `CommandInstruction.cwd` to be a `VirtualPath`.
  - Updated `ExecCommandInput.paths` to be a `PathBuf`.

#### 🚀 Updates

- Updated plugin function calls to run on a separate blocking thread, instead of blocking the main thread.
- **Configuration**
  - Added `[tools.*.plugin]` and `[backends.*.plugin]` fields for specifying a plugin locator for the respective tool or backend. This is an alternative to the `[plugins.tools]` and `[plugins.backends]` tables.
- **Lockfiles**
  - Added a "Locked" column to the `proto outdated` and `proto status` tables, which displays the version locked for the configured spec. The column is only displayed when a tool has a matching lockfile record. Additionally, both commands now include a `locked_version` field in their `--json` output.
  - Updated `proto outdated --update` to also update matching records in the lockfile when versions are written to their respective configs. Since the new versions have not been installed yet, checksums are removed from the migrated records, and will be re-populated on the next install.
  - Updated `proto pin` (and `proto install --pin`) to also update matching records in the lockfile. When the pinned version has been resolved, records are migrated to the new spec, otherwise records for the previous spec are removed.
  - Updated `proto unpin` to remove matching records from the lockfile.
  - Updated `proto clean` to no longer remove records from the lockfile when cleaning stale versions, as the version may still be required by a config and used on other machines.
  - Checksums are now only removed from migrated records when the resolved version changes, instead of always.
  - Added a "locked" label to `proto versions` output for versions that have a lockfile record, and a `locked` field to its `--json` output.
  - Updated `proto debug config` to render `.protolock` files alongside their sibling configs, and to include them in a `locks` field in its `--json` output.
  - Updated `proto diagnose` to report lockfile health warnings: records missing a resolved version, duplicate records, and stale records that no longer match a configured version.
- **WASM API**
  - Added a `RealPath` type, which is a newtype wrapper around `PathBuf` that represents a real path on the host file system. This is a sibling to the `VirtualPath` type, which represents a virtual path in the guest WASM environment.
  - Added `convert_to_virtual_path` and `convert_to_real_path` helper functions for converting between real and virtual paths, using a list of host-to-guest path mappings.
    - Can also use `VirtualPathExt::to_real_path` and `RealPathExt::to_virtual_path` extension traits for the same functionality.

#### 🐞 Fixes

- Fixed an issue where multiple `proto install` commands running concurrently could cause a race condition where they would all unpack to the same directory, clobbering the install.

#### 🧩 Plugins

- **Ruby**
  - Added support for installing pre-built Ruby binaries from `jdx/ruby` when available. This is now the default instead of build from source.

## 0.59.0

#### 💥 Breaking

- Removed the underscore "micro/build" segment from calendar versions. Use standard build metadata instead.
  - Example: `2024-02-26_123-alpha.0` -> `2024-02-26-alpha.0+123`

#### 🚀 Updates

- Added unstable Java support (more below).
- Added a new version specification parser that better supports semantic and calendar versions.
- Added support for version scopes/prefixes in the parser, for example: `openjdk-21.0.2`, `pypy-2.1`.
- Added the following codec support to self-compressed binaries (not packed with tar or zip): `bzip2`, `xz`, and `z`.
- Added `.tar.Z` (LZW format) support.
- Updated offline/internet detection to take into account AI agent firewall policies. If networking is disabled, we mark as offline, otherwise if its open or filtered, we mark it as online.
- Updated archive unpacking to be streamed when applicable.
- Improved our OpenTelemetry (OTEL) implementation to support the following:
  - Added experimental HTTP support. Can be enabled with `OTEL_EXPORTER_OTLP_PROTOCOL=http/protobuf`.
  - Added experimental TLS support for both HTTP and gRPC.
  - Added support for `OTEL_SERVICE_NAME`, `OTEL_*_EXPORTER`, `OTEL_EXPORTER_OTLP_*_PROTOCOL`, and `OTEL_EXPORTER_OTLP_*_ENDPOINT` environment variables.

#### 🧩 Plugins

- **Java**
  - Added unstable support for Java, both JDK and JRE. Can be used with the `java`/`jdk` and `jre` identifiers respectively.
  - Supports 33 different vendors, including OpenJDK, Oracle, Amazon Corretto, Azul Zulu, Eclipse Temurin, and more.
  - Based on the [foojay.io](https://foojay.io/) distribution index APIs.
- **Yarn**
  - Added experimental support for Yarn v6. This is a Rust based implementation of Yarn, so it installs quite differently than previous versions.

#### 🐞 Fixes

- Fixed an issue where `proto clean` would not recursively clean certain directories.
- Fixed an issue where we didn't check for an internet connection when downloading a plugin from an OCI registry or from GitHub.
- Fixed an issue where `proto run` (and shims) could recursively execute forever when falling back to a global executable on `PATH` that is itself a proto shim from another store (typically caused by `HOME` or `PROTO_HOME` changing, or symlinked paths). We now detect the loop and error, and skip shims from foreign stores during the `PATH` lookup.
- Fixed an issue where `proto run` (and shims) would place the paths of a required tool (e.g. `node` for `npm`) before the paths of the tool being ran within `PATH`, causing the wrong executable to be used.
- Fixed an issue where concurrent `proto install`s could lose entries in the shims registry (`~/.proto/shims/registry.json`), breaking secondary executables like `uvx`, `bunx`, and `npx`.
- Fixed an issue where the NDJSON output was overzealous and would apply to output that it shouldn't, like `proto activate` syntax.
- Fixed some issues where `$XDG_DATA_HOME` wasn't being respected.

#### ⚙️ Internal

- Updated Rust to v1.97.0.
- Updated dependencies.

## 0.58.2

#### 🚀 Updates

- Added `PROTO_BUILTIN_REGISTRY_*` environment variables for overriding the built-in plugin registry.
- Updated checksum comparison to be case-insensitive, as some tools may provide a checksum in uppercase, while others may provide it in lowercase.

#### 🧩 Plugins

- **Poetry**
  - Will now detect a Poetry version from `tool.poetry.requires-poetry` in `pyproject.toml`.

#### ⚙️ Internal

- Updated dependencies.

## 0.58.1

#### 🚀 Updates

- Added a post-install check that ensures an executable or directory exists after a tool is installed. If not, an error will be thrown.

#### 🧩 Plugins

- **Schema (config based)**
  - Added `[platform.*.arch]` and `[platform.*.libc]` tables for platform-scoped `{arch}`/`{libc}` token overrides.

#### 🐞 Fixes

- Fixed Copilot CLI not being detected as an AI agent.
- Fixed an issue where the shim registry may get out of sync.

#### ⚙️ Internal

- Updated dependencies.

## 0.58.0

#### 🚀 Updates

- Added macOS `.pkg` and `.dmg` support for downloaded pre-builts.
- Added a new global `--reporter` option, and `PROTO_REPORTER` environment variable, for changing how proto prints command output. Supported reporters are `text` (default), `json`, and `ndjson`.
- Added automatic [NDJSON output](https://ndjson.com/) for detected AI agents and bots, making proto easier to consume from automated workflows.
- Added OpenTelemetry (OTEL) support for exporting traces, logs, and metrics over OTLP.
  - Added `--otel`, `--otel-logs`, and `--otel-service-name` global options.
  - Added metrics for tool installs, install steps, tool uninstalls, and plugin loads.
- Improved the bin/shim registry layer, so that we can better detect executable name collisions.
- Improved performance of checksum file hashing.
- Updated `proto diagnose` to include warnings about executable name collisions.
- **WASM API**
  - Added `DownloadPrebuiltOutput.post_script_args` field, which allows plugins to specify a list of arguments to pass to the post-install script when executing it.

#### 🐞 Fixes

- Fixed an issue where uninstalling a tool by version may leave around a stale/dangling bin file in `~/.proto/bin`.

#### ⚙️ Internal

- Updated wasmtime to v43 (from 41).
- Updated dependencies.

## 0.57.5

#### 🐞 Fixes

- Fixed an issue where stale cached plugins would not be re-acquired.

## 0.57.4

#### 🐞 Fixes

- Fixed a Windows file locking race condition.

#### ⚙️ Internal

- Updated dependencies.

## 0.57.3

#### 🚀 Updates

- Updated `proto exec` and `proto run` to no longer check for a new proto version. This should speed up execution a bit as it avoids network calls.
- Improved the runtime performance of `proto run` slightly.
- Improved performance by reducing the amount of file syscalls.

#### ⚙️ Internal

- Updated Rust to v1.96.0.
- Updated dependencies.

## 0.57.2

#### 🚀 Updates

- Added a `PROTO_PLUGINS_USE_URL_DIST` environment variable, that can be set to utilize the old URL based pattern for loading plugins, instead of using ghcr.io.

#### 🐞 Fixes

- Fixed an issue where Windows styled paths were being used in Windows shells that required POSIX paths.

#### ⚙️ Internal

- Updated dependencies.

## 0.57.1

#### 🐞 Fixes

- Fixed a regression where we would make unnecessary network calls when downloading plugins and the cache exists.

## 0.57.0

#### 🎉 Release

In an effort to combat GitHub's flakiness when downloading plugins, we're migrating from raw URLs to referencing OCI artifacts in ghcr.io / GitHub Packages (also known as GitHub Container Registry). Yeah we know, we're still using GitHub, but we want to experiment with this, and verify that ghcr.io is more reliable and stable than the raw file CDN.

If this turns out not to be true, we'll revert back to the previous implementation and look into other alternatives.

#### 💥 Breaking

- If you are using a custom OCI registry that requires authentication, you will now need to set `auth = true` in your settings.
  ```toml
  [settings]
  unstable-registries = [{ registry = "custom.host.com", auth = true }]
  ```
- If you are using a custom OCI registry as the fallback for unknown plugin identifiers, you will now need to set `default = true` in your settings.
  ```toml
  [settings]
  unstable-registries = [{ registry = "custom.host.com", default = true }]
  ```
- When installing a tool for the first time, we no longer pin the version to the global `~/.proto/.prototools` config.

#### 🚀 Updates

- Added 2 new backends, `cargo` and `npm`, allowing you to install CLIs from their respective registries. Simply prefix the package name with the backend identifier, for example:
  ```toml
  "cargo:cargo-dist" = "0.31"
  "npm:typescript" = "6"
  ```
- Added `auth` and `default` options to the `settings.unstable-registries` configuration entries.
  - `auth` indicates whether the registry requires authentication or not. If true, we'll attempt to retrieve credentials from the Docker config for this registry's host.
  - `default` indicates whether this registry should be used as the default when no registry is specified in the locator, or when only an identifier is provided.
- Added support for `.tar.zst` archives (tar + zstd compression).
- Updated OCI registry artifacts to support tar archives as a supported media type.
  - The archive will be downloaded, then unpacked, and searched for a valid WASM file.
- Updated `proto versions` command and `list_tool_versions` MCP tool to support a filter option, which is a version range/requirement, to filter the versions list.
  - `proto versions node ~24`
  - `list_tool_versions node --filter ~24`
- Updated the [`moonrepo/build-wasm-plugin`](https://github.com/moonrepo/build-wasm-plugin) GitHub action to support publishing to ghcr.io.

#### 🐞 Fixes

- Fixed an issue where some tools that require a backend (asdf) would generate broken shims.
- Fixed an issue where `proto outdated --update` would overwrite aliases.

#### ⚙️ Internal

- Added extensive E2E tests to catch issues and regressions moving forward. These E2E tests run on the command line, not through Rust's testing framework, to better simulate real world usage and catch issues that unit tests may miss.
- Updated dependencies.

## 0.56.4

#### 🚀 Updates

- Added file system locking to temporary files while downloading plugins. This should mitigate issues where multiple processes are attempting to download the same plugin at the same time.
- Updated the OCI client to inherit settings from `settings.http` when applicable.

#### 🐞 Fixes

- Fixed an issue where different URLs with the same file name could conflict while writing temporary files.

## 0.56.3

#### 💥 Breaking

- Reverted the `proto exec --raw` changes from v0.56 until we can properly handle all edge cases.

#### 🚀 Updates

- Added in-memory locking for plugin downloads with the same URL, to avoid race conditions where multiple threads attempt to download/rename/copy files at the same time. This primarily applies to the `npm`, `pnpm`, and `yarn` plugins, as they all utilize the same underlying WASM plugin.

#### 🐞 Fixes

- Fixed an issue where arguments with spaces or special characters were not quoted correctly when running in a shell, resulting in a syntax parse error.
- Potential fix for the "Failed to load and create plugin: expected at least one module field" error.

#### ⚙️ Internal

- Updated Rust to v1.95.0.
- Updated dependencies.

## 0.56.2

#### 🚀 Updates

- Added request retry support, that will retry up to 3 times with exponential backoff for transient errors (network issues, rate limits, etc).
- Updated PowerShell commands to use `-EncodedCommand` instead of `-Command` to avoid quoting/escaping issues. Let us know if you run into any issues with this change.

#### 🐞 Fixes

- Fixed an issue where file paths may be too long when downloading plugins, triggering an OS error.

#### 🧰 Tools

- **pnpm**
  - Added support for pnpm v11 `pn` and `pnx` shims.

#### 🛡️ Security

- Fixed a zip slip vulnerability in the tar archive extraction logic.

#### ⚙️ Internal

- Updated dependencies.

## 0.56.1

#### 🐞 Fixes

- Fixed an issue where commands with `--` would be considered a complex command and force run within a shell.
- Fixed some PowerShell quoting issues.

## 0.56.0

#### 💥 Breaking

- Made some changes to the `proto exec` command as we no longer auto-quote/escape the command arguments.
  - Removed the `--raw` flag as it's not needed anymore.
  - If you need to use quotes/escapes, you can quote the entire command to execute:
    - Before: `proto exec node -- node -e "console.log('hello world')"`
    - After: `proto exec node -- 'node -e "console.log('hello world')"'`
- Updated child processes executed from WASM plugins to not always run in a shell by default, as it adds too much overhead.
- Removed the `--on-init` flag from `proto activate`, as the initialization hook now runs by default.

#### 🚀 Updates

- Updated `proto activate` and `proto exec` to resolve and execute tools in dependency chain order, ensuring environment variables and PATH entries are set in the correct order.
  - This allows tools that depend on other tools to work correctly in these workflows. For example, `npm` depends on `node`, but `npm` should take precedence.
- Added support for shell aliases, that will be injected into the environment during `proto activate`.
  - Aliases can be configured with the new `shell.aliases` setting.
- Added support for base64 encoded `data://` locators for plugins. This is primarily for tools built around proto, like moon.
- Added `dash` shell support.
- Improved performance of environment variable collection, and virtual path conversions.
- Improved shim creation error handling.
- **WASM API**
  - Added `ExecCommandInput.paths` field, which allows plugins to specify a list of real or virtual paths to prepend to the `PATH` environment variable when executing a command.
  - Added `ExecCommandOutput.streamed` field, which indicates whether the command was executed with streaming output or not.
  - Added `PluginContext.working_dir` and `PluginUnresolvedContext.working_dir` fields, which provide the current working directory as a virtual path.

#### 🧩 Plugins

- **npm, pnpm, yarn**
  - Added `.npmrc` and `.yarnrc.yml` support. Will parse local and user rc files to extract auth token information.
  - Will pass authorization HTTP headers when making requests for downloading prebuilts.
- **Python, Ruby**
  - Updated build from source system dependencies and added `apk` (Alpine) support.

#### 🐞 Fixes

- Fixed `settings.url-rewrites` not applying to the `schema_tool` plugin.

#### ⚙️ Internal

- Updated quoting/escaping for many shells.
- Updated dependencies.

## 0.55.4

#### 🚀 Updates

- **WASM API**
  - Added a `ActivateEnvironmentInput.globals_dir` field.

#### 🧩 Plugins

- Updated `deno_tool` to v0.15.9.
  - Added Windows Arm64 support.
- Updated `node_depman_tool` to v0.17.6.
  - Updated `shared-globals-dir` to also work with `proto activate` and not just `proto run`.
  - Now sets `pnpm_config_global_dir` and `pnpm_config_global_bin_dir` environment variables.

#### 🐞 Fixes

- Fixed an issue executing paths on Windows that contain special characters.
- Potential fix for issues where proto is used outside of the user directory and WASM doesn't have file system access.

#### ⚙️ Internal

- Updated Rust to v1.94.0.
- Updated dependencies.

## 0.55.3

#### 🐞 Fixes

- Fixed an issue when attempting to link binaries and a "failed to create" error occurs. This mainly affects the `moonx` binary.
- Fixed an issue with (un)pin/(un)alias commands that would print broken output when the version contains `>` or `<`.

#### ⚙️ Internal

- Updated dependencies.

## 0.55.2

#### 🚀 Updates

- When writing `package.json` files, we'll now respect `.editorconfig` settings.

#### 🐞 Fixes

- Fixed a regression where bins/shims would not be created if the toolchain was restored from a cache and the tools were already installed. This only affects CI environments like GitHub Actions.

## 0.55.1

#### 🐞 Fixes

- Temporary fix for HTTP request cache failing with invalid UTF8/deserialization errors.
- Potential fix for `package.json` fields being re-ordered when un/pinning versions.

## 0.55.0

This release is light on new features, but a large portion of the internals were rewritten to better scale with Rust's borrow checker and ownership model. This should lead to less bugs, easier maintenance, and more extensibility in the future. This should be fully backwards compatible, but please report any issues you may find.

#### 🚀 Updates

- Improved `proto run` to automatically detect when a requested command is a bin provided by another tool (e.g., `npx` from `npm`, `bunx` from `bun`) by checking the local shims registry, and redirect to the parent tool with the correct executable.
- Added a `--tool-native` flag to `proto pin` that will pin the version to a native tool file using the tool itself (via a plugin call), instead of pinning to `.prototools`.
  - For example, `proto pin node lts --tool-native` will pin to `package.json` `devEngines`.
- Added a `--tool-native` flag to `proto unpin` that will unpin the version from a native tool file using the tool itself (via a plugin call), instead of unpinning from `.prototools`.
- **WASM API**
  - Added `pin_version` and `unpin_version` plugin functions.
  - Added `PinVersionInput`, `PinVersionOutput`, `UnpinVersionInput`, and `UnpinVersionOutput` types.

#### 🐞 Fixes

- Fixed an issue with multi-`proto install` where if one tool failed to install, the others that required it would never resolve.
- Fixed an issue with IPv6 IPs not resolving correctly during offline detection.

#### 🧩 Plugins

- Updated `bun_tool` to v0.16.6.
  - Added `pin_version` and `unpin_version` support, which maps to `package.json` `devEngines`.
  - Fixed some `package.json` version parsing issues.
- Updated `node_tool` to v0.17.7.
  - Added `pin_version` and `unpin_version` support, which maps to `package.json` `devEngines.runtime`.
  - Fixed some `package.json` version parsing issues.
- Updated `node_depman_tool` to v0.17.3.
  - Added a `registry-url` config setting.
  - Added `pin_version` and `unpin_version` support, which maps to `package.json` `devEngines.packageManager`.
  - Fixed some `package.json` version parsing issues.

#### ⚙️ Internal

- Updated Rust to v1.93.0.
- Updated dependencies.

## 0.54.2

#### 🚀 Updates

- Updated `proto uninstall <tool>` (without a version) to call uninstall hooks for each installed version before tearing down.
- Updated `env.file`s to not error when the file does not exist.
- Updated plugin commands to execute in the current process scope if no shell could be detected.

#### 🧩 Plugins

- Updated `bun_tool` to v0.16.5.
  - Added `package.json` `devEngines.runtime` support for version detection.
- Updated `deno_tool` to v0.15.7.
  - Fixed an issue where checksums did not work in v2.0.0.
- Updated `node_tool` to v0.17.6.
  - Added `package.json` `devEngines.runtime` support for version detection.
- Updated `node_depman_tool` to v0.17.2.
  - Added `package.json` `devEngines.packageManager` support for version detection.

#### ⚙️ Internal

- Updated dependencies.

## 0.54.1

#### 🚀 Updates

- Added `PROTO_TEMP_DIR` environment variable to customize the temporary directory used by proto.
- Added the ability for plugins to run post-install scripts after installing a prebuilt.
- **WASM API**
  - Added `/temp` virtual path support.
  - Added `DownloadPrebuiltOutput.post_script` field.

#### 🧩 Plugins

- Updated `moon_tool` to v0.4.0.
  - Added support for the future moon v2 distribution format.
- Updated `node_tool` to v0.17.4.
  - Added experimental support for musl on Linux ARM64.

#### 🐞 Fixes

- Fixed `proto clean` not removing all stale versions.

#### ⚙️ Internal

- Updated Rust to v1.92.0.
- Updated wasmtime to v37 (from v30).
- Updated dependencies.

## 0.54.0

#### 🚀 Updates

- Added a new command, `proto mcp`, that will start an MCP server for AI agents to interact with.
  - Supports the following tools:
    - `install_tool` - Install a tool with a specified version.
    - `uninstall_tool` - Uninstall a tool with a specified version.
    - `list_tool_versions` - List available and installed versions for a tool.
    - `get_config` - Get the current proto configuration.
  - Supports the following resources:
    - `proto://config` - Get the current proto configuration.
    - `proto://env` - Get the current proto environment, store, variables, and more.
    - `proto://tools` - List installed tools and their versions.
- Added a new command, `proto shell`, that will initialize a list of tools into the environment and start an interactive shell session.
  - By default, it will use the current shell, but you can override this with the `--shell` option.
  - Example: `proto shell node@20 npm@10`

#### 🧩 Plugins

- Updated `ruby_tool` to v0.2.5.
  - Added `irb` shim support.

#### ⚙️ Internal

- Updated Rust to v1.91.0.
- Updated dependencies.

## 0.53.4

#### 🧩 Plugins

- Updated `python_tool` to v0.14.5.
  - Pre-builts will now use a much smaller archive when downloading.
  - Fixed a UTF-8 unpacking error.

#### ⚙️ Internal

- Updated dependencies.

## 0.53.3

#### 🚀 Updates

- Added a `--quiet` flag to `proto uninstall`.

#### 🐞 Fixes

- Fixed an issue where `global` config mode wasn't respected during version detection.

## 0.53.2

#### 🐞 Fixes

- Minor fixes for the activate workflow.

#### 🧩 Plugins

- Updated `node_depman_tool` to v0.17.0.
  - Added an internal shims feature that resolves issues when npm/pnpm/yarn binaries are ran in isolation (from the install directory). This typically only happens for activate workflows.

#### ⚙️ Internal

- Updated dependencies.

## 0.53.1

#### 🐞 Fixes

- Fixed some environment variable loading order issues for activate/run flows.

#### 🧩 Plugins

- Updated `schema_tool` to v0.17.7.
  - Fixed an unwanted primary executable being injected with the tool identifier, instead of inheriting the user configured primary.

#### ⚙️ Internal

- Reworked identifier handling. This _should_ be backwards compatible.
- Updated dependencies.

## 0.53.0

#### 💥 Breaking

- Backend managed tools must now include the backend prefix when configuring in `[tools]`, to avoid naming collisions with non-backend tools. Example: `[tools."asdf:zig"]` instead of `[tools.zig]`.
  - We'll temporarily support the old format until the next release, in which it will be removed completely.
- **WASM API**
  - Removed `RegisterToolOutput.config_schema` field. Use `define_tool_config` instead.

#### 🚀 Updates

- Added a new command, `proto exec`, that can be used to execute a command in the context of a temporarily activated proto environment. A list of tools and versions can be provided, and the command will run with those tools available in `PATH`.
  - Example: `proto exec node@20 npm@10 -- node --version`
- Improved backend plugin support.
  - Added a `[backends.<id>]` setting for configuring the backend (not the tool) itself.
  - Improved interoperability between plugins.
- Added a mechanism for plugins to setup the environment during activation and execution workflows.
- **WASM API**
  - Added a `get_backend_config` helper function to retrieve the backend configuration.
  - Added a `define_tool_config`, `define_backend_config`, and `activate_environment` plugin (guest) functions.
  - Added a `DefineToolConfigOutput`, `DefineBackendConfigOutput`, `ActivateEnvironmentInput`, and `ActivateEnvironmentOutput` types.
  - Added a `ToolInventoryOptions.scoped_backend_dir` field.
  - Added a `NativeInstallInput.force` field.

#### 🐞 Fixes

- Fixed an issue where shims that belong to a backend (like `asdf`) would fail to run.
  - You may need to regenerate your shims or reinstall the tool to mitigate this.

#### ⚙️ Internal

- Updated Rust to v1.90.0.
- Updated dependencies.

## 0.52.5

#### 🐞 Fixes

- Fixed some `package.json` parsing issues for JavaScript related plugins.

#### ⚙️ Internal

- Updated dependencies.

## 0.52.4

#### 🚀 Updates

- Added a `--raw` flag to `proto debug config` and `proto debug env` for deeper debugging purposes.

#### 🐞 Fixes

- Fixed an issue where relative `file://` plugins would not resolve relative to the directory it's configured in.

#### ⚙️ Internal

- Updated dependencies.

## 0.52.3

#### 🐞 Fixes

- Potential fix for the "Failed to rename" error that occurs when downloading plugins. This error can easily trigger when parallel processes are all attempting to download the same plugins.
- Fixed an issue where xz/liblzma was dynamically linked, instead of statically.

#### ⚙️ Internal

- Updated dependencies.

## 0.52.2

#### 🐞 Fixes

- Fixed an issue where the "new proto version check" would run more often than necessary.

#### ⚙️ Internal

- Updated dependencies.

## 0.52.1

#### 🐞 Fixes

- Fixed an unexpected "operating system/architecture mismatch" error that can arise when installing tools.

## 0.52.0

#### 💥 Breaking

- Reworked how backends (asdf, etc) are configured. Instead of being prefixed on the version, they are now on the tool identifier. Example: `zig = "asdf:0.14"` -> `"asdf:zig" = "0.14"`
  - This opens the door for new functionality in the future, and also makes more logical sense.
  - We tried to keep the old functionality intact as much as possible, but it may be buggy. We highly suggest migrating to the new format!
- Removed the `[tools.*.backend]` setting, as it doesn't work with this new pattern.
- **WASM API**
  - Renamed `ToolContext` to `PluginContext`.
  - Renamed `ToolUnresolvedContext` to `PluginUnresolvedContext`.
  - Renamed `CommandInstruction.bin` field to `exe`.
  - Renamed `RegisterToolOutput.inventory` field to `inventory_options`.
  - Renamed `ToolInventoryMetadata` to `ToolInventoryOptions`.

#### 🚀 Updates

- Added support for custom and third-party backend plugins, which can be configured with the new `[plugins.backends]` setting.
  - To differentiate between tool plugins, a new `[plugins.tools]` setting was also added. Existing plugins should continue to work without modification.
  - Added a `--type` option to `proto plugin add` and `proto plugin remove`.
- Updated lockfiles to track `os` and `arch` information.
  - For existing entries, we attempt to backfill these values. If you run into issues, delete the lockfile and regenerate it with `--force`.
- **WASM API**
  - Added a `RegisterToolOutput.lock_options` field, so that tools can customize how to interact with the lockfile.

#### ⚙️ Internal

- Updated dependencies.

## 0.51.6

#### 🚀 Updates

- Added unstable support for bubbling up logs from WASM plugins (when applicable).
- Improved argument quoting for child processes to be based on the current shell.

#### ⚙️ Internal

- Updated Rust to v1.89.0.
- Updated dependencies.

## 0.51.5

#### 🚀 Updates

- Improved `registry://` fallthrough handling.

#### 🐞 Fixes

- Fixed an issue where auto-clean would delete a tool, but our "last used" logic would leave around stale artifacts, resulting in missing tool/executable errors.
- Fixed an issue where activated tools would not track a last used at, and could be accidentally deleted by auto-clean.

#### ⚙️ Internal

- Updated dependencies.

## 0.51.4

#### 🐞 Fixes

- Fixed an issue where `proto install <tool> <req>` would resolve to a version from the local manifest, instead of remote available versions.
- Fixed an issue that would cache remote versions for a tool when there were none available (network issue, etc).

#### ⚙️ Internal

- Added MSRV (`package.rust-version`) to all Rust crates.

## 0.51.3

#### 🐞 Fixes

- Fixed an issue with build from source flows that would not attempt to auto-install system dependencies in CI.

## 0.51.2

#### 🐞 Fixes

- Fixed an issue what would cause an "unknown field `spec`" error within moon when there were conflicting proto versions.
  - Tools that were installed with proto 0.51.x before this patch will have a broken manifest. You'll need to manually modify the manifest and remove the `spec` and `version` fields within the `lock` entry, or force re-install the tool.

## 0.51.1

#### 🐞 Fixes

- Fixed a GLIBC version not found error. We built on Ubuntu v24 instead of v22 by accident (oops).

## 0.51.0

#### 💥 Breaking

- Removed `--canary` from `proto install`, just use `canary` as the version specifier instead.

#### 🚀 Updates

- Added unstable lockfile support through a `.protolock` file.
  - Can be enabled per-project with the new `settings.unstable-lockfile` setting.
  - This feature is still a work in progress and hasn't been fully implemented yet.
  - Updated `proto install` to support lockfiles.
    - Versions will be inherited from the lockfile if there's a matching specification record.
    - Checksums of downloaded tools are stored and validated in the lockfile.
    - Added an `--update-lockfile` flag, which will bypass the lockfile record.
  - Updated `proto uninstall` to support lockfiles.
    - Will remove any matching record from the lockfile.
- Added unstable support for OCI registries as a plugin storage mechanism.
  - Added a new `registry://` locator: `registry://ghcr.io/org/plugin`.
  - Plugins are stored as a layer/artifact within the OCI image.
  - Supports all plugin formats, WASM, TOML, JSON, and YAML.
  - Can customize registries with the new `settings.unstable-registries` setting.

#### ⚙️ Internal

- Updated dependencies.

## 0.50.5

#### 🐞 Fixes

- Fixed an issue where `proto activate` would remove manually inserted `~/.proto` paths.

## 0.50.4

#### 🚀 Updates

- Added timing information to plugin process executions and network requests.

#### 🐞 Fixes

- Fixed an issue where installing multiple tools would fail when one of the tools is building from source and attempts to install system dependencies. For now when installing multiple tools, system dependencies will not be installed and the build assumes they exist.

#### ⚙️ Internal

- Updated dependencies.

## 0.50.3

#### 🐞 Fixes

- Fixed an issue with `proto activate` that would generate invalid Fish syntax.

#### ⚙️ Internal

- Updated dependencies.

## 0.50.2

#### 🐞 Fixes

- Fixed an issue with `proto activate` where previously set environment variables would not be unset when changing directories.
- Fixed an issue with `proto activate` where `[env]` variables would sometimes not be set.

#### ⚙️ Internal

- Updated Rust to v1.88.0.
- Updated dependencies.

## 0.50.1

#### 🚀 Updates

- Added a `cache-duration` setting and `PROTO_CACHE_DURATION` environment variable, to control how long plugins are cached for (in seconds).
- Updated Windows shell to use `powershell.exe` if `pwsh.exe` is not available.

#### 🧩 Plugins

- Updated `schema_tool` to v0.17.4.
  - Added `metadata.default-version` and `metadata.plugin-version` fields.

## 0.50.0

#### 💥 Breaking

- Updated `proto install <tool>` (without version) to install a version pinned in `.prototools`, instead of the latest version. If you want to install the latest version, you can use `proto install <tool> latest`.

#### 🚀 Updates

- Comments are now preserved when updating TOML config files (`.prototools`, etc).
- Commands executed from WASM plugins will now always run within a shell.
  - Added a `PROTO_SHELL` environment variable that can be set to define which shell to use, otherwise defaults to the current process shell.
- Added environment variable support to many non-tool related `.prototools` settings.
- Added a new `settings.url-rewrites` setting that allows you to rewrite URLs using regex patterns.
  - This is useful if you have an internal mirror or proxy that you want to use.
- Updated the `proto activate` command:
  - Will now run the initialization hook immediately, instead of waiting for a directory change. Because of this, the `--on-init` option has been deprecated.
  - Added a new `--no-init` option that will skip the initialization hook. This will function like it did previously.
- Updated the `proto bin` command:
  - Added a new `--dir` option that will print a directory instead of a file. Supports the value "exes" or "globals".
  - Added a new `--all` option that will print all paths, instead of just the first.

#### 🐞 Fixes

- Fixed an issue where plugins that provide a checksum directly, instead of a URL, would fail to verify the checksum correctly.
- Fixed an issue with the asdf backend where a plugin expects the checkout folder to have a specific name.
- Fixed some path normalization issues on Windows.

#### 🧩 Plugins

- Updated `asdf_backend` to v0.3.
  - Updated the backend ID/path to `asdf/<tool>` instead of `asdf-<tool>`.
  - Updated scripts to extract the command/shell to execute with from its shebang.
- Updated `bun_tool` to v0.16.
  - Added detection sources: `.bumrc`, `.bun-version`, `package.json` (volta, engines, packageManager)
- Updated `node_tool` to v0.17.
  - Added support for `volta.extends` when detecting a version.
- Updated `node_depman_tool` to v0.16.
  - Improved `package.json` parsing.
- Updated `python_uv_tool` to v0.3.
  - Added detection sources: `uv.toml`, `pyproject.toml`

#### ⚙️ Internal

- Updated dependencies.

## 0.49.5

#### 🚀 Updates

- Added a global `--log-file` option (and `PROTO_LOG_FILE` environment variable) that will write all logs to a file.
  - This is useful for debugging issues that are hard to reproduce, or when you want to keep a log of the commands ran.

#### ⚙️ Internal

- Updated dependencies.

## 0.49.4

#### 🚀 Updates

- Updated `proto run` (and shims) to fallback and run a global executable on `PATH` of the same name if a version was not configured and detected.
  - This change aims to mitigate a situation where the `~/.proto/shims` file takes precedence on `PATH` but proto should not be used.

#### 🐞 Fixes

- Fixed some shell quoting/escaping issues on Bash/Zsh.

#### ⚙️ Internal

- Updated dependencies.
- Updated wasmtime to v30 (from v29).

## 0.49.3

#### 🐞 Fixes

- Fixed some weird WASM path handling issues on Windows. For third-party plugin authors, we suggest pulling in the latest PDKs and releasing a new version.
- Fixed an issue where the "new version available" message would appear when running a tool's `--version` and `--help` commands.

#### 🧩 Plugins

- Updated all plugins to pull in the path fixes.
- Updated `node_tool` to v0.16.2.
  - Added experimental musl (alpine) support.

## 0.49.2

#### 🚀 Updates

- Added support for bzip2, xz/lzma, and zstd compression for zip archives.

#### 🐞 Fixes

- Fixed an issue where terminal prompt validation would not trigger.
- Fixed some Nushell issues for the `proto activate` flow.
  - You'll need to regenerate the module: `(proto activate nu) | save ~/.config/nushell/proto-hook.nu`

#### ⚙️ Internal

- Updated Rust to v1.87.0.
- Updated dependencies.

## 0.49.1

#### 🐞 Fixes

- Fixed a regression with virtual paths that broke path composition.
  - This primarily affects the `rust` tool.

#### ⚙️ Internal

- Updated dependencies.

## 0.49.0

#### 🚀 Updates

- Added a new RFC for lockfiles: https://github.com/moonrepo/proto/issues/779
- Updated `proto activate` to no longer take a snapshot of `PATH` that can become stale.
- Updated multi `proto install` to write a markdown compatible error log when a tool fails to install.
- Removed timeouts from plugin calls.
- WASM API
  - Added `SendRequestInput.headers` field.
  - Reworked the `VirtualPath` enum/type.

#### 🐞 Fixes

- Fixed `PATH` modifications after `proto activate` being lost.

#### ⚙️ Internal

- Updated dependencies.

## 0.48.1

#### 🚀 Updates

- WASM API
  - Added `HostEnvironment.ci` field.
  - Added `InstallHook.forced` and `quiet` fields.

#### 🧩 Plugins

- Updated `node_tool` to v0.16.2.
  - Fixed `bundled-npm` install not respecting `--force` and `--quiet` args.

## 0.48.0

#### 🚀 Updates

- Added internal lockfile records that will validate against checksums for authenticity.
  - Records are stored for each tool in their inventory manifest: `~/.proto/tools/<name>/manifest.json`
  - This is not retroactive and will only apply to installed tools going forward.
- Added a new Ctrl+C handler on Windows for shims, that should pass the signal down to the
  underlying executable, instead of being captured in the shim. This is based on Cargo's implementation.
- Added support for SHA512 checksums.
- Added support for Windows checksum files generated with `Get-FileHash`.
- Updated `proto install <tool>` to detect a version from the current directory if a version is not provided.
- WASM API
  - Added `Checksum` and `ChecksumAlgorithm` APIs.
  - Added `NativeInstallOutput.checksum` field.
  - Added `VerifyChecksumInput.download_checksum` field.

#### 🧩 Plugins

- Updated `deno_tool` to v0.15.3.
  - Added checksum support for versions >= v2.
  - Switched to GitHub releases for download URLs.
- Updated `schema_tool` to v0.17.2.
  - Added fields: `platform.*.exes-dirs`, `install.exes.*.parent-exe-args`, `detect.ignore`

#### ⚙️ Internal

- Linux binaries are now built on Ubuntu v22 instead of v20.
- Updated dependencies.

## 0.47.11

#### 🚀 Updates

- Added a light terminal theme. Can be enabled with `--theme=light` or `PROTO_THEME=light`.
  - This is still a work in progress. Open to feedback on color/contrast choices.

#### ⚙️ Internal

- Updated dependencies.

## 0.47.10

#### 🐞 Fixes

- Fixed an issue where `proto upgrade` would fail to fetch the latest version.

#### ⚙️ Internal

- Updated dependencies.

## 0.47.9

#### 🚀 Updates

- Added `ash` shell support (primarily for alpine).

#### ⚙️ Internal

- Updated Rust to v1.86.0.
- Updated dependencies.

## 0.47.8

#### 🐞 Fixes

- Fixed an issue where progress bars were rendering incorrectly.

## 0.47.7

#### 💥 Breaking

- Reverted the ability for proto to shim itself, and in turn the ability to pin the proto version.
  - This was causing large process trees, where proto would recursivelay call itself, and eating up a lot of resources.
  - We automatically attempt to remove the old shims, but if you run into any weirdness, you may need to manually remove `~/.proto/shims/proto` and `~/.proto/shims/proto-shim`.
  - We'll revisit this feature in a future release.

#### ⚙️ Internal

- Updated dependencies.

## 0.47.6

#### 🚀 Updates

- Added `PROTO_AUTO_INSTALL_HIDE_OUTPUT` to install the progress output when auto-install is triggered.
- Updated auto-install output not to show when `--version` or `--help` is passed.

#### 🐞 Fixes

- Attempted fix for an issue where CTRL-C/BREAK signals were not propagating correctly on Windows.
- Fixed an issue where we were converting the casing of certain JSON/YAML schema keys that shouldn't be converted.

#### ⚙️ Internal

- Updated Rust to v1.85.1.
- Updated dependencies.

## 0.47.5

#### 🚀 Updates

- Added a way for plugins to prepend arguments for parent executable based commands.
- WASM API
  - Added `ExecutableConfig.parent_exe_args`.

#### 🐞 Fixes

- Fixed an issue where `proto upgrade` would fail when the `proto` shim is intercepting the execution.
- Fixed an issue where the `load_versions` WASM call would fail for plugins with an older PDK version.

## 0.47.4

#### 🚀 Updates

- Updated `proto run` (and shims) to not error with "not a built-in plugin" when the executable exists globally on `PATH`, but is currently not configured/managed by proto in the working directory.
  - This error can occur when a `~/.proto/shims` file exists for a tool, but the version/plugin is not configured.
  - This should make interoperability a little bit nicer.
- Reduced the amount of `locate_executables` calls for certain flows when linking binaries.

#### 🐞 Fixes

- Fixed an issue where `proto activate` would load more plugins than necessary, causing a performance hit.
- Fixed an issue during `--build` where the system package manager would error attempting to load existing packages.

#### ⚙️ Internal

- Updated dependencies.

## 0.47.3

#### 🐞 Fixes

- Removed the global pinning that is triggered during `proto upgrade`. This fixes a weird edge case that puts your store in a broken state. This change won't be noticeable until after you upgrade to this version.

## 0.47.2

#### 🚀 Updates

- Improved the asdf backend integration.
- WASM API
  - Added a new `ToolUnresolvedContext` type to better differentiate what values are actually available during certain operations.
  - Added `BuildInstructionsInput.install_dir` and `LocateExecutablesInput.install_dir` field.
  - Added `RunHookResult.paths` field.

#### 🧩 Plugins

- Updated `asdf_backend` to v0.2.
  - Added `exec-env` experimental script support. Runs as a `pre-run` hook to extract any set environment variables.
  - Added `latest-stable` script support when the alias "stable" is used for a version.
  - Reduced the amount of calls made for converting `/proto/backends` virtual paths into a real path.

#### 🐞 Fixes

- Fixed an issue where `proto plugin` sub-commands wouldn't work correctly with backend related tools.

#### ⚙️ Internal

- Updated dependencies.

## 0.47.1

#### 🐞 Fixes

- Fixed the version backend being lost when pinning via `proto install --pin`.
- Fixed some issues with `proto regen` that require a resolved version to function correctly.
- Fixed the backend repository being `git` pulled too often.
- Fixed backend related shims failing with a no executable found error.

## 0.47.0

#### 💥 Breaking

- WASM API
  - Deprecated `LocateExecutablesOutput.exes_dir` field.
  - Removed `LocateExecutablesOutput.primary`, and `secondary` fields.

#### 🚀 Updates

- Added a new plugin type, `backend`, that allows us to use plugins from 3rd-party version/package managers, with initial support for [asdf](https://asdf-vm.com) (Unix only).
  - To enable, prefix the version with `asdf:`, for example:
    ```
    act = "asdf:0.2"
    ```
  - Or set the new `backend` tool setting.
    ```
    [tools.act]
    backend = "asdf"
    ```
  - The asdf repository will be cloned into `~/.proto/backends`, and the scripts provided will be executed on-demand.
  - Currently does not support the `exec-env` script, which may be required for certain tools.
  - Thanks to @LorenzoBloedow for the contribution!
- Added a new built-in tool: `poetry` (Python)
- Added shim support to the internal `proto` tool, allowing the proto version to be pinned in `.prototools`, and the version to dynamically be detected at runtime. This enables a specific proto version to be used per project.
- Updated `proto install` to now install proto if a version has been defined.
- Updated offline connection checks to also ping IPv6 addresses for Google & CloudFlare DNS.
  - Added a `PROTO_OFFLINE_IP_VERSION` to control which version to only check against.
- WASM API
  - Added `DownloadPrebuiltOutput.checksum` field.
  - Added `DetectVersionInput` struct.
  - Added `LocateExecutablesOutput.exes_dirs` field.
  - Added `ParseVersionFileInput.context` field.

#### 🧩 Plugins

- Added `asdf_backend` v0.1.
- Added `python_poetry_tool` v0.1.
- Updated `proto_tool` to v0.5.1.
  - Now supports shims.
- Updated `rust_tool` to v0.13.1.
  - Better rustup install handling.

#### ⚙️ Internal

- Updated Rust to v1.85.
- Updated dependencies.

## 0.46.1

#### 🐞 Fixes

- Fixed an issue where duplicate tools would load, resulting in rename/file not found errors.

## 0.46.0

#### 💥 Breaking

- WASM API
  - Removed deprecated `fetch`, `fetch_url`, `fetch_url_bytes`, `fetch_url_text`, and `fetch_url_with_cache` helper functions. Use the newer fetch functions instead.

#### 🚀 Updates

- Added `$XDG_DATA_HOME` support when detecting the proto store. Will be used if `$PROTO_HOME` is not set, and will fallback to `$HOME/.proto`.
- Added `settings.build` configuration, allowing aspects of the build from source process to be customized.
- Updated `proto install` to log checkpoints instead of rendering progress bars in a non-TTY environment.
- Updated `proto install` to support build from source when installing multiple tools.
  - If the build fails, a markdown compatible log file will be written to the current directory.
- Disabled HTTP request caching when in a Docker container.
- Improved our errors implementation, rewriting some error messages, and updating error codes.
- Started on a new "backend" plugin system, allowing third-party tools to be used as proto plugins.
  - For example, asdf on Unix, and scoop on Windows. This will land in the next release.
- WASM API
  - Added `BuildInstruction::RemoveAllExcept` variant.
  - Added `register_backend` plugin function.
  - Added `fetch`, `exec`, `exec_captured`, `exec_streamed`, `get_host_env_var`, `set_host_env_var`, `add_host_paths`, `into_real_path`, and `into_virtual_path` helper functions.
  - Added `generate_build_install_tests!` test macro.
  - Renamed `ToolMetadataInput` to `RegisterToolInput`.
  - Renamed `ToolMetadataOutput` to `RegisterToolOutput`.

#### 🧩 Plugins

- Updated `bun_tool` to v0.15.
- Updated `deno_tool` to v0.15.
- Updated `go_tool` to v0.16.
- Updated `moon_tool` v0.3.
- Updated `node_tool` to v0.16.
- Updated `node_depman_tool` to v0.15.
- Updated `python_tool` to v0.14.
- Updated `python_uv_tool` v0.2.
- Updated `ruby_tool` v0.2.
- Updated `rust_tool` to v0.13.
- Updated `schema_tool` to v0.17.

#### ⚙️ Internal

- Updated dependencies.
- Updated wasmtime to v29 (from v26).

## 0.45.2

#### 🚀 Updates

- Improved build from source.
  - Instead of installing all system dependencies, we will now only install those that are missing.
  - Before installing, we now prompt you whether to install, skip, or use `sudo`.
  - Git repositories are now cloned with depth=1.
  - Builders can now configure secondary executables.
- WASM API
  - Added `BuilderInstruction.exes` field.
  - Added `LoadVersionsInput.context` field.
  - Added `ResolveVersionInput.context` field.

#### 🧩 Plugins

- Updated `schema_tool` to v0.16.4.
  - Added additional `version` tokens to TOML, JSON, and YAML plugins.

#### ⚙️ Internal

- Updated dependencies.

## 0.45.1

#### 🐞 Fixes

- Fixed an issue where generating all the `~/.proto/bin` files for a tool may result in missing file warnings.
  - Previously, we assumed that the exe locations from the resolved version would apply to all the versions being linked, but this isn't always true and isn't backwards compatible.
  - We've now updated the bin linking to make a WASM API call for _each_ version being linked when locating exes, in hopes that this now finds the correct locations.
- Fixed some directory unlocking issues.

#### 🧩 Plugins

- Updated `python_tool` to v0.13.1.
  - Improved logic that detects legacy installs.

## 0.45.0

#### 🚀 Updates

- Added new built-in tools: `moon`, `uv` (Python), and `ruby`.
- Added a new interactive "build from source" flow for many built-in tools.
  - Added `--build` and `--no-build` to `proto install`.
  - Supported for `deno`, `go`, `moon`, `node`, `python`, and `ruby`.
- WASM API
  - Added a `build_instructions` plugin function for building from source, with associated structs and enums.
  - Added a `ToolMetadataOutput.default_install_strategy` field, which defaults to prebuilds.
  - Added a `ToolMetadataOutput.unstable` field, which can mark the tool as unstable.
  - Added a `ToolContext.temp_dir` field.

#### 🧩 Plugins

- Added `moon_tool` v0.1.
- Added `python_uv_tool` v0.1.
- Added `ruby_tool` v0.1 (via `ruby-build`).
- Updated `bun_tool` to v0.14.1.
- Updated `deno_tool` to v0.14.
  - Added build from source support.
- Updated `go_tool` to v0.15.
  - Added build from source support.
- Updated `node_tool` to v0.14.
  - Added build from source support.
- Updated `node_depman_tool` to v0.14.2.
- Updated `python_tool` to v0.13.
  - Added build from source support (via `python-build`).
- Updated `rust_tool` to v0.12.1.

## 0.44.7

#### 🚀 Updates

- Updated `proto install`, `proto outdated`, and `proto status` to respect the `settings.detect-strategy` setting.

#### 🐞 Fixes

- Fixed an issue where cached versions may be written to the wrong location.

## 0.44.6

#### 🚀 Updates

- Updated parallel tool loading to only loads tools that have a configured version, instead of loading all tools that proto is aware of (like built-in tools). Should see better performance for commands that require loading multiple tools.

#### 🐞 Fixes

- Fixed an issue where PowerShell would error trying to remove an environment variable that hasn't been set.

#### ⚙️ Internal

- Updated Rust to v1.84.

## 0.44.5

#### 🚀 Updates

- Updated `auto-clean` to only run on the `proto activate`, `install`, `outdated`, `regen`, and `status` commands.

#### 🐞 Fixes

- Fixed an issue where `proto setup` would hang during proto installation when the command is piped into.
- Fixed an issue where `auto-clean` would delete things over 0 days old.

## 0.44.4

#### 🐞 Fixes

- Fixed an issue where interactive prompts sometimes wouldn't be displayed.
- Fixed `NO_COLOR` and `FORCE_COLOR` being unexpectedly set in some situations.
- Potentially fixed an issue where PowerShell `proto activate` would fail to execute with `Invoke-Expression`.

#### ⚙️ Internal

- Renamed `moonrepo/tools` to `moonrepo/plugins`.

## 0.44.3

#### 🐞 Fixes

- Fixed an issue where the terminal width isn't available in CI, causing a panic.

## 0.44.2

#### 🚀 Updates

- Changed the "is proto process running?" check during `proto upgrade` to a confirmation prompt, instead of a hard error, allowing you to continue the upgrade if you so wish.
  - Added more logging around the process checks to understand what is going on.

#### ⚙️ Internal

- Updated dependencies.

## 0.44.1

#### 🐞 Fixes

- Fixed some minor UI layout issues.

## 0.44.0

This is a unique release that focused primarily on cleaning up our current commands, either by removing arguments, or merging functionality. On top of that, we've refactored all the terminal output using a new UI library powered by [iocraft](https://docs.rs/iocraft/latest/iocraft/). Read the blog post for more information!

#### 💥 Breaking

- Removed the `proto list` and `proto list-remote` commands, use `proto versions` instead.
- Removed the `--global` option from `proto alias`, `unalias`, `pin`, and `unpin`, use `--to` or `--from` instead.
- Removed the `--purge` option from `proto clean`, use `proto uninstall` instead.
- Removed the `--purge-plugins` option from `proto clean`, use `proto clean plugins` instead.

#### 🚀 Updates

- Implemented a new terminal user interface (TUI) and output style for _all_ commands.
- Added a `--yes` option to `proto outdated`, that skips confirmation prompts.
- Added a `--json` option to `proto clean`, to capture the cleaned result as JSON.
- Added a new command, `proto versions <tool>`, that lists all available remote and installed versions/aliases.
- Added a confirmation prompt to `proto uninstall` flows.
- Updated `proto clean` to accept a target in which to clean as the 1st argument. For example, `proto clean cache`.
- Moved the `--json` and `--yes` options into global options.

#### 🧩 Plugins

- Updated `python_tool` to v0.12.2.
  - Switched to `astral-sh/python-build-standalone` from `indygreg/python-build-standalone` for pre-built images.

## 0.43.3

#### 🐞 Fixes

- Fixed an issue where an empty globals directory was being skipped instead of being used as a fallback.

## 0.43.2

#### 🐞 Fixes

- Fixed an issue where the globals directory may not exist for the `pre_run` hook.
- Fixed invalid Nushell syntax generated from `proto activate`.

## 0.43.1

#### 🐞 Fixes

- Fixed invalid PowerShell syntax generated from `proto activate`.

## 0.43.0

#### 🚀 Updates

- Added a system that allows plugins to require other plugins to be installed, before they will install.
- Added an `--on-init` option to `proto activate`, which will trigger the activation hook immediately in the shell, instead of waiting for a directory/prompt change to occur.
  - If you were manually executing `_proto_hook` before, this will now fail. Please remove!
- Added support for loading `.env` files through the special `env.file` and `tools.*.env.file` settings.
  ```toml
  [env]
  file = ".env"
  ```
- Added support for `~/.netrc` configuration to all HTTP requests.
- Improved implementation of HTTP request/response caching. Now takes into account [HTTP cache semantics](https://github.com/kornelski/rusty-http-cache-semantics).
- Updated `proto install` to multi-install tools in topological order.
- Updated `proto upgrade` to error if there's another process of proto currently running.
- Updated `proto setup` to default to a fallback shell if none could be detected, instead of erroring.
- WASM API
  - Added `ToolMetadataOutput.requires`, allowing the plugin to require other plugins. For example, npm requires node.

#### 🐞 Fixes

- Fixed the order of shell profiles/configs when applicable.
- Updated `proto setup` to inherit `PROTO_HOME` if already set, instead of defaulting to `$HOME/.proto`.

#### 🧩 Plugins

- Updated `node_depman_tool` to v0.14.1.
  - Added `node` as a required plugin.
- Updated `python_tool` to v0.12.1.
  - Fixed an issue where our bin linking would point to an invalid executable path.
- Updated `schema_tool` to v0.16.2.
  - Added `metadata.requires`, for defining plugin requirements.

#### ⚙️ Internal

- Updated identifiers, versions, and locators to use [compact strings](https://crates.io/crates/compact_str).
- Updated wasmtime to v26 (from v23).
- Updated Rust to v1.83.

## 0.42.2

#### 🚀 Updates

- When adding or viewing a plugin, we now display any deprecation messages from the plugin to the user.
- WASM API
  - Added `ToolMetadataOutput.deprecations`.

#### 🧩 Plugins

- Updated `schema_tool` to v0.16.1.
  - Brought back `platform.*.bin-path` to support legacy plugin configs.

## 0.42.1

#### 🚀 Updates

- When installing many tools with `proto install|use`, a failed install for a single tool will no longer abort the install of the other tools.
- Added more logging to debug the "File exists (os error 17)" issue.

#### 🐞 Fixes

- Fixed the wrong `proto_version` being passed to WASM function calls.
- When usign the Bash shell, will avoid using `.bash_profile` unless it explicitly exists. This is to support Ubuntu `.profile` setups.

## 0.42.0

#### 💥 Breaking

- Each tool's primary executable file name is no longer based on the plugin's identifier, and is now based on what's configured in the new `LocateExecutablesOutput.exes` setting.
- We've reworked how the `~/.proto/bin` directory works. Instead of only symlinking globally pinned versions (from `~/.proto/.prototools`), we now create a symlink for every tool executable, and every major + minor version installed within that tool. For example, when we install `node`, we may have the following:
  - `~/.proto/bin/node` - Points to the highest installed version.
  - `~/.proto/bin/node-<major>` - Points to the highest version within that major range (`~major`). Is created for each separate major version, for example: `node-20`, `node-22`.
  - `~/.proto/bin/node-<major>.<minor>` - Points to the highest version within that major + minor range (`~major.minor`). Is created for each separate major + minor version, for example: `node-20.1`, `node-22.4`.
  - `~/.proto/bin/node-canary` - Points to a canary install, if it exists.
- WASM API
  - Deprecated `LocateExecutablesOutput.primary` and `LocateExecutablesOutput.secondary` (use `exes` instead).
  - Updated `ToolMetadataOutput.plugin_version` to a `Version` type instead of `String`.

#### 💥 Breaking

- Removed `--global` arg from `proto plugin add|remove`.

#### 🚀 Updates

- Added support for JSON and YAML based configurations for non-WASM schema based plugins. This is an alternative to TOML, but supports all the same settings.
- We now cache all text-based HTTP requests made from WASM plugins for 12 hours. This should greatly reduce the overhead cost of making requests, and will help for situations where an internet connection is lost.
- WASM API
  - Added `ExecutableConfig.primary`.
  - Added `LocateExecutablesOutput.exes`.
  - Added `ToolMetadataOutput.minimum_proto_version`.
  - Added `ParseVersionFileInput.path`.

#### 🐞 Fixes

- Fixed an issue where `proto upgrade` would pin `proto` to `~/.proto/.prototools`.

#### 🧩 Plugins

- Updated `bun_tool` to v0.14.
- Updated `deno_tool` to v0.13.
- Updated `go_tool` to v0.14.
- Updated `node_tool` to v0.13.
- Updated `node_depman_tool` to v0.14.
  - Added support for `volta.extends`: https://docs.volta.sh/advanced/workspaces
  - Updated `volta` to take precedence over `engines` in `package.json`.
- Updated `python_tool` to v0.12.
  - Removed `python<major>` and `pip<major>` executables. Use the new bins feature instead.
  - Added `~/.local/bin` as a globals lookup directory.
- Updated `rust_tool` to v0.12.
- Updated `schema_tool` to v0.16.
  - Removed `platform.*.bin-path` support (use `exe-path` instead).
  - Deprecated `install.primary` and `install.secondary`.
  - Added `install.exes` for defining primary and secondary executables.

#### ⚙️ Internal

- Updated Rust to v1.82.

## 0.41.7

#### 🐞 Fixes

- Fixed an issue where command lookup within `PATH` may return an invalid result.

## 0.41.6

#### 🚀 Updates

- Added more internal logging when executing commands or making requests.
- Updated `PROTO_DEBUG_COMMAND` environment variable to support streaming the output of a running command to the terminal if set to "stream".

## 0.41.5

#### 🚀 Updates

- Added a `--log verbose` level, which includes span information on top of the trace level.

#### 🐞 Fixes

- Fixed an issue where `--dump` can be interrupted.

## 0.41.4

#### 🚀 Updates

- Added support for bz2 archives.

#### 🧩 Plugins

- Updated `schema_tool` (TOML) to v0.15.1.
  - Added `{versionMajor}`, `{versionMajorMinor}`, `{versionYear}`, `{versionYearMonth}`, `{versionPrerelease}`, and `{versionBuild}` tokens.

#### ⚙️ Internal

- Updated dependencies.

## 0.41.3

#### 🐞 Fixes

- Attempted fix for a panic that occurs when unlocking a directory on Windows Server.

## 0.41.2

#### 🚀 Updates

- Added a `--force` option to `proto install` that can force a reinstall of an existing tool.

#### 🐞 Fixes

- Fixed an issue where `canary` versions could not be ran as they would always be reported as not installed.

#### 🧩 Plugins

- Updated `node_tool` to v0.12.2.
  - Fixed "bundled" npm overwriting the pinned npm version.
- Updated `node_depman_tool` to v0.13.1.
  - Updated shared globals injection to work for all npm commands and not just add/remove.

#### ⚙️ Internal

- Updated dependencies.

## 0.41.1

#### 🧩 Plugins

- Updated `node_tool` to v0.12.1.
  - Fixed arm64 -> x64 compatibility not working correctly for versions < 16.

## 0.41.0

#### 🚀 Updates

- Added support for updating the `~/.prototools` file (root of user home directory).
- Added `--pin=user` to `proto install`.
- Added `--to=global|local|user` to `proto alias`, `pin`, and `plugin add`.
- Added `--from=global|local|user` to `proto unalias`, `unpin`, and `plugin remove`.
- Added aliases for pin locations.
  - `cwd` -> `local`
  - `home` -> `user`
  - `store` -> `global`
- Added new `settings.offline` settings that control how offline checks work.
- Deprecated the `--global` flag.

#### ⚙️ Internal

- Updated Rust to v1.81.
- Updated WASM runtime.

## 0.40.4

#### ⚙️ Internal

- Re-released as previous deploy failed.

## 0.40.3

#### 🚀 Updates

- Added a new `settings.http.secure-proxies` setting that always handles `https` requests.

#### 🐞 Fixes

- Fixed an issue where partially downloaded files would trigger checksum failures.

## 0.40.2

#### 🐞 Fixes

- Fixed a regression where `all` no longer worked for `--config-mode`.

## 0.40.1

#### 🚀 Updates

- Improved Nushell generated syntax.

#### 🐞 Fixes

- Fixed `--help` not showing possible values for `--config-mode`.

## 0.40.0

#### 💥 Breaking

- Removed `--include-global` and `--only-local` flags from all applicable commands. Use the new `--config-mode` instead.
- WASM API
  - Removed the `ToolMetadataOutput.inventory.disable_progress_bars` field.
  - Removed the `is_musl` function. Use the host environment instead.
  - Migrated testing APIs to async instead of sync.
  - Deprecated many functions.

#### 🚀 Updates

- Added a new `--config-mode` (`-c`) global option that controls how configuration are loaded.
  - Supports the following values:
    - `global` - Only load `~/.proto/.prototools`.
    - `local` - Only load `./.prototools` in the current directory.
    - `upwards` (default) - Load `.prototools` while traversing upwards, but do not load `~/.proto/.prototools`.
    - `upwards-global` - Load `.prototools` while traversing upwards, and do load `~/.proto/.prototools`.
  - When not provided, the default mode is dependent on the command being ran.
    - For `activate`, `install`, `outdated`, `status` -> `upwards`
    - Everything else -> `upwards-global`
- Updated `proto install` to show detailed progress bars.
  - Includes downloaded bytes / total bytes stats.
  - Displays the current phase of the install (download, unpack, etc).
  - Displays multiple progress bars when installing many tools.
- Updated HTTP requests that occur from WASM to utilize the same HTTP client that proto does. This allows for the `[settings.http]` settings to be used, which weren't previously.
- WASM API
  - Added `ToolMetadataOutput.config_schema`, which can be used to define a JSON schema for the plugins configuration.
  - Added a new `send_request` host function, that uses the same HTTP client as proto does.
  - Added `fetch_bytes`, `fetch_json`, and `fetch_text` functions that use this new host function.

#### 🧩 Plugins

- Updated `bun_tool` to v0.13.
- Updated `deno_tool` to v0.12.
- Updated `go_tool` to v0.13.
- Updated `node_tool` to v0.12.
- Updated `node_depman_tool` to v0.13.
- Updated `python_tool` to v0.11.
- Updated `rust_tool` to v0.11.
- Updated `schema_tool` to v0.15.

#### ⚙️ Internal

- We now provide a plugin for proto itself, so you can now do `proto install proto`. However, this doesn't link bins/shims and is primarily used internally for upgrade/install flows.

## 0.39.7

#### 🚀 Updates

- We rewrote our self-upgrade to account for more edge cases and based its functionality on [other implementations](https://github.com/mitsuhiko/self-replace) in the Rust ecosystem. It should be more reliable moving foward, but if you're on a broken version of proto that can't self-upgrade, reinstall proto entirely to pull the latest version.

#### 🐞 Fixes

- Fixed a "Failed to copy" or "Text file busy" error when self-upgrading proto.

## 0.39.6

#### 🐞 Fixes

- Fixed a potential race condition with the auto-clean that was triggering a file rename/move error.

## 0.39.5

#### 💥 Breaking

- We've discovered a bug with the new "pin proto version" feature that will require non-trivial amount of work to resolve correctly. However, to resolve the bug at this time, the pinning functionality will now only work if you run `proto activate` in your shell.

#### 🚀 Updates

- Improved performance slightly for `proto activate`.
- Improved the logic around cleaning the `~/.proto/tools/proto` directory.
- Updated the `auto-clean` setting to automatically run in more contexts.

## 0.39.4

#### 🐞 Fixes

- Fixed an issue where `proto activate --include-global` would not pass arguments down to its child processes.

## 0.39.3

#### 🚀 Updates

- Added `--check` and `--json` options to `proto upgrade`.
- Added an explicit version argument to upgrade/downgrade to for `proto upgrade`.

#### 🐞 Fixes

- Fixed an issue where `proto upgrade` may error with access denied when renaming binaries.

#### 🧩 Plugins

- Updated `node_tool` to v0.11.8.
  - Fixed macOS nightly detection.

## 0.39.2

#### 🚀 Updates

- Updated `proto diagnose` to check the current proto version.

#### 🐞 Fixes

- Disabled the version check requests for `proto activate`.

#### 🧩 Plugins

- Updated `deno_tool` to v0.11.4.
  - Updated canary to find an applicable release based on the current os/arch combination.
- Updated `node_tool` to v0.11.7.
  - Updated canary to find an applicable release based on the current os/arch combination.

## 0.39.1

#### 🚀 Updates

- Updated `proto activate` to set `PROTO_HOME` if it is not defined in the current shell.

#### 🐞 Fixes

- Fixed a performance regression on `proto activate`. Should exit immediately now.

## 0.39.0

#### 💥 Breaking

- Updated `proto activate` to not include tools without a configured version and to not include global tools found in `~/.proto/.prototools` by default.
  - If you would like to include global tools, pass `--include-global`.
  - Do be aware that having a lot of global tools will cause considerable performance loss when activation is triggered.

#### 🚀 Updates

- Added a new setting to `.prototools`, `settings.builtin-plugins`, that can be used to disable all built-in plugins, or only allow a few select plugins.
  - Supports a boolean or list of plugin names.
  - All are enabled by default for backwards compatibility.
- Added `PROTO_NO_MODIFY_PROFILE` and `PROTO_NO_MODIFY_PATH` environment variables to `proto setup` (for automated workflows).
- Updated `proto status` to display and include versions from ecosystem files (`.nvmrc`, etc).
- Updated `github://` plugin locators to support monorepos. Append the project name (that tags are prefixed with) to the path: `github://moonrepo/plugins/node_tool`
- Merged `proto use` and `proto install` commands. If no arguments are provided to `proto install`, it will install all configured tools.
- You can now pin a version of proto itself within `.prototools`, and proto shims will attempt to run proto using that configured version, instead of the global version.
  ```toml
  proto = "0.38.0"
  ```

#### 🧩 Plugins

- Updated `go_tool` to v0.12.
  - Changed the `gobin` setting to `false` by default.
- Updated `node_depman_tool` to v0.12.
  - Added a `dist-url` config setting, allowing the download host to be customized.

#### ⚙️ Internal

- Updated Rust to v1.80.

## 0.38.4

#### 🐞 Fixes

- Attempted fix for some certificate issues when making requests.

## 0.38.3

#### 🧩 Plugins

- Updated `go_plugin` to v0.11.4.
  - Fixed `go.mod`/`go.work` version detection/parsing on Windows.
- Updated `node_depman_plugin` to v0.11.6.
  - Fixed the shared globals directory not resolving correctly.

## 0.38.2

#### 🚀 Updates

- Improved our logic around "update shell profile if not already setup".

#### 🐞 Fixes

- Fixed powershell syntax when joining paths and environment variables.

## 0.38.1

#### 🚀 Updates

- Support `.x` when parsing versions. Will be treated as `*`.

#### 🐞 Fixes

- Fixed and removed some "unreachable" branches when parsing versions.

## 0.38.0

#### 💥 Breaking

- While not a direct breaking change, we've added escaping/quoting logic to shell injected values, which was required for the new activation workflow. Please report an issue on GitHub or Discord if the value we injected has incorrect syntax!

#### 🚀 Updates

- Added an experimental command called `proto activate` that can be ran within your shell profile to "activate the proto environment", by setting necessary environment variables and paths when changing directories.
  - Globally installed packages will now be available automatically. This wasn't possible through shims alone.
  - Binaries that come pre-installed with a tool (and are not shims) will also be available automatically.
- Added support for [murex](https://murex.rocks/) shells.
- Added a `--include-global` flag to `proto use`, that will also install globally configured tools.
- WASM API
  - Added `LocateExecutablesOutput.exes_dir` field.

#### 🧩 Plugins

- Updated `node_plugin` and `node_depman_plugin` to v0.11.4.
- Updated `python_plugin` to v0.10.4.
- Updated `rust_plugin` to v0.10.5.
  - Respect `CARGO_HOME` during rustup installation.
- Updated `schema_plugin` (TOML) to v0.14.0.
  - Added `platform.*.exes_dir`.
  - Renamed `platform.*.bin_path` to `exe_path`.

## 0.37.2

#### 🐞 Fixes

- Fixed `proto upgrade` not working correctly when the release is in progress, or not available yet.

#### 🧩 Plugins

- Updated `bun_plugin` to v0.12.2.
- Updated `deno_plugin` to v0.11.2.
- Updated `go_plugin` to v0.11.2.
- Updated `node_plugin` and `node_depman_plugin` to v0.11.3.
- Updated `python_plugin` to v0.10.2.
- Updated `rust_plugin` to v0.10.3.
  - Updated `RUSTUP_HOME` to support relative paths.
- Updated `schema_plugin` (TOML) to v0.13.1.
  - Updated `resolve.aliases` to support ranges, requirements, and aliases.
  - Updated `resolve.version-pattern` and `resolve.git-tag-pattern` to support year/month/day regex group names (for calver support).

## 0.37.1

#### 🧩 Plugins

- Updated `node_plugin` and `node_depman_plugin` to v0.11.2.
  - Fixed yarn "2.4.3" not resolving or downloading correctly.
- Updated `python_plugin` to v0.10.2.
  - Will now create a pip shim that includes the major version, for example, `pip3`.

## 0.37.0

#### 💥 Breaking

- WASM API
  - Changed `SyncManifestOutput` `versions` field to the `VersionSpec` type instead of `Version`.
  - Changed `LoadVersionsOutput` `canary`, `latest`, and `aliases` fields to the `UnresolvedVersionSpec` type instead of `Version`.
  - Changed `LoadVersionsOutput` `versions` fields to the `VersionSpec` type instead of `Version`.
  - Renamed `VersionSpec::Version` to `VersionSpec::Semantic`. The inner `Version` must also be wrapped in a `SemVer` type.

#### 🚀 Updates

- Added experimental support for the [calver](https://calver.org) (calendar versioning) specification. For example: 2024-04, 2024-06-10, etc.
  - There are some caveats to this approach. Please refer to the documentation.
  - This _should_ be backwards compatible with existing WASM plugins and tools, but in the off chance it is not, please pull in the new PDKs and publish a new release, or create an issue.
- Added a new command, `proto diagnose`, that can be used to diagnose any issues with your current proto installation.
  - Currently diagnoses proto itself, but in the future will also diagnose currently installed tools.
- WASM API
  - Added `VersionSpec::Calendar` and `UnresolvedVersionSpec::Calendar` variant types.

#### ⚙️ Internal

- Improved command execution. May see some slight performance gains.
- Updated wasmtime to v21 (from v17).
- Updated Rust to v1.79.

## 0.36.2

#### 🚀 Updates

- Added Nushell support to `proto completions`.

## 0.36.1

#### 🚀 Updates

- Improved logic to detect the `proto-shim` binary when proto is installed in non-standard locations.

## 0.36.0

#### 🚀 Updates

- Added a `proto plugin search` command that can be used to search for community created plugins.
- Added a `proto unpin` command, for removing a pinned version from a `.prototools` file.
- Updated `proto uninstall` to also remove entries from `.prototools` if the version was uninstalled.
- Updated plugin locator strings to use common protocol syntax. The custom `source:` syntax is deprecated.
  - `source:./file.wasm` -> `file://./file.wasm`
  - `source:https://url.com/file.wasm` -> `https://url.com/file.wasm`
  - `github:org/repo` -> `github://org/repo`
- Updated some error messages to include copy for work arounds.

#### 🐞 Fixes

- Fixed invalid `PATH` syntax for Elvish shell.

#### 🧩 Plugins

- Updated `bun_plugin` to v0.12.1.
- Updated `deno_plugin` to v0.11.1.
- Updated `go_plugin` to v0.11.1.
- Updated `node_plugin` and `node_depman_plugin` to v0.11.1.
- Updated `python_plugin` to v0.10.1.
- Updated `rust_plugin` to v0.10.1.
- Updated `schema_plugin` (TOML) to v0.13.0.
  - Added `resolve.aliases` and `resolve.versions` settings, allowing an explicit list of aliases and versions to be defined.

#### ⚙️ Internal

- We now lock the bin/shims directory when creating/removing files.
  - This is an experiment to help avoid race conditions where multiple proto processes are all trying to write to the same location.
  - If this results in too large of a performance hit, we'll remove the locking.
- Reworked how serde defaults are applied for input/output plugin function types.

## 0.35.5

#### 🐞 Fixes

- Fixed version parsing when ranges included a leading `v`, for example `>=v18.0.0`.

## 0.35.4

#### 🐞 Fixes

- Fixed some scenarios where the shims were unnecessarily being created.

## 0.35.3

#### 🐞 Fixes

- Attempted fix for the "inventory directory has been overridden" error (primarily happens with the Rust plugin).

## 0.35.2

#### 🚀 Updates

- Added a `PROTO_DEBUG_SHIM` environment variable, which will output some debug information for the shim executable. This will help uncover issues with the shim itself.

## 0.35.1

#### 🧩 Plugins

- Updated `go_plugin` to v0.11.1.
  - Added `gofmt` as a secondary shim/binary.
  - Updated `go.mod` version parsing to use better ranges.

## 0.35.0

#### 🚀 Updates

- Added experimental support for the following shells: ion, nu, xonsh.
- Added a global `--dump` flag, that will dump a trace profile that can be inspected in `chrome://tracing`.
  - Is not supported for `proto run` or when running a tool shim.
- Updated `proto setup` to prompt the user to select a shell if one could not be detected.

#### 🧩 Plugins

- Updated `bun_plugin` to v0.12.0.
- Updated `deno_plugin` to v0.11.0.
- Updated `go_plugin` to v0.11.0.
- Updated `node_plugin` and `node_depman_plugin` to v0.11.0.
- Updated `python_plugin` to v0.10.0.
- Updated `rust_plugin` to v0.10.0.
- Updated `schema_plugin` (TOML) to v0.12.

#### ⚙️ Internal

- Updated Rust to v1.78.
- Started on "build from source" APIs.

## 0.34.4

#### 🚀 Updates

- Added `.zshenv` as a valid shell profile option.

#### 🐞 Fixes

- Fixed `proto outdated --update` erasing other content in the file.

## 0.34.3

#### 🐞 Fixes

- Fixed some edge cases around version resolving.

## 0.34.2

#### 🐞 Fixes

- Another attempted fix for `proto outdated` latest checks.

#### ⚙️ Internal

- Added a lot of trace logs around version resolving.

## 0.34.1

#### 🐞 Fixes

- Fixed an issue where global versions would overwrite local versions in `proto status` and `proto outdated`.
- Fixed an issue where the "latest" alias would sometimes not be resolved.

#### 🧩 Plugins

- Updated `node_plugin` and `node_depman_plugin` to v0.10.3.
  - Fixed yarn "latest" alias pointing to the v1 latest, instead of v4 (berry) latest.

## 0.34.0

#### 💥 Breaking

- Updated `proto install --pin` to pin to the local `.prototools` by default, instead of the global `~/.proto/.prototools`. This now aligns with the other pinning commands and args.

#### 🚀 Updates

- Added a new option for the `detect-strategy` setting, `only-prototools`, that only reads versions from `.prototools`, and not tool related files.
- Added a new command, `proto status`, that shows the status of active tools.
  - An active tool is one that has been configured in `.prototools`.
  - Includes the resolved version, install path, configured path, and more.
- Updated `proto outdated` with a better developer experience.
  - Displays all tools and available updates as a table of data.
  - Includes newest (matching range) and latest versions available.
  - Includes the config file that the tool + version was loaded from.
  - When `--update` is passed, will now prompt to confirm the update.
  - When updating versions, versions are now written to their original config file, instead of local.
  - Updated the `--latest` flag to use the latest version when updating, instead of newest.
- Updated `proto setup` (which is ran during proto installation) to modify the `PATH` system environment variable on Windows. To disable this functionality, pass `--no-modify-path`.

#### 🧩 Plugins

- Added a `dist-url` setting, allowing the distribution download URL to be customized, for the following plugins:
  - bun, deno, go, node
- Updated `bun_plugin` to v0.11.1.
- Updated `deno_plugin` to v0.10.2.
- Updated `go_plugin` to v0.10.2.
- Updated `node_plugin` and `node_depman_plugin` to v0.10.2.

#### 🐞 Fixes

- Fixed `proto clean` accidentally deleting older proto version shims.

## 0.33.0

> This version failed to build correctly, so had to bump another minor.

## 0.32.2

#### 🧩 Plugins

- Updated `bun_plugin` to v0.11.0.
  - Added Windows support.
  - Will now use the baseline build on x64 Linux when available.

## 0.32.1

#### 🐞 Fixes

- Fixed an issue where the version suffix was being stripped from non-version folders in the tool directory. Primarily affects Rust.

#### ⚙️ Internal

- Updated Rust to v1.77.

## 0.32.0

#### 💥 Breaking

- Removed the `PROTO_INSTALL_DIR` environment variable, use `PROTO_HOME` instead.
- Removed the deprecated `/workspace` virtual path prefix, use `/cwd` instead.
- Rewrote the `proto_pdk_test_utils` crate from the ground up to be easier to use.

#### 🚀 Updates

- Cleaned up command stdout and stderr messaging.
- Updated some commands to exit with a non-zero code when data or requirements are missing.
- Implemented a new store structure/layout system for better reliability.

#### 🧩 Plugins

- Updated `bun_plugin` to v0.10.1.
- Updated `deno_plugin` to v0.10.1.
- Updated `go_plugin` to v0.10.1.
- Updated `node_plugin` and `node_depman_plugin` to v0.10.1.
- Updated `python_plugin` to v0.9.
  - Will now create a secondary executable that includes the major version in the file name, for example, `python3`.
- Updated `rust_plugin` to v0.9.1.
- Updated `schema_plugin` (TOML) to v0.11.
  - Added `install.primary` and `install.secondary` settings, for advanced configuring executables.
  - Updated `platform.*.bin-path` to support interpolation.

#### ⚙️ Internal

- Updated dependencies.

## 0.31.5

#### 🐞 Fixes

- Fixed an issue where incorrect newlines were being written to PowerShell profiles.

## 0.31.4

#### 🐞 Fixes

- Fixed `proto clean` and `proto setup` hanging in CI or Docker waiting for input.

## 0.31.3

#### 🚀 Updates

- Updated plugin IDs to support underscores.

#### 🐞 Fixes

- Fixed `.gz` wrapped files not being executable after being unpacked.

## 0.31.2

#### 🐞 Fixes

- Fixed non-tar associated `.gz` archives not being unpacked correctly.
- Fixed musl checks failing on Alpine Linux.

#### 🧩 Plugins

- Updated `schema_plugin` (TOML) to v0.10.1.
  - Added an `install.libc` setting, to customize the libc wording used.

## 0.31.1

#### 🐞 Fixes

- Fixed the globals directory not always being populated correctly. This is required for `shared-globals-dir`.

## 0.31.0

In preparation for an official v1 release, improved stability, and overall developer experience, we're renaming some commands, and removing the "global packages" functionality.

#### 💥 Breaking

- Renamed the `proto tool` commands to `proto plugin`.
- Removed the `proto tool list-plugins` command, and merged its functionality into `proto plugin list`.
- Removed the `proto install-global`, `proto list-global`, and `proto uninstall-global` commands.
- Removed support for the old user config feature (`~/.proto/config.toml`) which was removed in v0.24.
- Removed support for `aliases` and `default_version` in the tool manifest, which was also removed in v0.24.
- Removed the `proto migrate 0.20` and `proto migrate 0.24` commands.
- WASM API
  - Removed `get_tool_id` and `get_proto_environment` helper functions.
  - Removed `install_global` and `uninstall_global` plugin functions.
  - Removed `InstallGlobalInput`, `InstallGlobalOutput`, `UninstallGlobalInput`, `UninstallGlobalOutput` types.

#### 🚀 Updates

- Added a `--resolve` option to `proto pin`, which will resolve the version to a valid value before pinning.
- Added `--aliases` and `--versions` options to `proto plugin list`.
- Added aliases to `proto plugin info`.
- Updated `--pin` option in `proto install` to support "local" and "global" values, allowing the config location to be customized.
  - When `--pin` is passed without a value, will default to "global" for backwards compatibility.
- WASM API
  - Updated the `pre_run` hook to return a result, allowing args/env vars to be injected into the running command.

#### 🐞 Fixes

- Fixed an issue where empty version strings were being parsed, causing failures.

#### 🧩 Plugins

- Updated `bun_plugin` to v0.10.
- Updated `deno_plugin` to v0.10.
- Updated `go_plugin` to v0.10.
- Updated `node_plugin` and `node_depman_plugin` to v0.10.
  - Removed the `intercept-globals` config setting.
  - Added a new `shared-globals-dir` setting, which injects args/env vars into npm/pnpm/yarn commands when they attemp to install global packages.
- Updated `python_plugin` to v0.8.
- Updated `rust_plugin` to v0.9.
- Updated `schema_plugin` (TOML) to v0.10.
  - Removed `globals` and `shims` settings.
  - Added a `platform.*.archs` setting, to limit what architectures are supported for that OS.
  - Added a `packages` setting for managing global packages. Supports `globals_lookup_dirs` and `globals_prefix` sub-settings.

## 0.30.2

#### 🧩 Plugins

- Updated `deno_plugin` to v0.9.1.
  - Added Linux ARM64 support (requires Deno >= v1.41).

#### ⚙️ Internal

- Updated dependencies.

## 0.30.1

#### 🧩 Plugins

- Updated `rust_plugin` to v0.8.1.
  - Uses the full triple target when installing and uninstalling toolchains.
- Updated `schema_plugin` (TOML) to v0.9.1.
  - Updated our regex to support Perl syntax like `\d`.

#### ⚙️ Internal

- Updated Rust to v1.76.

## 0.30.0

#### 💥 Breaking

- WASM API
  - Updated `VirtualPath::real_path` to return an `Option` if conversion fails.

#### 🚀 Updates

- Updated `proto setup` (which is ran during proto installation) to be interactive.
  - Will now prompt you to choose which shell profile to modify, or not at all.
  - Improved the output messages based on the state of the install.
  - Added `--no-profile` and `--yes` arguments to control this.

#### 🐞 Fixes

- Attempted fix for PowerShell profile updates when using Windows 11 and OneDrive folders.

#### 🧩 Plugins

- Updated `node_plugin` and `node_depman_plugin` to v0.9.1.
  - Added version detection support for `volta` in `package.json`.

#### ⚙️ Internal

- Updated dependencies.

## 0.29.1

#### 🐞 Fixes

- Fixed virtual path conversion issues on Windows (mostly affected `rust-plugin`).

## 0.29.0

#### 💥 Breaking

- WASM API
  - Renamed `err!` macro to `plugin_err!`.
  - Renamed `get_tool_id` to `get_plugin_id`.
  - Renamed `get_proto_environment` to `get_host_environment`.
  - Renamed `/workspace` virtual path to `/cwd`.
  - Renamed `ExecCommandInput.env_vars` to `env`.
  - Removed `HostEnvironment.proto_dir` field.
  - Updated `plugin_err!` result to not be wrapped in `Err`.
  - Updated `VirtualPath::join` to return `VirtualPath` instead of `PathBuf`.

#### 🚀 Updates

- Added `env` and `tools.*.env` settings to `.prototools` to support environment variables.
  - Will automatically set variables when a tool is executed.
  - Allows for directory-level and tool-specific variables.
- Added support for environment based config files, like `.prototools.production`.
  - Takes higher precedence than `.prototools`.
  - Can be enabled with the `PROTO_ENV` environment variable.
- Updated `proto tool info` to display aliases and environment variables.
- Updated WASM logs to be shown alongside proto's `--log` output (under the `extism::pdk` namespace).
- WASM API
  - Added color support to error and host log messages through an HTML-like tag syntax.
  - Added `real_path!(buf, ..)` and `virtual_path!(buf, ..)` macro variants for working with `Path` and `PathBuf`.
  - Added a `fetch_url_bytes` function.
  - Improved the implementation of many PDK macros.

#### 🧩 Plugins

- Updated `bun_plugin` to v0.9.
- Updated `deno_plugin` to v0.9.
- Updated `go_plugin` to v0.9.
- Updated `node_plugin` and `node_depman_plugin` to v0.9.
  - Changed the `bundled-npm` and `intercept-globals` settings to be `false` by default (instead of `true`).
- Updated `python_plugin` to v0.7.
- Updated `rust_plugin` to v0.8.
- Updated `schema_plugin` (TOML) to v0.9.
  - Added `globals.bin` setting, for customizing the bin used for installs/uninstalls.

## 0.28.2

#### ⚙️ Internal

- Updates in preparation for the v0.29 release.

## 0.28.1

#### 🚀 Updates

- WASM API
  - Updated the `set_env_var` host function (and `host_env!` macro) to append `PATH` instead of overwriting it, and to also support virtual paths.

#### 🐞 Fixes

- Fixed `proto upgrade` moving the old binary to the wrong location.

#### 🧩 Plugins

- Updated `rust_plugin` to v0.7.1.

## 0.28.0

This release primarily upgrades our WASM runtime. For plugin authors, you'll need to update to the latest PDK and publish a new version. Old plugins are incompatible.

#### 💥 Breaking

- WASM API
  - Refactored the `HostLogInput` enum into a struct (this should be transparent if using the `host_log!` macro).
  - Removed support for old and deprecated APIs: `locate_bins`, `create_shims`.
  - Removed `get_proto_user_config` and `format_bin_name` functions.
  - Updated `get_tool_id` to return a `Result<String>` instead of `String`.
- WASM test utils
  - Removed `WasmTestWrapper::set_environment()` method. Use `create_plugin_with_config` and pass a config object instead.

```rust
// Before
let mut plugin = create_plugin("test-id", sandbox.path());
plugin.set_environment(HostEnvironment {
    arch: HostArch::Arm64,
    os: HostOS::Linux,
    ..Default::default()
});

// After
let plugin = create_plugin_with_config(
  "test-id",
  sandbox.path(),
  HashMap::from_iter([map_config_environment(HostOS::Linux, HostArch::Arm64)]),
);
```

#### 🚀 Updates

- Will now display an upgrade message when the current proto version is out of date.
- Improved error messages when a system command does not exist.
- Improved error messages to include the plugin identifier when applicable.
- Updated our "last used at" logic to avoid race conditions with the tool manifest.
- WASM API
  - Added `from_virtual_path` and `to_virtual_path` host functions.
  - Added `virtual_path!` and `real_path!` macros.
  - Added `ExecCommandInput.working_dir` field.

#### 🐞 Fixes

- Fixed an issue where command executions from the context of a plugin weren't taking virtual paths into account.

#### 🧩 Plugins

- Updated `bun_plugin` to v0.8.
- Updated `deno_plugin` to v0.8.
- Updated `go_plugin` to v0.8.
- Updated `node_plugin` and `node_depman_plugin` to v0.8.
- Updated `python_plugin` to v0.6.
- Updated `rust_plugin` to v0.7.
- Updated `schema_plugin` (TOML) to v0.8.

#### ⚙️ Internal

- Updated Extism (plugin runtime) to v1 (from v0.5).

## 0.27.1

#### 🐞 Fixes

- Fixed broken `proto regen` output.

## 0.27.0

#### 🚀 Updates

- Added a `proto regen` command, that can be used to regenerate shims, and optionally relink bins.
- Updated `proto setup` and the installation script to support PowerShell profiles.
  - Will no longer use `setx` commands on Windows.

#### 🧩 Plugins

- Updated `schema_plugin` (TOML) to v0.7.1.
  - Now uses named regex captures for better version parsing.

#### ⚙️ Internal

- Updated Rust to v1.75.

## 0.26.5

#### 🐞 Fixes

- Fixed an issue where shims wouldn't work when executing with a different file string case.

## 0.26.4

#### 🚀 Updates

- Added more lookup directories when locating the `proto-shim` file.
- Updated the CLI to set the `PROTO_VERSION` environment variable.

## 0.26.3

#### 🐞 Fixes

- Avoid force creating shims in CI when not necessary.

## 0.26.2

#### 🐞 Fixes

- Fixed the `bun_plugin` being set to an incorrect version.
- Temporarily fixed "Access is denied" errors on Windows when creating shims.
- More improvements for the Elvish shell.

## 0.26.1

#### 🚀 Updates

- Added a `proto debug env` command, for debugging basic env/store information.
- Updated version resolve errors to include the tool that failed.
- Updated missing install errors to include the file that a version was detected from.

#### 🐞 Fixes

- Fixed `proto setup` injecting incorrect shell configuration for Elvish.

#### ⚙️ Internal

- Temporarily clean old binaries that are no longer supported.

## 0.26.0

#### 💥 Breaking

- Removed old and deprecated CLI commands.
- WASM API
  - Removed the `post_run` hook.

#### 🚀 Updates

- Implemented a new shim strategy for both Unix and Windows.
  - No longer creates Bash scripts on Unix, or PowerShell scripts on Windows.
  - Instead creates a new Rust based executable that is truly native.
  - Handles stdin, pipes, and redirects efficiently and correctly.
  - Better compatibility and portability.
- WASM API
  - Added a `ToolContext.proto_version` field.
  - Added a `ExecutableConfig.shim_env_vars` field.
  - Updated `ExecutableConfig.shim_before_args` and `ExecutableConfig.shim_after_args` to support a list of strings.

#### 🐞 Fixes

- Fixed an issue where binaries were being symlinked with broken versions in their file name (most commonly for Python).

#### 🧩 Plugins

- Updated `bun_plugin` to v0.7.
  - Will now symlink a `bunx` binary to `~/.proto/bin`.
- Updated `deno_plugin` to v0.7.
- Updated `go_plugin` to v0.7.
- Updated `node_plugin` and `node_depman_plugin` to v0.7.
  - Will no longer symlink binaries (`~/.proto/bin`) for all package managers.
  - You'll most likely need to delete any old bins manually.
- Updated `python_plugin` to v0.5.
- Updated `rust_plugin` to v0.6.
- Updated `schema_plugin` (TOML) to v0.7.

#### ⚙️ Internal

- Added basic telemetry to track tool install/uninstall metrics.

## 0.25.3

#### 🚀 Updates

- Added `--include-global` to `proto outdated` to include versions from `~/.proto/.prototools`.
- Added `--only-local` to `proto outdated` to only checks versions from `.prototools` in current directory.
- Improved the messaging of `proto outdated`.

#### 🐞 Fixes

- Fixed `proto outdated` checking global versions in `~/.proto/.prototools` by default.

## 0.25.2

#### ⚙️ Internal

- Updated dependencies.

## 0.25.1

#### 🐞 Fixes

- Fixed `proto debug config` printing an invalid config structure.
- Fixed `proto install` displaying the incorrect version labels.
- Fixed `proto install` not always pinning a version on 1st install.

## 0.25.0

#### 🚀 Updates

- Added Linux arm64 gnu and musl support (`aarch64-unknown-linux-gnu` and `aarch64-unknown-linux-musl`).
- Added a `proto debug config` command, to debug all loaded configs and the final merged config.
- Added a `PROTO_BYPASS_VERSION_CHECK` environment variable, to bypass loading and checking of versions. Useful when internet is unreliable.

## 0.24.2

#### 🚀 Updates

- Deferred loading of the HTTP client until it's needed. This should improve execution times.

#### 🐞 Fixes

- Fixed an issue where `proto use` would install tools from `~/.proto/.prototools`.
- Fixed an issue where our directory locking would fail on Windows when the inventory path was overwritten.
- Fixed stable being considered a latest alias.

#### ⚙️ Internal

- Updated dependencies.

## 0.24.1

#### 🚀 Updates

- Added an `--aliases` flag to `proto list` and `proto list-remote`.
- Updated `proto tool list` to include remote aliases provided by the tool.
- Updated `proto tool info` to include local configuration and installed versions.

#### 🧩 Plugins

- Updated `node_plugin` and `node_depman_plugin` to v0.6.1.

## 0.24.0

#### 💥 Breaking

> To ease the migration process, we've added a new migrate command. Simply run `proto migrate v0.24` after upgrading proto!

- Standardized configuration files.
  - Merged `~/.proto/config.toml` functionality into `.prototools` under a new `[settings]` table. This means settings like `auto-clean` can be defined anywhere now.
  - Removed `~/.proto/config.toml`. Use `~/.proto/.prototools` instead, which is now the new global config (via `--global` arg).
  - Moved `node-intercept-globals` setting to `tools.node.intercept-globals`.
- Reworked user configured aliases and default/global version.
  - Moved values to `.prototools` (user managed) from `~/.proto/tools/<name>/manifest.json` (internally managed).
  - Aliases are now stored in the `[tools.<name>]`, while the default version is at the root.
    ```toml
    node = "20.10.0"
    [tools.node.aliases]
    work = "^18"
    ```
- Updated `proto alias` and `proto unalias` to longer write to the global config by default. Now requires a `--global` flag.
  - This change was made to align with `proto pin`, `proto tool add`, and `proto tool remove`.

#### 🚀 Updates

- Added a `proto migrate v0.24` command for migrating configs. We'll also log a warning if we detect the old configuration.
  - For some scenarios, we'll attempt to auto-migrate under the hood when applicable.
- Added support for defining configuration that can be passed to WASM plugins.
  - Can be added to `.prototools` under a `[tools.<name>]` table.
  - Moved Node.js specific settings into this new format.
    ```toml
    [tools.node]
    bundled-npm = false
    intercept-globals = false
    ```
- Updated non-latest plugins to be cached for 30 days, instead of forever.
- Updated cleaning to also remove old proto versions from `~/.proto/tools/proto`.
- WASM API
  - Added a `get_tool_config` function. Can be typed with a serde compatible struct.
  - Deprecated the `get_proto_user_config` function.

#### 🐞 Fixes

- Fixed an issue where resolving canary versions wouldn't work correctly.

#### 🧩 Plugins

- Updated `bun_plugin` to v0.6.
- Updated `deno_plugin` to v0.6.
- Updated `go_plugin` to v0.6.
- Updated `node_plugin` and `node_depman_plugin` to v0.6.
- Updated `python_plugin` to v0.4.
- Updated `rust_plugin` to v0.5.
- Updated `schema_plugin` (TOML) to v0.6.

## 0.23.8

#### 🚀 Updates

- Added a `PROTO_SHELL_PROFILE` environment variable, to control which shell profile to modify (when applicable).
- Added a `PROTO_INSTALL_DIR` environment variable, to control where the `proto` binary is located. Works for both installing and upgrading.

#### 🐞 Fixes

- Fixed `proto upgrade` not working on Linux musl.

## 0.23.7

#### 🐞 Fixes

- Actually fixed `proto use` this time.

## 0.23.6

#### 🚀 Updates

- Enabled wasmtime caching, which should improve performance of WASM plugins by 10-20%.

#### 🐞 Fixes

- Fixed an issue where `proto use` (or parallel processes) would run into file system
  collisions when attempting to download and install multiple TOML schema based tools.

#### ⚙️ Internal

- Updated dependencies.
- Updated parent execution to prefer `proto run <tool>` over `<tool>.exe` on Windows.

## 0.23.5

#### 🚀 Updates

- Updated tools that require execution through a parent tool, to avoid using shims.
- Updated `.cmd` shims to no longer prompt with "Terminate batch job?".

#### 🐞 Fixes

- Fixed executable extension checks on Windows.
- Fixed `.cmd` and `.ps1` shims not exiting correctly.

#### ⚙️ Internal

- Updated dependencies.

## 0.23.4

#### 🐞 Fixes

- Fixed `proto list-global` not resolving a version.

#### 🧩 Plugins

- Updated `node_plugin` and `node_depman_plugin` to v0.5.3.
  - Updated globals install to use a `--prefix` arg instead of `PREFIX` env var.
  - Fixed an incorrect globals directory on Windows.
- Updated `python_plugin` to v0.3.0 (from v0.2.0).
  - Removed `--user` from global package installation via `proto install-global`. Packages are now installed into the tool directory for the current Python version.

## 0.23.3

#### 🚀 Updates

- Updated `proto install-global` and `proto uninstall-global` to detect/resolve a version first, as some package managers require it.
- Updated Windows to _not_ use symlinks for binaries, and instead copy the `.exe` file. This is required to solve "A required privilege is not held by the client" errors, because symlinks require admin privileges.

#### 🐞 Fixes

- Fixed an issue where `proto list-global` would panic when canonicalizing paths.
- Fixed multi-version ranges (`||`) not resolving locally installed versions correctly.

## 0.23.2

#### 🐞 Fixes

- Fixed an issue where checksum verification would fail if the `.sha256` file prefixed the file name with `*`.
- Fixed an issue where installing a global would fail to find a proto shim on Windows.

## 0.23.1

#### 🐞 Fixes

- Fixed an issue where broken symlinks would fail to be removed. This would result in subsequent "File exists (os error 17)" errors.

#### ⚙️ Internal

- Updated Rust to v1.74.
- Updated dependencies.
- Updated logs to now include nanoseconds.

## 0.23.0

#### 💥 Breaking

- Deprecated and moved tool/plugin commands to `proto tool` subcommand.
  - Moved `proto add-plugin` to `proto tool add`.
  - Moved `proto remove-plugin` to `proto tool remove`.
  - Moved `proto plugins` to `proto tool list-plugins`.
  - Moved `proto tools` to `proto tool list`.

#### 🚀 Updates

- Added a `proto tool info` command for viewing information about a tool and its plugin.
- Added a `detect-strategy` setting to `~/.proto/config.toml` to configure which strategy to use when detecting a version. Accepts:
  - `first-available` (default) - Will use the first available version that is found. Either from `.prototools` or a tool specific file (`.nvmrc`, etc).
  - `prefer-prototools` - Prefer a `.prototools` version, even if found in a parent directory. If none found, falls back to tool specific file.
- Added support to plugins to ignore certain paths when detecting a version.
- Updated Windows to create 3 shim files for each tool: `.cmd` (cmd.exe), `.ps1` (powershell), and no extension (bash).
- WASM API
  - Added `DetectVersionOutput.ignore` field.

#### 🧩 Plugins

- Updated `node_plugin` and `node_depman_plugin` to v0.5.2.
- **Node**
  - Will now ignore detecting versions from `node_modules` paths.
  - Fixed Yarn v1.22.x archive not unpacking correctly.

## 0.22.2

#### 🐞 Fixes

- Fixed an issue where version detection would read files found in `node_modules` (which you usually don't want).

## 0.22.1

#### 🐞 Fixes

- Fixed an issue where `proto clean` or `proto use` (with auto-clean) would crash.

## 0.22.0

#### 🚀 Updates

- Refactored and standardized how executables (bins and shims) are managed.
  - Binaries (`~/.proto/bin`) and shims (`~/.proto/shims`) now share the same internal data structures.
  - For the most part, is a 1:1 relation. There will be a shim for every binary, and vice versa.
  - Reduced the amount of WASM calls to locate executables to 1 call.
  - Removed the concept of local shims (was a hidden implementation detail).
- Reworked the `proto bin` command.
  - By default returns an absolute path to the real executable (`~/.proto/tools/<tool>/<version>/bin`).
  - Pass `--bin` to return the `~/.proto/bin` path.
  - Pass `--shim` to return the `~/.proto/shims` path.
- Updated `proto clean --purge` and `proto uninstall` to accurately delete all executables.
- Updated `proto uninstall` to support removing the tool entirely (simply omit the version).
- Updated internet connection checks to only check during critical workflows.
  - Will no longer happen if we have a fully-qualified version (primarily for `proto run`).
  - Will still happen for partial versions, as we need to resolve to a fully-qualified.
  - Will always happen for install, upgrade, and other flows that must download files.
- TOML API
  - Added `install.no_bin` and `install.no_shim` fields.
- WASM API
  - Added `locate_executables` function.
  - Added `LocateExecutablesInput`, `LocateExecutablesOutput`, `ExecutableConfig` structs.
  - Deprecated `locate_bins` and `create_shims` functions.
  - Deprecated `LocateBinsInput`, `LocateBinsOutput`, `CreateShimsInput`, `CreateShimsOutput`, `ShimConfig` structs.

#### 🐞 Fixes

- Fixed an issue where config files in the user home directory were not loaded.

#### 🧩 Plugins

- Updated `bun_plugin` to v0.5.
- Updated `deno_plugin` to v0.5.
- Updated `go_plugin` to v0.5.
- Updated `node_plugin` and `node_depman_plugin` to v0.5.
- Updated `python_plugin` to v0.2.
- Updated `rust_plugin` to v0.4.
- Updated `schema_plugin` (TOML) to v0.5.
- **Node**
  - Updated the `npm` tool to create the `npx` shim instead of the `node` tool.
  - Updated symlinked binaries to use the shell scripts instead of the source `.js` files (when applicable).

#### ⚙️ Internal

- Plugin versions are now pinned and tied to proto releases to avoid unintended drift and API changes.

## 0.21.1

#### 🐞 Fixes

- Fixed an issue where uninstalling the "default version" doesn't delete the symlinked binary.
- Fixed an issue where the versions cache was not being read.
- Fixed an issue where installing a tool would write to the wrong temporary directory.

## 0.21.0

#### 💥 Breaking

- WASM API
  - Removed `input.context` from `LoadVersionsInput` and `ResolveVersionInput`.

#### 🚀 Updates

- Added Linux x64 musl support (`x86_64-unknown-linux-musl`).
- Improved file and directory locking. Will now work correctly across processes and signals, especially for those killed/dropped.
- Updated WASM functions to use explicit Rust enum types for versions to properly handle all variations (version, alias, requirement, range).
- WASM API
  - Uses `VersionSpec` enum:
    - `ResolveVersionOutput.version`
    - `ToolContext.version`
  - Uses `UnresolvedVersionSpec` enum:
    - `LoadVersionsInput.initial`
    - `ParseVersionFileOutput.version`
    - `ResolveVersionInput.initial`
    - `ResolveVersionOutput.candidate`
    - `SyncManifestOutput.default_version`
    - `ToolMetadataOutput.default_version`

## 0.20.4

#### 🐞 Fixes

- Fixed an issue where auto-install would keep re-installing a tool.
- Fixed more WASM memory issues.

## 0.20.3

#### 🚀 Updates

- Added a `PROTO_OFFLINE_TIMEOUT` environment variable to control the timeout for offline checks (in milliseconds).
- Added a `PROTO_OFFLINE_HOSTS` environment variable to customize additional hosts/IPs to check for offline status.
- WASM API
  - Updated `host_log!` to support writing to stdout/stderr.

#### 🐞 Fixes

- Fixed `proto migrate` failing on Windows.

#### ⚙️ Internal

- Added more logging to WASM functions.

## 0.20.2

#### 🚀 Updates

- Improved offline checks and behaviors.

#### 🐞 Fixes

- Fixed a WASM memory issue that would error with "extism_call failed".
- Fixed an issue where virtual paths would be mis-prefixed.

#### ⚙️ Internal

- Renamed `/home` virtual path to `/userhome` to avoid conflicts.
- Updated dependencies.

## 0.20.1

#### 🚀 Updates

- Updated `proto use` to load plugins in parallel.

#### 🐞 Fixes

- Fixed an issue where `proto use` would not bubble up errors for tools that fail to install.

#### ⚙️ Internal

- Increased the timeout for WASM function calls from 30s to 90s.
- Improved and clarified some error messages.

## 0.20.0

#### 💥 Breaking

> To ease the migration process, we've added a new migrate command. Simply run `proto migrate v0.20` after upgrading proto!

- The generated shims have moved to `~/.proto/shims` from `~/.proto/bin`. You'll need to manually update `PATH` in your shell profile if you'd like to continue using the "runtime version detection" functionality.

  ```diff
  export PROTO_HOME="$HOME/.proto"
  -export PATH="$PROTO_HOME/bin:$PATH"
  +export PATH="$PROTO_HOME/shims:$PROTO_HOME/bin:$PATH"
  ```

  Furthermore, we suggest deleting all files in `~/.proto/bin` except for `proto(.exe)`.

- WASM API
  - Removed `env_vars` from `ToolMetadataOutput` and `ToolContext`. Use `host_env!` macro instead.

#### 🚀 Updates

- Reworked the `~/.proto/bin` directory to now contain symlinks to the original tool executables. This is a non-shim based alternative that can be used stand-alone or in unison with our shims.
  - The globally pinned version is the version that's symlinked. This can be updated with `proto install --pin`.
  - This approach _does not_ detect a version at runtime.
- Added a `proto migrate` command for easily applying changes between breaking releases.
- Added support for minisign checksum files. Can now verify `.minisig` signatures for downloaded tools.
- Updated `proto use` to install tools in parallel.
- Updated `proto plugins` and `proto tools` to load plugins in parallel.
- Updated `proto run` to error when the tool attempts to self-upgrade outside of proto.
- TOML API
  - Added a `metadata` setting.
  - Added a `install.checksum-public-key` setting.
- WASM API
  - Added a `self_upgrade_commands` field to `ToolMetadataOutput`.
  - Added a `checksum_public_key` field to `DownloadPrebuiltOutput`.
  - Removed `checksum` from `VerifyChecksumInput`.

#### ⚙️ Internal

- Minor performance improvements to runtime version detection.
- Improved error handling and messages.

## 0.19.3

#### 🚀 Updates

- Ensures the installation directory is empty before unpacking/moving files during an install.
- WASM API
  - Added `install_dir` to `DownloadPrebuiltInput` and `NativeInstallInput`.

#### ⚙️ Internal

- Updated dependencies.

## 0.19.2

#### 🚀 Updates

- Updated `proto clean` to also clean the `~/.proto/temp` directory.
- Updated `proto install` to unpack installs to a temporary directory, before moving to the final store location.

## 0.19.1

#### 🚀 Updates

- The file loaded for `proto outdated` is now output in the terminal.
- WASM API
  - Added `get_env_var` and `set_env_var` host functions.
  - Added `host_env!` macro.

## 0.19.0

#### 💥 Breaking

- Removed `proto global`, use `proto pin --global` instead.
- Removed `proto local`, use `proto pin` instead.

#### 🚀 Updates

- Added a `proto outdated` command that'll check for new versions of configured tools.
- Added a `proto pin` command, which is a merge of the old `proto global` and `proto local` commands.
- Added a `pin-latest` setting to `~/.proto/config.toml` that'll automatically pin tools when they're being installed with the "latest" version.
- Updated `proto install` to auto-clean stale plugins after a successful installation.

#### ⚙️ Internal

- Added `PROTO_WASM_LOG` environment variable to toggle the logging of messages from Extism and WASM plugins. Useful for debugging.

## 0.18.5

#### ⚙️ Internal

- Added `PROTO_DEBUG_COMMAND` to include all output when debugging command execution.
- Added more logs to bubble up important information.

## 0.18.4

#### 🐞 Fixes

- Attempts to fix "Failed to parse JSON" errors in relation to the manifest or cached versions.

## 0.18.3

#### 🐞 Fixes

- Another attempt at fixing WASM memory issues.
- Fixed an issue where binaries sometimes could not be located for "installed" tools.

## 0.18.2

#### 🐞 Fixes

- Hopefully fixed an isse where WASM memory was running out of bounds.
- Fixed an issue where failed installs/uninstalls would exit with a zero exit code.

#### ⚙️ Internal

- Fixed an issue where install/uninstall events weren't always firing.

## 0.18.1

#### 🐞 Fixes

- Update our rustls dependency to use OS native certificates.

## 0.18.0

#### 🚀 Updates

- Added a `proto tools` command for listing all installed tools and their versions.
- Added an `http` setting to `~/.proto/config.toml` to control proxies and certificates when making http/https requests, primarily for downloading tools.
  - New `allow-invalid-certs` setting for allowing invalid certificates (be careful).
  - New `proxies` setting for customizing internal proxy URLs.
  - New `root-cert` setting for providing a root certificate (great for corporate environments).

#### 🐞 Fixes

- Fixed `load_git_tags` by automatically filtering tags that end with `^{}` (dereferenced tags).

## 0.17.1

#### 🚀 Updates

- Updated `proto install --pin` to also pin even if the tool has already been installed.
- Updated Windows to use `pwsh` when available.

#### 🐞 Fixes

- Fixed an issue where `proto install` and `proto list-remote` would read from the cache and be unaware of newly released versions upstream.

## 0.17.0

#### 💥 Breaking

- WASM API
  - Updated `exec_command!` to no longer throw on non-zero exit codes. You'll now need to handle failure states manually.

#### 🚀 Updates

- Added Python language support via the `python` identifier.
- Added colors to command line `--help` menus.
- Added canary support to all applicable tools.
  - New `--canary` flag for `proto install`.
  - Canary release will always be the latest, and can be re-installed.
- Updated the following locations to support partial versions and aliases:
  - Tool versions in `.prototools`.
  - Pinning a default version with `proto install --pin`.
  - Setting global version with `proto global`.
  - Setting local version with `proto local`.
- TOML API
  - Added `install.download_url_canary` and `install.checksum_url_canary` settings.
- WASM API
  - Added `command_exists`, `is_musl`, and `get_target_triple` helper functions.
  - Added `skip_install` field to `NativeInstallOutput`.
  - Added `skip_uninstall` field to `NativeUninstallOutput`.

#### ⚙️ Internal

- Now supports `.zst` (or `.zstd`) archive formats.
- Improved version, alias, and requirement handling.

## 0.16.1

#### 🐞 Fixes

- Fixed an issue where `proto clean --purge` would not delete shims.

## 0.16.0

#### 💥 Breaking

- WASM API
  - Requires `extism` >= v0.5.
  - Requires `extism-pdk` >= v0.3.4.

#### 🚀 Updates

- We now include the current proto version in logs.
- Added a `proto add-plugin` command for adding a plugin to a config file.
- Added a `proto remove-plugin` command for removing a plugin from a config file.
- Updated `proto clean` with `--purge` to completely remove a tool from proto.
- Updated `proto clean` with `--purge-plugins` to remove all installed plugins.
- Updated `proto clean` to also remove stale/unused plugins.

#### 🐞 Fixes

- Fixed some commands where their shorthand alias was not being registered correctly.

#### ⚙️ Internal

- Added folder locking during tool installation to avoid colliding processes.
- Renamed `PROTO_ROOT` to `PROTO_HOME`, but we'll support `PROTO_ROOT` for the time being.

## 0.15.1

#### ⚙️ Internal

- Improved file locking logic and scenarios.
- Improved logging to pinpoint slow operations.
- Updated Rust to v1.72.

## 0.15.0

#### 💥 Breaking

- WASM API
  - Removed `env` from all inputs. Use `get_proto_environment` function or `context` input instead.

#### 🚀 Updates

- Added a `proto uninstall-global` command for uninstalling a global dependency from a tool.
- Updated the `proto plugins` command to include the plugin's version when applicable.
- TOML API
  - Added `globals.uninstall-args` to schema, allowing globals to be uninstalled.
- WASM API
  - Added `install_global`, `uninstall_global`, `native_uninstall`, and `sync_shell_profile` plugin functions.
  - Added `pre_install`, `post_install`, `pre_run`, and `post_run` plugin hooks.
  - Added `plugin_version` field to `ToolMetadataOutput`.
  - Added a `VirtualPath` enum for working with virtual and real paths. All `PathBuf` inputs have been updated to this new type.
  - Added a `context` field to some inputs, that includes the plugin ID, tool directory, and current version.
  - Added a `get_tool_id` function for accessing the current plugin ID.
  - Added a `get_proto_environment` function for accessing information about the host and proto environment.

#### 🐞 Fixes

- Fixed an issue where some error messages would be obfuscated.

#### ⚙️ Internal

- The `proto_cli` crate can no longer be used as a library, use `proto_core` instead.

## 0.14.2

#### 🐞 Fixes

- Added file locking around the remote versions cache to avoid fs race conditions.

## 0.14.1

#### 🐞 Fixes

- Fixed an issue where `proto setup` would sometimes not initialize.

## 0.14.0

#### 💥 Breaking

- Versions defined in `.prototools` must be fully-qualified semantic versions. Partial versions (missing patch or minor) are no longer supported. This may change in the future based on feedback.
- Tool and plugin names must now be in kebab-case.
- Node
  - Yarn 2+ is now installed using `@yarnpkg/cli-dist`. We no longer downgrade to the latest v1.
  - Will no longer detect a version from `engines` in `package.json` (too problematic).
- TOML API
  - Moved `install.global-args` to `globals.install-args`.
  - Moved `install.globals-dir` to `globals.lookup-dirs`.
  - Removed `install.unpack` (proto should be smart enough now to figure this out).
- WASM API
  - Renamed host function `trace` to `host_log`.

#### 🚀 Updates

- [Node.js (and package managers)](https://github.com/moonrepo/node-plugin) and [Rust](https://github.com/moonrepo/rust-plugin) are now powered by WASM plugins, and have been removed from core.
  - Please report any issues you encounter or discrepancies from the previous release!
- Improved version detection and requirement resolution.
- Rust
  - Will now detect a version/channel from `rust-toolchain.toml` and `rust-toolchain`.
- TOML API
  - Added new `globals` section.
- WASM API
  - Added `host_log!` and `exec_command!` macros for working with host functions.
  - Added `default_version` and `inventory` fields to `ToolMetadataOutput`.
  - Added `home_dir` field to `ToolMetadataInput` and `LocateBinsInput`.
  - Added `globals_prefix` field to `LocateBinsOutput`.
  - Updated `exec_command` with stream/inherit support.
  - Updated `bin_path` in `LocateBinsOutput` and `ShimConfig` to a `PathBuf`.

## 0.13.1

#### 🚀 Updates

- WASM API
  - Added the plugin `id` to every `env` field.
  - Added `initial` to `LoadVersionsInput`.

#### 🐞 Fixes

- Fixed an issue where version requirements using `>`, `>=`, `<`, or `<=` wouldn't parse correctly.

## 0.13.0

#### 🚀 Updates

- [Bun](https://github.com/moonrepo/bun-plugin), [Deno](https://github.com/moonrepo/deno-plugin), and [Go](https://github.com/moonrepo/go-plugin) are now powered by WASM plugins, and have been removed from core.
  - This is an experiment before we migrate Node.js and Rust to WASM.
  - Please report any issues you encounter or discrepancies from the previous release!
- Added a new plugin configuration locator, `github:org/repo`.
- Added a `proto plugins` command, for listing all active and configured plugins.
- Updated `proto clean` and `proto use` to load and merge all `.prototools` from the current directory and upwards.
- WASM API
  - Added a `format_bin_name` function.
  - Added a `check_supported_os_and_arch` function.
  - Added a `checksum` field to `VerifyChecksumInput`.
  - Renamed `ParseVersion*` to `ParseVersionFile*`.
  - Published a `proto_pdk_test_utils` package for writing tests.

#### ⚙️ Internal

- Rewrote the plugin downloading and registry layers.
- Updated Rust to v1.71.

## 0.12.1

#### 🚀 Updates

- WASM API
  - Added a `trace` host function, for logging trace messages via the host machine.
  - Added an `exec_command` host function, for executing system commands on the host machine.
  - Added an `fetch_url_with_cache` function, for making an HTTP request and caching the response.
  - Added `fallback_last_globals_dir` field to `LocateBinsOutput`.
  - Updated `load_git_tags` to use the new `exec_command` function.

#### 🐞 Fixes

- Fixed an issue where shims were always being created.

## 0.12.0

#### 💥 Breaking

- Removed `schema:` as a prefix for TOML based plugins. Use `source:` instead.

#### 🚀 Updates

- Added experimental support for WASM based plugins.
- Added `source:` as a plugin prefix.

#### ⚙️ Internal

- Updated Cargo dependencies.
- Updated to `cargo-dist` v0.0.6.

## 0.11.2

#### 🐞 Fixes

- Fixed an args escaping issue for Unix based shims.

## 0.11.1

#### 🐞 Fixes

- Fixed an issue where `--log` would fail with an invalid value when running a tool.

## 0.11.0

#### 🚀 Updates

- Added shim support for `bunx` (bun), `pnpx` (pnpm), and `yarnpkg` (yarn).
- Added a global `--log` option to all commands.
- Improved tracing log messages.

#### ⚙️ Internal

- Updated Cargo dependencies.
- Refactored shims from the ground up for easier maintenance.

## 0.10.6

#### 🚀 Updates

- Added `PROTO_CACHE` environment variable to control whether to read from temporary cache or not.

## 0.10.5

#### 🚀 Updates

- Added `PROTO_AUTO_CLEAN`, `PROTO_AUTO_INSTALL`, and `PROTO_NODE_INTERCEPT_GLOBALS` environment variables.
- Added a `node-intercept-globals` setting to control the Node.js/npm/etc globals behavior.

## 0.10.4

#### 🚀 Updates

- Updated Node.js to use x64 on arm64 machines when arm64 is not available (<16).

#### 🐞 Fixes

- Fixed an issue where writing to shells would omit a trailing newline.

## 0.10.3

#### 🚀 Updates

- Improved error messages for missing or unsupported downloads.

#### 🐞 Fixes

- Fixed an issue where `proto upgrade` would fail on Windows.
- Fixed an issue where version requirement `>=0.0.0 <0.0.0` would fail to parse.

## 0.10.2

#### 🐞 Fixes

- Fixed a bad release.

## 0.10.1

#### 🐞 Fixes

- Fixed an issue where `proto install-global` for Node.js would recursively call and fail.

## 0.10.0

#### 💥 Breaking

- Updated Windows `~/.proto/bin` shims to use `.cmd` files instead of `.ps1` files. This will interop better with the default `PATHEXT` environment variable.

## 0.9.2

#### 🐞 Fixes

- Fixed an index out of bounds issue with `yarn`.
- Fixed an issue with Windows shims not being ran correctly.
- An attempt to fix "proto killed" errors after running `proto upgrade`.

## 0.9.1

#### 🚀 Updates

- Updated npm/pnpm/yarn to error when attempting to install a global binary. Use `proto install-global` instead.

#### ⚙️ Internal

- Improved handling of alternate tool binaries, like `npx` and `node-gyp`.

## 0.9.0

#### 🚀 Updates

- Added `install.unpack` setting to TOML plugin schema.
- Updated `npm` to also create a `node-gyp` global shim.

#### ⚙️ Internal

- Updated Cargo dependencies.

## 0.8.3

#### 🐞 Fixes

- Fixed an issue where shim files would sometimes not be found.

#### ⚙️ Internal

- Updated Cargo dependencies.
- Updated to `cargo-dist` v0.0.6.

## 0.8.2

#### 🐞 Fixes

##### Rust

- Fixed an issue where "is installed" checks would sometimes fail.
- Fixed an issue where it would load the manifest cache from the wrong path.

#### ⚙️ Internal

- Migrated to a new sandbox implementation for testing.

## 0.8.1

#### 🐞 Fixes

- Installed versions are now sorted during detection, so that latest versions are always used first.
- Updated `proto clean` to properly handle cleaning installed plugins.

## 0.8.0

#### 🚀 Updates

- Improved version detection to scan locally installed versions more often, instead of resolving to the latest remote version.
  - This will result in far less "version not installed" errors.
  - Fully-qualified semantic versions are still used as-is.
- Updated `proto use` to also install tools based on environment/ecosystem config in the current working directory.
  - For example, will install a `packageManager` from `package.json`.
  - This is pseudo replacement for `corepack`.
- Updated shims to only be created on initial install, or when the internal API changes, instead of always.

#### 🐞 Fixes

- Fixed an issue with `npx` not handling args correctly.
- Fixed an issue where `moon clean` would fail on an empty/missing plugin.

## 0.7.2

#### 🐞 Fixes

- Temporary fix for "text file busy" error when creating shims.

## 0.7.1

#### 🐞 Fixes

- Attempt to fix an issue where `manifest.json` would fail to parse while running concurrent processes.

## 0.7.0

#### 🚀 Updates

- Added TOML schema based plugins support, allowing for custom tools/CLIs to be managed in proto.
- Added a `[plugins]` section to `~/.proto/config.toml` and `.prototools`.
- Added a `--yes` option to `proto clean`, allowing prompts to be bypassed.
- Added a `auto-clean` setting to `~/.proto/config.toml`, enabling automatic cleaning when `proto use` is ran.
- Updated `proto use` to also install configured plugins.

#### ⚙️ Internal

- Updated Rust to v1.69.
- Updated tool and plugin names to be kebab-case.

## 0.6.1

#### ⚙️ Internal

- Added read/write file locking for the `manifest.json` file.

## 0.6.0

#### 🚀 Updates

- Added a `proto clean` command for removing old/stale tool installations.
- Added a `proto list-global` command for listing all installed global packages for a tool.
- Updated `proto install-global` to support installing multiple globals.

#### ⚙️ Internal

- Greatly improved error messages.
- We now track install/last used timestamps for future functionality.

## 0.5.0

#### 🚀 Updates

- Added a `proto install-global` command for installing global packages for a tool.
- Added `proto alias` and `proto unalias` commands for creating custom version aliases.

#### 🐞 Fixes

- Fixed an issue where `PROTO_LOG` logs were not always shown.

#### ⚙️ Internal

- Updated cargo dependencies.

## 0.4.0

#### 🚀 Updates

- Added Rust as a supported language.
  - Requires `rustup` to be installed globally.
- Added a global user config at `~/.proto/config.toml`.
  - Added a new setting `auto-install`, that will automatically install a missing tool when `proto run` is executed.
- Added a `proto upgrade` command for upgrading the proto binary to latest.
- Added spinners and progress bars to install, uninstall, and upgrade flows.
- Updated Node.js to download `.tar.xz` archives, resulting in smaller files and less bandwidth.

#### 🐞 Fixes

- Updated `proto setup` on Windows to use the Windows registry when updating `PATH`.

#### ⚙️ Internal

- Added support for `.tar.xz` archives.

## 0.3.2

#### 🐞 Fixes

- Fixed `proto setup` to fallback to a shell instead of failing.

## 0.3.1

#### 🐞 Fixes

- Fixed the `npx` shim not being created.
- Fixed Windows installation issues.

## 0.3.0

#### 💥 Breaking

- When detecting a version and proto encounters a range/requirement using `^`, `~`, `>=`, etc, proto will now resolve the version against the currently installed versions in `~/.proto`, instead of resolving to an arbitray fixed version.

#### 🚀 Updates

- Added "bundled" as a supported alias for `npm`.
- Updated `proto local` and `proto global` to support aliases as well as versions.
- Updated `go` to automatically set `GOBIN` in your shell profile if has not been.
- Updated `node` to automatically install the `npm` version that comes bundled with Node.js.

#### 🐞 Fixes

- Another attempt to fix SSL issues.

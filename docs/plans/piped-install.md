# Install proto with `curl | bash`, without prompts

**Status:** Based on `86bbe7ea` (and `a6688a7` in `titon/website`) · Implementing since `68ed3df4` · 5 of 5
steps done

## Goal

`curl -fsSL https://titon.dev/install/proto.sh | bash` and `irm https://titon.dev/install/proto.ps1 | iex`
install proto and set up the shell without reading stdin. Binaries come from the installers that
cargo-dist publishes with each release. `proto setup` stays as a command that users run by hand to
choose another shell or profile, and it works when proto is already on `PATH`.

**Out of scope:**

- Setting up `PATH` with cargo-dist. It only adds the directory it installs into (`bin`), not `shims`.
- `titon/setup-toolchain`. It runs the same scripts and needs no change.
- `proto setup --shell <shell> --yes` when proto is already on `PATH`. It still does nothing, as today.
- Published blog posts. Their commands keep working.

## State before this work

- The install scripts live in `titon/website`, in `web/public/install/proto.sh` and `proto.ps1`.
  `setup-toolchain` downloads them from that repository's `master` branch, so a merge there affects
  every user of the action at once.
- `proto.sh` downloads and unpacks a release archive, then runs `proto setup "${setup_args[@]}"`, which
  prompts for a profile. `proto.ps1` does the same, but never runs setup, and prints a command to run.
- With `PROTO_GITHUB_TOKEN` or `GITHUB_TOKEN` set, both download through the GitHub API, to avoid
  403s and 429s on shared CI runners (moon#2803). github.com ignores tokens, so cargo-dist's own
  token variable doesn't replace this. `setup-toolchain` sets the token by default.
- cargo-dist installers (`proto_cli-installer.sh` and `.ps1`) exist for 0.56.0 and later, and 0.14.2.
  Those from 0.56.0 on support `PROTO_CLI_UNMANAGED_INSTALL=<dir>`, which installs into `<dir>`, and
  doesn't touch `PATH` or write an install receipt.
- `moon.sh` and `moon.ps1`, next to the proto scripts, already hand over to cargo-dist's installer for
  newer versions, and keep the old code for older ones.
- `proto setup` (`crates/cli/src/commands/setup.rs`):
  - exits early, reporting success, when `shims` or `bin` is on `PATH` (line 54), so running it by hand
    after an install does nothing
  - doesn't prompt with `--yes`, `PROTO_YES=true` (0.39 and later) or in CI, and then uses
    `find_setup_profile` (`crates/cli/src/shell.rs:59`)
  - fails when a flag is passed twice, like `--yes`, but accepts a flag along with its variable
  - writes the value of `$PROTO_HOME` into the profile when it's set, which it is in every shell that
    proto was set up in, so a second profile gets `/Users/me/.proto` instead of `$HOME/.proto`
- `find_setup_profile` returns `PROTO_SHELL_PROFILE`, then a profile that's already set up, then the
  first that exists, then `get_env_path`. For zsh, that last one is `.zshenv`. On macOS, login shells
  then run `path_helper` from `/etc/zprofile`, which moves the system directories first, so
  `/usr/bin/python3` wins over proto's shim. This was reproduced. With `.zshrc`, shims come first.
- For Bash, it returns `.bash_profile` when both that and `.bashrc` exist, like on Fedora and Arch.
  Terminals that open a non-login shell only read `.bashrc`, so they don't find proto.
- `proto diagnose` names `get_env_path` when no profile was recorded (`diagnose.rs:57` and `:85`).

**Specs and ADRs:** none cover installing or setup.

## Decisions

- **proto edits the profile, not cargo-dist**: the script installs the binaries with cargo-dist, then
  runs `proto setup` without prompts. Rejected: cargo-dist only, like moon, as shims wouldn't work until
  the user ran setup.
- **The scripts only change for 0.66 and later, and `latest`**: older versions keep the current download
  code, and prompt (or on Windows, print the command), as their setup may choose a profile that new
  terminals don't read when it doesn't prompt.
- **The current download code also stays for tokens**, and on Windows when a group policy restricts
  scripts, as cargo-dist's installer refuses to run then. Anything else from 0.66 on uses cargo-dist. This
  keeps CI working, at the cost of two paths.
- **`proto setup` leaves the previous profile as it is, and names it**: rejected removing the lines, as
  proto would then delete from files that users edit.
- **Without prompts, zsh uses `.zshrc`, and Bash uses `.bashrc`, or its login profile on macOS**: those
  are what new terminals read. A profile that already adds proto to `PATH` is still kept, but not one that
  only sets `PROTO_HOME`.
- **When `~/.zshenv` sets `ZDOTDIR`, and it isn't in the environment, Zsh uses `~/.zshenv`**: Zsh ignores
  `~/.zshrc` then, and proto can't tell which one it reads. Rejected running Zsh to get the value, as that
  runs the user's profile during setup.
- **Only `$HOME/.proto` is written with a variable**: another shell may not set `XDG_DATA_HOME`, so a store
  there is written as its full path, and so is a relative `PROTO_HOME`.
- **The rule for which profile new terminals read lives in `starbase_shell`**, as `Shell::get_interactive_path`, since it's about the
  shell and not proto. It's in 0.14.11. Only Zsh and Bash use it, so that other
  shells keep the profile they get today.
- **Setup only prompts when `ProtoSession::can_prompt` says so**: that's false with `--yes`, in CI, with
  JSON output, when stdin or stdout isn't a terminal, and with `TERM=dumb`, where prompts return their default
  answer without asking. `proto run` and `proto outdated --update` use it too, so the latter now updates
  without asking in those cases.
- **Windows also runs setup, but only updates the user's `Path`**: that covers every shell. A PowerShell
  profile would print an error in every terminal when the execution policy is `Restricted`, the default
  in Windows PowerShell. `proto setup` can still add one. Rejected detecting the policy, as it depends on
  how the script was started. *Assumption.*
- **Git Bash without `unzip` is sent to PowerShell**: both ways of installing need `unzip` there, as the
  script always has. From 0.66 on, `proto.sh` checks for it first. CI doesn't test Git Bash, as the
  Windows runner has no `unzip`.
- **On Windows, tools can't add variables to a profile until the user runs `proto setup`**: the script
  doesn't record a profile, so Go's `gobin` does nothing until then. The Go page says so.
- **The scripts ship after proto 0.66**: until then, `latest` is 0.65, and a new macOS user would get
  `.zshenv`. *Assumption.*

## Steps

Steps 1 and 2 are in this repository, for 0.66. Steps 3 to 5 are in `titon/website`, merged once 0.66 is
released.

### 1. Setup without prompts picks the profile that new terminals read (Done)

**Files:** `crates/cli/src/shell.rs`, `crates/cli/src/commands/diagnose.rs`,
`crates/cli/tests/setup_test.rs`, `CHANGELOG.md`, `Cargo.toml` and `Cargo.lock` (new `starbase_shell`).
In `titon/starbase`: `crates/shell/src/shells/mod.rs`, `bash.rs`, `zsh.rs`

In `find_setup_profile`, after the loop that looks for a profile that's already set up:

- Zsh: return `~/.zshenv` when it sets `ZDOTDIR`, and the variable isn't in the environment.
- Zsh and Bash: otherwise, return `shell.get_interactive_path(home_dir)`, a new method in `starbase_shell`. It
  defaults to `get_config_path`, which for Zsh is `.zshrc`, and follows `ZDOTDIR`. Bash returns
  `.bashrc` if it exists, except on macOS, where terminals open login shells. Otherwise it returns
  `.bash_profile` if it exists, or `.profile`.
- Anything else continues as today.

Say why in a comment, and update the function's doc comment. In `diagnose.rs`, use `find_setup_profile`
in place of both `get_env_path` fallbacks, so that both commands name the same file.

`run_base_fish_setup` in the tests always passes `--shell fish`. Make the shell a parameter, and remove
`ZDOTDIR` from the environment. Test zsh with no files, only `.zshenv`, only `.zprofile` (all use
`.zshrc`), and a `.zshenv` that's already set up (kept). Test Bash with both `.bash_profile` and
`.bashrc`, and with only `.bashrc`, on Linux and macOS.

**Verify:** `just test true true setup` passes. (`just test setup` runs every test, as the first two
arguments aren't the filter.)

### 2. `proto setup` can be run again to choose another profile (Done)

**Files:** `crates/cli/src/commands/setup.rs`, `crates/cli/src/session.rs`,
`crates/cli/src/commands/run.rs`, `crates/cli/src/commands/outdated.rs`,
`crates/cli/tests/setup_test.rs`, `CHANGELOG.md`

- Only exit early when setup can't prompt (`session.can_prompt()` is false). Without a terminal, prompts
  return their first option, which would edit a profile in scripts where setup does nothing today.
- In `update_shell_profile`, load the preferred profile (`store.load_preferred_profile`) before saving the
  new one. Return it when it differs from the chosen profile, and `detect_profile_setup` says it's
  `Complete`. Don't check it against `find_profiles`, which leaves out custom paths, and returns only
  `PROTO_SHELL_PROFILE` when that's set.
- When there is one, add a line to the final notice: proto is also set up in that file, and its lines can
  be removed if they're no longer needed. It may belong to another shell that the user still wants.
- When `store.dir` is `$HOME/.proto`, write `PROTO_HOME` in that form, even if the variable is set. Write
  any other location as its full path, also `$XDG_DATA_HOME/proto`, as another shell may not set that.

**Verify:** `just test true true setup` passes, with new tests: `--yes` with proto on `PATH` changes
nothing, `PROTO_SHELL_PROFILE` with `--yes` names the previous profile, and `PROTO_HOME` set to the
default is written as `$HOME/.proto`. Then run `proto setup` by hand in a terminal, with a temporary
`HOME` and proto on `PATH`: it prompts, updates the chosen profile, and names the previous one.

### 3. `proto.sh` installs with cargo-dist, and doesn't prompt (Done)

**Files (`titon/website`):** `web/public/install/proto.sh`

- Keep the outer braces, argument parsing, and the block that resolves `home_dir`.
- Versions that match `0.[0-9].*`, `0.[1-5][0-9].*` or `0.6[0-5].*` are legacy, and work as they do today.
- Use the current download code for those, or when a token is set. It needs no other changes. Only it
  needs the target and libc detection.
- Otherwise, build the installer's URL like `moon.sh` does, with `titon/proto` and `proto_cli-installer.sh`,
  and pipe it to `sh` with `PROTO_CLI_UNMANAGED_INSTALL="$install_dir"`. Also set `PROTO_CLI_INSTALL_DIR`
  to the same, as the installer prefers it if the user has it set. With `PROTO_DEBUG=true`, also set
  `PROTO_CLI_PRINT_VERBOSE=1`. `pipefail` is already on, so a failed download or install stops the script.
- Both paths end with the current `exec "$bin_path" setup "${setup_args[@]}"`, in a function that they
  share. Unless the version is legacy, `export PROTO_YES=true` first. Don't add `--yes` to the arguments, as passing it twice is an error.

**Verify:** with `env -i HOME=<temp dir> PATH=/usr/bin:/bin SHELL=/bin/zsh`, run each of these, and check
the exit code, the binaries, and the profile:

- `cat proto.sh | bash`: cargo-dist's output, then `.zshrc` is set up (`.zshenv` before 0.66)
- `cat proto.sh | bash -s -- 0.65.3 --yes --no-modify-profile`: the current download code, and no profile
- `cat proto.sh | bash -s -- 0.65.3` in a terminal: the current download code, and a prompt
- latest with `GITHUB_TOKEN` set: the current download code, and no prompt
- `bash <(cat proto.sh)`: same as the first
- `cat proto.sh | bash -s -- 0.99.0`: fails, and doesn't run setup

### 4. `proto.ps1` installs with cargo-dist, and runs setup (Done)

**Files (`titon/website`):** `web/public/install/proto.ps1`, `.github/workflows/ci.yml`

- Split the versions and tokens as in step 3. Also use the current download code when
  `Get-ExecutionPolicy -Scope` is `Restricted` or `AllSigned` for `MachinePolicy` or `UserPolicy`. Ask
  `powershell.exe`, as that runs the installer, and PowerShell 7 has its own policies.
  cargo-dist's installer refuses to run then, and `-ExecutionPolicy Bypass` can't override it.
- For cargo-dist, run the installer in a child process like `moon.ps1` does
  (`powershell.exe -ExecutionPolicy Bypass -c "irm <url> | iex"`), with the two install directory
  variables from step 3 set to `$InstallDir`.
- From 0.66 on, replace the closing message with `& $BinPath @SetupArgs`, with `PROTO_YES` and
  `PROTO_NO_MODIFY_PROFILE` set to `true`. Older versions keep the message.
- After the installer, and after setup, `throw` if `$LASTEXITCODE` isn't 0. Don't use `exit`, as it closes
  the user's terminal under `iex`.
- Restore every environment variable that the script sets in a `finally`, including `PROTO_LOG` and
  `STARBASE_FORCE_TTY`, which stay set in the user's session today.
- Add an `install-scripts` job to CI: Bash on Ubuntu and macOS, and both `powershell` and `pwsh` on
  Windows, each with and without `GITHUB_TOKEN`. It pipes the checked-out script into `bash` or `iex`, and
  runs the installed `proto --version`. On Windows, also check that the user's `Path` has `shims` and
  `bin`, that no variables are left in the session, and that installing a version that doesn't exist
  throws. Set `CI: 'false'` on the job, as proto acts differently in CI, and this should install like a
  user does. This job is the only check of `proto.ps1`, unless whoever does this has Windows.

**Verify:** every combination in the new job passes.

### 5. The docs use the piped commands (Done)

**Files (`titon/website`):** in `web/content/proto/docs`: `index.mdx`, `start/team.mdx`, `guides/ci.mdx`,
`commands/setup.mdx`, `commands/diagnose.mdx`, `advanced/env-vars.mdx`, `start/index.mdx`,
`tools/go.mdx`. Also `web/src/components/proto/ProtoHome.tsx`

Read `AGENTS.md` and `docs/DOCS_STYLE_GUIDE.md` there first.

- Replace `bash <(curl …)` with `curl -fsSL https://titon.dev/install/proto.sh | bash`. With arguments, use
  `| bash -s -- 0.66.0 --no-modify-profile`. Leave out `--yes`, which is now implied.
- `index.mdx`: remove the process substitution paragraph and the `psub` example for Fish. Say that the
  script updates the detected shell's profile without asking, and that `proto setup` chooses another.
  On Windows, remove the manual setup step. The script updates `Path`, and `proto setup` adds a PowerShell
  profile, which a custom `PROTO_HOME` needs unless it's already set for the user.
- `ProtoHome.tsx`: change the macOS and Linux command, and remove the `setup` line from the Windows one.
- `commands/setup.mdx`: describe it as the way to customize an install. It can be run again from a
  terminal when proto is on `PATH`, and names the previous profile. List the profiles from step 1.
- `commands/diagnose.mdx:46`: setup no longer needs both directories to be missing from `PATH`.
- `env-vars.mdx:213`: `PROTO_SHELL_PROFILE` is also used when the file doesn't exist.

**Verify:** `rg 'bash <\(curl|psub' web/content/proto/docs web/src` finds nothing, and `lint:links` passes.

## Edge cases

- **proto is already on `PATH`** (reinstalling): the binaries are replaced, and the profile is left alone
  (step 2).
- **The user wants no changes to their profile**: `--no-modify-profile` and `PROTO_NO_MODIFY_PROFILE=true`
  still work, and setup prints the lines to add. On Windows, it only does along with `--no-modify-path`, as
  the user's `Path` is updated otherwise.
- **`--shell fish` passed to a script**: `fish` is read as the version, as today. `--shell=fish` works.
- **Scripts that run `zsh -c`**: they don't read `.zshrc`, so on a machine without one they no longer find
  proto. `PROTO_SHELL_PROFILE=~/.zshenv` keeps that.
- **`$SHELL` isn't set** (containers): the shell comes from the parent process. For `RUN curl … | bash` in a
  Dockerfile that's `sh`, so `.profile` is used. Without `ps`, like in slim images, it can't be read, and
  Bash is used when it's on `PATH`.
- **Versions before 0.66**: `proto.sh` prompts for them, as today, so they need `bash <(curl …)` or `--yes`.

## Testing

The prompt itself has no automated test, as the sandbox tests have no terminal. Step 2 checks it by hand.

## Spec changes

- `docs/specs/setup.md` (new): which profile setup uses with and without prompts, when it does nothing,
  what it writes, and how the install scripts call it.

## Risks

- **A broken script reaches every CI job that uses `setup-toolchain`.** Those jobs have a token, so they
  keep the current download code. Setup exits early there, as the action adds proto to `PATH` first. To
  back out, revert in `titon/website`.
- **An installer from cargo-dist changes how it handles `PROTO_CLI_UNMANAGED_INSTALL`.** The CI job in
  step 4 only runs for changes to the website, so check it when updating cargo-dist.

## Review log

### Round 1

- **Fixed**: Zsh and Bash kept a profile that only sets `PROTO_HOME`, so `PATH` could go into `.zshenv`, or a
  Bash profile that new terminals don't read.
- **Fixed**: with an unexported `ZDOTDIR` in `~/.zshenv`, setup created a `~/.zshrc` that Zsh ignores. Use
  `~/.zshenv` when it sets `ZDOTDIR`, like 0.65 did (the user's choice, over asking Zsh for the value).
- **Fixed**: `can_prompt` was true with piped stdin, and the prompt then hung.
- **Fixed**: `PROTO_HOME="$XDG_DATA_HOME/proto"` became `/proto` in a shell that doesn't set the variable. Only
  write `$HOME/.proto` as a variable (the user's choice).
- **Fixed**: the notice named the profile that was just set up as the previous one, when it's a symlink.
- **Fixed**: reinstalling on Windows in the same terminal printed lines to add to a profile, although the
  user's `Path` was already set. Also remove the unreachable "Add the following to your PATH" branch.
- **Fixed**: the changelog didn't say that `proto outdated --update` no longer asks with `TERM=dumb`, or that
  setup doesn't prompt with JSON output. Neither did the docs for `outdated`.
- **Fixed**: the CI job only checked one variable for leaks, and its comment said that it would notice a
  missing `PROTO_YES`. It can't, as it has no terminal. A piped install no longer prompts without the
  variable either, so only the comment was corrected.
- **Fixed**: the Windows docs for a custom location failed when only `XDG_DATA_HOME` is set.
- **Declined**: on Linux, Bash without a `.bashrc` gets `.profile`, which non-login terminals don't read. It's
  the same in 0.65, documented, and mostly affects containers.
- **Declined**: the "xz is required" message in `proto.sh` can never show. It's in the old download code,
  which this work leaves as it is.

### Round 2

- **Fixed**: a relative `PROTO_HOME` was written to the profile as it is, so new terminals didn't find proto.
- **Fixed**: installing Moon 2.x through `iex` left `$ErrorActionPreference = 'Stop'` in the user's terminal.
- **Fixed**: CI only ran installs that succeed, so it couldn't notice an `exit`, or a failure that isn't
  reported, in the PowerShell scripts.
- **Fixed**: the `outdated` docs didn't say that piped stdin skips the prompt, and the changelog left out the
  same change to `proto run`.
- **Fixed**: three statements in this plan, on where the profile rules live, and why the CI job sets `CI`.
- **Declined**: `proto.ps1`, and `moon.ps1` for 1.x, also leave `$ErrorActionPreference` set. They always
  have, and fixing it means wrapping the whole script.

### Round 3

- **Fixed**: three statements in this plan and the setup docs, on the state before this work, when cargo-dist
  isn't used on Windows, and that `--no-modify-profile` doesn't print the lines there.
- **Declined**: the CI check for failed installs doesn't notice a PowerShell script that ends with `exit 0`.
  It does notice any other code, and a script that stops throwing.

No other findings held up, so this was the last round.

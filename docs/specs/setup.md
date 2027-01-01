---
applies-to:
  - crates/cli/src/commands/setup.rs
  - crates/cli/src/commands/setup/**
  - crates/cli/src/commands/diagnose.rs
  - crates/cli/src/session.rs
  - crates/cli/src/shell.rs
---

# Setup

`proto setup` makes proto available in new terminals, by adding its directories to a shell profile,
and on Windows to the user's `Path`. The install scripts on titon.dev run it without prompts, and
users run it by hand to choose another profile. This spec covers both, and when proto is allowed to
prompt. What `proto activate` adds to a shell isn't covered.

**Not in the code yet:** titon.dev still serves the old install scripts, where `proto.sh` prompts, and
`proto.ps1` only prints the setup command. The ones described here are merged once 0.66 is released. See
[INSTALL_SCRIPTS.md](../todo/INSTALL_SCRIPTS.md).

## Flow chart

```mermaid
flowchart TD
    A["Install scripts, 0.66 and later"] -->|"PROTO_YES=true"| B["setup"]
    U["User runs proto setup"] --> B
    B --> C{"can_prompt"}
    C -->|"no, and proto is on PATH"| D["Report success, change nothing"]
    C -->|"with --no-modify-profile"| J
    C -->|"no"| E["find_setup_profile"]
    C -->|"yes"| F["prompt_for_shell_profile"]
    E --> G{"detect_profile_setup"}
    F -->|"a profile"| G
    F -->|"None"| J
    G -->|"Complete"| I["Record the profile"]
    G -->|"HomeOnly, None"| H["Append the missing lines"]
    H --> I
    I --> J["Windows: do_add_to_path"]
    J --> K["Print the result"]
```

## Behaviour

### Prompting

- `proto setup`, `proto run` and `proto outdated --update` must only prompt when
  `ProtoSession::can_prompt` is true. It's false with `--yes` or `PROTO_YES`, in CI or during a
  deployment, with JSON output, when stdin or stdout isn't a terminal, and with `NO_TTY` or `TERM=dumb`.
- Each command decides what to do without a prompt. Setup uses its defaults, `proto outdated --update`
  goes ahead, and `proto run` fails with the command to use instead.
- Commands that delete something, like `proto uninstall`, use `ProtoSession::should_skip_prompts`. It's
  only true with `--yes`, in CI or during a deployment. They must not go ahead just because a prompt
  can't be answered.
- When setup can't prompt, and proto's `shims` or `bin` directory is on `PATH`, it must report success
  and change nothing, including on Windows.
- When setup can prompt, it must continue even if proto is on `PATH`, so that it can be run again to
  choose another profile.

### Shell

The shell is the first of these that's found:

1. `--shell`
2. `$SHELL`, then the closest parent process that's a shell
3. The user's choice, when setup can prompt
4. The default of `starbase_shell`, which on Unix is Bash when it's on `PATH`, and otherwise `sh`

### Profile without prompts

`find_setup_profile` returns the first of these that applies:

1. `PROTO_SHELL_PROFILE`, as it is, even when the file doesn't exist.
2. A profile of the shell that already [adds proto to `PATH`](#what-is-written). This doesn't look at the
   recorded profile, so a file that isn't one of the shell's own isn't found.
3. For Zsh, `~/.zshenv` when it sets `ZDOTDIR`, and the variable isn't in the environment.
4. For Zsh and Bash, the profile that new terminals read, even when the file doesn't exist:
   - **Zsh**: `.zshrc`, in `ZDOTDIR` when that's set.
   - **Bash on macOS**: `.bash_profile` when it exists, and otherwise `.profile`.
   - **Bash elsewhere**: `.bashrc` when it exists, and otherwise the same as on macOS.
5. For other shells, a profile that only sets `PROTO_HOME`, then the first one that exists, in the
   order of `Shell::get_profile_paths`, and lastly the one that the shell uses for environment variables.

For Fish, `conf.d/proto.fish` is also one of its profiles, and comes last. It's never the default, as Fish
loads it before `config.fish`, and what that adds to `PATH`, like Homebrew, then comes before the shims.

`proto diagnose` must name the recorded profile, and when there is none, the one that setup would use.

### Profile with prompts

The user chooses from every profile of the shell, or only `PROTO_SHELL_PROFILE` when that's set. They
can also enter another absolute path, or choose none. Profiles that are already set up are marked.

### What is written

- Setup only appends to a profile. It must not change or remove what's already there.
- It adds `PROTO_HOME`, then puts `$PROTO_HOME/shims` and `$PROTO_HOME/bin` at the front of `PATH`, in
  that order and in the syntax of the shell.
- A profile adds proto to `PATH` when a line contains both `PROTO_HOME` and `shims`, and only sets
  `PROTO_HOME` when a line contains just that. Lines that start with `#` don't count. Nothing else is
  recognised, like a `PATH` with the full path, or `proto activate`.
- A profile that only sets `PROTO_HOME` must only get the `PATH` lines, and one that already adds proto
  to `PATH` must not be changed.
- `PROTO_HOME` must be written as `$HOME/.proto` when that's where the store is, even when the variable
  is set to its full path. Any other location must be written as a full path, including a relative
  `PROTO_HOME`, and `$XDG_DATA_HOME/proto`.
- The profile is recorded in the store, in the file `profile`. Installing a tool that needs variables in
  a profile, like `gobin` for Go, adds them to the recorded one, and does nothing when none is recorded
  or the file doesn't exist.
- When setup uses a profile while another one was recorded, and that still adds proto to `PATH`, it must
  name the other one, so that the user can remove the lines. Another path to the same file, like a
  symlink, isn't another profile.
- With `--no-modify-profile`, or when the user chooses none, no profile is changed or recorded. Setup
  prints the lines to add, except on Windows when it updates the user's `Path`.

### Windows

- Setup must also add the two directories to the front of the `Path` of the user's account, unless
  `--no-modify-path` is passed. `--no-modify-profile` doesn't prevent it.
- It must only add what's missing, and keep the other entries and the type of the registry value as they
  are. A directory that's already there keeps its place.
- Entries are compared like Windows does: regardless of case, quotes and trailing separators, and with
  variables like `%USERPROFILE%` expanded.
- It notifies other programs of the change, so that new terminals get it without signing out.

### Install scripts

`proto.sh` and `proto.ps1` are in [titon/website](https://github.com/titon/website), in
`web/public/install`. They accept a version, and pass every argument that starts with `-` to setup.

For every version:

- They install into `bin` of the store, which they find like proto does: `PROTO_HOME`, then
  `$XDG_DATA_HOME/proto`, then `$HOME/.proto`.
- When `PROTO_GITHUB_TOKEN` or `GITHUB_TOKEN` is set, they download the release archive through the GitHub
  API. The token must only be sent to api.github.com. When the API can't be used, they must download
  without the token instead.
- When an install or setup fails, they must fail too. Setup must not run after a failed install.
- `proto.sh` must do nothing when its own download is cut off, so Bash has to read all of it before it
  runs any of it.
- `proto.ps1` runs in the user's session under `iex`, so it must `throw` instead of calling `exit`, and
  restore every environment variable that it sets.

For 0.65 and earlier, they must keep their old behaviour: they download the archive, and then `proto.sh`
runs setup with prompts, and `proto.ps1` prints the setup command.

For 0.66 and later, and `latest`:

- They must not read stdin, so that `curl -fsSL https://titon.dev/install/proto.sh | bash` works. They run
  setup with `PROTO_YES=true`.
- `proto.ps1` also sets `PROTO_NO_MODIFY_PROFILE=true`, so that setup only updates the user's `Path`.
- Without a token, they use the installer that cargo-dist publishes with each release. `proto.ps1` downloads
  the archive instead when a group policy only allows signed scripts, or none, as the installer refuses to
  run then.
- cargo-dist must not change `PATH`. Both `PROTO_CLI_UNMANAGED_INSTALL` and `PROTO_CLI_INSTALL_DIR` are
  set to the `bin` directory, as its installer prefers the latter.
- In Git Bash without `unzip`, `proto.sh` must fail before downloading, and point to `proto.ps1`.

## Interface

| Option | Variable | Effect |
| --- | --- | --- |
| `--shell` | | Shell to set up |
| `--yes` | `PROTO_YES` | Don't prompt |
| `--no-modify-profile`, `--no-profile` | `PROTO_NO_MODIFY_PROFILE` | Don't change a profile |
| `--no-modify-path` | `PROTO_NO_MODIFY_PATH` | Don't change the user's `Path` on Windows |
| | `PROTO_SHELL_PROFILE` | Profile to use |

The variables of options only accept `true` and `false`. Passing an option twice is an error, but passing
it along with its variable isn't. That's why the install scripts set variables: a user may pass the same
option to the script.

- **`ProtoSession::can_prompt`** returns whether a prompt can be shown and answered.
- **`find_setup_profile`** returns the profile to use without prompts.
- **`detect_profile_setup`** returns how much of proto's setup a profile contains.
- **`Shell::get_interactive_path`**, in `starbase_shell`, returns the profile that new terminals read.

To support another shell, its `PATH` statement must have `PROTO_HOME` and `shims` on one line, and its
comments must start with `#`, or setup adds its lines again on every run. If not every terminal reads all of
its profiles, it also needs its own `get_interactive_path`, and to be added to step 4 above.

## Design decisions

- **proto updates the profile, not cargo-dist**: cargo-dist only adds the directory that it installs
  into, so shims wouldn't work until the user ran setup.
- **Zsh uses `.zshrc`, not `.zshenv`**: on macOS, login shells run `path_helper` after `.zshenv`, which
  moves the system directories to the front. `/usr/bin/python3` then wins over proto's shim.
- **Bash uses a different profile on macOS**: terminals there open login shells, which don't read
  `.bashrc`. On Linux, most open shells that only read `.bashrc`.
- **For Zsh and Bash, a profile that only sets `PROTO_HOME` isn't preferred**: new terminals may not read
  it. Neither shell reads all of its profiles in every terminal.
- **An unexported `ZDOTDIR` means `~/.zshenv`**: Zsh then ignores `~/.zshrc`, and proto can't see where it
  reads from. Asking Zsh for the value was rejected, as that runs the user's profile during setup.
- **Which profile a terminal reads is decided in `starbase_shell`**: it's about the shell, not proto.
  Only Zsh and Bash use it, as they're the ones with profiles that not every terminal reads. The `ZDOTDIR`
  exception and every other rule are in proto.
- **Only `$HOME` is written as a variable**: another shell may not set `XDG_DATA_HOME`, and the path would
  then start at the root.
- **The previous profile is named, not cleaned up**: proto would otherwise delete lines from a file that
  users edit, and that another shell may still use.
- **The Windows script doesn't add a PowerShell profile**: every shell reads `Path`, and a profile prints
  an error in every terminal under the default execution policy of Windows PowerShell. Users can add one
  with `proto setup`. The cost is that Windows puts the `Path` of the machine before the user's, so a tool
  that's installed for every user wins over proto's shim.
- **Downloads with a token don't use cargo-dist**: its installer downloads from github.com, which ignores
  tokens. Shared CI runners would then hit the rate limit.
- **The scripts keep their old behaviour for 0.65 and earlier**: without prompts, setup in those versions
  may choose a profile that new terminals don't read.

## Limits

- **Shells that don't read the profile don't find proto**, like `zsh -c` when it's started outside of a
  terminal. Setting up `~/.zshenv` as well covers those, with `PROTO_SHELL_PROFILE`. On macOS, `.zshenv`
  alone lets system tools win in login shells, which also affects users whose `~/.zshenv` sets `ZDOTDIR`.
- **On Linux, Bash without a `.bashrc` uses `.bash_profile` or `.profile`**, which most terminals don't
  read. This mostly affects containers.
- **A profile that's already set up is kept, even when new terminals don't read it**, like `.bashrc` on
  macOS. Running `proto setup` in a terminal chooses another.
- **Setup doesn't compare locations.** A profile that sets another `PROTO_HOME` counts as set up, so after
  moving the store, it has to be changed by hand.
- **Without prompts, `bin` on `PATH` is enough for setup to do nothing**, even when `shims` is missing. This
  also means that `--shell` with `--yes` can't set up a second shell.
- **On Windows, new terminals don't know a custom `PROTO_HOME`** after running the install script, unless
  it's set for the user's account. `proto setup` adds it to a profile.
- **On Windows, tools can't add variables to a profile** until the user runs `proto setup`, as the install
  script doesn't record one.
- **The install scripts read `--shell fish` as version `fish`.** Use `--shell=fish`.
- **`curl | bash` can't answer the prompts of 0.65 and earlier.** Use `bash <(curl …)`, or pass `--yes`.

**Code:** [setup.rs](../../crates/cli/src/commands/setup.rs),
[windows.rs](../../crates/cli/src/commands/setup/windows.rs), [shell.rs](../../crates/cli/src/shell.rs),
[session.rs](../../crates/cli/src/session.rs), and [setup tests](../../crates/cli/tests/setup_test.rs)

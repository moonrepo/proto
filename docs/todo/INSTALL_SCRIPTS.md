# Install scripts: follow-up work

What's left after making `curl -fsSL https://titon.dev/install/proto.sh | bash` work without prompts.
How setup and the scripts work is in the [setup spec](../specs/setup.md).

## When 0.66 is released

- **Merge [titon/website#56](https://github.com/titon/website/pull/56) after the release, not before.**
  Until then, `latest` is 0.65, which may choose `.zshenv` when it doesn't prompt. The docs in it also
  pin 0.66.0. A merge affects every CI job that uses `titon/setup-toolchain`, as it runs the scripts from
  that repository's `master` branch. To back out, revert it there.
- **Rerun its CI before merging.** So far, `latest` was 0.65 in every run. Also check that the piped
  command sets up `.zshrc` on macOS.
- **Remove "Not in the code yet"** from the setup spec after the merge.

## proto

- **Test on Linux and Windows.** The changes to setup only ran on macOS. The Bash tests expect another
  profile on Linux (`crates/cli/tests/setup_test.rs`), and nothing tests the Windows output.
- **Test the prompts.** The sandbox tests have no terminal, so choosing a profile, and running setup again
  with proto on `PATH`, were only checked by hand.
- **Check cargo-dist's installer when updating it.** The scripts rely on `PROTO_CLI_UNMANAGED_INSTALL`
  installing into that directory without changing `PATH`. Nothing checks that, as the website's CI only
  checks that proto was installed.
- **Don't wait for an answer that can't come in other commands.** `clean`, `install`, `uninstall` and
  `upgrade` check `should_skip_prompts` (`crates/cli/src/session.rs`), so with piped stdin they can wait
  forever, like `proto uninstall` does. They can't just use `can_prompt`, as they'd then delete without
  asking. Make them fail and name `--yes` instead.
- **Replace a set up profile that terminals don't read.** On macOS, `find_setup_profile`
  (`crates/cli/src/shell.rs`) keeps a `.bashrc` that's already set up, and setup reports success, but new
  terminals don't find proto. 0.65 could choose that file.
- **Don't skip setup when only `bin` is on `PATH`** (`crates/cli/src/commands/setup.rs`), as shims don't
  work then. Check first that it doesn't affect `proto activate --no-shim`.
- **Keep `shims` before `bin` in the user's `Path`** on Windows. With only `shims` there, `do_add_to_path`
  (`crates/cli/src/commands/setup/windows.rs`) puts `bin` first, which `proto diagnose` then reports.
- **Write a tool's variables in the syntax of the recorded profile.** `update_shell` in
  `crates/cli/src/workflows/install_workflow.rs` uses the shell that it detects, which can be another one.

## Website (`titon/website`, `web/public/install`)

- **Restore `$ErrorActionPreference`.** Under `iex`, `proto.ps1`, and `moon.ps1` for 1.x, leave it set to
  `Stop` in the user's terminal. They always have, and it means wrapping each script.
- **Notice `exit 0` in the PowerShell scripts.** The CI step that checks for a failed install stops there,
  and passes. Moving its check into a `finally` may be enough, but wasn't tried.
- **Test `proto.sh` in Git Bash.** CI doesn't, as the Windows runner has no `unzip`.
- **Test on a machine with a group policy that restricts scripts.** `proto.ps1` then downloads the archive
  itself, which was only read.
- **Fix the "xz is required" message of `proto.sh`.** It never shows, as the script compares the extension
  `.tar.xz` with `.xz`. Without `xz`, the user gets an error from `tar` instead.

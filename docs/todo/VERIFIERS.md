# Download verifiers: follow-up work

What's left after adding typed verifiers. How they work is in the [download verification
spec](../specs/download-verification.md). Items B3 and B5 of [AUDIT.md](AUDIT.md) are covered by it,
except for the parts listed under "Decisions to make".

## Before the next release

- **Check a real Swift signature.** Swift on Linux is the only official tool that uses GPG, and weak
  digests are now rejected. No real signature of Swift was tested. If it fails, the error names the
  option that relaxes the rule, and `create_legacy_verifier` can set it for the deprecated fields.
- **Test on Linux and Windows.** Everything so far ran on macOS.

## Plugins repo (`moonrepo/plugins`)

- **Schema plugin**: support `verify`, with token interpolation in URLs and names, and in override
  lists.
- **Node, Bun, Zig, Go and Swift**: move from the `checksum*` fields to `verify`. A plugin that only
  returns `verify` must set `minimum_proto_version`, as older versions install without verifying.
- **Request headers** are sent to every verifier URL, so keep those on the host of the download when
  the headers contain credentials.

## Website docs

- Update `checksums.mdx`, `lockfile.mdx`, `schema-plugin.mdx` and `tool.mdx`.

## proto

- **Progress message**: it says "Verifying checksum against <file>" for signature files too
  (`crates/cli/src/workflows/install_workflow.rs`).
- **Plugin function test**: no test in the repo calls a plugin's `verify_checksum` function, as no
  test plugin has it.
- **Large signed downloads** are read twice, once for the signature and once for the sha256. If
  that's too slow for Swift's archive of about 1 GB, hash it while verifying the signature.

## Decisions to make

- **Unverified installs**: should they warn, instead of logging at `debug`? npm, pnpm, yarn and Ruby
  publish nothing to verify with, and would warn on every install.
- **Deprecated fields**: when do the `checksum*` fields get `#[deprecated]`, and when are they
  removed? Best done once the official plugins use `verify`.

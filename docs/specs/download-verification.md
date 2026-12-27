---
applies-to:
  - crates/core/src/verify/**
  - crates/core/src/flow/install.rs
  - crates/core/src/flow/lock.rs
  - crates/core/src/lockfile.rs
  - crates/pdk-api/src/api/checksum.rs
  - crates/pdk-api/src/api/mod.rs
  - crates/pdk-api/src/api/verify.rs
---

# Download verification

How proto checks that a pre-built tool it downloaded is the one its author published, and the same
one that was locked. A plugin says how to verify a download, with a list of verifiers. proto runs
them, and compares a checksum that it computes itself to the lock record. This spec covers both
checks, and which checksum a lock record holds. How lockfiles are found, matched and pruned isn't
covered.

## Flow chart

```mermaid
flowchart TD
    A["download_prebuilt (plugin)"] -->|"verify"| C{"Verifiers and URLs valid?"}
    A -->|"no verify, so deprecated fields if any"| B["create_legacy_verifier"]
    B --> C
    C -->|"no"| X["Error, nothing is unpacked"]
    C -->|"yes"| D["Download the tool, then checksum and signature files"]
    D -->|"failed"| X
    D -->|"verifiers"| E["verify_subject"]
    D -->|"deprecated fields, and plugin has verify_checksum"| F["verify_checksum (plugin)"]
    D -->|"no verifiers"| G["Hash with sha256"]
    E -->|"any verifier fails"| X
    F -->|"not verified"| X
    E --> H{"Matches the lock record?"}
    F --> H
    G --> H
    H -->|"no"| X
    H -->|"yes, or nothing locked and not immutable"| I["Unpack and record the checksum"]
```

## Behaviour

### Terms

- **Checksum**: an algorithm and a hash, like `sha256:<hash>`. It's never a key or a signature.
- **Verifier**: one way to check a file, which is `checksum`, `gpg` or `minisign`, with its options.
- **Subject**: the file that a verifier checks, which is the download, or the checksum file of the
  verifier it's nested in. Its name is the one it's saved as: `download_name` for the download, or
  `name` for a checksum file, or else the last part of the URL after the user's rewrites.
- **Or else**: what applies when the first isn't set or can't be determined. It's never a second
  attempt after the first has failed.

### General rules

- Every verifier must pass. There are no optional verifiers, and no "any of these".
- A verifier that's invalid, incomplete, or can't get a file it needs must be an error, and never
  count as passed. So must a type or option that this version of proto doesn't know.
- The options and URLs of every verifier, including nested ones, must be checked before anything is
  downloaded. Keys, signatures and hashes are only read when verifying.
- A signature must be checked with something that the plugin itself provides, like a public key.
  Whoever replaces the download can also replace the other files that proto downloads.
- A verifier must not use the network. proto downloads what it needs, so that the rules for URLs
  apply.
- A download must pass its verifiers, and match its lock record, before it's unpacked.
- Verifying must run in the background, so that it doesn't block other installs. Hashing a download
  again for its lock record may block them, as it's rare.
- A plugin must set an option to make a verifier less strict. Expired GPG keys and signatures are
  the exception, as they're accepted by default.
- If a plugin provides no way to verify, the download is still installed, and this is logged at
  `debug`.
- URLs go through the user's URL rewrites. Insecure ones are rejected, unless the user allows them.
- Files for verifying are requested with the same HTTP headers as the download, and must never
  replace the download or each other when they have the same name.

### Checksum verifier

Compares the hash of the subject to an inline `hash`, or to a checksum file from a `url`. Exactly
one of them must be set. The algorithms are md5, sha1, sha256 and sha512.

The algorithm for an inline hash is `algorithm`, or else follows from the length of the hash.

For a checksum file:

- **Entries.** These formats are supported, and other lines are ignored:
  - `<hash>`
  - `<hash>  <name>`, separated by whitespace, with an optional `*` before the name
  - `<algorithm> (<name>) = <hash>` (BSD)
  - The output of PowerShell's `Get-FileHash`
- **Labels.** An entry that names an algorithm that proto doesn't support, or that doesn't fit the
  length of its hash, is ignored. A SHA3-256 hash would otherwise be read as sha256.
- **Names.** An entry applies when its name, or the last part of its path, is exactly `file_name`,
  or else the name of the subject. `foo-tool.tar.gz` isn't `tool.tar.gz`. An entry without a name
  applies to every file.
- **PowerShell paths.** A file is often hashed under another name than it's published as, so the
  path is ignored when it's the only one and no other entry has a name.
- **Algorithm.** It's `algorithm`, or else follows from the name of the checksum file, or else is
  the strongest one listed for the subject. Entries of other algorithms aren't compared, so an MD5
  hash can't pass a file that also lists a SHA-256, unless the plugin or the name of the checksum
  file picks MD5.
- **Result.** It passes when any of the remaining entries matches, in any letter case. Having no
  entry for the subject is an error of its own, not a mismatch.

**Signed checksum files.** A checksum verifier with a `url` has a `verify` list of its own, for the
checksum file. It's nested one level deep only: a checksum verifier in that list can't have another
`verify`. At most one verifier in it may use the cleartext GPG format.

### Minisign verifier

Verifies a signature from a `url`, or an inline `signature`, with any of the `public_keys`. A key is
the base64 string, or the contents of a `.pub` file. A key that can't be parsed is an error, even if
another one would have matched.

- **File name.** If the trusted comment has a `file:` field, it must be `file_name`, or else the
  name of the subject. This stops the signature of a file with another name, such as an older
  version, from being accepted. `ignore_file_name` turns this off. A comment without the field
  passes.
- **Legacy signatures**, which aren't pre-hashed, are rejected unless `allow_legacy` is set, as they
  can't be verified while streaming the file.

### GPG verifier

Verifies a signature with any of the `public_keys`, which are armored blocks that may each contain
many keys. It passes when at least one signature was created by one of the keys, and that key and
signature meet every rule below. If a signature is valid but breaks a rule, the error names the
rule, and the option that relaxes it if there is one.

| Rule                                                                               | Option                                         |
| ---------------------------------------------------------------------------------- | ---------------------------------------------- |
| The key must be for signing, or not say what it's for                              | None                                           |
| The signature must not use MD5, SHA-1 or RIPEMD-160                                | `allow_weak_digests`                           |
| The key, and its primary key, must not be revoked                                  | `allow_revoked`                                |
| The key, or its primary key, must be listed, if any are                            | `fingerprints`                                 |
| The key, and its primary key, must not have expired when the signature was created | Off, unless `expiry` is `when-signed` or `now` |
| The key, its primary key, and the signature must not have expired today            | Off, unless `expiry` is `now`                  |

**Formats.**

- `detached` (default): the signature comes from a `url` or an inline `signature`. A file may be
  armored or binary.
- `cleartext`: the checksum file contains its own signature. It's only allowed in the `verify` of a
  checksum verifier. Only the signed text is read for entries, as anyone can add text around it.

**Which keys can be used.**

- A primary key must have signed its own details. Signatures on it by other people are ignored.
- A subkey must be signed by its primary key, and must have signed its primary key in return, unless
  it's marked as not for signing. A key could otherwise claim the subkey of somebody else.
- What a key is for and when it expires must only be read from the signed part of those signatures,
  as anyone can change the rest:
  - For a subkey, it's the newest one by its primary key.
  - For a primary key, it's the newest direct-key signature, and for what that doesn't say, the
    newest one of the primary user ID. A version 6 key must have a direct-key signature.
  - When several were created at the same second, the most restrictive value applies, as anyone can
    change their order.
- A key without a valid signature of its own is skipped. It's an error when no usable key is left.
- Text-mode signatures are accepted, although they ignore differences in line endings.
- Copies of a key aren't merged. A revoked copy has no effect on another, so a plugin must replace
  the old copy.

**How key blocks are read.** Nothing in a block may be dropped without one of these results:

| In the block                                                 | Result                                       |
| ------------------------------------------------------------ | -------------------------------------------- |
| Primary key with a version that isn't supported              | Skipped                                      |
| Any other primary key that can't be read                     | Error                                        |
| Damaged subkey                                               | Error                                        |
| Subkey of a kind that isn't supported                        | Skipped, with its signatures                 |
| Other content of a key that isn't supported or is incomplete | Skipped, as anyone can add it on a keyserver |
| Any other content of a key that can't be read                | Error                                        |
| Anything before the first key, like a revocation certificate | Error, as it would have no effect            |
| Marker and padding packets, anywhere                         | Skipped                                      |

### Deprecated fields

`checksum`, `checksum_name`, `checksum_public_key` and `checksum_url` still work, but only when
`verify` is empty. proto turns them into one verifier, which follows all of the rules above:

- With a `checksum_url`, the extension of `checksum_name`, or else of the URL, decides the type:
  `asc` and `sig` are GPG; `minisig`, `minisig2` and `minisign` are Minisign; anything else is a
  checksum file. The URL is the one from the plugin, before the user's rewrites. A signature without
  a `checksum_public_key` is an error, and `checksum` is ignored.
- With only a `checksum`, it's an inline hash.

**The `verify_checksum` plugin function** replaces that one verifier, when the plugin has the
function. It's never called when `verify` is set. It receives the checksum or signature file, and a
digest of the download. The digest uses the algorithm of the checksum, or sha256 when it's unknown
or the file is a signature. Not being able to detect the algorithm isn't an error here, as the
plugin may know the format.

### Lock records

**What's recorded.** The checksum of a download is always computed by proto from the file itself. It
uses the algorithm of the first verifier, from `verify` or the deprecated fields, that compared a
sha256 or sha512 hash, and sha256 if there's none. Nested verifiers don't count. With the
`verify_checksum` function, it's the algorithm of the digest that the plugin received, or sha256 if
that's md5 or sha1. A signature is therefore locked as the sha256 of the download.

A native install has no file to hash, so the checksum that its plugin reports is recorded as it is,
including md5 and sha1.

**How it's compared.** An install compares its checksum to the record in the lockfile, or else in
the tool's manifest. `proto lock --force` compares it to the record for the platform being locked.
With `--update-lockfile`, the lockfile isn't compared, and its record is replaced.

| Locked checksum                           | Download                                                                                            | Native install |
| ----------------------------------------- | --------------------------------------------------------------------------------------------------- | -------------- |
| Same algorithm                            | Must be equal                                                                                       | Must be equal  |
| Another algorithm that isn't weak         | Hashed again with it. If equal, the locked one is kept                                              | Mismatch       |
| Another algorithm that's weak (md5, sha1) | Hashed again with it. If equal, it's replaced by the stronger one, unless the lockfile is immutable | Mismatch       |
| None                                      | Recorded, or an error when the lockfile is immutable                                                | Same           |

A native install that reports no checksum is a mismatch when one is locked. A build from source has
no checksum, so it's not compared.

**What's read.**

- `gpg:` and `minisign:` values hold a public key, which says nothing about the download. They're
  read as no checksum, and disappear the next time that the lockfile is written. A checksum is
  recorded for them by `proto lock`, and by `proto install` when it downloads the tool, for its own
  platform.
- Any other value that can't be read, including an empty hash, is an error.

### Errors and logs

- Messages never include a public key, and never include control characters from a signature or a
  key.
- A mismatch shows the received and the expected hash.
- The key that verified a download is logged at `debug`.

## Interface

- **`verify`** in `DownloadPrebuiltOutput` is the list of verifiers. Each has a `type` of
  `checksum`, `gpg` or `minisign`, and options that are documented in
  [verify.rs](../../crates/pdk-api/src/api/verify.rs). For example, as TOML:

  ```toml
  [[verify]]
  type = "checksum"
  url = "https://nodejs.org/dist/v24.0.0/SHASUMS256.txt"

  [[verify.verify]]
  type = "gpg"
  url = "https://nodejs.org/dist/v24.0.0/SHASUMS256.txt.sig"
  public_keys = ["-----BEGIN PGP PUBLIC KEY BLOCK-----..."]
  ```

- **`verify_checksum`** is an optional plugin function, only for the deprecated fields.
- **`checksum`** in a lock record, and in the output of a native install, is written as
  `<algorithm>:<hash>`.
- **Older versions.** proto 0.65 and older ignore `verify`, and install the download without
  verifying it, so a plugin that only returns `verify` must set `minimum_proto_version`. proto 0.65
  also reports a mismatch for GPG and Minisign tools that a newer version has locked, and can't load
  a lockfile with an md5 or sha1 record.
- **HTTP headers** of the download reach the host of every verifier URL, so a plugin whose headers
  contain credentials must keep those URLs on the host of the download.

## Extending

**A new type of verifier**, such as cosign:

1. Add its options and a `Verifier` variant in `crates/pdk-api/src/api/verify.rs`, with its rules in
   `validate`, and the files it needs in `sources`. `validate` must require what the plugin trusts,
   such as a public key, or the identity expected in a certificate. proto downloads what `sources`
   returns, so the install flow doesn't change.
2. Add a module in `crates/core/src/verify/`, and call it from `run_verifiers`.
3. Run `just gen`, and name the `minimum_proto_version` for plugins in the changelog.

**A new hash algorithm**, such as BLAKE3:

1. Add a `ChecksumAlgorithm` variant, in order of strength, and to `is_weak` if it's not collision
   resistant. If it ranks above sha512, files that list both are no longer locked as sha512.
2. Leave it out of `locks_downloads` until the version that supports it has been out for a long
   time. Older versions can't load a lockfile with an algorithm that they don't know. The checksum
   of a native install is recorded anyway, so mention this in the changelog.
3. Add it to `Hasher` in `verify/digest.rs`, and to the help text of
   `ProtoVerifyError::UnknownAlgorithm`.
4. Add its file extensions in `verify/detect.rs`. Only add it to `detect_algorithm_from_hash` if no
   other algorithm has hashes of the same length.
5. Run `just gen`, and name the `minimum_proto_version` for plugins in the changelog.

The compiler doesn't ask for `is_weak`, the help text, or anything in `verify/detect.rs`.

## Design decisions

- **Only plugins configure verifiers**: users can't add, change or require them in `.prototools`.
- **`checksum` doesn't mean signature**: a public key used to be stored as a checksum, which made
  lock records that didn't detect a changed download.
- **Unknown options are errors**: an older proto would otherwise drop an option like `fingerprints`,
  and accept more than the plugin intended.
- **Expired GPG keys are accepted by default**: authors keep publishing files with expired keys.
  Both keys that the Swift plugin embeds have expired. Rejecting them would break its installs.
- **An unverified download is only logged at `debug`**: the npm, pnpm, yarn and Ruby plugins return
  nothing to verify with, so a warning would show for every install of them.
- **The signer isn't in the lock record**: a new key would look like a changed download. It's logged
  instead.
- **sha512 is locked as sha512**: always using sha256 would report a mismatch in other versions of
  proto, and in moon, for tools that are already locked with sha512.
- **Weak checksums of native installs are recorded**: they're better than none, and there's no file
  to compute a stronger one from.
- **Lock checksums that can't be read are errors**: a typo can't be told apart from an algorithm of
  a newer proto, and ignoring either would skip a check without anyone noticing.
- **proto splits GPG key blocks into keys itself**: the `pgp` crate silently drops what it can't
  read, and guessing what it dropped has caused several bugs, such as skipping a damaged key.

## Limits

Builds from source aren't verified. Sigstore, GitHub attestations, SSH signatures and signify aren't
supported.

These cases are rare, and are left as they are:

- **GPG packets in the wrong place.** What's in the same block as a key, but in the wrong place, can
  be ignored along with what follows it, such as a revocation of the key after its last subkey. Only
  a block put together by hand has this.
- **Designated revokers.** A GPG key is only revoked by its own signature, or that of its primary
  key. A revocation by another key that the owner has named for this is ignored.
- **Expired self-signatures.** `expiry` uses the expiration of the key. The one of its
  self-signature is ignored.
- **Unsupported curves.** An intact subkey on a curve that our library doesn't support can look
  damaged, which is an error. This was only seen with version 6 ECDSA subkeys, and with version 4
  subkeys whose key isn't in the usual format.
- **Undetectable damage.** Some damage to a key block can't be detected, such as a changed version
  number, which looks like an unsupported key. The checksum of the block itself isn't checked.
- **Mixed checksum files.** If a file only has entries of an unsupported algorithm, such as SHA-384,
  and one `Get-FileHash` block, the hash of that block applies to every file.
- **Wrapped PowerShell output.** A file name that PowerShell wrapped matches nothing, unless the
  path is ignored anyway. A hash that it wrapped, or an entry indented directly below a path, isn't
  read.

**Code:** [verify](../../crates/core/src/verify),
[install.rs](../../crates/core/src/flow/install.rs), [lock.rs](../../crates/core/src/flow/lock.rs),
[lockfile.rs](../../crates/core/src/lockfile.rs), [verifier
types](../../crates/pdk-api/src/api/verify.rs), and [install
tests](../../crates/core/tests/installer_lock_test.rs)

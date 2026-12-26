# Typed download verifiers for checksums, minisign and GPG

**Status:** Based on `a18a6b6a0` · Implementing since `453c9ffcc` · 8 of 8 steps done

## Goal

Replace proto's checksum handling with a list of typed verifiers that a plugin returns from
`download_prebuilt`. Each verifier (`checksum`, `minisign`, `gpg`) has its own options with
defaults, a checksum file can itself be signature-verified, and a new kind of signature is a new enum
variant plus one host module. Lock records always become a content digest of the download, which
they are not today for minisign and GPG tools. Plugins that only use the existing `checksum*`
fields keep working.

**Out of scope:**

- The plugins repository (`moonrepo/plugins`): adopting `verify` in Node, Bun, Zig, Go and Swift,
  and the schema plugin's override lists and token interpolation. Separate plan, after this ships.
- Website documentation (`checksums.mdx`, `lockfile.mdx`, `schema-plugin.mdx`, `tool.mdx`).
- Sigstore, GitHub attestations, SSH signatures and signify. The model below was checked against
  their inputs, but none is implemented.
- User settings in `.prototools` to override or require verification. Decided: plugins only.
- A `custom` verifier type. The `verify_checksum` plugin function keeps working for the legacy
  fields only.
- Hashing while downloading, checksums for builds from source, and computing a checksum for native
  installs.
- A warning for installs that have no verifier. It stays a `debug` log; `docs/todo/AUDIT.md` B5
  keeps that bullet.

## Current state

- **API.** `DownloadPrebuiltOutput` has `checksum`, `checksum_name`, `checksum_public_key` and
  `checksum_url` (`crates/pdk-api/src/api/mod.rs:656-672`). `Checksum` is
  `{ algo, key: Option, hash: Option }` serialized as one string, with algorithms `gpg`,
  `minisign`, `sha256`, `sha512` (`crates/pdk-api/src/api/checksum.rs:17-40`). No API struct uses
  `deny_unknown_fields`, so a host ignores fields it doesn't know.
- **Flow.** `Installer::prepare_prebuilt` (`crates/core/src/flow/install.rs:481`) has three
  branches: `checksum_url` (`:559`), inline `checksum` written to a temp `CHECKSUM.<algo>` file
  (`:597`), and a self-generated sha256 (`:622`). `Installer::verify_checksum` (`:963`) calls
  `generate_checksum`, then the plugin's `verify_checksum` function if it exports one, otherwise
  the host's `verify_checksum`, and returns the generated value.
- **File names.** The archive is saved as `resolve_file_name(output.download_name, url)`
  (`install.rs:527`), and that saved name is what a checksum file's entries are matched against
  (`crates/core/src/checksum/sha.rs:41`). Most official plugins set `download_name`.
- **Detection.** `detect_checksum_algorithm` (`crates/core/src/checksum/mod.rs:102`) picks the
  algorithm from the file extension (`asc|sig` is GPG, `minisig|minisign`, `sha256|sha256sum`,
  `sha512|sha512sum`), then the names `shasums256.txt`/`shasums512.txt`, then content.
- **Defects this plan fixes.**
  - Lock records for GPG hold the whole armored key, and for minisign the public key, so they
    don't bind the download (AUDIT B3). The install path calls `verify_checksum`, which discards
    what `verify_checksum_with_metadata` returns (`crates/core/src/checksum/mod.rs:20`), and
    the 0.61 entry in `CHANGELOG.md` describes behaviour the install path doesn't have.
  - An inline `gpg:` or `minisign:` checksum can't verify: the temp file is empty (`install.rs:601`).
  - Manifest entries match with `line.ends_with(name)` (`sha.rs:65`), so `foo-tool.tar.gz`
    authorises `tool.tar.gz`.
  - Detection runs before the plugin hook, so a format the host can't identify fails before the
    plugin is asked (`install.rs:978-986`).
  - GPG accepts MD5 and SHA-1 signatures and non-signing subkeys, and one key failing
    `verify_bindings` fails the whole keyring (`crates/core/src/checksum/gpg.rs:143-167`).
  - Minisign reads the whole download into memory (`crates/core/src/checksum/minisign.rs:20`),
    never reads the trusted comment, and `.minisig2` (Minisign 2) isn't detected.
  - All verification runs on the async task. `ProtoInstallError::FailedJoin`
    (`crates/core/src/flow/install_error.rs:97`) exists but is never constructed.
- **Lock comparison.** `Locker::verify_locked_record` compares `ir != lr` on the whole `Checksum`
  (`crates/core/src/flow/lock.rs:853`), against the record from `get_resolved_locked_record`
  (`lock.rs:138`): the lockfile, or failing that the tool manifest. `proto lock --force` has its
  own comparison (`install.rs:326-345`) against `find_platform_record`, because the resolved
  record is for the host machine. `LockRecord` is shared by `.protolock` and `manifest.json`
  (`crates/core/src/lockfile.rs:55`, `crates/core/src/tool_manifest.rs:25`). proto 0.65, and moon
  through `proto_core` 0.65, compare the same strings.
- **Tests.** GPG and sha parsing have unit tests. Minisign has no verification test. The only
  successful `checksum_url` installs are tests that download real tools (Node, proto); none is
  offline. `crates/core/tests/installer_lock_test.rs` has a loopback server whose response body is
  the request path, and uses the `api-usage` test plugin, which only exposes
  `prebuilt-checksum-url` and `prebuilt-checksum-name` (`plugins/api-usage/src/lib.rs:31-34`).

**Specs and ADRs:** none exist. `docs/todo/AUDIT.md` B3 and B5 describe the defects above. This
plan departs from them in two places, both listed under Decisions: B3 asks for a signer fingerprint
in the record, and B5 asks for expired keys to be rejected.

## Decisions

- **Naming**: the new field is `verify: Vec<Verifier>`; `Checksum` stays the name of a plain
  digest. Confirmed by the user. Rejected: `checksums`, which would call signatures checksums.
- **Who configures**: plugins and TOML schema plugins only. Confirmed by the user.
- **Scope**: signed checksum manifests, cleartext-signed manifests, GPG policy options, and md5
  and sha1 for upstream checksum files are all included. Confirmed by the user.
- **Lock digest**: the first top-level `checksum` verifier that used sha256 or sha512 decides the
  record's algorithm. With none, the record is sha256. Confirmed by the user in principle (keep
  upstream sha256 or sha512). Rejected: always sha256, which makes proto 0.65 and moon report a
  mismatch for dotnet and some Java records.
- **No signer in the record**: the record is only the digest. The verifying key's fingerprint is
  logged at `debug`. This departs from AUDIT B3 and from the 0.61 entry in `CHANGELOG.md`; a signer in the
  record would make a key rotation look like a changed download. Assumption.
- **Compatibility**: the four legacy fields stay and are mapped to verifiers by the host. They are
  deprecated in doc comments only, with no `#[deprecated]` attribute yet, since the schema plugin
  and most official plugins use them. Assumption.
- **Nesting**: only a `checksum` verifier has a nested `verify`, which verifies its own file. This
  is how aqua's registry expresses a signed manifest. A nested checksum verifier may not have a
  `verify` of its own: `checksum` then `gpg` is allowed, `checksum` then `checksum` then `gpg` is
  an error. Assumption.
- **Composition**: every verifier in a list must pass. No optional or any-of verifiers. Assumption.
- **Strict parsing**: verifier structs use `deny_unknown_fields`, and the enum has no catch-all
  variant. An older host then fails on an option or type it doesn't know, instead of dropping a
  security option such as `fingerprints`. Both reviewers confirmed this works inside a tagged enum.
  Assumption.
- **GPG defaults**: weak signature digests, non-signing keys and revoked keys are rejected, and
  expiry is ignored. Expiry can't default to a check, because both keys embedded in the Swift
  plugin have expired (2025-03-19 and 2026-09-16); this departs from AUDIT B5. Assumption.
- **Defaults apply to legacy fields too**: a plugin using `checksum_url` gets the same GPG
  defaults, the minisign `file:` check, and exact file-name matching. Assumption.
- **Legacy lock records**: `minisign:<key>` and `gpg:<key>` values are read as no checksum. With
  `--immutable-lockfile` they fail with the existing `ImmutableMissingChecksum` error until
  `proto lock` is run. Among official plugins this only affects Swift on Linux. Assumption,
  following AUDIT B3 and D5.
- **Weak lock checksums**: proto never has the file of a native install, so it can't compute a
  stronger digest. An md5 or sha1 that the plugin reports for one is recorded and compared like any
  other checksum, as it's better than none. Regular downloads never record one, as proto computes
  a sha256 of the file. Proto 0.65 can't load a lockfile with an md5 or sha1 record, but it can't
  run a plugin that reports those algorithms either. Confirmed by the user. Rejected: dropping
  them, which leaves nothing to compare and fails immutable installs.
- **Unreadable lock checksums are an error**: any other value that doesn't parse fails to load, as
  in 0.65. A typo can't be told apart from an algorithm added by a newer
  proto, and ignoring either would skip a check without anyone noticing, and drop the value the next
  time the lockfile is written. Confirmed by the user.
- **`verify_checksum` function**: only called when the legacy fields were used and `verify` is
  empty. No official plugin exports it. Assumption.

- **Chained constructor**: `ChecksumVerifier::from_url(url)` was added while building, because
  `signed_by` is on that struct and `Verifier::checksum_url` returns the enum, so the two couldn't
  be chained.
- **Labelled entries**: a checksum file entry that names an algorithm we don't support, or one that
  doesn't fit the length of its hash, is ignored. SHA3-256 would otherwise be read as sha256.
- **Extension case**: extensions of checksum files are matched in any case, such as `.SHA256`.
- **Incomplete verifiers**: `verify_subject` errors for an empty list, or when a material or nested
  verifier that was declared is missing, so that a mistake in the caller can't pass a download.
- **GPG key errors**: a keyring where every certificate is unusable is an invalid public key, not
  "no key matched". Errors for keys use a fixed message, as pgp's text can contain parts of the key.
- **Text-mode GPG signatures**: accepted, as before, though they ignore differences in line endings.
- **GPG back-signatures**: required for subkeys without key flags too, not only those with the
  signing flag. We accept them as signers, so a certificate could otherwise claim another's subkey.
- **GPG key properties**: read separately from the direct-key signature and then the primary user
  ID, as a direct-key signature may omit flags or expiry. Signatures created at the same second use
  the most restrictive value, as anyone can reorder them. A version 6 key must have a direct-key
  signature, since removing it would hide its restrictions.
- **GPG expiry boundary**: a key or signature has expired at the exact second it expires.
- **Duplicate GPG certificates**: copies aren't merged, so a revoked copy doesn't affect another.
  A plugin must replace the old copy of a key.
- **Checks before downloads**: verifiers and their URLs, nested ones included, are checked before the
  archive is downloaded, not only before the verifier files. A mistake then fails right away.
- **`ProtoInstallError::Hash` removed**: only the old `checksum` module produced it. Removing it and
  `Installer::verify_checksum` changes the public Rust API.
- **Legacy file type**: comes from the name or URL that the plugin returned, not from the URL after
  `rewrite_url`, so a mirror can't change whether it's a checksum file or a signature. Without a
  configured name, a file is still saved under the name in the rewritten URL, which is used to detect
  the algorithm of a checksum file.
- **Plugin hook for signatures**: `verify_checksum` receives a sha256 of the download for signature
  files. It used to receive the public key, which said nothing about the download.
- **Empty hashes are an error**: a checksum like `sha256:` used to parse, and two of them were equal,
  so a native install could match a lock record without either having a hash.
- **Key blocks**: the `pgp` crate silently drops packets that it can't read, so proto splits each
  armored block in `public_keys` into certificates itself, and looks at the version of each primary
  key first. A key with an unsupported version is skipped, and it's an error when no other key is
  left. Any other primary key that can't be read is an error, and so is a damaged subkey. Anything
  before the first key of a block is also an error, as it may be a revocation certificate, which has
  no effect there. After the primary key, what the crate doesn't support or is incomplete is skipped,
  so that the key stays usable: a kind of subkey, like the secp256k1 encryption subkeys that GnuPG
  creates, or a signature that someone added on a keyserver. Other packets that can't be read, like
  a malformed signature or an unknown critical packet, are errors. Marker and padding packets are
  ignored anywhere.
- **Mismatch error code**: a wrong hash is now `proto::verify::mismatched_hash`. The previous
  `proto::install::invalid_checksum` remains for a plugin's `verify_checksum` function.

## API shape

New file `crates/pdk-api/src/api/verify.rs`. Field names are snake_case and URLs and names are
plain strings, so the schema plugin can use the types as TOML and interpolate tokens.

```rust
api_enum!(
    #[serde(tag = "type", rename_all = "kebab-case")]
    pub enum Verifier {
        #[cfg_attr(feature = "schematic", schema(nested))]
        Checksum(ChecksumVerifier),
        #[cfg_attr(feature = "schematic", schema(nested))]
        Gpg(GpgVerifier),
        #[cfg_attr(feature = "schematic", schema(nested))]
        Minisign(MinisignVerifier),
    }
);

// All three: api_struct! with #[serde(default, deny_unknown_fields)], every field skipped when empty.
pub struct ChecksumVerifier {
    pub algorithm: Option<ChecksumAlgorithm>, // detected when omitted
    pub file_name: Option<String>,            // entry to look up; defaults to the subject's name
    pub hash: Option<String>,                 // inline hex digest
    pub name: Option<String>,                 // save the checksum file as; defaults to the URL's last segment
    pub url: Option<String>,                  // checksum file
    pub verify: Vec<Verifier>,                // verifiers for the checksum file itself
}

pub struct MinisignVerifier {
    pub allow_legacy: bool,        // accept non-prehashed signatures; default false
    pub file_name: Option<String>, // expected `file:` in the trusted comment; defaults to the subject's name
    pub ignore_file_name: bool,    // skip the `file:` check; default false
    pub name: Option<String>,
    pub public_keys: Vec<String>,  // base64 key, or the contents of a `.pub` file
    pub signature: Option<String>, // inline signature file contents
    pub url: Option<String>,       // signature file
}

pub struct GpgVerifier {
    pub allow_revoked: bool,         // default false
    pub allow_weak_digests: bool,    // MD5, SHA-1, RIPEMD-160; default false
    pub expiry: GpgExpiry,           // ignore (default) | when-signed | now
    pub fingerprints: Vec<String>,   // accepted signers; empty accepts any key in `public_keys`
    pub format: GpgSignatureFormat,  // detached (default) | cleartext
    pub name: Option<String>,
    pub public_keys: Vec<String>,    // armored keys, each may hold many certificates
    pub signature: Option<String>,   // inline armored signature
    pub url: Option<String>,         // signature file; must be unset for `cleartext`
}
```

`GpgExpiry` and `GpgSignatureFormat` use `api_unit_enum!` (kebab-case, with `#[default]` on the
first variant). `SourceLocation` (`crates/pdk-api/src/api/source.rs:32`) is the existing example of
a tagged enum with nested structs.

`Checksum` ends up as `{ algo: ChecksumAlgorithm, hash: String }` with algorithms `md5`, `sha1`,
`sha256`, `sha512`. Its string form is unchanged for sha256 and sha512.

"Subject" means the file a verifier checks. For a top-level verifier it is the archive, named as it
is saved: `resolve_file_name(output.download_name, download_url)`. For a nested verifier it is the
parent's checksum file, named `resolve_file_name(name, url)`.

Node, as a schema plugin would write it:

```toml
[[install.verify]]
type = "checksum"
url = "https://nodejs.org/dist/v{version}/SHASUMS256.txt"

[[install.verify.verify]]
type = "gpg"
url = "https://nodejs.org/dist/v{version}/SHASUMS256.txt.sig"
public_keys = ["-----BEGIN PGP PUBLIC KEY BLOCK-----..."]
```

### Adding an algorithm later

For a new kind of verifier, such as cosign:

1. An options struct and a `Verifier` variant in `crates/pdk-api/src/api/verify.rs`, with its arms in
   `validate` and `nested`, which the compiler asks for.
2. Its entry in `Verifier::sources()` (step 1): the files or inline values it needs, each with a
   role. A type that needs two files, such as a signature and a certificate, returns two.
3. A module in `crates/core/src/verify/` and an arm in the dispatch in `verify/mod.rs` (step 3).
4. `just gen`, and a changelog entry telling plugin authors which `minimum_proto_version` to set.

Nothing in the install flow, the lockfile, or the legacy mapping changes.

For a new hash algorithm, such as BLAKE3:

1. A `ChecksumAlgorithm` variant in `crates/pdk-api/src/api/checksum.rs`, with its name, hash length,
   and whether it's weak or used for lock records.
2. A `Hasher` arm in `verify/digest.rs`.
3. File extensions in `verify/detect.rs`. When no other algorithm has hashes of the same length, also
   add it to the list in `detect_algorithm_from_hash`, or lines with its hashes are ignored. When
   one does, leave it out, so that it's only used when a plugin, label or file name asks for it.
   The compiler asks for neither.
4. Its name in the help text of `ProtoVerifyError::UnknownAlgorithm`.
5. `just gen`, and a changelog entry.

Don't use it for lock records at first. An older proto fails to load a lockfile with an algorithm it
doesn't know, so the version that adds support must ship well before one that records it.

## Steps

### 1. Add the verifier types and the md5 and sha1 algorithms

**Files:** `crates/pdk-api/src/api/verify.rs` (new), `crates/pdk-api/src/api/mod.rs`,
`crates/pdk-api/src/api/checksum.rs`, `crates/pdk-api/tests/verify_test.rs` (new),
`crates/pdk-api/tests/checksum_test.rs`, `crates/core/src/checksum/mod.rs`

Add the types from "API shape" and export them from `api/mod.rs`. Do not add the `verify` field to
`DownloadPrebuiltOutput` yet; that happens in step 6, so that no commit has a host that accepts the
field and ignores it.

Add `Verifier::sources(&self) -> Vec<VerifierSource>`, where a source is
`{ role: &'static str, url: Option<&str>, name: Option<&str>, inline: Option<&str> }`. `checksum`
returns one source (`url`/`name`, or nothing for an inline `hash`), `minisign` and detached `gpg`
return one (`url`/`name` or `signature`), and cleartext `gpg` returns none. Step 6 downloads
whatever this returns, so the flow doesn't know about individual types.

Add `Verifier::validate(&self, nested: bool) -> Result<(), VerifierError>` with these rules, each a
distinct error that names the verifier type and field:

- `checksum`: exactly one of `hash` and `url`. `verify` must be empty when `hash` is set, and when
  `nested` is true.
- `minisign` and detached `gpg`: exactly one of `url` and `signature`, and `public_keys` not empty.
- cleartext `gpg`: `url`, `name` and `signature` all unset, `public_keys` not empty, and `nested`
  must be true, as only a checksum file can be a cleartext-signed message. At most one cleartext
  verifier per list.

Add constructors for plugin authors, such as `Verifier::checksum_url(url)`,
`Verifier::checksum(Checksum)`, `Verifier::minisign(url, key)` and `Verifier::gpg(url, key)`, plus
`ChecksumVerifier::signed_by(verifier)`.

Add `Md5` and `Sha1` to `ChecksumAlgorithm`, with `Checksum::md5` and `Checksum::sha1`, and their
`md5:`/`sha1:` string forms. Untagged strings are still only guessed for 64 and 128 characters.
Derive `schematic::Schematic` on `ChecksumAlgorithm` behind the `schematic` feature, which
`Option<ChecksumAlgorithm>` in an `api_struct!` needs. Add the two variants to the sha arm of the
`match` in `crates/core/src/checksum/mod.rs:29-68` so the workspace builds.

**Verify:** `cargo nextest run -p proto_pdk_api`. New tests, with `serde_json`: each verifier
round-trips, including a nested one; an unknown `type` and an unknown option both fail to
deserialize; defaults are omitted when serializing; each `validate` rule.

### 2. Add digest, manifest and detection helpers to core

**Files:** `crates/core/src/verify/mod.rs` (new), `crates/core/src/verify/digest.rs` (new),
`crates/core/src/verify/manifest.rs` (new), `crates/core/src/verify/detect.rs` (new),
`crates/core/src/verify/verify_error.rs` (new), `crates/core/src/lib.rs`, `crates/core/Cargo.toml`,
`Cargo.toml`

Create a `verify` module next to the existing `checksum` module, which stays in use until step 6.
Until step 7 removes them, `ChecksumAlgorithm::{Gpg, Minisign}` still exist; treat them as an
unknown-algorithm error wherever this module matches on the enum.

- `digest.rs`: `hash_reader(reader, &[ChecksumAlgorithm]) -> Result<Vec<Checksum>, _>` reads once
  in 64 KiB chunks and feeds every requested hasher. Hashes are lowercase hex. Add `sha1` 0.11 and
  `md-5` 0.11 as direct dependencies (both are in `Cargo.lock`); `sha2` is reachable as
  `starbase_utils::hash::sha256::native`.
- `manifest.rs`: one line parser, used for both detection and lookup, returning entries of
  `{ hash, name: Option, algorithm: Option }`. A hash is a hex string of 32, 40, 64 or 128
  characters; anything else is not an entry. Shapes:
  - a bare hash: no name
  - `<hash>  <name>`, `<hash> *<name>`, and a single space between them (SapMachine): the name is
    the rest of the line, so names with spaces work
  - BSD `ALG (name) = hash`: name and algorithm
  - PowerShell `Get-FileHash` output: the `Hash` line gives the hash and the `Algorithm` line the
    algorithm. The `Path` line is ignored, as today, so the entry has no name, unless the file
    lists more than one path, or has another entry with a name. Each entry is then named after its
    own path. A path that PowerShell wrapped keeps its line breaks, so when the file name itself
    was wrapped it matches nothing, and the lookup fails with no entry.
- Lookup, given the wanted file name and an optional algorithm:
  - A named entry is a candidate when its name, after removing a leading `*` and `./`, equals the
    wanted name, after removing a leading `./`, or its last path component does (split on `/` and
    `\`). An entry without a name
    is always a candidate, as today.
  - The algorithm is the configured one, else from `detect.rs` by extension or file name, else the
    strongest among the candidates (an entry's own algorithm, or its hash length), in the order
    sha512, sha256, sha1, md5. Only candidates of that algorithm are compared, so an MD5 line can't
    satisfy a file that also lists SHA-256.
  - Result: no candidates is "no entry for this file"; otherwise it passes when any candidate's
    hash equals the digest, compared case-insensitively, and is a mismatch when none does.
- `detect.rs`: the algorithm for a checksum file name: extension (`md5`, `sha1`, `sha256`,
  `sha512`, each also with a `sum` suffix), then lowercased name (`shasums256.txt`,
  `shasums512.txt`). Also a function that classifies a legacy checksum file name as GPG (`asc`,
  `sig`), minisign (`minisig`, `minisign`, `minisig2`) or checksum.
- `verify_error.rs`: `ProtoVerifyError` with `proto::verify::*` codes. Separate variants for: an
  invalid verifier (wrapping step 1's validation error), no entry for the file, hash mismatch
  (expected, actual, file), unknown algorithm, no key matched the signature, an invalid key or
  signature file, a policy rejection naming the policy and the option that relaxes it, a file-name
  mismatch in a trusted comment, and I/O. Messages must never include a public key, and control
  characters are stripped from any trusted comment or key user ID they print.

**Verify:** `cargo nextest run -p proto_core verify`. Port the nine tests from
`crates/core/src/checksum/sha.rs:86-156` to the parser, and add: a suffix-only match is rejected
(`foo-tool.tar.gz` does not match `tool.tar.gz`); a listed path matches by its last component,
with `/` and with `\`; a BSD line; a single-space line; a file listing md5 and sha256 for one name
only accepts the sha256; a `Hash: SHA256` style line is not an entry; md5 and sha1 files.

### 3. Add the checksum, minisign and GPG verifiers

**Files:** `crates/core/src/verify/checksum.rs` (new), `crates/core/src/verify/minisign.rs` (new),
`crates/core/src/verify/gpg.rs` (new), `crates/core/src/verify/mod.rs`

Verification is synchronous, owns its data and does no network I/O, so it can be unit-tested and
later moved into a blocking task. Define in `verify/mod.rs`:

```rust
pub enum SubjectData { File(PathBuf), Bytes(Vec<u8>) }

pub struct Subject {
    pub name: String,        // see "Subject" under API shape
    pub data: SubjectData,   // the archive is a file; a checksum file is bytes
    digests: Vec<Checksum>,  // cache, filled by `digest(algo)`
}

pub struct Material { pub role: &'static str, pub name: String, pub bytes: Vec<u8> }

pub struct ResolvedVerifier {
    pub verifier: Verifier,
    pub materials: Vec<Material>,       // one per `Verifier::sources()` entry, same order
    pub nested: Vec<ResolvedVerifier>,  // only for `checksum`
}

pub struct Verified {
    pub subject: Subject,                    // handed back so its digest cache can be reused
    pub lock_algorithm: ChecksumAlgorithm,   // per the "Lock digest" decision
    pub signers: Vec<String>,                // fingerprints or key IDs that verified, for logging
}

pub fn verify_subject(subject: Subject, verifiers: &[ResolvedVerifier])
    -> Result<Verified, ProtoVerifyError>;
```

Each verifier module exposes one function taking the subject, its options and its materials (and for
`checksum`, its nested verifiers), and returning
`{ trusted: Option<Vec<u8>>, signers: Vec<String>, algorithm: Option<ChecksumAlgorithm> }`. The
signers include those of nested verifiers.
`verify_subject` runs every verifier in order, fails on the first error, and sets `lock_algorithm`
from the first checksum result whose `algorithm` is sha256 or sha512, else sha256.

- **checksum.** With `hash`, compare it to the subject's digest; the algorithm is `algorithm`, or
  guessed from the hash length. With `url`, build a `Subject` from the material (its name and
  bytes) and run the nested verifiers on it with the same loop. The text to parse is the `trusted`
  bytes a nested verifier returned, or the material when none did. Then look up `file_name`, or
  the subject's name, as described in step 2.
- **minisign.** Accept each key as a bare base64 line or as `.pub` file contents (use the last
  non-empty line). Try each key, moving on for `UnexpectedKeyId` and `UnexpectedAlgorithm`, and
  failing for any other error. Use `verify_stream` with 64 KiB reads. When `allow_legacy` is set
  and the signature is a legacy one, fall back to `verify` with the whole subject in memory.
  After the signature verifies, read the trusted comment: unless `ignore_file_name`, a `file:`
  field must equal `file_name`, or the subject's name. A comment without that field passes.
- **gpg (detached).** Port key and signature parsing from
  `crates/core/src/checksum/gpg.rs:14-128`, except for how blocks are split into keys, which the
  "Key blocks" decision covers. A block that fails to parse is still an error. A
  certificate that fails `verify_bindings` is skipped with a `debug` log of the reason, instead of
  failing the keyring. For each signature, the candidates are the keys and subkeys matching its
  `issuer_fingerprint()` or `issuer_key_id()`, or every key when it has neither. Call
  `Signature::verify` with a reader over the subject. It passes when one signature verifies under
  one candidate, and `signers` is that key's fingerprint. Policy options come in step 4.

The cleartext format returns a "not supported" error until step 4.

For minisign tests, use the key and signatures in `minisign-verify`'s own tests (a key with a
legacy and a prehashed signature over `test`, with `file:test` in the trusted comment), copied in
as constants. Add a Minisign 2 pair the same way if that crate's tests have one.

**Verify:** `cargo nextest run -p proto_core verify`. Port the GPG tests from
`crates/core/src/checksum/gpg.rs:171-499`, asserting `signers` where they asserted a fingerprint.
Drop `records_signer_fingerprint_and_artifact_sha256`, which tests the removed record form. Keep
`rejects_keyring_with_a_malformed_block` as an error. Add: minisign success, tampered file, wrong
key, second of two keys, a key of the other algorithm listed first, legacy signature with and
without `allow_legacy`, `file:` mismatch with and without `ignore_file_name` and with `file_name`;
a checksum file whose nested GPG signature is valid, invalid, and absent; an inline hash; a keyring
with one certificate whose binding signature is bad still verifies with another; `lock_algorithm`
for `[sha512]`, `[sha256, sha512]`, `[gpg]` and `[md5]`.

### 4. Add GPG policy options and cleartext-signed files

**Files:** `crates/core/src/verify/gpg.rs`, `crates/core/src/verify/checksum.rs`,
`crates/core/src/verify/mod.rs`

A signature and key pair passes when the signature verifies cryptographically and every policy
below accepts it. Verification passes when any pair passes. When none does, report the policy
error of the first pair that verified cryptographically, otherwise "no key matched".

Replace step 3's use of `verify_bindings`, which treats every signature on a user ID as a
self-signature, so that one certification by somebody else, common in keys from a keyserver,
disqualifies the whole certificate. Ignore signatures that don't verify under the certificate's own
primary key. The primary key is a candidate when at least one self-signature remains, and a subkey
when a valid binding signature remains, including its back-signature (see the decision on those).

Key properties come from the key's newest valid self-signature: for a subkey, its binding
signature; for a primary key, its direct-key signature, or else the self-signature on its primary
user ID. For a subkey, the primary key's revocation and expiry apply as well.

- **Signing capability.** The key must have the signing flag. `Signature::key_flags()` returns
  empty flags when the subpacket is absent, so look for `SubpacketData::KeyFlags` among the hashed
  subpackets first: a self-signature without that subpacket accepts the key.
- **Weak digests.** Reject a signature whose `hash_alg()` is MD5, SHA-1 or RIPEMD-160 unless
  `allow_weak_digests`.
- **Fingerprints.** When `fingerprints` isn't empty, the verifying key's fingerprint, or its
  primary key's, must be listed. Compare case-insensitively and ignore spaces.
- **Revocation.** Unless `allow_revoked`, reject a key carrying a revocation signature that
  verifies under its own primary key (`details.revocation_signatures`, and revocations among a
  subkey's signatures).
- **Expiry.** `ignore` checks nothing. `when-signed` requires the signature's `created()` time to
  be before the key's expiry (key creation time plus `key_expiration_time()`). `now` also requires
  the key, and the signature through `signature_expiration_time()`, not to have expired at the
  current time.

Cleartext: with `format = "cleartext"` the subject's bytes are the signed message and there is no
material. Parse with `CleartextSignedMessage::from_string`, verify each of its signatures with the
same candidates and policy, and return `signed_text()` as `trusted`. The parser rejects text before
and after the message, but accepts unsigned text between the body and the signature, and any armor
header on the signature, so only `signed_text()` can be trusted. Step 3's checksum verifier then
parses entries from that text and never from the raw file.

pgp's key builder has no option for expiry or revocation, so the expired and revoked test keys
need their self-signature or revocation built by hand with `SignatureConfig`. If that proves
impractical, commit small armored fixtures made with `gpg` under
`crates/core/tests/__fixtures__/gpg/`, with the commands in a README beside them.

**Verify:** `cargo nextest run -p proto_core verify`. One test per policy, rejected by default and
accepted with its option: an authentication-only subkey, an RSA key signing with SHA-1, a
fingerprint not in the list, a revoked key, and an expired key under each `expiry` value. A key
with no key-flags subpacket is accepted. A certificate that is also certified by another key still
verifies, and a subkey whose only binding is by another key doesn't. A cleartext-signed manifest
verifies, and a hash placed outside the signed body is not accepted. Both Swift release keys, in
`tools/swift/src/keys` of the plugins repo, are usable under the default policy; check this by hand
if they aren't copied in.

### 5. Compare lock records by the record's algorithm

**Files:** `crates/core/src/lockfile.rs`, `crates/core/src/flow/lock.rs`,
`crates/core/src/flow/lock_error.rs`, `crates/core/src/flow/install.rs`,
`crates/core/tests/locker_test.rs`, `crates/core/tests/lockfile_test.rs`,
`crates/core/tests/tool_manifest_test.rs`, `crates/core/tests/installer_lock_test.rs`,
`crates/core/src/verify/mod.rs`, `crates/core/src/verify/verify_error.rs`,
`crates/pdk-api/src/api/checksum.rs`, `crates/pdk-api/tests/checksum_test.rs`,
`plugins/mocked-tool/src/proto.rs`

The install flow writes `gpg:<key>` and `minisign:<key>` records until step 6, so those keep
loading and comparing as they do today. Step 6 starts ignoring them in the same commit that stops
writing them. Ignoring them here would make each such record unusable by the next process, which
fails an immutable install even after `proto lock`.

- `LockRecord.checksum` needs no deserializer yet. `md5:` and `sha1:` values load since step 1, and
  values that don't parse as a `Checksum` keep failing as they do today, in both `.protolock` and
  `manifest.json`. Add tests for both.
- Add `compare_checksums(install, locked, rehash, make_error)` in `lock.rs`, returning
  `Result<Option<Checksum>, ProtoLockError>`, where `rehash` is
  `Option<&dyn Fn(ChecksumAlgorithm) -> Result<Checksum, ProtoLockError>>`. Equal checksums return
  `Ok(None)`. With different algorithms and a `rehash`, it hashes the download with the locked
  algorithm (any but the `gpg` and `minisign` keys). When that matches, it returns
  `Ok(Some(locked))` for sha256 and sha512, and `Ok(None)` for md5 and sha1, so that the install's
  stronger checksum replaces a weak one, such as from a hand edit. Until step 6 the install's can
  be a public key, which never replaces a weak hash. A plain `proto lock` skips a record that has
  any checksum, so only an install that downloads or `proto lock --force` replaces it. Everything
  else is the existing mismatch error, built by the caller's `make_error`. Add a `ProtoLockError`
  variant for a failed re-hash.
- Put checks on the algorithm in methods on `ChecksumAlgorithm`: `is_key`, `is_weak` and `Display`.
  They replace the checks in `verify/mod.rs` and the name helper in `verify_error.rs`.
- Add `Locker::verify_locked_record_with(spec, install_record, rehash)`, returning
  `Result<Option<Checksum>, ProtoLockError>` and using `compare_checksums` for the
  `(Some, Some)` arm at `lock.rs:845`. `verify_locked_record` calls it with `None` and discards the
  checksum, so its callers and tests don't change.
- In `install_from_prebuilt` (`install.rs:670`), pass a `rehash` that hashes `download_file`. When
  a checksum comes back, store it in the install record, so a matching record isn't rewritten
  with another algorithm.
- In `lock_with_temp_dir` (`install.rs:326-345`), replace the inline comparison with
  `compare_checksums` against the record from `find_platform_record`, with the same `rehash`.
  It can't use `verify_locked_record_with`, which reads the host machine's record. When a checksum
  comes back, keep it in the record, so that `--force` doesn't rewrite its algorithm either.
- Native installs (`install.rs:156`) record whatever checksum the plugin reports, including md5 and
  sha1, and compare it on later installs. With no file to hash, differing algorithms stay a
  mismatch.

The re-hash runs synchronously. It only happens when a record's algorithm differs from the
install's, which is rare.

**Verify:** `cargo nextest run -p proto_core`. New tests: a lockfile and a manifest with
an unknown prefix such as `blake3:` or a typo such as `sha25:` fail to load, and the lockfile isn't
changed; `md5:` and `sha1:` load from both; `minisign:<key>` and a multi-line `gpg:<armored key>`
still load and compare; a `sha512:` record verifies a download whose install record is sha256, and is still
`sha512:` afterwards, also with `proto lock --force`; a wrong `sha512:` record fails with the
mismatch error; an `md5:` record verifies a download and is replaced by its sha256, and a wrong one
fails; a native md5 checksum is recorded, passes when it matches, also when immutable, and fails
when it differs.

### 6. Switch the install flow to verifiers

**Files:** `crates/pdk-api/src/api/mod.rs`, `crates/core/src/verify/legacy.rs` (new),
`crates/core/src/verify/mod.rs`, `crates/core/src/flow/install.rs`,
`crates/core/src/flow/install_error.rs`, `crates/core/src/checksum/` (deleted),
`crates/core/src/lib.rs`, `crates/core/src/lockfile.rs`, `plugins/api-usage/src/lib.rs`,
`crates/core/tests/installer_lock_test.rs`, `crates/core/tests/locker_test.rs`,
`crates/core/tests/lockfile_test.rs`, `crates/core/tests/tool_manifest_test.rs`,
`crates/pdk-test-utils/src/wrapper.rs`

Add `verify: Vec<Verifier>` to `DownloadPrebuiltOutput`, skipped when empty. Mark the four legacy
fields as deprecated in their doc comments, pointing at `verify`.

`legacy.rs` maps legacy output to verifiers when `verify` is empty, keeping today's precedence:

- `checksum_url` set: classify the file name (`checksum_name`, or the URL's last segment) with the
  function from step 2. GPG and minisign become that verifier with `url`, `name`, and
  `public_keys` set from `checksum_public_key`, which is an error when missing. Anything else
  becomes a checksum verifier with `url` and `name`. An inline `checksum` is ignored, as today.
- only `checksum` set: a checksum verifier with `hash` and `algorithm`.
- neither: no verifiers.

Rewrite `prepare_prebuilt`. Step 1 runs before the archive download, and the rest after it:

1. Call `validate` on every verifier, nested ones with `nested: true`. Collect every URL from
   `sources()` across the tree, apply `config.rewrite_url`, and reject insecure URLs with the
   existing `InsecureUrl` error. All of this happens before anything is downloaded.
2. Download each source with the same downloader and `http_headers` as today, into `temp_dir`
   under `resolve_file_name(name, url)`. If that path is already taken by the archive or another
   file, save it under `temp_dir/verify-<n>/` instead. Emit `InstallPhase::Verify { url, file }`
   and record the `download_checksum` step for each. Read the file into a `Material`. Inline
   sources become one too, as `verify_subject` requires a material for every `sources()` entry,
   with the same role and in the same order. A failed download fails the install.
3. In one `tokio::task::spawn_blocking`, call `verify_subject`, then take the subject's digest in
   `lock_algorithm`, which is usually already cached. Map a join failure to `FailedJoin`. Record it
   as the `verify_checksum` step. Log `signers` at `debug`.
4. With no verifiers, don't call `verify_subject`, as an empty list is an error. Log
   at `debug` that the download is unverified, and compute the sha256 in `spawn_blocking`, recorded
   as `generate_checksum`.
5. Set `record.checksum` from that digest.

Keep the plugin function for legacy output. When `verify` was empty, a legacy verifier was mapped,
and the plugin exports `verify_checksum`, call it in place of step 3's `verify_subject`:

- For a signature file, `download_checksum` is a sha256. The plugin used to receive the public key.
- `checksum_file` is the downloaded checksum or signature file. For an inline `checksum` it is a
  file named `checksum.<algo>`, like `checksum.sha256`, containing the hash.
- `download_checksum` is the archive's digest in the algorithm that step 2's detection and lookup
  give for that file, or sha256 when they give none. Detection failing no longer stops the plugin
  from being asked.
- The lock digest uses `download_checksum`'s algorithm when it is sha256 or sha512, else sha256.
- `verified: false` is the existing `InvalidChecksum` error.

Put the choice of these three values in a function that takes no plugin, so it can be unit-tested.
No test plugin exports `verify_checksum`, and adding it to `api-usage` would route every legacy
test through it, so the WASM call itself stays untested, as it is today.

In the same commit, add a deserializer on `LockRecord.checksum` (`crates/core/src/lockfile.rs`) that
returns `None` for values starting with `gpg:` or `minisign:`, with a `debug` log that doesn't include the value.
Go by the prefix, so that step 7 can remove the algorithms. Every other value that doesn't parse stays an error. Do not put this leniency in `Checksum` itself, where a plugin's typo would
turn into an unverified install. Have native installs drop `gpg` and `minisign` checksums before
recording, but only after `verify_locked_record`, otherwise an immutable install whose record has no
checksum would pass without being verified.

Replace `ProtoInstallError::Checksum` with a variant wrapping `ProtoVerifyError`, remove
`ProtoInstallError::Hash`, which only the old module produced, remove
`Installer::verify_checksum`, and delete `crates/core/src/checksum/`.

Test support: add `prebuilt-checksum`, `prebuilt-checksum-public-key` and `prebuilt-verify` (a
`Vec<Verifier>`) settings to the `api-usage` plugin, and let `spawn_prebuilt_server` in
`installer_lock_test.rs` take a map of path to response body, so a test can serve a checksum file
or signature. Set `context` in `WasmTestWrapper::verify_checksum`
(`crates/pdk-test-utils/src/wrapper.rs:214`), which the neighbouring functions already do.

**Verify:** `just build-wasm` and `just lint-wasm`, then `cargo nextest run -p proto_core` with
`WARPGATE_PLUGINS_DIR` pointing at the directory that holds the freshly built test plugins. New
tests in `installer_lock_test.rs`: a legacy `checksum_url` install succeeds and records `sha256:`;
a `.sha512` checksum file records `sha512:`; a wrong hash fails before unpacking; an inline legacy
checksum; a `verify` list with a checksum file signed by a nested GPG verifier; a minisign verifier
records `sha256:<hex>` and not the key; a tool with an existing `minisign:<key>` record installs
and the record becomes `sha256:`; `minisign:<key>` and a multi-line `gpg:<armored key>` value now
load with no checksum from a lockfile and a manifest, fail with `ImmutableMissingChecksum` when
immutable, and are re-locked by `proto lock` without `--force`; a 404 for a signature fails the
install; two verifiers with the same file name don't overwrite each other; an insecure nested URL
is rejected before any verifier file is requested. A TOML test in `crates/core` parses `[[verify]]`
with a nested `[[verify.verify]]` through `starbase_utils::toml`. The existing test at
`installer_lock_test.rs:814` still passes.

### 7. Make `Checksum` digest-only

**Files:** `crates/pdk-api/src/api/checksum.rs`, `crates/pdk-api/src/api/verify.rs`,
`crates/pdk-api/tests/checksum_test.rs`, `crates/core/src/lockfile.rs`,
`crates/core/src/verify/digest.rs`, `crates/core/src/verify/manifest.rs`,
`crates/core/src/verify/legacy.rs`, `crates/core/src/verify/checksum.rs`,
`crates/core/src/verify/mod.rs`, `crates/core/src/flow/lock.rs`,
`crates/core/src/flow/install.rs`, `crates/core/tests/locker_test.rs`,
`crates/core/tests/installer_lock_test.rs`, `plugins/mocked-tool/src/proto.rs`,
`crates/cli/tests/install_one_lockfile_test.rs`,
`crates/cli/tests/install_all_lockfile_test.rs`

Nothing constructs a key-based checksum after step 6. Remove `Checksum.key`,
`ChecksumAlgorithm::{Gpg, Minisign}`, `ChecksumAlgorithm::is_key` and
`Checksum::{gpg, gpg_verified, minisign}`, and make `hash` a `String`. Parsing only requires a
hash that isn't empty, as tests rely on values like `sha256:invalid`.
`gpg:` and `minisign:` strings now fail with `UnsupportedAlgorithm`, and the deserializer from step
6 keeps reading them from lock records as no checksum, as it goes by the prefix. `Checksum` keeps `Eq`.
Remove the `is_key` checks in `verify/mod.rs` and for native installs in `install.rs`, along with the
`protokey` tool of `mocked-tool` and its tests. A plugin that reports a `gpg:` or `minisign:`
checksum now fails when its output is parsed.
Remove the public-key handling in `compare_checksums` and its tests in `locker_test.rs`, the
unknown-algorithm arm in `Hasher::new`, the algorithm check at the top of
`ChecksumManifest::lookup`, and their tests, all added in step 2. Update the places that read
`hash` as an `Option` (`Verifier::checksum`, `verify_digest`, `legacy.rs`, and the tests at
`install_one_lockfile_test.rs:841,851`).

**Verify:** `just test`. `crates/pdk-api/tests/checksum_test.rs` asserts that `gpg:` and
`minisign:` strings are rejected, and the step 6 tests for legacy records still pass.

### 8. Regenerate types and write the changelog

**Files:** `crates/codegen/src/main.rs`, `package/src/api-types.ts`, `registry/schema.json`,
`CHANGELOG.md`

Run `just gen` and commit the output, except for an unrelated change to a `homepageUrl` in
`registry/data/third-party.json`. Register the new types in `crates/codegen/src/main.rs`
(around `:51-55`) only if they aren't reached through `DownloadPrebuiltOutput`.

Add an unreleased section to `CHANGELOG.md` in the existing style:

- `💥 Breaking`
  - **WASM API**: removed `Checksum.key`, `Checksum::gpg`, `Checksum::gpg_verified`,
    `Checksum::minisign` and the `gpg`/`minisign` algorithms, so a plugin that returns one now
    fails; `Checksum.hash` is no longer optional, and an empty hash is an error; `verify_checksum`
    is only called for the deprecated `checksum*` fields.
  - **Checksums**: file names in a checksum file must match exactly; GPG rejects MD5, SHA-1 and
    RIPEMD-160 signatures, non-signing keys and revoked keys by default; minisign requires the
    trusted comment's `file:` to match the download.
  - **Lockfile**: a checksum with an empty hash, such as `sha256:`, no longer loads. GPG and
    minisign records now hold a digest of the download instead of the public
    key. A native install's md5 or sha1 checksum is recorded as is, which older versions can't
    read. Existing GPG and minisign records are rewritten by `proto lock`, or by the next install that downloads the
    tool, and `--immutable-lockfile` fails for them until then. proto 0.65 reports a mismatch for
    such a tool once a newer proto has re-locked it.
- `🚀 Updates`, under **Checksums**: the `verify` field and each verifier's options; signed and
  cleartext-signed checksum files; md5 and sha1 checksum files; BSD-style checksum files;
  Minisign 2 (`.minisig2`). A plugin that returns only `verify` must set `minimum_proto_version`
  to this release, because older versions ignore the field and install without verifying.
- `🐞 Fixes`: signature and checksum verification now runs on a blocking thread; one certificate
  with an invalid binding no longer rejects a keyring; a checksum file the host can't identify no
  longer fails before the plugin's `verify_checksum` is called.
- `⚙️ Internal`: removed the `proto_core::checksum` module, `Installer::verify_checksum`, and the
  `Checksum` and `Hash` install errors, in favour of `proto_core::verify`. Error codes that started
  with `proto::checksum` now start with `proto::verify`.

**Verify:** `just lint`, `just lint-wasm`, `just format-check` and `just test` pass.
`git diff package/src/api-types.ts` shows `Verifier` as a union tagged by `type`, and `Checksum`
still as a string.

## Edge cases

- **`checksum` and `checksum_url` both set (Java)**: the URL wins and the inline value is ignored,
  as today. Step 6.
- **`download_name` differs from the upstream file name**: entries are matched against the saved
  name, as today. A plugin whose checksum file lists another name sets `file_name`. Step 3.
- **Checksum file lists the name twice with different hashes**: passes when any entry with that
  name matches. Step 2.
- **Checksum file doesn't list the file**: fails with a "no entry" error, not a mismatch. Step 2.
- **`.sig` through the legacy fields**: still GPG. A minisign or cosign `.sig` needs an explicit
  `type`. Step 6.
- **Empty `public_keys`, a verifier with no source, or one with two**: a validation error before
  anything is downloaded, never a skip. Steps 1 and 6.
- **Unknown `type` or option from a newer plugin**: `download_prebuilt`'s output fails to parse,
  and the serde message names the unknown variant or field. Step 1.
- **A newer plugin on proto 0.65**: `verify` is ignored and the install is unverified. Mitigated
  only by `minimum_proto_version`, which is compiled out of debug builds
  (`crates/core/src/tool.rs:397-417`). Step 8 documents it.
- **`proto lock --platform`**: verifiers don't depend on the host platform, and path separators in
  checksum files are handled on every host. Steps 2 and 6.
- **A lockfile rewrite drops legacy values of other platforms**: any command that writes
  `.protolock` rewrites every record, so key-only values disappear for all platforms at once. They
  bound nothing, and `proto lock` fills them in. Step 6.
- **A tool already installed with a key-only record**: an install that downloads nothing leaves a
  same-version record alone (`lock.rs:264-272`), so the record stays without a checksum until
  `proto lock` runs. Step 6.
- **Minisign legacy signatures on large files**: `allow_legacy` reads the file into memory, which
  is today's behaviour for every minisign file. Step 3.

## Testing

Per-step checks cover unit and offline integration tests. Beyond those:

- `just test` after steps 5, 6 and 7. `crates/cli/tests/lock_test.rs` compares records through
  `api-usage` downloads, and the `*_lockfile_test.rs` files through `mocked-tool`'s native
  install.
- `just test` also installs Node and proto from the network with the built-in plugins, which use
  the legacy fields (`crates/cli/tests/exec_test.rs:297`, `run_test.rs:894`,
  `install_one_test.rs:189`). Go and Deno are only installed by `just test-e2e`
  (`e2e/tests/12-install-deno.sh`, `13-install-go.sh`). Run it once after step 6, as the check
  that bare-hash and `Get-FileHash` files still verify through the legacy mapping.
- After `just build-wasm`, plugin-backed tests load stale plugins unless `WARPGATE_PLUGINS_DIR`
  points at the fresh build, when a shared `CARGO_TARGET_DIR` is in use.

## Spec changes

- `docs/specs/download-verification.md` (new): the verifier model (types, options and defaults,
  nesting, all-must-pass), what a subject's name is, how legacy fields map to verifiers, when the
  plugin's `verify_checksum` function runs, which digest a lock record holds and how records with
  another algorithm or a legacy value are read and compared, and the rule that anything declared
  but unverifiable fails.

## Risks

- **GPG defaults reject a signature that verifies today.** Swift on Linux is the only official
  user, and which digest its signatures use wasn't checked. It would show as a policy error naming
  the option that relaxes it. The plugins follow-up must run the Swift tests against this build
  before the built-in plugin version is bumped. If a real Swift signature needs it, have the legacy
  mapping set `allow_weak_digests`.
- **Exact name matching breaks a third-party plugin that relied on suffix matching.** It would
  fail with "no entry for file". The plugin can set `download_name` to the listed name, or move to
  `verify` with `file_name`.
- **The minisign `file:` check fails a legacy plugin whose saved name differs from the signed
  name.** No official or community plugin uses minisign today. The plugin moves to `verify` with
  `file_name` or `ignore_file_name`.
- **Mixed proto versions on one lockfile.** Limited to GPG and minisign tools by the lock digest
  decision. Reverting step 6 brings back key-only records, and needs step 7 to be reverted too.
- **An extra pass over large downloads.** Signature-verified tools are read twice (verify, then
  sha256), as GPG tools are today. If Swift's roughly 1 GB archive becomes too slow in debug
  builds, hash through a tee reader during signature verification.
- **Request headers go to every verifier URL.** `http_headers` are sent to checksum hosts today,
  and now also to nested signature URLs, which may be another host. The plugins follow-up should
  keep verifier URLs on the download's host when headers carry credentials.
- **The progress message says "Verifying checksum against <file>" for signature files too**
  (`crates/cli/src/workflows/install_workflow.rs:339`). Left as is; reword it if it reads wrongly.

## Open questions

- Should an install with no verifier warn instead of logging at `debug`? Recommended: not in this
  plan, as npm, pnpm, yarn and Ruby publish nothing and would warn on every install.
- Should the legacy fields get `#[deprecated]`, and in which release are they removed?
  Recommended: add the attribute once the official plugins have moved to `verify`.

## Review log

### Round 1

- **Fixed**: adding a hash algorithm took more than this plan said. One with 64-character hashes, like
  BLAKE3, was read as sha256 in checksum files, and would have been written to lock records. The
  names, hash lengths, order of strength, and which algorithms downloads are locked with are now
  methods or traits of `ChecksumAlgorithm`. Tried with a temporary BLAKE3 variant.
- **Fixed**: a `Get-FileHash` file that lists several files accepted the hash of any of them. Entries
  are now named after their path when there is more than one distinct path.
- **Fixed**: a block in `public_keys` without a key, such as a separate revocation certificate, was
  silently dropped. It's now an error.
- **Fixed**: a `file_name` that starts with `./`, copied as listed, never matched.
- **Fixed**: `proto lock` printed only "Invalid verifier configuration.". The message now includes
  what is invalid.
- **Fixed**: the docs of `VerifyChecksumInput.download_checksum` and `PluginFunction::VerifyChecksum`
  didn't match when the function is called and with what.
- **Fixed**: out-of-date plan text: what reverting step 6 does, back-signatures in step 4, the name of
  an inline checksum file, what a rewritten URL still affects, and how to add an algorithm.
- **Declined**: a revocation in the same armored block as a key, but in the wrong place, such as after
  the last subkey, is ignored, as the parser attaches it to something else or skips it. The user
  accepted this as a known limit: it takes a hand-assembled block.
- **Declined**: with `expiry` set to `now` or `when-signed`, the expiration of a key's self-signature
  is ignored; only the key's own expiration counts. The user accepted this as a known limit: it's
  rare, and both settings are opt-in.

### Round 2

- **Fixed**: a checksum file with entries that have names and a single `Get-FileHash` block accepted
  the hash of that block for every file. Round 1 only covered files with multiple blocks. A block is
  now also named after its path when any other entry has a name.
- **Fixed**: the error for a block without a key, from round 1, also failed the keyring for a separate
  block with a key of an unsupported version, which was skipped before. It's skipped again, and now
  also when it's a separate entry in `public_keys`.
- **Fixed**: the steps for adding a hash algorithm left out the list that detects one by its length,
  and a help text that names each algorithm.
- **Fixed**: step 3 described a verifier's result with one signer, while it has a list.
- **Declined**: lines of an algorithm that proto doesn't support, like `SHA384 (tool.tar.gz) = <hash>`,
  don't count as entries with a name. A file with only such lines and a single `Get-FileHash` block
  still accepts the hash of that block for every file. The user accepted this as a known limit: the
  mix is unlikely, and only the file that the block lists would be accepted.

### Round 3

- **Fixed**: a key with an unsupported version still failed the keyring when its subkeys were also
  unsupported, and a damaged key next to a good one was skipped as if it were unsupported. Both came
  from guessing what the `pgp` crate had dropped. As every round found a problem here, the user
  approved reading key blocks differently, instead of another patch. See the "Key blocks" decision.
- **Fixed**: step 3 still mentioned a single `signer` in two places.
- **Fixed**: a review of that change found that a subkey that should be skipped was an error after a
  misplaced user ID, and that no test checked that the signatures of a skipped subkey are skipped too.
- **Declined**: a subkey on a curve that the `pgp` crate doesn't support can look damaged, which is an
  error, although it's intact. Seen with version 6 ECDSA subkeys, and with version 4 subkeys whose key
  isn't in the usual format. The user left it as a known limit, because such keys are very rare and the
  failure is a clear error.

The review ended here. The third code review found nothing else, and the review of the new key block
reading left nothing open.

# What to look for

Read the sections you were asked to cover: [B](#b-bugs), [S](#s-security), [P](#p-performance), [L](#l-low-level), [C](#c-compatibility), [Q](#q-quality), [T](#t-tests), [D](#d-docs), [G](#g-gaps).

These are places where problems tend to hide, not rules to enforce. Something on this list is a finding only if you can say what goes wrong or what it costs in this code. The project's own rules, specs and ADRs come before anything here.

## B. Bugs

**Panics on input.** `unwrap`, `expect`, indexing, slicing, `RefCell` borrows, and integer division or `try_into` on values that come from users, files, the network or plugins. Slicing a string at a byte offset that may not be a character boundary. An `unwrap` that can't fail is fine, and in tests it always is.

**Arithmetic.** Overflow panics in debug builds and wraps in release. Look at subtraction on unsigned values, `as` casts that truncate or lose the sign, and time differences when the clock moves back.

**Error paths.** Errors swallowed by `let _ =`, `.ok()` or `unwrap_or_default()`. An exit status that's never checked. State left half changed when `?` returns early. A retry that repeats something that already happened. Errors that reach the user without saying which file, key or command failed.

**Matches and conditions.** `_ =>` arms that will silently absorb a new variant. In ordered checks, cases that an earlier branch captures by mistake. Defaults that hide a missing value.

**Recursion and cycles.** Input that refers to itself, such as extends, aliases, dependencies and symlinks, without a visited set or depth limit. A stack overflow aborts the process and can't be caught.

**Files.** Checking that a file exists and then using it. Writes that leave a truncated file if interrupted, instead of writing a temporary file and renaming it. Renames across filesystems. Two processes writing the same file. Leftovers after a failure. Paths that aren't UTF-8.

**Threads and async.**
- blocking calls, or long computation, inside an async function
- a lock held across an `.await`, or two locks taken in different orders
- futures dropped halfway, by `select!` or a timeout, after they changed something
- tasks that are spawned and never joined, so that their panics and errors vanish
- unbounded channels or task counts
- atomics with an ordering too weak for what they guard

**Traits that must agree.** `Hash` with `Eq`, `Ord` with `PartialOrd` and `Eq`, `Borrow` with both. Serialize and deserialize as a round trip, including names, defaults and unknown fields. `FromStr` with `Display`.

**Cleanup.** `Drop` that panics, blocks, or is skipped by `process::exit`. Reference cycles through `Rc` or `Arc` that never get freed. Child processes that outlive their parent.

**Order.** Output, hashes or cache keys that depend on the iteration order of a hash map or of a directory listing.

## S. Security

- **Trust.** For each input, who controls it? Follow config files in a cloned repository, archives, downloads, plugin output and environment variables to where they do something.
- **Commands.** Arguments joined into a shell string. A program looked up through a `PATH` that a repository can change.
- **Paths.** `..`, absolute paths and symlinks in archives or config that escape the intended directory. `Path::join` with an absolute path replaces the base.
- **Verification.** A checksum or signature checked after the content was used, compared with a value from the same place, or skipped without a word when missing.
- **`unsafe`.** Every block should have a `// SAFETY:` comment that is actually true. Check aliasing, lifetimes, alignment, uninitialized memory, and that a safe function can't be called in a way that breaks it. The same goes for hand-written `Send` and `Sync`.
- **Secrets.** Credentials or tokens in the source, logs, error messages, `Debug` output, caches, or files that others can read.
- **Exhaustion.** Sizes, counts or nesting taken from input without a limit.
- **Dependencies.** Known advisories, and build scripts or macros that do more than they should.

## P. Performance

Start from what runs often or handles a lot of data. A cost on a path that runs once at startup rarely matters. Measure if the claim depends on a number.

- Quadratic or worse work: `contains` on a `Vec` inside a loop, repeated `remove(0)`, or rescanning everything for each item
- The same file read, command run, glob walked or regex compiled more than once
- Work done one at a time that could run together, or together without a limit so that it competes with itself
- Cloning in a loop, cloning to satisfy the borrow checker, or cloning a large value where `Arc`, `Cow` or a borrow would do
- `collect` into a collection that is only iterated again, or `format!` and `to_string` in hot code
- Collections grown step by step when the size is known
- Whole files or responses held in memory when they could be streamed
- Locks held longer than needed, or one lock that everything waits for
- Large enum variants or futures that get moved around a lot
- File access, processes and other system calls that could be avoided. See [L](#l-low-level).

## L. Low level

The boundary between the code and the operating system, C libraries, and WASM hosts or guests.

### System calls

**Measure first.** Count the calls in a trace, because the expensive ones are rarely where the code looks expensive.

- Trace a release build with warm caches, then again with cold ones. Debug builds can do extra work that users never see.
- Include child processes and group the counts by process. One `git` command can make more calls than the whole program.
- On Linux, use `strace -f -c` for totals, and `strace -f` to see which paths repeat. On macOS, `dtruss` needs root and is limited by system protection, so interpose the libc functions in a build of your own, or trace in a Linux container if there is one.
- Platforms differ. Loading TLS certificates, for example, can take hundreds of calls on Linux and almost none on macOS. Say which platform the counts are from.
- Report each cost as calls per item times the number of items, such as "4 `stat`s for each task and file", and what it would be after the fix. Compare elapsed and CPU time too: fewer calls with no change in either is worth little.

**Work that isn't needed**
- Clients, certificates, plugins, thread pools or caches set up by every command, though few use them
- Asking the system or network before checking the cache that could answer
- Rewriting a file with the same content, or updating a timestamp on every run
- Building an error or report only to discard it, when that queries the terminal or captures a backtrace

**Work that is repeated**
- `exists()` and then open or read. Open it once and handle "not found", which also removes a race.
- Metadata fetched again by each layer that handles the same path, or fetched for directory entries whose `file_type()` was enough
- `canonicalize`, the working directory, the terminal size, or a program's location on `PATH` looked up again for each item
- A tree walked once per pattern, or walked into ignored directories and filtered afterwards
- Several tasks starting the same work at once, before the first has filled the cache

**Processes.** Starting one is among the most expensive things a program can do.
- One command per item where a single command, or a library in the same process, could answer for all of them
- A shell started only to run one program
- A bare program name, which can cost a failed attempt for each `PATH` entry on every spawn
- `pre_exec` and other options that make the standard library fork instead of using `posix_spawn`

**Reads, writes and waiting**
- Many small or unbuffered reads and writes, or a flush after every line. Whatever gets buffered still has to be flushed on exit and before a prompt.
- `sync_all` where losing the file wouldn't matter. Where it would, the call is needed.
- `tokio::fs` for many small operations, since each one goes through the blocking thread pool
- Polling in a loop, or checking whether a child has exited after every chunk of its output, instead of waiting once

**Before removing a call,** find out why it's there. A check that looks redundant may be a security check, a lock that fixed a race, or what notices that a file changed. For every cached result, say what makes it stale and what happens then: a wrong result is worse than a slow one. Suggest a test that the output stays the same.

### ABI and FFI

**Calling C**
- Declarations that don't match the header or the platform: argument types, `c_long` and `c_char`, which differ between targets, or variadic functions declared as normal ones. Prefer `libc`, `rustix` or `windows-sys` to declarations written by hand.
- Structs, unions and enums that cross without `repr(C)`, `repr(transparent)` or a fixed integer type. A C value that isn't one of a Rust enum's variants, or a `bool` other than 0 or 1, is undefined behaviour. So take an integer and convert it.
- Memory freed by a different allocator than the one that made it, or with no clear owner. The same goes for file descriptors and handles that are closed twice or never.
- Strings without a terminating NUL, pointers from a temporary `CString`, null pointers, and lengths in the wrong unit
- Panics in a callback that C calls. In `extern "C"` they abort the process, so catch them and return an error if it should survive.
- Return values that are ignored, `errno` or `GetLastError` read after another call may have replaced it, and codes that don't mean failure, such as `EINTR`
- Code between `fork` and `exec`, as in `pre_exec`, or in a signal handler, that allocates, locks or logs. That can deadlock.

**Relying on Rust's own layout.** It can change with the compiler version, so types can't be shared through a dynamic library, a file, shared memory or a `transmute` unless their layout is fixed. For bytes that leave the process, also check padding, alignment and byte order.

**WASM hosts and guests.** The two are often built and released separately, so treat what passes between them as a public format.
- A new field without a default, or a new enum variant without a fallback, breaks whichever side is older. Check both directions: old plugin with new host, and new plugin with old host.
- A plugin that imports a function the host doesn't have usually fails to load at all, even if it never calls it.
- Every crossing copies, and usually serializes, its data. Look for host calls in a loop that could be one call with a list, and for large values sent back and forth unchanged.
- Pointers and `usize` are 32 bits in `wasm32`. Offsets and lengths from a guest are untrusted input, and a view of its memory is no longer valid once the memory grows.

**Choosing binaries for a target**
- glibc or musl, `gnueabi` or `gnueabihf`, and `msvc` or `gnu`, detected wrongly or assumed
- A binary built against a newer glibc than its users have, or with `target-cpu=native`
- An architecture taken from the running process, which may be emulated, when the machine's own is what matters

## C. Compatibility

- **Public API.** Removed or changed items, new required trait methods, new variants or fields on types that aren't `#[non_exhaustive]`, tighter bounds, and lost auto traits such as `Send`. Dependency types in public signatures, which turn their major release into yours.
- **Formats.** Config, lockfiles, caches, command line flags, JSON output and exit codes that others read. Can the new version read old files? What does an old version do with new ones?
- **Features.** Combinations that don't compile, features that aren't additive, and defaults that pull in a lot.
- **Platforms.** Path separators, drive letters, case-insensitive filesystems, line endings, `.exe`, permissions, signals, and locked files on Windows. Code behind `cfg` that this machine never compiles. WASM, where the environment and clock belong to the sandbox.
- **Outside tools and specifications.** Where the code imitates or parses something else, compare it with that thing's docs or source at the version in use, not with memory. Try the forms real users write. Tests written by the same author share the same wrong assumption.
- **MSRV.** Newer language or library features than the declared version allows.

## Q. Quality

A finding here has to name the cost: what is hard to change, what has already gone wrong, or what a reader will misunderstand. Taste isn't a cost.

- The same logic written several times and already drifting apart, or a helper written again when the project or a dependency has one
- Functions that do several unrelated things, or nest so deeply that the conditions can't be followed. Around 80 lines is a reason to look, not a finding.
- Types that allow states that can't happen: several `bool`s that depend on each other, `Option`s that are always set together, or strings that stand for a fixed set of values
- Ownership that works against the caller: `&Vec<T>` or `&String` parameters, taking ownership without needing it, or returning a clone of something that could be borrowed
- Dead code, unused features, stale `allow` attributes, and `TODO`s about things that have been done
- Names that say something other than what the code does, and unexplained numbers
- Abstractions with one user, such as a trait with one implementation or a generic with one type
- Unused, duplicated or outdated dependencies, and features enabled but not needed
- Rules of the project that the linter can't check, such as banned types or required helpers

## T. Tests

- Behaviour with no test, starting with error paths, edge cases and whatever broke before
- Tests that would still pass if the code were wrong: no assertion, an assertion on the mock, or a snapshot that recorded a bug
- Tests that depend on order, timing, the network, the user's machine or the current date
- Tests that are ignored, or behind a feature or platform that CI never runs
- Parsers and formats with only hand-picked inputs, where a round trip or property test would find more

## D. Docs

- Docs, comments, help text or examples that describe something the code no longer does
- Specs and ADRs that the code contradicts. Say which one looks wrong.
- Public items whose errors, panics or safety conditions a caller needs to know and can't see
- Changelog entries missing for changes users will notice, if the project keeps one
- Rules in `AGENTS.md`, `CLAUDE.md` or similar files that are out of date, since agents will follow them

## G. Gaps

These are suggestions, so say what each costs, and put the simplest option first. Leave out anything that no one has needed yet.

- Something users or other crates already work around. Open issues and code that depends on this are the best evidence.
- Support for a feature that is missing in one of several similar places. A table of feature against place shows this well.
- Types that don't compose: missing common traits, private types in public positions, or an API that forces a clone, a runtime or a global on its caller
- Error messages that don't say what to do next
- APIs that are easy to misuse, where a type or a better name would prevent it
- Failures that can't be diagnosed from the logs

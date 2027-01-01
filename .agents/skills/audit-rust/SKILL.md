---
name: audit-rust
description: Audit Rust code for bugs, security, performance, API and quality problems, prove what can be proven, report the findings with IDs and severities, then fix the ones the user picks. The target can be a diff, a branch, a package, or a whole system or plan. Use when the user wants Rust code audited, reviewed, cleaned up or checked for quality, robustness, performance, system calls, dependencies or tech debt, with phrasings like "audit crates/foo", "check my changes", "review this branch before I push", "find bugs in the lockfile system" or "does the code match this plan", or wants to continue an audit, such as "fix B3 from the audit". Not for GitHub pull request URLs or numbers, reviewing a draft plan's wording, or code in other languages.
---

# Audit Rust

Find what is wrong with a piece of Rust code, prove as much of it as possible, and help the user fix what they choose.

The user acts on this report, often weeks later and in a new session. So a finding has to be true, has to say what it costs to leave alone, and has to hold enough detail to fix without this conversation. Ten findings that hold up are worth more than forty that need checking again.

Nothing in the code changes until the user has seen the report and picked what to fix. Don't commit, push or open a pull request unless asked.

## Subagents

Use the column for the agent you're running in. In any other, such as OpenCode, use the strongest model it offers. If you can't choose a model or effort level, use the session's own rather than stopping. If there are no subagents at all, do the roles yourself, and tell the user that nothing was checked independently.

| Role | Claude Code | Codex |
|---|---|---|
| Explorer (section 1, systems only) | `opus`, `high` | latest Sol, `high` |
| Auditor (section 3) | `opus`, `xhigh` | latest Sol, `xhigh` |
| Verifier (section 4) | `opus`, `xhigh` | latest Sol, `xhigh` |
| Fixer (section 6) | `opus`, `high` | latest Sol, `high` |

Put the project rules that apply in every brief, along with the paths of the files in `docs` that do, because some subagents start without the project's `AGENTS.md` or `CLAUDE.md`. All but the fixer are read-only: they may run code in a temporary directory, but they change nothing in the repository. Fixers edit files, but never commit.

Match the effort to the target. For a diff of a few files, do the audit yourself and skip the auditors.

## 1. Settle the target

| Target | What to audit | What counts |
|---|---|---|
| **Diff** | Uncommitted changes, including untracked files, or the commits given | Problems the change adds, exposes or makes worse |
| **Branch** | Every commit since it left its base | The same |
| **Package** | A crate by name or path, or a directory or file inside one | Everything, however old |
| **System or plan** | The code behind a spec, a plan, or a named flow such as "installs", across crates | Everything, however old, plus whether it does what the spec or plan says |

With no argument, use the uncommitted changes if there are any, otherwise the current branch if it isn't the default one, otherwise ask. If a name could be two things, such as a crate and a branch, ask which.

If the argument is an existing audit report, or a finding's ID, read the report and go to section 6. If a report already covers this target, update it instead of starting another: keep its IDs, check whether its open findings still hold, and don't raise what the user declined again without new evidence.

- **Diff**: `git diff HEAD`, plus `git ls-files --others --exclude-standard`.
- **Branch**: the base is the pull request's, if there is one (`gh pr view <branch> --json baseRefName`). Otherwise compare the default branch and any release branches, such as `develop-3.x`, and take the one with the fewest commits in `git rev-list --count <base>..<branch>`. Then use `git diff <base>...<branch>`. For a branch that isn't checked out, add a worktree in a temporary directory (`git worktree add --detach <dir> <branch>`) and remove it when done, so the user's checkout stays as it is. Mention uncommitted changes that this leaves out.
- **Package**: find it with `cargo metadata --no-deps --format-version 1`. Some repositories hold several workspaces, so look for other root `Cargo.toml` files if it isn't listed.
- **Spec**: its `applies-to` paths and "Code" section say where the code is.
- **Plan**: its status line and `git log` say how much is built. For the built part, audit the code and check it against the plan. For the rest, audit the code it's about to change, and look for problems that would break its steps or that it should fix along the way.
- **System without a spec**: send an explorer to find its entry points, the crates it crosses, what it stores, and where it hands over to something else. Show the user those boundaries before going on, since a wrong one wastes the whole audit.

A whole workspace is too much for one audit to cover well. Suggest splitting it into systems, recommend an order based on what would hurt most if it broke, and start with the one the user picks.

Tell the user the target in a line or two: what's in, what's out, and how much code it is. Mention any code in it that isn't Rust and won't be covered.

## 2. Learn the rules and run the tools

**Read the project's own rules** before judging anything, because a deliberate choice isn't a finding:

- `AGENTS.md`, `CLAUDE.md` or whatever else the project uses to instruct agents, and `CONTRIBUTING.md`, at the root and next to the code
- `clippy.toml`, `[workspace.lints]`, `rust-toolchain.toml`, and the crate's features and MSRV
- everything in `docs` that covers the code: list the folder and read what applies. Accepted ADRs are binding, specs say what's intended, and plans say what is about to change.

**Run the tools** with the project's own commands (`justfile`, `Makefile`, `.moon/`, CI), limited to the affected crates, and with any environment variables its rules ask for. Without such commands, use:

```bash
cargo check -p <crate> --all-targets
cargo clippy -p <crate> --all-targets -- -D warnings
cargo fmt -p <crate> --check
cargo nextest run -p <crate> --no-fail-fast
```

Use `cargo test` if nextest isn't installed. Doc tests always need `cargo test --doc`. If the crate has features, also check it without the default ones and with each one that the target uses, since code behind a feature often stops compiling unnoticed.

**Read [references/rust-builds.md](references/rust-builds.md) before the first build.** It says to respect `$CARGO_TARGET_DIR`, and to run `cargo clean --workspace` when switching between checkouts, because Cargo can otherwise silently run the wrong code. Give its full path to every subagent that builds.

Where they're installed and fit the target, also use `cargo shear` for unused dependencies, `cargo deny` or `cargo audit` for advisories, `cargo semver-checks` for a published library's API, `cargo llvm-cov` to see what tests never reach, and `cargo miri` for `unsafe`. Don't install tools or toolchains. If one would have helped, say so in the report.

A failing build or test is the first finding, not a reason to stop. For a diff or branch, check whether it also fails on the base before blaming the change.

## 3. Look for problems

[references/checklist.md](references/checklist.md) says what to look for, one section for each category. The letters give findings their IDs:

| Letter | Category | Look for it in |
|---|---|---|
| B | Bugs: wrong results, panics, races, broken error paths | every target |
| S | Security | every target |
| P | Performance | every target |
| L | Low level: system calls, ABI, FFI and WASM boundaries | code that does a lot of file, process or network work, or that crosses one of those boundaries |
| C | Compatibility: public API, config, formats, other platforms, outside tools | every target |
| Q | Quality: structure, readability, idioms, dependencies | every target |
| T | Tests that are missing or prove nothing | every target |
| D | Docs, specs and comments that disagree with the code | every target |
| G | Gaps: missing capabilities, awkward APIs, poor errors | packages and systems |

If the user asked about one thing, such as performance, look only for that, but mention anything serious you come across.

Send auditors in parallel. Split a branch or package by category, for example B + S, P + L, and Q + C + T + D + G, leaving out L and G where they don't apply. Split a system by flow or by area instead, because its worst bugs are where the parts meet, and have each auditor cover all categories for its area. Two to four is usually right, and a large system may need more.

Give each auditor its scope, the checklist's path and which sections to use, the full path of [references/review-findings.md](references/review-findings.md), the project rules, and the tool results. If the `rust-skills` skill is installed, also give it the paths of the rule files that fit its sections. Ask for:

- the problem, with `path:line`, and the input or state that triggers it
- what goes wrong as a result, or what the code costs as it is
- how it knows: reproduced or read
- what it checked and found to be fine, so that the report can say what was covered

Tell them to follow the code out of the target, to its callers, to what it stores, and to the source of the dependencies it relies on, at the version in `Cargo.lock`. Advice from the checklist or `rust-skills` that wasn't followed isn't a finding by itself: a `.clone()` in a cold path or an `.unwrap()` that can't fail costs nothing.

While they work, read the most important files yourself. You'll be judging what comes back.

## 4. Prove or drop

Merge duplicates, and combine findings that share a root cause. Then try to prove each one wrong, as [references/review-findings.md](references/review-findings.md) describes. That file also defines the evidence and severity labels used below.

Reproduce every bug and security problem you can, as well as any performance claim that depends on a number. Write a throwaway test or program, and keep it outside the repository:

- Make a small crate in a temporary directory with a `path` dependency on the crate, and copy the workspace's `Cargo.lock` next to it so that versions match.
- `rust-toolchain.toml` doesn't apply there, so name the version yourself: `cargo +<version> run`.
- Build in the usual target folder, as `rust-builds.md` explains.
- For a command line tool, point `HOME` and its own data directories at the temporary directory. It could otherwise change the user's real files.
- For private code, make a copy of the workspace there and add the test to the copy.

Label each finding with the evidence it has: Reproduced, Read or Untested.

For anything Critical or High that isn't reproduced, send a verifier that sees only the claim and the code, and ask it to refute the claim, with the full path of `review-findings.md`. For a large report, have verifiers do the same for the Medium findings.

Then set the severities. A structure that is already causing mistakes counts as Medium. Formatting and anything `clippy --fix` can handle go in one line, not in a finding each.

## 5. Report

For a diff or branch, put the report in the chat. For a package, system or plan, save it to `docs/audits/<name>.md`, and show the user a summary with a link. Follow the project's style for file names, and use another folder only if its rules name one. Older audits may still be in `docs/todo`: if you update one of those, move it to `docs/audits` and fix the links to it. If the user asks for it in the chat or in a file, do that instead.

```markdown
# <Target> audit

**Status:** Audited `<commit>` on <date> · <n> open, <n> fixed, <n> declined

<What was covered, and the overall verdict, in two or three sentences.>

## Decisions needed

| Decision | Recommendation |
|---|---|
| <question> (B2) | <answer, and why> |

## Order of work

1. **<Theme>**: B1, B4, S1. <Why first, and what is best fixed together.>

## Findings

| ID | Severity | Evidence | Finding |
|---|---|---|---|
| B1 | High | Reproduced | <what goes wrong, as a plain statement> |

### B1. <What goes wrong>

High. Reproduced: <the input or steps, and the result>.

**Problem.** <The cause, with `path:line` references.>

**Fix.** <The simplest one that works, what it touches, and what else it would change. For a larger alternative, say what it buys.>

**Test.** <What would have caught it.>

## Tools

<What was run and the result.>

## Checked and fine

- <What was looked at closely and holds up>

## Not covered

- <What wasn't checked, and why, such as platforms it couldn't run on>
```

Leave out sections with nothing to say, except "Not covered". Put the most severe first in the table. An ID never changes or gets reused, because commits and plans will refer to it. If the fix belongs in another repository, such as a dependency the user also maintains, name the repository in the finding.

A short report doesn't need all of this. If a diff has two findings, give the verdict, the two findings, what was run, and what wasn't covered. If it has none, say so and stop there.

If the code and a spec disagree, say which one looks wrong instead of assuming it's the code. If the same problem shows up in many places, report it once, list the places, and suggest `create-adr` if a rule would stop it from coming back.

Don't commit the report unless asked. If it describes a security problem that hasn't been fixed in a release, point out that committing it to a public repository would disclose the problem.

End by asking which findings to fix: all, High and above, certain IDs, or none. If any depend on a decision, ask about those at the same time.

## 6. Fix what the user picked

If the audit isn't from this session, first check that each finding still holds, since the code may have changed. If you audited a branch that isn't checked out, ask where to make the fixes, because the temporary worktree gets removed.

**Large fixes need a plan.** If one changes a public API, crosses several systems or needs a design, suggest `create-plan` and give it the report's path and the IDs.

For the rest, work through them one at a time, or as a group where they share a cause, in the report's order. Use a new fixer for each if there are more than a few:

1. **Write the test first** where the finding is about behaviour, and see it fail for the reason the report gives. If it passes, the finding is wrong: tell the user, and don't fix it.
2. **Make the smallest change that fixes the cause**, following [references/less-code.md](references/less-code.md), and give fixers its full path. Check every caller of the code involved, and fix a shared cause once. Follow the project's rules and nearby code, and the `rust-skills` guidelines where they don't conflict. If you notice something else, add it to the report instead of fixing it too.
3. **Run the same tools as in section 2** on everything the change affects, including crates that depend on it. Don't weaken a test or add an `allow` to make them pass.
4. **Read the diff yourself**, not just the fixer's report.
5. **Update the report**, if it's a file: mark the finding **Fixed** or **Declined** in the table, with the reason if declined, and update the counts.

Leave formatting and `cargo clippy -p <crate> --all-targets --fix --allow-dirty --allow-staged` until last. Those two flags turn off cargo's protection of uncommitted work, so if the crate has any that isn't part of the audit, ask first.

If a fix turns out to need a different approach from the one in the report, or changes behaviour that users rely on, stop and ask.

When they're done, review the combined diff once more as in section 3, since fixes are a common source of new bugs. Then tell the user what was fixed, what was tested, and what is still open, and leave the changes for them to review. If they want commits, make one for each finding or group and put the IDs in the message. If a fix changed what a spec describes, suggest `create-or-update-spec`.

Once nothing in a report is open, offer to delete it. Declined findings go with it, so ask whether any of their reasons should move to a spec first.

## 7. Finish

If you built from a temporary crate, copy or worktree, clean the shared target folder as `rust-builds.md` explains. Then remove them.

If the `usage-report` skill is available, run it for `audit-rust` and show its table in the chat, not in the report.

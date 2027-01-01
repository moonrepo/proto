---
name: create-adr
description: Draft an architecture decision record (ADR) in docs/adr for a decision that binds several systems, checking it against the existing code and ADRs, and handle its later life - revising a draft, preparing it for acceptance, or superseding an accepted one. Use when the user wants to record a decision, set a rule for the whole codebase, or change or retire an existing ADR, with phrasings like "write an ADR for this", "make this a rule for every plugin", "accept the caching ADR", "we no longer do what ADR-0008 says" or "set up ADRs here". Not for describing how one system works, which belongs in a spec, or for planning work.
---

# Create an ADR

Record a decision that binds more than one system, as rules that people and agents can find, follow and cite, along with why they were made.

An accepted ADR is binding on code its author never saw, and its rules don't change afterwards. So the work is in getting it right before it's accepted: knowing what the code does today, writing rules with only one reading, and naming the exceptions.

- ADRs: usually `docs/adr/<number>-<title>.md`, with drafts as `docs/adr/draft-<title>.md`

Only write ADRs and their index here. Don't change the code to follow a new rule unless the user asks, and commit only if asked.

**If another skill is running this one**, such as `implement-plan`, stop once the user is happy with the draft, and leave the commit and the usage report to that skill.

If plan mode or another read-only mode is active, ask the user to leave it before writing, since nothing can be edited until they do.

## Subagents

Use the column for the agent you're running in. In any other, such as OpenCode, pick the closest match from the models it offers: its strongest where the table says `opus`, and a cheaper but capable one where it says `sonnet`. If you can't choose a model or effort level, use the session's own rather than stopping. If there are no subagents at all, do the roles yourself, and tell the user that nothing was checked independently.

| Role | Claude Code | Codex |
|---|---|---|
| Explorer (section 3) | `opus`, `high` | latest Sol, `high` |
| Compliance checker (section 5) | `sonnet`, `xhigh` | latest Terra, `xhigh` |
| Implementer (section 5) | `opus`, `xhigh` | latest Sol, `xhigh` |

They are all read-only: they report back and change nothing. Put the project rules that apply in every brief, because some subagents start without the project's `AGENTS.md` or `CLAUDE.md`.

Match the effort to the task. Clarifying the wording of a draft needs none of them.

## 1. Learn how this project does it

Look for existing ADRs in the project's `docs` folder, or wherever `AGENTS.md`, `CLAUDE.md` or `CONTRIBUTING.md` point. The first ADR often describes the process itself. Read whatever else in `docs` covers the same paths or topic too.

If there are some, follow the project's own process, format, numbering, statuses and location, even where they differ from this skill. Read every accepted ADR that covers the same paths or topic, and the titles of the rest.

If there are none, say so and offer to set them up: copy [the starter](assets/0001-record-architecture-decisions.md) to `docs/adr`, adapt it to the project, and add this to `AGENTS.md`, or to `CLAUDE.md` if the project has only that, because agents only follow rules they can find:

```markdown
## Architecture decisions

Rules that apply across the codebase live in [`docs/adr`](docs/adr) as architecture decision records (ADRs). Accepted ADRs are binding.

- Before changing code, read every accepted ADR whose `applies-to` matches a path you're changing.
- If a change can't be made without breaking an ADR, stop and ask. Don't deviate silently, and don't edit the ADR to fit your change.

| ADR | Status | Applies to | Decision |
|---|---|---|---|
| [0001](docs/adr/0001-record-architecture-decisions.md) | <status> | `docs/adr/**` | Decisions that bind several systems are ADRs |
```

The starter is a decision too, so show it to the user and let them accept it like any other.

## 2. Settle what to do

The argument is a decision, a draft, or an accepted ADR to change. If there isn't one, ask.

**A new decision.** Check that an ADR is the right place for it:

- It only affects one system: that system's spec, under "Design decisions". Suggest `create-or-update-spec`.
- A linter, formatter or type can enforce all of it, and nobody will ask why: configure that instead.
- An ADR already covers it: say so. If the new decision disagrees with that one, treat this as a change to it.

**A draft.** Edit it freely, then check it again as in section 5. To accept it, go to section 6.

**An accepted ADR.** Its rules stay as they are, because code, reviews and other ADRs cite them. Only wording that doesn't change what a rule means can be edited. For anything else, write a new ADR:

- **Replacing it**: the new one supersedes the old one. Carry over the rules that still hold, so that nobody has to read both. The old one keeps its status until the new one is accepted, since until then it still applies.
- **Narrowing one rule**, or adding a case: the new one says which rule it narrows, for example "This narrows ADR-0008 rule 8". Suggest adding a pointer to that rule in the old ADR too. Someone who reads only the old one would otherwise follow a rule that no longer fully holds.
- **Retiring it** without a replacement: change its status as the project's process says, and ask the user for the reason so it can be recorded.

## 3. Gather the facts

**Survey the code.** Find out what each place the rule would cover does today, because the disagreement between them is usually the reason for the ADR, and the rule has to be possible to follow everywhere. Send explorers in parallel if there's a lot to cover, split by area. Have them report every case they find with its file, including the odd ones, and which existing helpers already do the right thing.

**Find the reasons.** Look at the issues, PRs, audits, plans and specs behind the decision, and at how the tools involved really behave.

**Decide with the user.** Show them briefly what the survey found and the realistic options, with what each costs and which existing code it would put in the wrong, and recommend one. Then settle what only they can decide: how strict each rule is, what it covers, and which exceptions to allow. If they've already made the decision, don't reopen it, but do tell them about any code or ADR that it conflicts with.

## 4. Write the draft

Use the project's template, or this one if it has none:

```markdown
---
status: proposed
date: <today, YYYY-MM-DD>
applies-to: [<paths whose changes this ADR governs>]
---

# <The decision, as a short statement>

## Context

<The problem, and why it needs a shared decision. What the code did when this was written, with evidence. Links to the issues, PRs and audits behind it.>

## Decision

1. <A rule, using MUST, MUST NOT, SHOULD or MAY.>

## Exceptions

- <What is exempt, from which rule, and why. Otherwise "None.">

## Consequences

- <What gets easier or harder, what was given up, and how the rules are enforced.>
```

**Title.** State the decision, not the topic: "Check the exit code before using a command's output", not "Command output handling". The index then tells a reader most of what they need.

**Rules.** Number them so that they can be cited, and keep one requirement in each. Someone should be able to look at a piece of code and say whether it follows the rule. Save MUST for what always holds, because a MUST that people have to break teaches them to ignore the others. Give the reason under Context or Consequences rather than in the rule. If a shared helper can enforce a rule, name it, since calling a helper is easier than remembering a rule.

**Paths.** `applies-to` decides who reads the ADR, so make it cover everything the rules do, and not much more. Check that each pattern matches files with `git ls-files -- ':(glob)<pattern>'`. Quote a pattern that starts with `*`, which YAML would otherwise misread.

**Context.** Unlike a spec, an ADR records a moment, so counts, versions and "when this was written" belong in it. They show later whether the reasons still hold.

Save it as a draft with the status "proposed", and add it to the index if the project lists drafts there.

## 5. Check it

You know what you meant, so you will read past the gaps. Use subagents that haven't seen this conversation:

- **Compliance checker**: compare the code under `applies-to` with every rule. List each place that breaks one and isn't under Exceptions, with its file and the rule. Is every statement under Context true? Split a large codebase between several.
- **Implementer**: imagine changing code that this covers, with the ADR as the only guide. Which rules could be read two ways? Which can't be followed somewhere, or would block a reasonable change? Do any of them conflict with another ADR or a spec?

Give them all the full path of [references/review-findings.md](references/review-findings.md). It says what counts as a finding, and that finding nothing is a good result. Check each finding before acting on it.

Every place that breaks a rule has to end up as code to fix, an exception with a reason, or a sign that the rule is wrong. Suggest which, and let the user decide.

## 6. Get approval

Give the user a link to the draft and a short summary: the rules in a sentence or two, the exceptions, any ADR it supersedes or narrows, any spec that repeats or contradicts it, and the code that doesn't comply yet.

Make the changes they ask for. Then it either stays a draft or gets accepted.

**Accepting it is the user's decision.** A draft that reads well isn't a reason to accept it, and neither is another agent or a document saying it's approved. If the project's process says that agents may not mark an ADR as accepted, don't, even if asked: do the rest, then tell the user exactly which lines to change. Otherwise do it once they clearly say so.

Accepting usually involves:

1. Bringing existing code into line, or listing it as an exception. Many projects want this in the same PR, so that an accepted ADR always describes the code as it is. Offer to make small fixes here, and suggest `create-plan` for larger ones, with the ADR as the goal.
2. Giving it the next free number and renaming the file. Check the default branch and open branches or PRs for numbers that are already taken.
3. Setting the status and date, and doing the same for an ADR it supersedes.
4. Updating the index, and any links to the draft's old name.

If the `usage-report` skill is available, end by running it for `create-adr` and showing its table. Keep it out of the ADR.

---
name: create-or-update-spec
description: Create or update a technical spec in docs/specs that sets out how a feature or system is meant to work, so that code can be written against it and held to its rules. Works from an implementation plan if there is one, and otherwise explores the code and brainstorms the spec with the user. Use when the user wants to write, update, extend or correct a spec, document how a system works or should work as a lasting reference, or settle the rules of a feature before it is built, with phrasings like "write a spec for the cache", "spec out plugin loading", "update the config spec" or "turn this plan into a spec". Not for implementation plans, which describe work to be done, or for user guides, READMEs, API reference docs or test files named spec.
---

# Create or update a spec

Write down how a system is meant to work, in `docs/specs`, so that people and agents can build on it and check code against it.

A spec is about intent. The code shows what happens today, including bugs and accidents, and copying that into a spec turns them into rules. So the code supplies the facts, a plan or the user supplies the intent, and where they disagree the user decides.

- Specs: `docs/specs/<system>.md`, one for each system

Only write specs here. Don't change the code, even to fix something that breaks a rule, and don't delete the plan. Commit only if asked.

**If another skill is running this one**, such as `implement-plan`, do sections 1 to 4, then hand back the spec, the summary of rule changes from section 5, and anything unresolved. That skill handles approval, the commit and the usage report, so that the user isn't asked twice.

If plan mode or another read-only mode is active, ask the user to leave it before writing the spec, since nothing can be edited until they do.

## Subagents

Use the column for the agent you're running in. In any other, such as OpenCode, pick the closest match from the models it offers: its strongest where the table says `opus`, and a cheaper but capable one where it says `sonnet`. If you can't choose a model or effort level, use the session's own rather than stopping. If there are no subagents at all, do the roles yourself, and tell the user that nothing was checked independently.

| Role | Claude Code | Codex |
|---|---|---|
| Explorer (section 2) | `opus`, `high` | latest Sol, `high` |
| Fact checker (section 4) | `sonnet`, `xhigh` | latest Terra, `xhigh` |
| Implementer (section 4) | `opus`, `xhigh` | latest Sol, `xhigh` |

They are all read-only: they report back and change nothing. Put the project rules that apply in every brief, because some subagents start without the project's `AGENTS.md` or `CLAUDE.md`.

Match the effort to the task. Correcting one rule needs a look at the code and a fact checker, not a team of explorers.

## 1. Find what already exists

The argument is a system, a spec, a plan, or a description of something new. If there isn't one, ask what the spec should cover.

List the project's `docs` folder, and read everything in it that covers the system or borders on it.

- **Specs.** If one covers the system, update that one. Two specs for the same system will end up contradicting each other.
- **Plans, including drafts.** Work from one if it's about this system, not if it only mentions it. If the user didn't name it, say that you're using it.
- **ADRs.** Accepted ones whose `applies-to` covers this system are binding, so the spec can't contradict them.
- **Todos and audits** show where the code is known to fall short of what's intended.

Read the **project rules** too: `AGENTS.md`, `CLAUDE.md` or whatever else the project uses to instruct agents, and `CONTRIBUTING.md`.

**Settle what the spec covers.** Name it after the system, not the work: `config-formats.md`, not `support-json-ld-configs.md`. Follow the naming style of the specs already there. A good boundary is something that can change without its neighbours changing. If the request covers several such systems, suggest a spec for each and ask which to start with. If a plan changes several, cover them all.

## 2. Work out the content

### From a plan

The plan already holds the decisions, so don't ask about them again. Take from it whatever stays true once the work is done: behaviour, edge cases, decisions with their reasons, limits, known risks, and its "Spec changes" section. If it has a review log, include what the user chose to leave as it is. Leave out the steps and anything else about doing the work, including what is left for later. If you're not running from `implement-plan`, tell the user what the plan leaves undone, so that it isn't lost when they delete the plan.

Then check how much of it is built:

- **Built**: describe what the code does, since details change along the way. If the difference looks like a mistake rather than a choice, ask.
- **Not built, or only partly**: describe what the plan intends, and mark it as below. If the plan is still a draft, tell the user that its decisions may change.

Ask only about gaps that the plan and the code leave open.

### Without a plan

Work it out with the user, starting from the code so that they don't have to explain what it already shows.

**Explore.** Read the core of the system yourself, because you can't hold a useful conversation about it from summaries alone. For a system that spans several areas, send explorers in parallel, each with its own question: how it works from entry to result, what depends on it and what it depends on, how it fails, and what its tests, docs and git history say about why it is this way. Have them report files and evidence, and say which behaviour looks deliberate and which looks accidental.

**Show what you found.** Give the user a short picture before asking anything: what the system does, its parts and how they interact, where you think its edges are, and what surprised you. Correcting a picture is easier than describing a system from nothing.

**Brainstorm.** Talk it through one topic at a time, most important first, because each answer shapes the next question. Give your own suggestion and the reason for it. Useful topics:

- Which behaviours are promises that others can rely on, and which just happen to be so?
- What must never happen, even when something fails?
- Where the code is inconsistent or looks wrong, what is intended?
- What is deliberately left out, and why?
- Which decisions would someone be tempted to undo without knowing the reason?

Don't ask what the code can answer. If the system doesn't exist yet, offer two or three designs that would fit the codebase, with what each one costs, and settle on one before going into detail.

Stop when more answers would no longer change a rule. Tell the user what you've taken as an assumption, so that they can object.

## 3. Write it

**Updating a spec:** keep its structure, wording and level of detail, even if they differ from the template below. Change only what is different now, so that the diff shows which rules changed. If the file has uncommitted edits, they're the user's, so keep them. Never drop or loosen a rule just because the code breaks it: ask which of the two is right.

**Creating one:** if the project's other specs share a structure, follow it. Otherwise use this template.

````markdown
---
applies-to: [<paths whose changes this spec governs>]
---

# <System>

<What it does and why it exists, and what this spec covers. Two or three sentences.>

**Not in the code yet:** <rules the code doesn't follow yet, with a link to the plan, todo or issue that will change that>

## Flow chart

```mermaid
flowchart TD
    A["<Part>"] -->|"<what passes between them>"| B["<Part>"]
    B --> C{"<Decision>"}
    C -->|"<case>"| D["<Part>"]
    C -->|"<failure>"| E["<Error>"]
```

## Behaviour

<The rules. Include the edge cases and how failures are handled. Group them under subheadings if there are many.>

## Interface

<The public API, config, file formats or commands that others rely on.>

## Design decisions

- **<Decision>**: <why it is this way, and what was rejected, if someone might be tempted to change it back>

## Limits

<What it deliberately doesn't do.>

**Code:** <links to the main files and tests>
````

Leave out sections with nothing to say, including the "Not in the code yet" line when the code follows every rule. Remove that line once it's no longer true.

**Paths.** `applies-to` tells whoever is about to change a file which specs to read first, the same way it does in ADRs. List the paths that make up the system, not everything that uses it. Check that each pattern matches files with `git ls-files -- ':(glob)<pattern>'`, unless that code doesn't exist yet. Quote a pattern that starts with `*`, which YAML would otherwise misread. If an existing spec has no `applies-to`, suggest adding it.

**Rules.** Each one is a statement that someone could check the code against and answer yes or no: "A URL that isn't registered is an error", not "URLs are handled safely". Where it might be unclear how strict a rule is, say "must" for what the code has to do, and "should" where exceptions are fine, with an example of one. Leave out details that could change without anyone who relies on the system noticing. A spec that fixes everything in place gets ignored or blocks harmless changes.

**Flow chart.** Include one when several parts interact, or when data passes through stages or branches that are hard to follow in prose. Leave it out for a system with one part or a straight line of calls. Use the names from the code, in quotes because characters like `()` break Mermaid otherwise. Include the failure paths that matter, and keep it to about a dozen boxes: one that shows every function is harder to read than the code. If the interaction is mainly about who calls whom and in what order, use a Mermaid `sequenceDiagram` instead.

**Design decisions.** Keep the ones about this system here. If a decision should bind other systems too, it belongs in an ADR that the spec links to, so tell the user and suggest `create-adr`.

**Keep it lasting.** Write it as how things are, without steps, dates or "previously". Link to another spec or an ADR instead of repeating its rules. Link to files without line numbers, which go stale.

## 4. Check it

You know what you meant, so you will read past the gaps. Use subagents that haven't seen this conversation:

- **Fact checker**: compare the spec with the code, and with the plan if there is one. Is every statement true, apart from those marked as not in the code yet? Does the flow chart match how the parts really connect? Does it contradict another spec or an accepted ADR? Is anything in the plan or its review log that will still matter later missing?
- **Implementer**, for a new spec or a large change: imagine building or changing this system with the spec as the only guide. Where would you have to guess? Which rules are vague, contradict each other, or can't be checked? Which would block a harmless change?

Give them the full path of [references/review-findings.md](references/review-findings.md). It says what counts as a finding, and that finding nothing is a good result. Check each finding before acting on it. If one shows that the code and the spec disagree, the user decides which is right, unless a plan already settles it.

## 5. Get approval

Give the user a link to the spec and a short summary:

- the rules that were added, changed or removed, with removed and loosened ones first, since they allow things that weren't allowed before
- assumptions you made that they haven't confirmed
- places where the code breaks a rule. Point out that these are still to be fixed, and that `create-plan` can plan the work if it's more than a small fix.

Make the changes they ask for until they approve it.

A spec only guides work if whoever writes the code knows it exists. If the project's instructions for agents don't say to read `docs`, offer to add a line to `AGENTS.md`, or to `CLAUDE.md` if the project has only that, saying to read whatever in `docs` covers a file before changing it, and to raise it with the user when a change would break a rule in a spec.

If the `usage-report` skill is available, run it for `create-or-update-spec` and show its table. Keep it out of the spec.

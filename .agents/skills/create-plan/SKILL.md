---
name: create-plan
description: Research a codebase and write an implementation plan to docs/plans, asking the user about decisions only they can make and having the draft independently reviewed before it is finalized. Use when the user wants a written, saved or reviewable plan for a feature, refactor, migration or large fix, with phrasings like "plan out X before we build it", "write up an implementation plan for X" or "turn this idea into a plan", or wants an existing draft in docs/plans/draft reviewed and finalized. Not for quick questions about approach, carrying out an existing plan, or plans that aren't about code.
---

# Create plan

Turn a request into an implementation plan that someone else could carry out without asking what you meant.

The reader is an agent in a new session, or a developer, who has the repository but none of this conversation. Anything you learned or agreed that isn't in the file is lost to them. The user also has to read it and judge whether it's right, so it should be complete without being long.

- Drafts: `docs/plans/draft/<name>.md`
- Final plans: `docs/plans/<name>.md`

Read the rest of `docs` too, but don't edit it here. Both paths are relative to the repository root. `<name>` is a short kebab-case description of the work, such as `add-lockfile-parser`.

This skill produces a plan and nothing else. Don't implement it, and don't commit it unless asked.

## Match the effort to the task

The steps below suit work that crosses several parts of a codebase. For a small change, do the research and review yourself and skip the subagents, because briefing them costs more than it saves. If the change is so small that a plan would be longer than the diff, say so and offer to just make the change.

If the work is too large for the user to review in one sitting, propose splitting it into plans that can each ship on their own. Agree on the split in step 4, then write only the first plan in full and list the others under "Out of scope". Detailed plans for later parts would rest on code that doesn't exist yet.

## Subagents

Use the column for the agent you're running in. In any other, such as OpenCode, pick the closest match from the models it offers: its strongest where the table says `opus`, and a cheaper but capable one where it says `sonnet`. If you can't choose a model or effort level, use the session's own rather than stopping. If there are no subagents at all, do the roles yourself, and tell the user that nothing was checked independently.

| Role | Claude Code | Codex |
|---|---|---|
| Explorer (step 2) | `opus`, `high` | latest Sol, `high` |
| Requirements (step 3) | `opus`, `xhigh` | latest Sol, `xhigh` |
| Fact checker (step 6) | `sonnet`, `xhigh` | latest Terra, `xhigh` |
| Implementer (step 6) | `opus`, `xhigh` | latest Sol, `xhigh` |

Put two things in every brief:

- **It's read-only.** The subagent reports back and doesn't edit files, commit, or start on the work, even if it finds something that's easy to fix.
- **The project rules that apply to its task**, from step 1. Some subagents start without the project's `AGENTS.md` or `CLAUDE.md`, so they won't know them otherwise.

## 1. Frame the task

The argument is either a description of the work or a path to an existing draft. With neither, ask what to plan. With a draft, its status line says which commit it was based on and how far it got, so continue from there. A draft without one, such as one written by plan mode, hasn't been reviewed. If the files it covers have changed since that commit (`git diff --stat <commit> -- <files>`), recheck those parts and update the commit before going on.

Restate the goal to yourself: what should be true afterwards, and what is out of scope. If the request could mean two substantially different things, ask now, since researching the wrong one wastes everything that follows.

Read the project's own rules, at the root and in the directories this work touches: `AGENTS.md`, `CLAUDE.md` or whatever else the project uses to instruct agents, and `CONTRIBUTING.md`. The plan has to follow them.

Then read the project's `docs` folder. List it, and read everything that covers what this work touches, including systems it only affects indirectly. Go by the `applies-to` paths where a file has them.

- **A plan for the same work**: update it instead of writing a second one that contradicts it. If it's related but different, read it for decisions that also apply here.
- **Specs** say what is intended, which the code alone can't tell you.
- **Accepted ADRs** are binding, so the plan has to follow them. Proposed ones aren't, but tell the user if one would change the plan once it's accepted.
- **Todos and audits** that this work would finish: link to them in the plan, and make updating them part of its last step.

**If plan mode is active**, or a planning agent that can't edit the project, you can write at most to its own plan file. Do the research and questions as normal, write the draft to that file, review it there, and present it for approval. If there is no such file, do the same with the draft in the chat. Once approved, and as soon as you can edit files, save it to `docs/plans/<name>.md` and stop, even though approval normally means starting work.

## 2. Explore the current implementation

Send explorer subagents in parallel, one per area that can be understood on its own: for example the code being changed, the things that depend on it, and how the project tests and releases. Two to four is usually right.

Tell each one the goal, the area it owns, and what to report:

- how it works today, with `path:line` references
- conventions and existing helpers the new work should follow or reuse
- anything surprising, or that contradicts the request
- where the code disagrees with a spec or ADR you gave it

Include the paths of the specs and ADRs that cover its area.

Ask for facts, not proposals. An agent that sees one area will suggest a design that suits only that area.

Then open the files that matter most and read them yourself. Summaries leave things out, and they sound equally confident when they are wrong. The plan will rest on these files.

## 3. Find requirements and edge cases

This comes after exploring because the edge cases that matter come from how the code really works. Use requirements subagents where there are separate angles worth covering, and pass them what step 2 found so that they don't have to rediscover it:

- **Behaviour**: inputs, states and failures the request doesn't mention
- **Compatibility**: public API, stored data, config, and other packages that rely on today's behaviour
- **Outside facts**: docs or source for any library, format or service the plan relies on, checked at the version in use

Sort the results into requirements the plan must meet, cases it should handle, and things to leave out on purpose. Drop the ones that couldn't happen in practice.

**Then choose the approach that needs the least new code.** Read [references/less-code.md](references/less-code.md), and take each part of the work through its options, using the helpers and patterns that step 2 found. This is where it has the most effect, because whoever carries out the plan will build what it says. If a much smaller version would do most of what the user wants, offer it as a question in step 4 instead of cutting the request yourself.

## 4. Settle the open questions

Subagents can't ask the user anything, so gather their open questions along with your own and ask from this session.

Ask only what the user alone can decide: scope, behaviour that users will notice, compatibility promises, trade-offs with no clear winner, and whether the spec or the code is right where they disagree in a way that affects this work. If the work can't be done without breaking an accepted ADR, that's a question too: change the approach, or supersede the ADR first with `create-adr`. If the code, specs or docs can answer it, look it up. If there is an obvious default, use it and record it as an assumption.

For each question, say briefly what you found that raises it, give the realistic options, and recommend one. Ask them together, most consequential first, rather than one at a time. If an answer opens a new question that matters, ask again, but don't drag it out.

If the user can't answer now, continue with your recommendations, list them under "Open questions", and leave the plan in `docs/plans/draft`.

## 5. Write the draft

Save it to `docs/plans/draft/<name>.md` right away, so that reviewers can read the file and nothing is lost if the session ends.

```markdown
# <What this delivers>

**Status:** Based on `<short commit>` · <Not reviewed | Reviewed, awaiting approval | Approved>

## Goal

<What will be true afterwards and why it's wanted. Two to four sentences.>

**Out of scope:** <what a reader might expect here but won't find, and why. Say which of it should still be done later.>

## Current state

<How the relevant code works today, with `path:line` references. Only what the steps below depend on.>

**Specs and ADRs:** <links to the ones this work touches, and what each one requires of it>

## Decisions

- **<Decision>**: <what was chosen, why, and what was rejected>. <Mark assumptions the user hasn't confirmed.>

## Steps

### 1. <Outcome of this step>

**Files:** `path/to/file.rs`, `path/to/new_file.rs` (new)

<What to change and how. Name the functions, types and existing helpers involved.>

**Verify:** <the command to run, or the behaviour to check, and the expected result>

## Edge cases

- <Case>: <what should happen, and which step handles it>

## Testing

<What to test beyond the per-step checks, and where those tests go.>

## Spec changes

- `docs/specs/<system>.md` (<new or existing>): <what it should say that it doesn't now>

## ADRs to write

- <Decision>: <which systems it should bind, and why>

## Risks

- <What could go wrong, how it would show up, and how to back out>

## Open questions

- <Anything unresolved, with the recommended answer>
```

Keep the status line current as the plan moves through the steps below, because it's how a later session knows where to resume. Leave out sections with nothing to say.

Use "Spec changes" to say what the specs should describe once the work is done, but don't make writing them a step. `implement-plan` does that at the end, from what was really built. Elsewhere, link to specs and ADRs instead of copying from them.

Use "ADRs to write" for a decision that other systems should follow too, not just the one being changed. Most plans have none. If one is listed, suggest `create-adr` when you ask for approval, since it's easier to agree on a rule before the code is built on it.

Order the steps so that the project still builds and passes its tests after each one, which lets the work stop or be reviewed at any point. Describe the approach instead of writing out the code: code in a plan goes stale and hides the reasoning. The exception is where the exact shape matters, such as a public type, a schema, or a subtle algorithm.

## 6. Review the draft

You know what you meant, so you will read past the gaps. Use two subagents that haven't seen this conversation. Give them the path to the draft and the original request, but don't defend the plan or tell them what you're unsure about.

- **Fact checker**: compare every claim with the repository. Do the files, functions and commands exist and behave as described? Does anything else depend on what's being changed that the plan doesn't mention? Does the plan contradict anything in `docs`, miss a spec that applies, or change specified behaviour without listing it under "Spec changes"? Does any step break a rule of an accepted ADR?
- **Implementer**: work through the steps as if about to do them. Where would you have to guess or stop? Is a step missing, out of order, or impossible to verify? Does the result deliver the original request? Could a step be dropped, or use something that already exists? Give it the full path of `references/less-code.md` for that last question.

Give both of them the full path of [references/review-findings.md](references/review-findings.md). It says what counts as a finding, and that finding nothing is a good result, because reviewers otherwise invent some.

Check each finding against the code before acting on it, then fix the draft. If one calls for a decision the user hasn't made, ask. If the fixes change the approach rather than the details, review once more. Then set the status to "Reviewed, awaiting approval".

## 7. Get approval and finalize

Show the user the draft: a link to it, the approach in two or three sentences, the assumptions you made without asking, and what the review changed. Don't repeat the plan. Then ask whether to finalize it.

If they want changes, make them and ask again, repeating the review if the approach changed.

Once they approve, set the status to "Approved" and move the file to `docs/plans/<name>.md`, so that a draft and a final version never exist side by side. If you were updating a final plan, replace it. Finish with a link to the final plan.

Leave the plan in `docs/plans/draft` if they haven't approved it, or if an open question would still change the work, and say what's needed to finish it.

Either way, if the `usage-report` skill is available, end by running it for `create-plan` and showing its table. Keep the table out of the plan file.

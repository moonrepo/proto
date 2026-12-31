---
name: implement-plan
description: Carry out an implementation plan from docs/plans one step at a time, using subagents to write the code and pausing for the user's review before each step is tested and committed, then review the whole result until no problems remain, turn the plan into a spec in docs/specs, and save what it left undone to docs/todo. Use when the user wants to implement, execute, start, continue or resume a saved plan, by name or file path, with phrasings like "implement the lockfile plan", "start on docs/plans/add-cache.md" or "pick up the plan where we left off". Not for writing or revising a plan, or for building something that has no plan file.
---

# Implement plan

Carry out a plan written by `create-plan`, or one like it, and leave behind working code, a commit for each step, a spec that describes the result, and a list of whatever is left to do.

Two things guide this skill. The user stays in control: nothing is committed until they have reviewed it. And the work can stop anywhere: progress is saved in the plan file and in git, so a new session can continue without this conversation.

- Plans: `docs/plans/<name>.md`, with unapproved drafts in `docs/plans/draft`
- Specs, which replace finished plans: `docs/specs/<system>.md`
- Work that a finished plan leaves undone: `docs/todo/<name>.md`

Don't push or open a pull request unless asked.

## Subagents

Use the column for the agent you're running in. In any other, such as OpenCode, use the strongest model it offers. If you can't choose a model or effort level, use the session's own rather than stopping. If there are no subagents at all, do the roles yourself, and tell the user that nothing was checked independently.

| Role | Claude Code | Codex |
|---|---|---|
| Implementer (sections 2 and 3) | `opus`, `high` | latest Sol, `high` |
| Code reviewer (section 3) | `opus`, `xhigh` | latest Sol, `xhigh` |
| Plan reviewer (section 3) | `opus`, `xhigh` | latest Sol, `xhigh` |

Your job in this session is to brief them, check their work, and talk to the user. Leaving the code to subagents keeps this conversation short enough to last through a long plan.

Put the project rules that apply to the task in every brief, along with the paths of the files in `docs` that do, because some subagents start without the project's `AGENTS.md` or `CLAUDE.md`. Reviewers are read-only: they report back and change nothing. Implementers edit files, but never commit.

Three guidelines go with the briefs. Give their full paths, since subagents don't know where this skill is installed:

- [references/less-code.md](references/less-code.md), for implementers and the code reviewer. The plan comes first: an implementer that finds a smaller way than the one the plan describes should report it, not switch to it.
- [references/review-findings.md](references/review-findings.md), for both reviewers. It says what counts as a finding.
- [references/rust-builds.md](references/rust-builds.md), in Rust projects, for everyone who builds, including you. It says to respect `$CARGO_TARGET_DIR` instead of making another target folder.

Below, "step" always means a step in the plan, and "section" means a part of this skill.

## 1. Get ready

**Find the plan.** The argument is a plan name or a file path. If there isn't one, or it matches nothing, list the plans in `docs/plans` and `docs/plans/draft` with their titles and statuses, and ask which to implement. If there are none, say so and suggest `create-plan`.

**Check that it's approved.** If the status line says it's awaiting approval, ask whether the user approves it as it stands. If they do, move it to `docs/plans` and continue. If it hasn't been reviewed or has open questions that affect the work, recommend finishing it with `create-plan` first, but let the user decide.

**Read what it relies on:** the whole plan, the project's own rules (`AGENTS.md`, `CLAUDE.md` or whatever else the project uses to instruct agents, and `CONTRIBUTING.md`), and everything in the project's `docs` folder that covers these files. List the folder instead of relying on the plan's links, since something may be newer than the plan. Accepted ADRs are binding: if the plan breaks one, settle that with the user before starting.

**Check that it still fits the code.** The status line names the commit the plan was based on. Look at what has changed since in the files it covers (`git diff --stat <commit> -- <files>`). If a change breaks one of its assumptions, tell the user what no longer holds and agree on a correction to the plan before starting. An implementer that finds the mismatch halfway through will improvise.

**Check the working tree and branch.** If there are uncommitted changes, leave them alone and keep them out of your commits. If they're in files the plan touches, ask the user what to do with them first. If the current branch is the default one, ask whether to create a branch or commit there directly.

**Record the start.** Update the status line as below, where the second commit is `HEAD` before any of this work. The review in section 3 needs it to find everything that changed.

```markdown
**Status:** Based on `<commit>` · Implementing since `<commit>` · <n> of <total> steps done
```

**Run the tests before changing anything**, along with the type checks and linters, so that problems that were already there don't get blamed on a step. If something fails, tell the user and ask whether to fix it first. If they'd rather go on, list the failures in the plan under the status line as `**Known failures:**`, so that a later session knows about them too.

When resuming, continue with the first step whose heading isn't marked `(Done)` or `(Skipped)`. Check the marks against the status line and `git log`, and look for uncommitted work from a step that was interrupted. If every step is marked, go to section 3 and continue from the plan's review log, if it has one.

If plan mode or another read-only mode is active, ask the user to leave it, since nothing can be edited until they do.

## 2. Implement each step

Take the steps in order, one at a time, since later steps build on earlier ones.

**Note what is already uncommitted** (`git status --short`), so that you can tell the step's changes from the user's.

**Brief an implementer.** Use a new one for each step, and give it:

- the path to the plan and the number of its step, with instructions to read the whole plan but do only that step
- anything that turned out differently in earlier steps
- what to report: what it changed, where it departed from the plan and why, and anything in the plan that turned out to be wrong

Have it confirm that the project builds, if it can at this point. If the plan doesn't match the code, or a step can't be done without breaking an ADR, it should stop and report instead of inventing an alternative.

**Check the result yourself.** Read the diff, not just the report. Is the step complete, does it follow the plan, and has it changed anything it shouldn't have? Send problems back to the same implementer, which still has the context.

**Check the steps that are left.** If this one showed that a later step won't work as written, correct that step in the plan now, while you know why. If the plan's goal or overall approach no longer holds, stop and agree with the user on how to change it before going any further.

**Ask the user to review.** Show them:

- what changed, in a few sentences, with links to the files that matter
- any departures from the plan, and any corrections to later steps, and why
- anything you're unsure about, or that deserves a close look
- how it will be tested once approved, or why it can't be tested yet

Then ask whether to approve it or change something. If they want changes, have them made and ask again. If they say to stop asking for each step, carry on without the review, and pause only when something departs from the plan or needs a decision.

If they reject the step altogether, undo it before trying anything else:

- Restore the files it changed (`git restore -- <files>`) and delete the files it created. Name each one, because a blanket `git restore .` or `git clean` would also destroy the user's own uncommitted work.
- If a file also has changes the user made, take out only the step's edits by hand.
- Undo any corrections to the plan that came from this step.

Then ask whether to try a different approach, change the plan, or skip the step, and check what depends on it before skipping. Mark a skipped step by adding `(Skipped)` to its heading in the plan, so that a later session doesn't pick it up again.

**Test it.** Run the step's **Verify** check, then the tests, type checks and linters that cover the code it touched. If the step can't be tested until later ones are done, skip this and note what is still untested, so that the step that completes it tests both.

Fix whatever fails. If the fix goes beyond what the user approved, such as a different approach or a change in behaviour, show it to them before committing. Don't commit a step with a failing test, other than the known failures, and don't weaken a test to make it pass.

**Mark it as done and commit it.** Add `(Done)` to the end of the step's heading in the plan, and update the count in the status line:

```markdown
### 2. Parse the lockfile (Done)
```

If the step departed from the plan, update its "Decisions" section too, because the spec will be written from it. Then commit the step's files by name, along with the plan if it's tracked in git, including its move out of `draft` if you just approved it. Follow the style of the project's recent commit messages, and describe the change itself, not its step number, since the plan won't exist later.

Tell the user it's committed in one line, and go on to the next step.

If the conversation has become long, a committed step is a good place to stop. Suggest continuing in a new session with the same command, which costs less because every response rereads the conversation so far.

## 3. Review the whole implementation

Steps that each look right can still be wrong together. Once they're all committed, run the full test suite and compare it with the known failures, then send both reviewers in parallel. Give them the plan's path and the starting commit from its status line, and have them review everything from that commit to `HEAD`.

- **Code reviewer**: bugs, security problems, broken compatibility, and missing tests, including in code that calls what changed. Try inputs and states that the tests don't cover. In the first round, also look for code that isn't needed, as `less-code.md` describes. In later rounds, report that, or any other cost that isn't a bug, only in what the fixes added, so that the loop can end.
- **Plan reviewer**: does the result achieve the plan's goal? Check every step, decision, edge case and test in the plan against the code, along with everything in `docs` that covers the changed files, such as specs and accepted ADRs. Look for anything missing, half finished, or left over.

Hold them to `review-findings.md`: every finding needs something concrete behind it, and finding nothing is a good result. This matters because the loop below ends only when they stop finding things, and a reviewer that feels obliged to report something never will.

Keep a review log at the end of the plan. Reviewers start with no memory of earlier rounds, and this conversation may end before the loop does, so the log is what carries the history forward.

```markdown
## Review log

### Round <n>

- **Fixed**: <the problem, and how it was fixed>
- **Dropped**: <the finding, and why it's wrong>
- **Declined**: <the finding, and the user's reason for leaving it>
- **Open**: <a finding that still needs a decision or a fix>
```

Then, for each round:

1. **Check each finding** against the code, and add it to the log: as dropped if it's wrong, otherwise as open.
2. **Ask the user** when a finding needs a decision, when fixing it would change the approach or behaviour they approved, or when you think it's real but not worth fixing. Otherwise go ahead.
3. **Fix the rest** with an implementer and test the fixes. Update the log so that nothing is left open, then commit the fixes, along with the plan if it's tracked in git.
4. **Tell the user** in a few lines what was found, fixed and dropped.
5. **Review again** with new reviewers, so that they aren't attached to earlier conclusions. Point them at what changed in the last round, since fixes are a common source of new bugs, but let them look at everything. Have them read the review log too: they should check that each fix solved its problem, avoid suggesting changes that would undo one, and raise dropped or declined findings again only with new evidence.

Stop when a round produces no findings that hold up, and record that in the log. If three rounds haven't got there, counting any from earlier sessions, stop and talk to the user. Reviews that keep finding problems usually mean that something in the design is wrong, and more patches won't fix that.

## 4. Replace the plan with a spec

A plan describes work to be done, so it stops being useful once the work is finished. A spec describes how the system is meant to work, and stays true until someone decides to change it.

**Offer to record wider decisions.** If the plan lists ADRs to write that don't exist yet, or a decision made along the way should bind other systems too, offer to draft them with `create-adr` now. The plan still holds the reasoning, and the spec can then link to the ADR. If this work finishes what a draft ADR was waiting for, say that it's ready to be accepted.

**Write or update the spec.** Run the `create-or-update-spec` skill with the plan's path, and tell it that the plan is built and that you're running it from here. It updates the spec that covers the system or creates one, has it checked against the code and the plan, and hands it back. Then carry on here with the approval below. If the skill isn't available, tell the user, and ask whether they want to install it first or have you write the spec without it.

**Save what's left to do.** Deleting the plan would lose everything it mentions but didn't deliver, so go through all of it, including the review log and what came up along the way:

- follow-up work, and anything listed as out of scope that should still happen
- steps that were skipped, or only partly done
- findings the user declined for now, rather than for good
- open questions, known failures, and anything still untested

Check each one against the code, since some may have been done along the way. Write the rest to `docs/todo/<name>.md`, named after the topic, or add it to a file there that already covers the topic. Say what to do, why it was left, and where in the code it belongs, because the reader won't have the plan. Link to the spec for how things work now instead of repeating it. If nothing is left, don't create a file.

What was ruled out for good isn't work to do. It belongs in the spec, with the reason.

**Ask the user to approve them.** Show them the spec with its summary of rule changes and anything unresolved, and the list of what's left to do, so that they can drop what they no longer want. Say that approving also deletes the plan. If the plan was never committed, point out that git can't bring it back.

**Commit it all together.** Once they approve, delete the plan, and point any links to it at the spec or the todo file. Commit that with the spec, the todo file and any ADR drafted above.

## 5. Finish

Give the user a short summary: what now works, the commits, the spec, what the reviews caught, and what is left to do, with a link to the todo file.

If the `usage-report` skill is available, run it for `implement-plan` and show its table. If the work took several sessions, say that it covers only this one.

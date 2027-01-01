# Report real findings

For anyone checking code, a plan, a spec or another document.

A finding costs its reader time, and every false alarm makes them trust the next one less. So report what is really wrong, show how you know, and leave out the rest.

The task you were given may narrow what counts, or ask for a different form. Follow it where it does.

## What counts

A finding is one of these:

- **A wrong result**: a concrete input or situation, and what goes wrong because of it
- **A broken rule**: the exact rule of the project, plan, spec or ADR that isn't met
- **A false statement**: what the text says, and what is actually true
- **A gap in a document**: the exact place where a reader would have to guess or stop, and what they couldn't tell
- **A cost**: what is slow, wasteful or easy to get wrong as it is, and who pays for it
- **Something that isn't needed**: exactly what to delete, or what replaces it

These aren't findings:

- style and naming preferences, unless the project has a rule about them
- anything a formatter or linter would catch
- "this could be simpler" or "consider doing X", with nothing that goes wrong otherwise
- general advice that wasn't followed, where it costs nothing here
- situations that can't happen

## Try to prove it wrong

Do this before reporting anything. Look for the guard, caller, type, test or sentence elsewhere that makes it a non-issue, and drop the finding if there is one.

A comment or test showing that something is deliberate doesn't make it right. If the result is still wrong, report it and say that it was intended.

If it depends on something you couldn't check, state the assumption.

## Say how you know

- **Reproduced**: you ran it and saw it happen, or measured it
- **Read**: you followed the whole path, including callers and guards, but ran nothing
- **Untested**: it depends on a platform, network, timing or data that you couldn't exercise

Reproduce what you can without changing the project, especially bugs, security problems, and claims about speed.

## Severity for code

It comes from what happens to the people who use the code, not from the kind of problem:

- **Critical**: data loss, a security hole that can be exploited, or broken for most users
- **High**: a real bug that users will hit, or a cost they will notice
- **Medium**: an edge case, a risky gap in tests, or a cost that will grow
- **Low**: small and cheap to live with, but worth fixing when someone is there anyway

Leave out anything below Low.

## Writing them up

- Put the most severe first, or for a document, whatever would mislead its reader most.
- Give each one its place, the problem, how you know, and a suggested fix in a sentence or two.
- Report the same mistake once, and list the places.
- If two sources disagree, say which one looks wrong instead of assuming.
- End with what you checked, and what you couldn't.

Finding nothing is a good result. Say so and stop, and never pad the list.

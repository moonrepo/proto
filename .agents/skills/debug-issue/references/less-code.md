# Write less code

Solve the whole problem with the least new code. Every line has to be read, tested and maintained by someone, so code that isn't needed costs something even when it's correct.

Being sparing applies to the solution, not to the work. Understand the problem fully, and finish every part of it.

The project's own rules, specs and accepted ADRs come before anything here, and so does what the user asked for.

## Choosing an approach

First read the code involved, and list everything the change has to reach: callers, other implementations, tests, config, docs and stored data. Choosing before that leads to a small change that is also wrong.

Then take the first of these that fully does the job:

1. **Leave it out**, if nobody asked for it and nothing needs it.
2. **Use what the codebase has**: a helper, type or pattern, used the way the code around it does.
3. **Use the standard library or the platform**, unless the project has its own version or bans that one.
4. **Use a dependency that's already installed.** Don't add one to save a few lines.
5. **Write the minimum**, in the simplest form that a reader follows the first time.

If two options are about the same size, take the one that handles edge cases correctly.

## Writing it

- Don't add options, abstractions, wrappers or settings for a future that nobody has described.
- Prefer deleting code to adding it, but keep the structure the project already has.
- When fixing a bug, look at every caller of the function involved, and fix the shared cause once instead of patching the caller that was reported.
- Code that is moved or merged keeps its error handling and validation.
- Short isn't the goal in itself. A clever line that has to be decoded is worse than three plain ones.

## What never gets cut

- anything the user, plan, spec or an ADR asks for
- validation of input from outside, and security
- error handling that prevents data loss or a misleading result
- support for the platforms the project supports
- accessibility
- tests for behaviour that could break

If one of these looks unnecessary, ask instead of removing it.

## Reviewing for it

Code that isn't needed is a finding only if you can say exactly what to delete, or name what replaces it, with its path. Check that the replacement really does the same job, including edge cases and errors, and that nothing else uses what you'd remove.

"This could be simpler" isn't a finding, and neither is a saving of a line or two.

---

Inspired by [Ponytail](https://github.com/DietrichGebert/ponytail).

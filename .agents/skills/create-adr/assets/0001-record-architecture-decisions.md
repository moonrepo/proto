---
status: proposed
date: YYYY-MM-DD
applies-to: [docs/adr/**]
---

# Record architecture decisions

## Context

Some decisions bind several parts of the codebase. When they live only in PR descriptions, chats and
plans, each part decides them again, sometimes differently.

Agents and new contributors only follow rules they can find. Architecture decision records (ADRs)
give these rules one place, a stable way to cite them, and a record of why they were made.

## Decision

### When to write an ADR

1. Write an ADR for a decision that applies to more than one system, or that sets a behavior users
   rely on across the project.
2. A decision that only affects one system stays with that system, in its spec or its code.

### Files

3. ADRs live at `docs/adr/NNNN-kebab-title.md`. Numbers have 4 digits, are assigned in order, and
   are never reused.
4. A new ADR starts as `docs/adr/draft-kebab-title.md` with `status: proposed`. It's numbered when
   it's accepted, so drafts on parallel branches don't collide.
5. ADRs MUST follow the template below.

### Rules

6. The Decision section is a numbered list of rules, using MUST, MUST NOT, SHOULD and MAY as defined
   in [RFC 2119](https://www.rfc-editor.org/rfc/rfc2119). A rule is cited as `ADR-NNNN.N`, for
   example `ADR-0001.6`. Numbering continues across subheadings, so each rule's citation is unique.
7. Code that enforces a rule, or is an exception to one, SHOULD cite it in a comment.
8. A rule SHOULD be enforced by a shared helper, lint or test when it can be.
9. Exceptions MUST be listed in the ADR's Exceptions section with their reason. Code that isn't
   listed MUST comply.

### Lifecycle

10. Only a maintainer accepts an ADR. Agents MAY draft ADRs, and MUST NOT set `status: accepted`.
11. An ADR is accepted in the same PR that brings existing code into compliance. Code that can't
    comply is listed under Exceptions instead.
12. Once accepted, an ADR's rules don't change. Wording MAY be clarified. To change a rule, write a
    new ADR that supersedes or narrows the old one. A superseded ADR's status becomes
    `superseded by NNNN`, and one that's narrowed gets a link to the new ADR. An ADR retired without
    a replacement is `deprecated`.
13. The ADR index in `AGENTS.md` MUST be updated in the same PR that adds an ADR or changes its
    status.

### Following ADRs

14. Before changing code, read every accepted ADR whose `applies-to` matches a changed path.
15. When a change can't be made without breaking an ADR, stop and ask a maintainer. Don't deviate
    silently, and don't edit the ADR to fit the change.

### Template

````md
---
status: proposed # proposed | accepted | superseded by NNNN | deprecated
date: YYYY-MM-DD # date of the last status change
applies-to: [src/**] # paths whose changes this ADR governs
---

# Title, as a short statement of the decision

## Context

The problem, and why it needs a shared decision. Link the issues, PRs and audits behind it.

## Decision

1. Numbered rules, using MUST, MUST NOT, SHOULD and MAY.

## Exceptions

What is exempt from a rule, and why. Otherwise "None."

## Consequences

What gets easier or harder, and the trade-offs accepted.
````

## Exceptions

None.

## Consequences

- Rules that span systems live in one place, and code comments point back to them.
- Accepting an ADR includes the work to bring existing code into compliance, so ADRs land slower,
  but an accepted ADR always describes the code as it is.
- The index in `AGENTS.md` is maintained by hand, so it can drift from the ADR files.

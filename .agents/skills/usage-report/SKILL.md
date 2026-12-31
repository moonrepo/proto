---
name: usage-report
description: Show how many tokens the current session or a skill run used, broken down by main session, subagent, model and effort. Reads Claude Code's logs, so other agents aren't supported yet. Use when the user asks what a skill, subagent or session cost in tokens, which model or subagent used the most, or where the tokens went, and when another skill asks for a usage report as its last step. Not for account limits, billing or plan usage, or for the cost of calling the Claude API from code.
---

# Usage report

Run the script and show its table as it is:

```bash
<skill-dir>/scripts/usage.py --skill <name>
```

`--skill` counts from the last time that skill was started, including the subagents launched since. Leave it out to cover the whole session.

Below the table, add a sentence only if something stands out, such as one subagent using far more than the rest. Don't pad it.

What the columns mean, if the user asks:

- **New input**: tokens the model read for the first time, including those written to the cache.
- **Cached input**: earlier context that was reread on each response. It is billed at a much lower rate, and it grows with the length of the conversation, so it is usually the largest number.
- **Output**: what the model wrote, including its thinking.

The totals are slightly low. Claude Code makes some calls of its own that it doesn't log, such as the ones behind web search. In one comparison with its internal total, new input and output were within 1%, and cached input was about 10% under. The response that shows the report isn't counted either, because it hasn't been logged yet.

The report gives tokens, not money. If the user wants the cost, look up current prices instead of recalling them.

The script reads Claude Code's logs only. In Codex, OpenCode or any other agent, don't run it: say in one line that the report isn't supported there yet, mention the agent's own usage command if it has one, and carry on. Do the same if the script says the report is unavailable. Never estimate the numbers.

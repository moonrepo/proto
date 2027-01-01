#!/usr/bin/env python3
"""Report token usage for a Claude Code session, by subagent and model.

Usage: usage.py [--skill NAME] [--session ID]

--skill counts from the last time that skill was started, including any subagents
launched since. Without it, the whole session is counted.

Reads the transcripts under ~/.claude/projects. Their format isn't a documented
interface, so anything unexpected ends in a short message rather than a traceback.
"""
import argparse
import json
import os
import re
import sys
from collections import defaultdict
from datetime import datetime
from pathlib import Path


def fail(message):
    print(f"Usage report unavailable: {message}")
    sys.exit(1)


def records(path):
    with open(path, encoding="utf-8", errors="replace") as handle:
        for line in handle:
            try:
                record = json.loads(line)
            except ValueError:
                continue  # A line may still be being written.
            if isinstance(record, dict):
                yield record


def when(record):
    try:
        return datetime.fromisoformat(record["timestamp"].replace("Z", "+00:00"))
    except (KeyError, AttributeError, ValueError):
        return None


def responses(path):
    """One entry per model response. A response spans several lines that share an id,
    each repeating its usage, so counting lines would count it several times."""
    found = {}
    for record in records(path):
        message = record.get("message")
        if record.get("type") != "assistant" or not isinstance(message, dict):
            continue
        usage, at = message.get("usage"), when(record)
        if not usage or not at or message.get("model") == "<synthetic>":
            continue
        entry = {
            "at": at,
            "model": message.get("model", "unknown"),
            "effort": record.get("effort") or "-",
            "new": (usage.get("input_tokens") or 0) + (usage.get("cache_creation_input_tokens") or 0),
            "cached": usage.get("cache_read_input_tokens") or 0,
            "out": usage.get("output_tokens") or 0,
        }
        previous = found.get(message.get("id"))
        if previous:
            entry["at"] = previous["at"]
            entry["out"] = max(entry["out"], previous["out"])
        found[message.get("id")] = entry
    return list(found.values())


def same_skill(name, wanted):
    # Plugin skills are recorded as "plugin:skill".
    return isinstance(name, str) and (name == wanted or name.split(":")[-1] == wanted)


def last_started(path, skill):
    """When the skill was last started, by the user as /skill or by Claude."""
    invoked = attributed = None
    for record in records(path):
        at = when(record)
        if not at:
            continue
        message = record.get("message")
        content = message.get("content") if isinstance(message, dict) else None
        if record.get("type") == "user":
            blocks = [content] if isinstance(content, str) else [
                b.get("text") for b in content or [] if isinstance(b, dict) and b.get("type") == "text"]
            for text in blocks:
                match = re.search(r"<command-name>/?([^<]+)</command-name>", text or "")
                if match and same_skill(match.group(1).strip(), skill):
                    invoked = at
        elif record.get("type") == "assistant":
            for block in content if isinstance(content, list) else []:
                if isinstance(block, dict) and block.get("type") == "tool_use" and block.get("name") == "Skill":
                    if same_skill((block.get("input") or {}).get("skill"), skill):
                        invoked = at
            if attributed is None and same_skill(record.get("attributionSkill"), skill):
                attributed = at
    return invoked or attributed


def tokens(count):
    if count >= 999_500:
        return f"{count / 1e6:.1f}M"
    return f"{count / 1000:.0f}k" if count >= 1000 else str(count)


def total(entries):
    return {key: sum(e[key] for e in entries) for key in ("new", "cached", "out")}


def cells(entries):
    t = total(entries)
    return f"{tokens(t['new'])} | {tokens(t['cached'])} | {tokens(t['out'])}"


def main():
    parser = argparse.ArgumentParser(description="Report token usage by subagent and model.")
    parser.add_argument("--skill")
    parser.add_argument("--session", default=os.environ.get("CLAUDE_CODE_SESSION_ID"))
    args = parser.parse_args()

    if not args.session:
        fail("this isn't running inside a Claude Code session.")
    if not re.fullmatch(r"[\w-]+", args.session):
        fail("that isn't a valid session id.")
    config = Path(os.environ.get("CLAUDE_CONFIG_DIR") or Path.home() / ".claude")
    matches = list((config / "projects").glob(f"*/{args.session}.jsonl"))
    if not matches:
        fail(f"no transcript found for session {args.session}.")
    transcript = max(matches, key=lambda p: p.stat().st_mtime)

    start = None
    if args.skill:
        start = last_started(transcript, args.skill)
        if not start:
            fail(f"the {args.skill} skill hasn't run in this session.")

    groups = [("Main session", responses(transcript), False)]
    for path in (transcript.with_suffix("") / "subagents").rglob("*.jsonl"):
        try:
            meta = json.loads(path.with_suffix(".meta.json").read_text(encoding="utf-8"))
        except (OSError, ValueError):
            meta = {}
        name = meta.get("description") or meta.get("agentType") or path.stem
        groups.append((name, responses(path), meta.get("finished") is False))

    rows, running, everything = [], [], []
    for index, (name, entries, unfinished) in enumerate(groups):
        if start and index == 0:
            entries = [e for e in entries if e["at"] >= start]
        elif start and entries and min(e["at"] for e in entries) < start:
            continue
        by_model = defaultdict(list)
        for entry in entries:
            by_model[(entry["model"], entry["effort"])].append(entry)
        if entries and unfinished:
            running.append(name)
        for (model, effort), group in by_model.items():
            rows.append((index > 0, min(e["at"] for e in group), name, model, effort, group))
        everything += entries
    if not everything:
        fail("the transcript has no usage data.")

    print("| | Model | Effort | New input | Cached input | Output |")
    print("|---|---|---|---|---|---|")
    for _, _, name, model, effort, group in sorted(rows, key=lambda r: r[:2]):
        name = " ".join(str(name).split()).replace("|", "\\|")
        print(f"| {name} | {model.replace('claude-', '')} | {effort} | {cells(group)} |")
    models = defaultdict(list)
    for entry in everything:
        models[entry["model"]].append(entry)
    if len(models) > 1:
        for model, entries in sorted(models.items(), key=lambda m: -total(m[1])["out"]):
            print(f"| **Total, {model.replace('claude-', '')}** | | | {cells(entries)} |")
    print(f"| **Total** | | | {cells(everything)} |")
    if running:
        print(f"\nStill running, so incomplete: {', '.join(running)}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, AttributeError, KeyError, TypeError, ValueError) as error:
        fail(f"the transcript format may have changed ({type(error).__name__}: {error}).")

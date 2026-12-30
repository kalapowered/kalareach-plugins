# SPDX-License-Identifier: Apache-2.0
"""Takes one of each kind out of whole recordings of the real Claude Code: a hook's event, a record
of a transcript, what a process writes down about itself, and its models and commands.

usage: claude.py <folder with the scenes> <output file>

A scene has one JSON object a line: "hook" has the name and the event of a hook, "file" the lines
that a transcript got, and "process" the whole text of `sessions/<pid>.json`. `lists.json` is what
`claude -p --input-format stream-json --output-format stream-json` answers to `initialize`.
"""

import json
import os
import re
import sys

scenes, output = sys.argv[1:]


def has(record, path):
    for field in path.split("."):
        if isinstance(record, list):
            record = record[0] if record else None
        if not isinstance(record, dict) or field not in record:
            return None
        record = record[field]
    return record


def record(kind, **fields):
    """A record of this type, with these values at these places: `__` stands for a dot."""
    want = {name.replace("__", "."): value for name, value in fields.items()}
    return lambda one: one.get("type") == kind and all(has(one, path) == value for path, value in want.items())


def says(kind, words):
    return lambda one: one.get("type") == kind and words in json.dumps(one)


def result(tool, decision):
    """What a tool gave back, after an allow or a refusal."""
    def fits(one):
        call = calls.get(has(one, "message.content.tool_use_id"))
        given = one.get("permissionDecision") or {}
        return call == tool and (given.get("decision"), given.get("source")) == ("accept", decision)
    return fits


RECORDS = {
    "prompt": record("user", promptSource="typed"),
    "prompt-with-picture": lambda one: record("user", promptSource="typed")(one)
    and "imagePasteIds" in one,
    "picture": lambda one: record("user", isMeta=True, turnCompanion=True)(one)
    and has(one, "message.content.text").startswith("[Image"),
    "queued-prompt": record("user", promptSource="queued"),
    "failed": record("assistant", isApiErrorMessage=True),
    "blocked": record("system", subtype="informational"),
    "thinking": record("assistant", message__content__type="thinking"),
    "text": record("assistant", message__content__type="text", message__stop_reason="end_turn"),
    "cut-text": record("assistant", isAbortedMidStream=True),
    "call": record("assistant", message__content__type="tool_use"),
    "result/Bash": result("Bash", "config"),
    "result/Bash/hook": result("Bash", "hook"),
    "result/Bash/person": result("Bash", "user_temporary"),
    "result/Bash/failed": lambda one: str(one.get("toolUseResult")).startswith("Error: Exit code"),
    "result/Read": result("Read", "config"),
    "result/Edit": result("Edit", "hook"),
    "result/Write": result("Write", "hook"),
    "result/AskUserQuestion": result("AskUserQuestion", "hook"),
    "result/ExitPlanMode": result("ExitPlanMode", "hook"),
    "denied": record("user", toolDenialKind="permission-rule"),
    "rejected": record("user", toolDenialKind="user-rejected", toolDenialBeforeRun=True),
    "stopped-call": record("user", toolDenialKind="user-rejected", toolDenialBeforeRun=None),
    "stopped": says("user", "[Request interrupted by user]"),
    "stopped-at-tool": says("user", "[Request interrupted by user for tool use]"),
    "enqueue": record("queue-operation", operation="enqueue"),
    "remove": record("queue-operation", operation="remove", reason="absorbed_mid_turn"),
    "dequeue": record("queue-operation", operation="dequeue"),
    "pop": record("queue-operation", operation="popAll"),
    "queued": record("attachment", attachment__type="queued_command"),
    "title": record("ai-title"),
    "stop-hooks": record("system", subtype="stop_hook_summary"),
    "turn-over": record("system", subtype="turn_duration"),
    "compacted": record("system", subtype="compact_boundary"),
    "summary": record("user", isCompactSummary=True),
    "caveat": says("user", "<local-command-caveat>"),
    "command": says("user", "<command-name>"),
    "printed": says("user", "<local-command-stdout>"),
    "command-system": says("system", "<command-name>"),
    "printed-system": says("system", "<local-command-stdout>"),
    "own-command": record("user", origin__kind="human", promptSource=None, isMeta=None),
    "own-command-text": lambda one: record("user", isMeta=True, turnCompanion=True)(one)
    and not has(one, "message.content.text").startswith("[Image"),
    "call-started": record("call-started"),
    "declined-call": record("declined-call"),
}


def tidy(text):
    """The recordings' own home folder is /home/me, also in names that are made from a path."""
    return re.sub(r"/home/[a-z]+/", "/home/me/", re.sub(r"-home-[a-z]+-", "-home-me-", text))


def short(value):
    """Only the first sentence of a long text: the rest is Claude Code's own words, or the model's,
    and nobody reads it here."""
    if isinstance(value, dict):
        return {name: short(one) for name, one in value.items()}
    if isinstance(value, list):
        return [short(one) for one in value]
    if isinstance(value, str) and len(value) > 110:
        return re.split(r"(?<=[.?!])\s", value)[0]
    return value


def described(thing, one):
    """What a command or an agent is, in words of ours."""
    words = {name: f"The {thing} {one['name']}." for name in one if "escription" in name}
    if len(one.get("argumentHint", "")) > 40:
        words["argumentHint"] = "[options]"
    return {**one, **words}


calls = {}
found = {"process": None, "hook": {}, "record": {}}
for name in sorted(name for name in os.listdir(scenes) if name.endswith(".jsonl")):
    with open(os.path.join(scenes, name), encoding="utf-8") as file:
        lines = [json.loads(line) for line in file]
    for line in lines:
        if process := line.get("process"):
            found["process"] = found["process"] or json.loads(tidy(process["text"]))
        if hook := line.get("hook"):
            event = hook["event"]
            kinds = [hook["name"], f"{hook['name']}/{event.get('tool_name', event.get('source', ''))}"]
            for kind in kinds:
                found["hook"].setdefault(kind.rstrip("/"), json.loads(tidy(json.dumps(event))))
        for text in line.get("file", {}).get("lines", []):
            one = json.loads(tidy(text))
            if has(one, "message.content.type") == "tool_use":
                calls[has(one, "message.content.id")] = has(one, "message.content.name")
            for kind, fits in RECORDS.items():
                if kind not in found["record"] and fits(one):
                    found["record"][kind] = one

with open(os.path.join(scenes, "lists.json"), encoding="utf-8") as file:
    lists = next(line for line in map(json.loads, file) if line["type"] == "control_response")
response = lists["response"]["response"]
# The account is nobody's business, and a project's own commands are read from its folder.
del response["account"]
builtin = [one for one in response["commands"] if one.get("builtin")]
response["commands"] = [described("command", one) for one in builtin]
response["agents"] = [described("agent", one) for one in response["agents"]]
found = {**short(found), "lists": json.loads(tidy(json.dumps(lists)))}
found["record"]["summary"]["message"]["content"] = "The conversation so far, in short."
found["hook"]["SubagentStop"]["last_assistant_message"] = "<summary>\nIn short.\n</summary>"
found["record"]["caveat"]["message"]["content"] = (
    "<local-command-caveat>The next command ran here.</local-command-caveat>"
)

if missing := RECORDS.keys() - found["record"].keys():
    print("never recorded:", *sorted(missing), file=sys.stderr)
with open(output, "w", encoding="utf-8") as file:
    json.dump(found, file, indent=1, ensure_ascii=False)
    file.write("\n")

# SPDX-License-Identifier: Apache-2.0
"""The plugin of Parrot, a pretend agent. It shows the whole protocol.

KalaReach starts it while `parrot` is in front of a session. Each line that comes in and each line
that goes out is one JSON object. docs/plugins.md in the KalaReach repository lists them all.
"""

import json
import sys
import time


def send(message):
    print(json.dumps(message), flush=True)


items = 0


def put(what):
    global items
    items += 1
    send({"is": "put", "id": str(items), "what": what})


# The permission asks that wait, each with the hook call that waits for its answer.
waiting = {}
working = None


def state(busy):
    global working
    if busy != working:
        working = busy
        if busy:
            send({"is": "state", "state": {"is": "working", "since": int(time.time() * 1000)}})
        else:
            send({"is": "state", "state": {"is": "idle"}})


def heard(message):
    kind = message["is"]
    if kind == "start":
        shout = {"id": "parrot/shout", "name": "Shout", "does": {"is": "fill", "hint": "What to shout"}}
        send({"is": "commands", "commands": [shout]})
    elif kind == "say":
        # What a person writes on the phone is typed for them.
        send({"is": "type", "text": message["text"] + "\r"})
        put({"is": "said", "text": message["text"]})
        send({"is": "done", "call": message["call"]})
    elif kind == "run" and message["command"] == "parrot/shout":
        send({"is": "type", "text": (message["value"] or "").upper() + "\r"})
        send({"is": "done", "call": message["call"]})
    elif kind == "hook":
        hook(message["call"], message["event"])
    elif kind == "answer":
        call = waiting.pop(message["ask"], None)
        if call is not None:
            allow = message["answer"]["is"] == "allow"
            send({"is": "print", "call": call, "value": {"allow": allow}})
            send({"is": "took", "ask": message["ask"]})
    elif kind == "hook_over":
        # Somebody answered at the computer instead.
        for ask, call in list(waiting.items()):
            if call == message["call"]:
                del waiting[ask]
                send({"is": "ask_over", "ask": ask, "reply": "Answered at the computer"})
    elif kind == "screen":
        # The prompt is the last line while it waits for you.
        rows = [row for row in message["rows"] if row.strip()]
        state(not (rows and rows[-1].startswith(">")))
    elif "call" in message:
        send({"is": "no", "call": message["call"], "say": "Parrot can't do that."})


def hook(call, event):
    if event["event"] == "reply":
        put({"is": "wrote", "text": event["text"]})
        send({"is": "line", "line": event["text"]})
        send({"is": "print", "call": call})
    else:
        ask = f"run-{call}"
        waiting[ask] = call
        what = {"is": "permission", "title": "Run a command", "detail": event["command"]}
        send({"is": "ask", "ask": ask, "what": what})


for line in sys.stdin:
    heard(json.loads(line))

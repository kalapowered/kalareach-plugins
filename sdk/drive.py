# SPDX-License-Identifier: Apache-2.0
"""Plays KalaReach's side, to try a plugin's program before anybody signs it.

    python3 sdk/drive.py <plugins folder> <id>

It starts the program of <folder>/<id>.toml, sends `start`, and shows what comes back. Then type:

    say hello                    a message from the phone
    run <button> [value]         one of its buttons
    hook {"event": "..."}        what a hook would send
    answer <ask> allow|deny      a phone's answer
    screen some text             what the terminal shows
"""

import json
import os
import subprocess
import sys
import threading
import tomllib


def main():
    folder, name = sys.argv[1:3]
    with open(os.path.join(folder, f"{name}.toml"), "rb") as file:
        code = tomllib.load(file)["code"]
    command = code.get("windows" if os.name == "nt" else "run") or code["run"]
    plugin = subprocess.Popen(command, cwd=os.path.join(folder, name), stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE, text=True)

    def show():
        for line in plugin.stdout:
            print("<", line, end="", flush=True)
        print("(the plugin ended)", flush=True)

    threading.Thread(target=show, daemon=True).start()
    calls = 0

    def send(**message):
        print(">", json.dumps(message), flush=True)
        plugin.stdin.write(json.dumps(message) + "\n")
        plugin.stdin.flush()

    program = {"name": name, "path": name, "args": [name], "pid": os.getpid()}
    send(**{"is": "start", "version": 1, "folder": os.getcwd(), "program": program, "kept": None})
    for line in sys.stdin:
        word, _, rest = line.strip().partition(" ")
        calls += 1
        if word == "say":
            send(**{"is": "say", "call": calls, "text": rest, "files": [], "when": "queue"})
        elif word == "run":
            button, _, value = rest.partition(" ")
            send(**{"is": "run", "call": calls, "command": button, "value": value or None})
        elif word == "hook":
            send(**{"is": "hook", "call": calls, "event": json.loads(rest)})
        elif word == "answer":
            ask, _, how = rest.partition(" ")
            send(**{"is": "answer", "ask": ask, "answer": {"is": how}})
        elif word == "screen":
            send(**{"is": "screen", "rows": [rest], "row": 0, "column": len(rest)})
        elif word:
            print("say, run, hook, answer or screen")
    plugin.stdin.close()
    plugin.wait(timeout=5)


if __name__ == "__main__":
    main()

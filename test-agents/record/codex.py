#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Records what the real `codex app-server` says, one file for each scene.

    record/codex.py path/to/codex [scene ...]

It needs no account: the model behind it is `model.py`. Everything happens in a folder of its own.
Paths of that folder become /home/riley in the recordings.
"""

import json
import os
import queue
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

import model

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "..", "recordings", "codex")


class Codex:
    def __init__(self, program, base, more=""):
        self.base = base
        self.work = os.path.join(base, "work")
        self.home = os.path.join(base, ".codex")
        os.makedirs(self.work, exist_ok=True)
        os.makedirs(self.home, exist_ok=True)
        self.model = model.serve()
        with open(os.path.join(self.home, "config.toml"), "w") as file:
            file.write(
                'model = "gpt-6-luna"\nmodel_provider = "scripted"\n'
                "check_for_update_on_startup = false\n" + more +
                "[model_providers.scripted]\n"
                f'name = "Scripted"\nbase_url = "http://127.0.0.1:{self.model.server_port}/v1"\n'
                'wire_api = "responses"\nrequest_max_retries = 0\nstream_max_retries = 0\n'
                f"[projects.{json.dumps(self.work)}]\ntrust_level = \"trusted\"\n"
            )
        self.env = {"HOME": base, "CODEX_HOME": self.home, "PATH": os.environ["PATH"],
                    "LANG": "C.UTF-8", "SHELL": "/bin/bash", "USER": "riley",
                    "TERM": "xterm-256color"}
        self.process = subprocess.Popen([program, "app-server"], cwd=self.work, env=self.env,
                                        stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, text=True)
        self.lines, self.inbox, self.next = [], queue.Queue(), 0
        self.began = time.time()
        threading.Thread(target=self.read, daemon=True).start()

    def note(self, side, message):
        self.lines.append({"at": round((time.time() - self.began) * 1000), "from": side,
                           "message": message})

    def read(self):
        for line in self.process.stdout:
            message = json.loads(line)
            self.note("server", message)
            self.inbox.put(message)

    def send(self, message, side="screen"):
        self.note(side, message)
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()

    def until(self, check, seconds=30):
        """What the server says next that fits. Everything before it is only written down."""
        end = time.time() + seconds
        while True:
            try:
                message = self.inbox.get(timeout=max(0.1, end - time.time()))
            except queue.Empty:
                print(*map(json.dumps, self.lines[-25:]), sep="\n")
                raise
            if check(message):
                return message

    def call(self, method, params, side="screen"):
        self.next += 1
        self.send({"id": self.next, "method": method, "params": params}, side)
        return self.until(lambda m: m.get("id") == self.next and "method" not in m)

    def says(self, method):
        return self.until(lambda m: m.get("method") == method)

    def ends(self, status="completed"):
        turn = self.says("turn/completed")["params"]["turn"]
        assert turn["status"] == status, turn

    def scene(self, name):
        """Writes down what was said since the last scene, without anything of this computer."""
        self.settle()
        for line in self.lines:
            self.tidy(line["message"])
        text = "".join(json.dumps(line) + "\n" for line in self.lines)
        # The longer one first: it is in the shorter one on macOS.
        for path in sorted({self.base, os.path.realpath(self.base)}, key=len, reverse=True):
            text = text.replace(path, "/home/riley")
        assert socket.gethostname() not in text, "the name of this computer is in it"
        with open(os.path.join(OUT, name + ".jsonl"), "w") as file:
            file.write(text)
        print(f"{name}: {len(self.lines)} messages", flush=True)
        self.lines, self.began = [], time.time()

    def tidy(self, message):
        params, result = message.get("params") or {}, message.get("result") or {}
        if "installationId" in params:
            params["installationId"] = "00000000-0000-4000-8000-000000000000"
            params["serverName"] = "computer"
        if "userAgent" in result:
            result["userAgent"] = "codex-tui/0.180.0"
        for entry in result.get("data") or []:
            if "skills" in entry:
                entry["skills"] = entry["skills"][:2]
                for skill in entry["skills"]:
                    skill["description"] = f"The skill {skill['name']}."
        if "Invalid request" in str(message.get("error")):
            message["error"]["message"] = message["error"]["message"].split(", expected")[0]

    def settle(self, quiet=1.5):
        while True:
            try:
                self.inbox.get(timeout=quiet)
            except queue.Empty:
                return

    def turn(self, thread, text):
        params = {"threadId": thread, "clientUserMessageId": f"said-{self.next}",
                  "input": [{"type": "text", "text": text, "text_elements": []}]}
        return self.call("turn/start", params)["result"]["turn"]["id"]


def record(program, base):
    codex = Codex(program, base)
    codex.send({"id": "kr-ready", "method": "thread/loaded/list", "params": {}}, "main")
    codex.until(lambda m: m.get("id") == "kr-ready")
    info = {"name": "codex-tui", "title": None, "version": "0.180.0"}
    codex.call("initialize", {"clientInfo": info, "capabilities": {"experimentalApi": True}})
    codex.send({"method": "initialized"})
    codex.call("config/read", {"cwd": codex.work, "includeLayers": False})
    codex.call("account/read", {"refreshToken": False})
    codex.call("model/list", {})
    codex.call("skills/list", {"cwds": [codex.work]})
    # As KalaReach turns the question tool on.
    config = {"features.default_mode_request_user_input": True,
              "tools.update_plan.enabled": True,
              "suppress_unstable_features_warning": True}
    started = codex.call("thread/start", {"cwd": codex.work, "config": config})
    thread = started["result"]["thread"]["id"]
    codex.scene("open")

    codex.turn(thread, "do say These are some words in several pieces.")
    codex.ends()
    codex.scene("talk")

    codex.turn(thread, "do run printf 'one\\ntwo\\n'; sleep 1; echo three")
    codex.ends()
    codex.scene("run")

    codex.turn(thread, "do ask touch allowed.txt")
    asked = codex.until(lambda m: "id" in m and "method" in m)
    codex.send({"id": asked["id"], "result": {"decision": "accept"}})
    codex.ends()
    codex.scene("command-allowed")

    codex.turn(thread, "do ask touch declined.txt")
    asked = codex.until(lambda m: "id" in m and "method" in m)
    codex.send({"id": asked["id"], "result": {"decision": "decline"}})
    codex.ends()
    codex.scene("command-declined")

    codex.turn(thread, "do ask touch cancelled.txt")
    asked = codex.until(lambda m: "id" in m and "method" in m)
    codex.send({"id": asked["id"], "result": {"decision": "cancel"}})
    codex.ends("interrupted")
    codex.scene("command-cancelled")

    turn = codex.turn(thread, "do ask touch stopped.txt")
    codex.until(lambda m: "id" in m and "method" in m)
    codex.call("turn/interrupt", {"threadId": thread, "turnId": turn})
    codex.ends("interrupted")
    codex.scene("interrupt-asked")

    codex.call("thread/settings/update", {"threadId": thread, "approvalPolicy": "untrusted",
                                          "sandboxPolicy": {"type": "readOnly"}})
    codex.turn(thread, "do edit note.txt HELLO")
    asked = codex.until(lambda m: "id" in m and "method" in m)
    codex.send({"id": asked["id"], "result": {"decision": "accept"}})
    codex.ends()
    codex.turn(thread, "do edit other.txt HELLO")
    asked = codex.until(lambda m: "id" in m and "method" in m)
    codex.send({"id": asked["id"], "result": {"decision": "decline"}})
    codex.ends()
    settings = {key: started["result"][key] for key in ("approvalPolicy", "approvalsReviewer")}
    codex.call("thread/settings/update", {"threadId": thread, **settings,
                                          "sandboxPolicy": started["result"]["sandbox"]})
    codex.scene("edit")

    codex.turn(thread, "do question Which fruit? Apple | Pear")
    asked = codex.until(lambda m: "id" in m and "method" in m)
    question = asked["params"]["questions"][0]["id"]
    codex.send({"id": asked["id"], "result": {"answers": {question: {"answers": ["Pear"]}}}})
    codex.ends()
    codex.scene("question")

    codex.turn(thread, "do plan Look at it | Change it")
    codex.ends()
    codex.scene("plan")

    turn = codex.turn(thread, "do wait 3000\ndo say Late.")
    codex.says("turn/started")
    steer = {"threadId": thread, "expectedTurnId": turn, "clientUserMessageId": "said-between",
             "input": [{"type": "text", "text": "do say Steered.", "text_elements": []}]}
    codex.call("turn/steer", steer)
    codex.ends()
    codex.scene("steer")

    turn = codex.turn(thread, "do wait 3000\ndo say Late.")
    time.sleep(1)
    codex.call("turn/steer", {**steer, "expectedTurnId": turn})
    codex.ends()
    codex.scene("steer-late")

    turn = codex.turn(thread, "do run sleep 3\ndo say Late.")
    time.sleep(1)
    codex.call("turn/steer", {**steer, "expectedTurnId": turn})
    codex.ends()
    codex.scene("steer-command")

    turn = codex.turn(thread, "do run sleep 20")
    codex.says("item/started")
    codex.until(lambda m: m.get("method") == "item/started"
                and m["params"]["item"]["type"] == "commandExecution")
    codex.call("turn/interrupt", {"threadId": thread, "turnId": turn})
    codex.ends("interrupted")
    codex.scene("interrupt")

    codex.turn(thread, "do run sleep 4")
    codex.says("turn/started")
    queued = {"threadId": thread, "submission": {"type": "text"}}
    for text in ("do say Queued.", "do say Never."):
        queued = {"threadId": thread, "clientUserMessageId": "queued-" + text[7],
                  "input": [{"type": "text", "text": text, "text_elements": []}]}
        added = codex.call("thread/queue/add", queued, "main")
    listed = codex.call("thread/queue/list", {"threadId": thread, "limit": 100}, "main")
    last = (listed.get("result") or {}).get("data") or [{}]
    codex.call("thread/queue/delete",
               {"threadId": thread, "queuedSubmissionId": last[-1].get("id")}, "main")
    codex.ends()
    codex.ends()
    codex.scene("queue")

    listed = codex.call("thread/items/list", {"threadId": thread, "limit": 5,
                                              "sortDirection": "desc"}, "main")
    if (listed.get("result") or {}).get("nextCursor"):
        codex.call("thread/items/list", {"threadId": thread, "limit": 5, "sortDirection": "desc",
                                         "cursor": listed["result"]["nextCursor"]}, "main")
    codex.call("thread/read", {"threadId": thread}, "main")
    codex.call("thread/list", {"limit": 10, "cwd": codex.work}, "main")
    codex.call("thread/backgroundTerminals/clean", {"threadId": thread}, "main")
    codex.call("no/such/method", {}, "main")
    codex.call("thread/items/list", {"threadId": "00000000-0000-7000-8000-000000000000"}, "main")
    codex.scene("main")

    codex.call("thread/compact/start", {"threadId": thread})
    codex.ends()
    codex.scene("compact")

    codex.call("thread/resume", {"threadId": thread})
    codex.call("thread/fork", {"threadId": thread})
    codex.scene("again")

    nobody = "00000000-0000-7000-8000-000000000000"
    words = [{"type": "text", "text": "do say Nothing.", "text_elements": []}]
    codex.call("initialize", {"clientInfo": info, "capabilities": {"experimentalApi": True}})
    codex.call("turn/steer", {"threadId": thread, "expectedTurnId": nobody, "input": words})
    codex.call("turn/interrupt", {"threadId": thread, "turnId": nobody})
    codex.call("turn/start", {"threadId": nobody, "input": words})
    codex.call("thread/read", {"threadId": nobody})
    codex.call("thread/resume", {"threadId": nobody})
    codex.call("thread/queue/delete", {"threadId": thread, "queuedSubmissionId": nobody})
    codex.send({"id": 0, "result": {"decision": "accept"}})
    codex.scene("errors")

    codex.turn(thread, "do wait 3000\ndo say Late.")
    turn = codex.says("turn/started")["params"]["turn"]["id"]
    codex.call("turn/steer", {"threadId": thread, "expectedTurnId": nobody, "input": words})
    codex.turn(thread, "do say From a second start.")
    codex.ends()
    codex.call("thread/queue/add", {"threadId": thread, "input": words}, "main")
    codex.call("thread/queue/add", {"threadId": thread, "clientUserMessageId": "queued-idle",
                                    "input": words}, "main")
    codex.ends()
    codex.scene("overlap")

    subprocess.run(["git", "init", "-q", codex.work], check=True)
    codex.call("review/start", {"threadId": thread, "target": {"type": "uncommittedChanges"}})
    codex.ends()
    codex.scene("review")

    codex.turn(thread, "do fail")
    codex.ends("failed")
    codex.scene("failed")

    codex.process.stdin.close()
    codex.process.wait(20)
    codex.model.shutdown()


if __name__ == "__main__":
    os.makedirs(OUT, exist_ok=True)
    folder = tempfile.mkdtemp(prefix="record-")
    try:
        record(os.path.abspath(sys.argv[1]), folder)
    finally:
        shutil.rmtree(folder, ignore_errors=True)

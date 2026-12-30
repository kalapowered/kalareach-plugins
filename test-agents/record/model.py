# SPDX-License-Identifier: Apache-2.0
"""A model that does what the last message says, for recordings of the real agents without an
account. It takes the same steps as the test agents, see `../src/script.rs`."""

import http.server
import json
import re
import threading
import time


def words(item):
    parts = item.get("content") or []
    if isinstance(parts, str):
        return parts
    return "".join(part.get("text", "") for part in parts if isinstance(part, dict))


def steps(text):
    found = [line.strip()[3:] for line in text.splitlines() if line.strip().startswith("do ")]
    return found or ["say You said: " + text.strip()]


class Model(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_GET(self):
        body = b'{"object":"list","data":[],"models":[]}'
        self.send_response(200)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        asked = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}")
        said = [words(item) for item in asked.get("input") or asked.get("messages") or []
                if item.get("role") == "user"]
        if said and steps(said[-1])[0] == "fail":
            return self.send_error(500)
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("connection", "close")
        self.end_headers()
        self.close_connection = True
        try:
            (self.for_opencode if self.path.endswith("chat/completions") else self.for_codex)(asked)
        except OSError:
            pass  # stopped by the person

    def data(self, value, kind=None):
        head = f"event: {kind}\n" if kind else ""
        text = value if isinstance(value, str) else json.dumps(value)
        self.wfile.write(f"{head}data: {text}\n\n".encode())
        self.wfile.flush()

    def next_step(self, said, done):
        """The step that is due after `done` tools have run since the message."""
        due = steps(said)
        return due[done] if done < len(due) else None

    # ------------------------------------------------------------------ Codex

    def for_codex(self, asked):
        said, done, chosen = "", 0, None
        for item in asked.get("input", []):
            if item.get("role") == "user":
                said, done = words(item), 0
            elif "output" in item:
                done += 1
                chosen = re.search(r'answers\\*"\s*:\s*\[\\*"([^"\\]*)', json.dumps(item["output"]))
        number = f"m{time.time_ns()}"

        def event(kind, **more):
            self.data({"type": kind, **more}, kind)

        event("response.created", response={"id": number})
        step = self.next_step(said, done)
        while step and step.startswith("wait "):
            time.sleep(int(step[5:]) / 1000)
            done += 1
            step = self.next_step(said, done)
        if step is None:
            step = f"say You chose: {chosen[1]}." if chosen else "say Done."
        word, _, rest = step.partition(" ")
        if word == "say":
            message = {"type": "message", "role": "assistant", "id": number, "content": []}
            event("response.output_item.added", output_index=0, item=message)
            for piece in re.findall(r"\S+\s*", rest):
                event("response.output_text.delta", item_id=number, output_index=0, content_index=0,
                      delta=piece)
            message = {**message, "content": [{"type": "output_text", "text": rest}]}
            event("response.output_item.done", output_index=0, item=message)
        else:
            event("response.output_item.done", output_index=0,
                  item=self.tool(asked, number, word, rest))
        usage = {"input_tokens": 1, "input_tokens_details": None, "output_tokens": 1,
                 "output_tokens_details": None, "total_tokens": 2}
        event("response.completed", response={"id": number, "usage": usage})

    def tool(self, asked, number, word, rest):
        call = {"id": number, "call_id": "c" + number}
        names = {tool.get("name") or tool.get("type") for tool in asked.get("tools", [])}
        if word == "edit":
            path, _, line = rest.partition(" ")
            name = "apply_patch"
            args = f"*** Begin Patch\n*** Add File: {path}\n+{line}\n*** End Patch\n"
        elif word == "plan":
            name = "update_plan"
            args = {"plan": [{"step": step.strip(), "status": "pending" if at else "in_progress"}
                             for at, step in enumerate(rest.split("|"))]}
        elif word == "question":
            text, _, choices = rest.partition("? ")
            name = "request_user_input"
            options = [{"label": one.strip(), "description": ""} for one in choices.split("|")]
            args = {"questions": [{"id": "q1", "header": "Question", "question": text + "?",
                                   "options": options}]}
        else:
            name = "exec_command"
            args = {"cmd": rest, "yield_time_ms": 10000}
            if word == "ask":
                args["sandbox_permissions"] = "require_escalated"
                args["justification"] = "The test wants to be asked."
        if "exec" in names and name not in names:
            code = f"const r = await tools.{name}({json.dumps(args)}); text(JSON.stringify(r));"
            return {"type": "custom_tool_call", "name": "exec", "input": code, **call}
        if name == "apply_patch":
            return {"type": "custom_tool_call", "name": name, "input": args, **call}
        return {"type": "function_call", "name": name, "arguments": json.dumps(args), **call}


def serve():
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Model)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server

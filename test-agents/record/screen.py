#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Records what the real Codex screen and the real `codex app-server` say to each other.

    record/screen.py path/to/codex [path/to/another/codex [folder]]

It needs tmux. The pictures of the terminal go beside the messages, as text. With another codex, the
first is the server and the other the screen, which shows whether a test agent fits the real one.
"""

import base64
import hashlib
import json
import os
import shutil
import socket
import struct
import subprocess
import sys
import tempfile
import threading
import time

import codex


class Socket:
    """The server's end of a WebSocket, as far as Codex uses it."""

    def __init__(self, stream):
        self.stream, self.lock = stream.makefile("rwb"), threading.Lock()
        key = None
        while (line := self.stream.readline().strip()):
            name, _, value = line.decode().partition(": ")
            if name.lower() == "sec-websocket-key":
                key = value
        digest = hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()
        self.stream.write(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\n"
                          b"Connection: Upgrade\r\nSec-WebSocket-Accept: "
                          + base64.b64encode(digest) + b"\r\n\r\n")
        self.stream.flush()

    def receive(self):
        """The next message, or None once it is closed."""
        text = b""
        while len(head := self.stream.read(2)) == 2:
            length = head[1] & 127
            if length > 125:
                size, kind = (2, ">H") if length == 126 else (8, ">Q")
                length = struct.unpack(kind, self.stream.read(size))[0]
            mask = self.stream.read(4)
            piece = self.stream.read(length)
            piece = bytes(byte ^ mask[at % 4] for at, byte in enumerate(piece))
            if head[0] & 15 == 8:
                return None
            if head[0] & 15 == 9:
                self.send(piece, 10)
            elif head[0] & 15 < 3:
                text += piece
                if head[0] & 128:
                    return text.decode()
        return None

    def send(self, data, kind=1):
        size = len(data)
        head = bytes([128 | kind]) + (bytes([size]) if size < 126 else struct.pack(">BH", 126, size)
                                      if size < 65536 else struct.pack(">BQ", 127, size))
        with self.lock:
            self.stream.write(head + data)
            self.stream.flush()


class Tap(codex.Codex):
    def __init__(self, program, screen, base):
        self.screen = self.hello = None
        # KalaReach turns the question tool on for each conversation.
        super().__init__(program, base, "suppress_unstable_features_warning = true\n"
                                        "features.default_mode_request_user_input = true\n")
        self.program, self.path = screen, os.path.join(base, "s")
        self.listener = socket.socket(socket.AF_UNIX)
        self.listener.bind(self.path)
        self.listener.listen()
        threading.Thread(target=self.accept, daemon=True).start()
        self.tmux = ["tmux", "-L", os.path.basename(base), "-f", "/dev/null"]
        self.start("new-session", "-d", "-x", "100", "-y", "32", "-s", "s")
        subprocess.run([*self.tmux, "set", "-g", "remain-on-exit", "on"], check=True)

    def start(self, *how, more=()):
        subprocess.run([*self.tmux, *how, self.program, "--remote", "unix://" + self.path,
                        "-C", self.work, *more], cwd=self.work, env=self.env, check=True)

    def accept(self):
        while True:
            stream, _ = self.listener.accept()
            self.screen = Socket(stream)
            while (text := self.screen.receive()) is not None:
                message = json.loads(text)
                # The server takes this only once, and a second screen gets the first answer.
                if message.get("method") == "initialize" and self.hello:
                    self.screen.send(json.dumps({"id": message["id"], "result": self.hello})
                                     .encode())
                else:
                    self.send(message)

    def note(self, side, message):
        super().note(side, message)
        if "userAgent" in (message.get("result") or {}):
            self.hello = message["result"]
        if side == "server" and self.screen:
            self.screen.send(json.dumps(message).encode())

    def picture(self, name):
        time.sleep(1.5)
        text = subprocess.run([*self.tmux, "capture-pane", "-p"], capture_output=True, text=True,
                              check=True).stdout
        text = text.replace(self.base, "/home/riley")
        with open(os.path.join(codex.OUT, name + ".txt"), "w") as file:
            file.write(text.rstrip() + "\n")
        print(text.rstrip(), flush=True)

    def type(self, text, *keys):
        subprocess.run([*self.tmux, "send-keys", "-l", text], check=True)
        time.sleep(0.5)
        for key in keys or ("Enter",):
            subprocess.run([*self.tmux, "send-keys", key], check=True)


def record(program, screen, base):
    tap = Tap(program, screen, base)
    try:
        thread = tap.says("thread/started")["params"]["thread"]["id"]
        tap.picture("screen-open")
        tap.scene("screen-open")
        tap.type("do say Hello there.")
        tap.ends()
        tap.picture("screen-talk")
        tap.scene("screen-talk")
        tap.type("do ask touch allowed.txt")
        tap.until(lambda m: "id" in m and "method" in m)
        tap.picture("screen-asks")
        tap.type("y", "")
        tap.ends()
        tap.picture("screen-allowed")
        tap.scene("screen-command")
        tap.type("do question Which fruit? Apple | Pear")
        tap.until(lambda m: "id" in m and "method" in m)
        tap.picture("screen-question")
        tap.type("2", "")
        tap.ends()
        tap.scene("screen-question")
        tap.type("/quit")
        tap.picture("screen-left")
        tap.scene("screen-quit")
        tap.start("respawn-pane", "-k", more=["resume", thread])
        tap.picture("screen-resumed")
        tap.scene("screen-resumed")
    finally:
        subprocess.run([*tap.tmux, "kill-server"], check=False)
        tap.process.stdin.close()


if __name__ == "__main__":
    words = [os.path.abspath(word) for word in sys.argv[1:]]
    codex.OUT = words[2] if len(words) > 2 else codex.OUT
    os.makedirs(codex.OUT, exist_ok=True)
    folder = tempfile.mkdtemp(prefix="rec-")
    try:
        record(words[0], words[1] if len(words) > 1 else words[0], folder)
    finally:
        shutil.rmtree(folder, ignore_errors=True)

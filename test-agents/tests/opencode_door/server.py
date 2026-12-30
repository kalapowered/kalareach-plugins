#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Stands for OpenCode: answers as its server does, and writes down which requests it got."""

import http.server
import json
import sys
import threading


class Server(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_GET(self):
        print(self.command, self.path, file=log, flush=True)
        self.send_response(200)
        if self.path != "/api/event":
            body = json.dumps({"version": "2.7.0"}).encode()
            self.send_header("content-type", "application/json")
            self.send_header("content-length", str(len(body)))
            self.end_headers()
            return self.wfile.write(body)
        self.send_header("content-type", "text/event-stream")
        self.send_header("transfer-encoding", "chunked")
        self.end_headers()
        for kind in ("one", "two", "three"):
            # In two pieces, as they may well come.
            for piece in (f'data: {{"type":"{kind}",', f'"data":"{kind}"}}\n\n'):
                self.wfile.write(f"{len(piece):x}\r\n{piece}\r\n".encode())
                self.wfile.flush()
        self.rfile.read(1)

    def do_POST(self):
        self.rfile.read(int(self.headers["content-length"]))
        self.do_GET()


log = open("requests", "a")
server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Server)
server.daemon_threads = True
threading.Thread(target=server.serve_forever, daemon=True).start()
print(json.dumps({"url": f"http://127.0.0.1:{server.server_port}"}), flush=True)
sys.stdin.read()

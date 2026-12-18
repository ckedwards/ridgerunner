#!/usr/bin/env python3
"""Reads the agent's page's console through WebDriver BiDi, the one thing in
the design's tool list that classic WebDriver can't do.

Start the app with --webdriver <port> first, then:
  python3 checks/console.py [port]

Opens a session with a BiDi socket, subscribes to log.entryAdded, loads a
page that logs, warns and throws, and prints what arrives.
"""

import base64
import json
import os
import socket
import struct
import sys
import time
import urllib.parse
import urllib.request

port = int(sys.argv[1]) if len(sys.argv) > 1 else 4444
base = f"http://127.0.0.1:{port}"


def call(method, path, body=None):
    data = json.dumps(body).encode() if body is not None else None
    request = urllib.request.Request(base + path, data=data, method=method,
                                     headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=60) as response:
        return json.loads(response.read())["value"]


class WebSocket:
    """Just enough of RFC 6455 for text frames on localhost."""

    def __init__(self, url):
        parts = urllib.parse.urlparse(url)
        self.socket = socket.create_connection((parts.hostname, parts.port))
        key = base64.b64encode(os.urandom(16)).decode()
        self.socket.sendall((f"GET {parts.path} HTTP/1.1\r\nHost: {parts.netloc}\r\nUpgrade: websocket\r\n"
                             f"Connection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode())
        response = b""
        while b"\r\n\r\n" not in response:
            response += self.socket.recv(1)
        assert b" 101 " in response.split(b"\r\n")[0], response

    def send(self, message):
        payload = json.dumps(message).encode()
        mask = os.urandom(4)
        header = bytes([0x81])
        if len(payload) < 126:
            header += bytes([0x80 | len(payload)])
        else:
            header += bytes([0x80 | 126]) + struct.pack(">H", len(payload))
        self.socket.sendall(header + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(payload)))

    def exactly(self, n):
        data = b""
        while len(data) < n:
            data += self.socket.recv(n - len(data))
        return data

    def receive(self, timeout):
        self.socket.settimeout(timeout)
        first, second = self.exactly(2)
        length = second & 0x7F
        if length == 126:
            length = struct.unpack(">H", self.exactly(2))[0]
        elif length == 127:
            length = struct.unpack(">Q", self.exactly(8))[0]
        return json.loads(self.exactly(length))


started = time.monotonic()
session = call("POST", "/session", {"capabilities": {"alwaysMatch": {"webSocketUrl": True}}})
url = session["capabilities"].get("webSocketUrl")
print("webSocketUrl:", url)
s = f"/session/{session['sessionId']}"
try:
    ws = WebSocket(url)
    ws.send({"id": 1, "method": "session.subscribe", "params": {"events": ["log.entryAdded"]}})
    page = """<!doctype html><title>Console check</title><script>
console.log("hello", 42); console.warn("careful"); setTimeout(() => { throw new Error("boom") }, 10);
</script>"""
    call("POST", f"{s}/url", {"url": "data:text/html," + urllib.parse.quote(page)})
    entries = []
    deadline = time.monotonic() + 5
    while time.monotonic() < deadline and len(entries) < 3:
        try:
            message = ws.receive(deadline - time.monotonic())
        except socket.timeout:
            break
        if message.get("method") == "log.entryAdded":
            p = message["params"]
            entries.append((p.get("level"), p.get("type"), p.get("text")))
            print("log:", entries[-1])
        elif "id" in message:
            print("reply:", json.dumps(message)[:120])
    print(f"{len(entries)} entries in {(time.monotonic() - started) * 1000:.0f} ms")
finally:
    call("DELETE", s)

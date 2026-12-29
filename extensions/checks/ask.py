"""Asks a running helper for a handoff, as the app does (src/link.rs), and
prints each answer's type, then the cookies' names: `ask.py <socket> <url>
[cancel-after-tab]`."""

import json
import socket
import struct
import sys


def send(s, m):
    body = json.dumps(m).encode()
    s.sendall(struct.pack("=I", len(body)) + body)


def read(s):
    head = b""
    while len(head) < 4:
        chunk = s.recv(4 - len(head))
        if not chunk:
            return None
        head += chunk
    (n,) = struct.unpack("=I", head)
    body = b""
    while len(body) < n:
        body += s.recv(n - len(body))
    return json.loads(body)


path, url = sys.argv[1], sys.argv[2]
cancel = len(sys.argv) > 3
s = socket.socket(socket.AF_UNIX)
s.settimeout(60)
s.connect(path)
host = url.split("/")[2]
send(s, {"type": "ask", "url": url, "check": url, "sites": [host]})
while True:
    m = read(s)
    if m is None:
        print("closed")
        break
    print(m["type"], end="")
    if m["type"] == "cookies":
        print(" " + " ".join(sorted(c["name"] for c in m["cookies"])))
        break
    if m["type"] == "failed":
        print(" " + m.get("reason", "") + ": " + m.get("error", ""))
        break
    print()
    if cancel and m["type"] in ("tab", "access"):
        send(s, {"type": "cancel"})
        print("cancelled")
        break

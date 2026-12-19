#!/usr/bin/env python3
"""WebDriver's "ladybird": installed under that name beside Ladybird's WebDriver
(ladybird-driver), which starts it as its browser.

WebDriver starts a browser for each session, with the arguments that connect
it back to WebDriver. This starts the spike's Ladybird host with those
arguments instead, its socket connected to the running spike app, so the
session's page is drawn in the app and driven by WebDriver. The app passes
the socket's path and the host's through WebDriver's environment.

RIDGE_SPIKE_SHIM_LOG=<file> appends WebDriver's arguments and the host's
stderr to that file, for when a session fails to start.
"""

import os
import socket
import sys

app = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
app.connect(os.environ["RIDGE_SPIKE_SOCKET"])
if app.fileno() != 3:
    os.dup2(app.fileno(), 3)
# The socket may be fd 3 already, where dup2 changes nothing: it would still
# close on exec.
os.set_inheritable(3, True)
host = os.environ["RIDGE_SPIKE_HOST"]
if os.environ.get("RIDGE_SPIKE_SHIM_LOG"):
    log = os.open(os.environ["RIDGE_SPIKE_SHIM_LOG"], os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600)
    os.write(log, (" ".join(sys.argv) + "\n").encode())
    os.dup2(log, 2)
# The app makes the page; the initial about:blank would be a second one.
arguments = [a for a in sys.argv[1:] if a != "about:blank"]
os.execv(host, [host, "--zgx-socket", "3", *arguments])

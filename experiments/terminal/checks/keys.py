#!/usr/bin/env python3
"""Show the bytes each keypress sends. Run inside the spike, press keys,
press ctrl-d twice to quit.

  keys.py           legacy encoding
  keys.py kitty     Kitty keyboard protocol, flags 1 (disambiguate) and
                    2 (report event types)
  keys.py mouse     SGR mouse reporting, any-event tracking
"""
import os, sys, termios, tty

mode = sys.argv[1] if len(sys.argv) > 1 else "legacy"
fd = sys.stdin.fileno()
old = termios.tcgetattr(fd)
tty.setraw(fd)
out = sys.stdout
if mode == "kitty":
    out.write("\x1b[>3u")
elif mode == "mouse":
    out.write("\x1b[?1003h\x1b[?1006h")
out.write(f"[{mode}] waiting for keys; ctrl-d twice quits\r\n")
out.flush()
eots = 0
try:
    while True:
        data = os.read(fd, 1024)
        eots = eots + 1 if data in (b"\x04", b"\x1b[100;5u") else 0
        out.write(repr(data)[2:-1] + "\r\n")
        out.flush()
        if eots == 2:
            break
finally:
    out.write("\x1b[<u\x1b[?1003l\x1b[?1006l")
    termios.tcsetattr(fd, termios.TCSADRAIN, old)

#!/usr/bin/env python3
"""Run a command; print its wall time and peak resident memory to stderr.
Usage: timed.py <label> <command> [args...]"""
import os, subprocess, sys, time
label, cmd = sys.argv[1], sys.argv[2:]
start = time.monotonic()
proc = subprocess.Popen(cmd)
_, _, usage = os.wait4(proc.pid, 0)
wall = time.monotonic() - start
print(f"{label}: {wall:.2f} s wall, max rss {usage.ru_maxrss / 1024:.0f} MiB, "
      f"cpu {usage.ru_utime + usage.ru_stime:.2f} s", file=sys.stderr)

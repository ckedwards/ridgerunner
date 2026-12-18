#!/usr/bin/env python3
"""The memory and CPU of the app and every process under it (the Ladybird
host and its helpers), WebDriver's left out.

  python3 checks/cost.py <app pid> [seconds]

Prints each process's PSS (its share of the memory it maps), the total, and
the CPU all of them used over the interval, as a share of one core.
"""

import os
import sys
import time

root = int(sys.argv[1])
seconds = float(sys.argv[2]) if len(sys.argv) > 2 else 30
tick = os.sysconf("SC_CLK_TCK")


def tree(pid):
    found = [pid]
    for child in open(f"/proc/{pid}/task/{pid}/children").read().split():
        found += tree(int(child))
    return found


def name(pid):
    return open(f"/proc/{pid}/comm").read().strip()


def pss(pid):
    for line in open(f"/proc/{pid}/smaps_rollup"):
        if line.startswith("Pss:"):
            return int(line.split()[1])
    return 0


def cpu(pid):
    fields = open(f"/proc/{pid}/stat").read().rsplit(")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


pids = [p for p in tree(root) if name(p) != "WebDriver"]
total = 0
for p in pids:
    kb = pss(p)
    total += kb
    print(f"{name(p):18} {p:8} {kb / 1024:8.1f} MiB")
print(f"{'total':27} {total / 1024:8.1f} MiB")

before = {p: cpu(p) for p in pids}
time.sleep(seconds)
used = sum(cpu(p) - before[p] for p in pids if os.path.exists(f"/proc/{p}"))
print(f"CPU over {seconds:.0f} s: {used / tick / seconds * 100:.2f}% of a core")

#!/usr/bin/env bash
# Idle cost of one process: resident memory, and CPU time over a window.
# Usage: idle.sh <pid> [seconds]
pid=$1 secs=${2:-30}
ticks() { awk '{print $14 + $15}' "/proc/$pid/stat"; }
hz=$(getconf CLK_TCK)
t0=$(ticks); sleep "$secs"; t1=$(ticks)
rss=$(awk '/VmRSS/ {print $2}' "/proc/$pid/status")
pss=$(awk '/^Pss:/ {s += $2} END {print s}' "/proc/$pid/smaps_rollup")
threads=$(awk '/Threads/ {print $2}' "/proc/$pid/status")
awk -v d=$((t1 - t0)) -v hz="$hz" -v s="$secs" -v rss="$rss" -v pss="$pss" -v th="$threads" \
  'BEGIN { printf "cpu %.2f%% (%d ticks in %ds)  rss %.1f MiB  pss %.1f MiB  threads %d\n", 100 * d / hz / s, d, s, rss / 1024, pss / 1024, th }'

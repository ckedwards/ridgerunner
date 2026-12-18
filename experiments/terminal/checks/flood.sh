#!/usr/bin/env bash
# Output for throughput runs: plain numbers, then styled lines.
case "$1" in
  plain) seq 1 5000000 ;;
  styled) yes $'\e[1;32mok\e[0m \e[38;2;200;120;50mtruecolour\e[0m ── 日本語 😀 \e[4munderlined\e[0m plain text to fill the row' | head -n 400000 ;;
esac

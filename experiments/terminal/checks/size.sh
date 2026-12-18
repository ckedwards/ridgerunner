#!/usr/bin/env bash
# Prints the terminal's size, and a ruler across its full width, whenever
# it changes. Resize the window and watch the ruler fit the new width.
show() {
  read -r rows cols < <(stty size)
  printf '\e[2J\e[H%sx%s (cols x rows)\n' "$cols" "$rows"
  for ((i = 1; i <= cols; i++)); do printf '%d' $((i % 10)); done
  printf '\e[%d;1Hbottom row' "$rows"
}
trap show WINCH
show
while :; do sleep 1; done

#!/usr/bin/env bash
# Walks through the scrollback checks one step at a time. Run it inside the
# spike:
#
#   mise exec -- cargo run --release -- bash checks/scrollback.sh
#
# Each step prints something, says what to look for, and waits for Enter.
# Note what you see at each step; nothing here can see the screen.

set -u
e=$'\e'
limit=10000 # SCROLLBACK_LINES in src/main.rs
read -r rows cols < <(stty size)

step() {
  printf '\n%s[1;33m── %s ──%s[0m\n' "$e" "$1" "$e"
}
look() {
  printf '%s[36m%s%s[0m\n' "$e" "$1" "$e"
}
wait_enter() {
  printf '%s[2m[Enter to go on]%s[0m ' "$e" "$e"
  read -r _
}
# A numbered line, styled so a lost colour or a broken wide character shows.
line() {
  local n=$1 extra=""
  ((n % 10 == 0)) && extra=" ${e}[1;32mevery tenth${e}[0m"
  ((n % 25 == 0)) && extra="$extra 日本語 😀"
  printf 'L%05d │ line %d of %d%s\n' "$n" "$n" "$2" "$extra"
}

step "1. Scrolling back"
for ((i = 1; i <= 200; i++)); do line "$i" 200; done
look "Scroll up with the wheel or touchpad, all the way to the top."
look "  · The first line is L00001, the numbers run in order, none missing or doubled."
look "  · Every tenth line is green, and every 25th has 日本語 😀 drawn whole."
look "  · Scrolling is smooth, and a touchpad scrolls by small amounts, not jumps."
look "Then press Enter while scrolled up: the view should jump back to the bottom."
wait_enter

step "2. The scrollback limit ($limit lines)"
total=12000
for ((i = 1; i <= total; i++)); do line "$i" "$total"; done
oldest=$((total - limit - rows + 1))
look "Scroll to the very top (scrolling fast is fine)."
look "  · The oldest line left should be near L$(printf '%05d' "$oldest"): $limit lines of"
look "    scrollback plus the $rows on screen. libghostty trims by memory pages, so"
look "    a few hundred lines either way is fine; L00001 still being there is not."
look "  · Getting there and back stays quick."
wait_enter

step "3. Scrolled up while output keeps coming"
look "For 15 seconds a line appears every 0.2 s. Scroll up a little while it runs."
look "  · Note whether the view stays where you put it or jumps to the bottom on"
look "    each new line. Staying put is what Ghostty does."
look "  · Then scroll back down: no lines are missing."
wait_enter
for ((i = 1; i <= 75; i++)); do
  printf 'S%03d │ streamed while you scroll\n' "$i"
  sleep 0.2
done
wait_enter

step "4. Long lines and resizing"
long=""
for ((i = 1; i <= 3 * cols / 10 + 1; i++)); do long+="$(printf '%-9s|' "w$i")"; done
for n in 1 2 3; do printf 'WRAP%d %s END%d\n' "$n" "$long" "$n"; done
look "Three lines, each about three screens wide, wrapped onto several rows."
look "  · Make the window narrower, then wider. The wrapped lines rewrap to fit,"
look "    with nothing cut off: each runs from WRAPn to ENDn with w1, w2, … in order."
look "  · Scroll up into steps 1–3 after resizing: older lines rewrap too."
wait_enter

step "5. The alternate screen"
look "Full-screen programs (an agent, vim, less) draw on a second screen that"
look "must not end up in the scrollback. Press Enter to switch to it."
wait_enter
tput smcup
printf '%s[2J%s[H' "$e" "$e"
for ((i = 1; i < rows; i++)); do printf 'ALT %03d · this is the alternate screen\n' "$i"; done
printf 'Scrolling here should not reveal the normal screen. Press Enter to leave.'
read -r _
tput rmcup
look "Back on the normal screen."
look "  · Steps 1–4 are back as they were."
look "  · Scrolling up shows no ALT lines anywhere."
wait_enter

step "6. Selecting in the scrollback"
look "Scroll up to any L line, select it from L to the end of the line (drag, or"
look "triple-click), press Ctrl+Shift+C, scroll down, and paste it here with"
look "Ctrl+Shift+V, then Enter. Middle-click works too, without the copy."
printf '> '
read -r pasted
if [[ $pasted =~ ^L([0-9]{5})\ │\ line\ ([0-9]+)\ of ]] && ((10#${BASH_REMATCH[1]} == BASH_REMATCH[2])); then
  printf '%s[32mok:%s[0m got line %d back intact\n' "$e" "$e" "$((10#${BASH_REMATCH[1]}))"
else
  printf '%s[31mnot an L line as printed:%s[0m %q\n' "$e" "$e" "$pasted"
fi

step "Done"
look "Tell Claude what you saw at each step."

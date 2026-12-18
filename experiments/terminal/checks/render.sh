#!/usr/bin/env bash
# Prints what the terminal must draw correctly: colours, styles, wide
# characters and emoji. Run it inside the spike and look.
e=$'\e'
printf 'styles:  normal %s[1mbold%s[0m %s[3mitalic%s[0m %s[1;3mbold-italic%s[0m %s[2mfaint%s[0m %s[4munderline%s[0m %s[4:3mcurly%s[0m %s[9mstrike%s[0m %s[7minverse%s[0m\n' \
  "$e" "$e" "$e" "$e" "$e" "$e" "$e" "$e" "$e" "$e" "$e" "$e" "$e" "$e" "$e" "$e"
printf '16:      '
for i in $(seq 30 37); do printf '%s[%dm■■%s[0m' "$e" "$i" "$e"; done
for i in $(seq 90 97); do printf '%s[%dm■■%s[0m' "$e" "$i" "$e"; done
printf '\n256:     '
for i in $(seq 16 51); do printf '%s[48;5;%dm  %s[0m' "$e" "$i" "$e"; done
printf '\ntruecol: '
for i in $(seq 0 4 255); do printf '%s[48;2;%d;%d;%dm %s[0m' "$e" "$i" $((255 - i)) 128 "$e"; done
printf '\n'
printf 'grid:    |abcdefghij|0123456789|\n'
printf 'cjk:     |日本語テキスト|한국어|中文|\n'
printf 'emoji:   |😀|👍🏽|❤️|🇨🇦|👨‍👩‍👧|\n'
printf 'combine: |e\xcc\x81|n\xcc\x83|a\xcc\x8a|\n'
printf 'box:     ┌──┬──┐ ▁▂▃▄▅▆▇█ ⠿ \n'
printf '         └──┴──┘ ←↑→↓ λ → ≠ ≤\n'
printf 'nerd:    \ue0b0 \uf418 \ue7a8 \uf120\n'
printf 'ligature: -> => != === <= >= :: www\n'

#!/usr/bin/env bash
# A trail as an agent leaves it, in a worktree of a large repository: a
# branch 50 commits behind the base with three commits of its own, then
# staged, unstaged and untracked changes on top.
#
#   checks/scenario.sh <repo> <worktree>
set -euo pipefail
repo=$1 worktree=$2
git -C "$repo" worktree add -q -b agent "$worktree" HEAD~50
cd "$worktree"
id=(-c user.name=Spike -c user.email=spike@example.invalid)
files=$(git ls-files 'drivers/gpu/drm/*.c' | sed -n 1,40p)
pick() { echo "$files" | sed -n "$1p"; }

# Three commits: 20 files changed, 5 added, 3 deleted, 2 renamed.
for i in $(seq 1 20); do echo "/* agent change $i */" >> "$(pick $i)"; done
git "${id[@]}" commit -qam "Change twenty files"
mkdir -p drivers/gpu/drm/agent
for i in $(seq 1 5); do printf '/* new file %s */\nint agent_%s(void) { return %s; }\n' $i $i $i > drivers/gpu/drm/agent/new$i.c; done
git add drivers/gpu/drm/agent && git "${id[@]}" commit -qm "Add five files"
git rm -q "$(pick 21)" "$(pick 22)" "$(pick 23)"
git mv "$(pick 24)" "$(pick 24 | sed 's/\.c$/_renamed.c/')"
git mv "$(pick 25)" "$(pick 25 | sed 's/\.c$/_renamed.c/')"
git "${id[@]}" commit -qm "Delete three files and rename two"

# Not committed: 5 staged, 5 unstaged, 3 untracked.
for i in $(seq 26 30); do echo "/* staged $i */" >> "$(pick $i)"; git add "$(pick $i)"; done
for i in $(seq 31 35); do echo "/* unstaged $i */" >> "$(pick $i)"; done
for i in 1 2 3; do echo "untracked $i" > "drivers/gpu/drm/agent/notes$i.txt"; done
git status --short | wc -l

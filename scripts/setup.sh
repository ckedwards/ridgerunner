#!/bin/sh
# Turns .githooks on as this clone's git hooks. Run it once after cloning:
# the setting is the clone's, so every worktree of it has the hooks too.
cd "$(git rev-parse --show-toplevel)" || exit 1
git config core.hooksPath .githooks || exit 1
echo "Hooks on: .githooks checks each commit's message, what's staged for secrets and layout, and a push's whole history for secrets."

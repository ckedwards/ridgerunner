#!/usr/bin/env bash
# Tests for scripts/commit-lint.sh. Run it: scripts/commit-lint.test.sh
set -u
cd "$(dirname "$0")" || exit 1
# shellcheck source=scripts/commit-lint.sh
. ./commit-lint.sh

BODY=$'\n\nExplains why the change was made, in a sentence or two.'
FOOTER=$'\n\nBREAKING CHANGE: the changes message sends one batch per save.\n\nRead `batch` where a client read `change`.'
failures=0
checks=0

fail() {
  failures=$((failures + 1))
  printf '✗ %s\n' "$1" >&2
  shift
  printf '    %s\n' "$@" >&2
}

ok() { # ok "<message>": it follows the rules
  checks=$((checks + 1))
  lint_message "$1" 0
  if [ "${#PROBLEMS[@]}" -gt 0 ]; then
    fail "expected no problems: ${1%%$'\n'*}" "${PROBLEMS[@]}"
  fi
}

bad() { # bad "<message>" "<part of a problem>" [allow fixups]
  local joined=''
  checks=$((checks + 1))
  lint_message "$1" "${3:-0}"
  [ "${#PROBLEMS[@]}" -gt 0 ] && joined=$(printf '%s\n' "${PROBLEMS[@]}")
  case "$joined" in
    *"$2"*) ;;
    *) fail "expected a problem containing \"$2\": ${1%%$'\n'*}" "got: ${joined:-none}" ;;
  esac
}

# the first line: type, optional crate scope, summary
ok "feat(daemon): keep a terminal running when the app disconnects$BODY"
ok "fix: correct the changed count across crates$BODY"
ok "build(dev-infra): check commit messages without Bun$BODY"
ok 'docs: describe the changes view'

# only the listed types; there is no chore
bad "chore: tidy up$BODY" 'there is no "chore"'
bad "feature: add x$BODY" "\"feature\" isn't a commit type"

# only crate scopes, and docs has none
bad "test(directory): search with a longer word$BODY" "\"directory\" isn't a scope"
bad 'docs(app): describe it' 'docs commits have no scope'

# the summary: imperative, lowercase start, no full stop, within 100 characters
bad "feat(app): Add the changes view$BODY" 'lowercase'
bad "feat(app): add the changes view.$BODY" 'full stop'
bad "feat(app): added the changes view$BODY" 'imperative'
bad "fix(term): fixes the cursor$BODY" 'imperative'
bad "fix(term): Fixes the cursor$BODY" 'imperative'
ok "fix(term): handle RTL text in a row$BODY"
ok "feat(term): address the cursor by cell$BODY"
bad "feat(app): $(printf 'x%.0s' $(seq 1 100))$BODY" 'keep it to 100'
# (trailing spaces are dropped first, so a missing summary reads as a malformed line)
bad "feat(app): $BODY" 'must be'

# a malformed first line says what the format is, and nothing else
bad 'Update stuff' 'must be "<type>(<scope>): <summary>"'
bad "feat(app):missing space$BODY" 'must be'
lint_message 'Update stuff' 0
checks=$((checks + 1))
[ "${#PROBLEMS[@]}" -eq 1 ] || fail 'a malformed first line is one problem' "${PROBLEMS[@]}"

# the body: required except for docs, after a blank line
bad 'feat(daemon): add the watcher' 'need a body'
bad $'feat(daemon): add the watcher\n\nToo short.' 'need a body'
ok 'docs: fix a typo'
bad $'feat(daemon): add it\nNo blank line before this explanation.' 'blank line'

# git's comments and trailers don't count as a body
ok "feat(app): add the changes view$BODY"$'\n\n# Please enter the commit message\n# Lines starting with \'#\' are ignored'
ok "feat(app): add the changes view$BODY"$'\n# ------------------------ >8 ------------------------\ndiff --git a/x b/x'
bad $'feat(app): add the changes view\n\nCo-Authored-By: Someone <a@b.c>' 'need a body'
bad $'feat(app): add the changes view\n\nFixes #12' 'need a body'
ok "feat(app): add the changes view$BODY"$'\n\nFixes #12'

# breaking changes need "!" in the title and a BREAKING CHANGE footer
ok "feat(proto)!: send file changes as one batch$BODY$FOOTER"
bad "feat(proto): send file changes as one batch$BODY$FOOTER" 'needs "!" in the title'
bad "feat(proto): send file changes as one batch$BODY$FOOTER" '"feat(proto)!: send file changes as one batch"'
bad "feat(proto)!: send file changes as one batch$BODY" 'needs a "BREAKING CHANGE:'
bad "feat(proto)!: send file changes as one batch$BODY"$'\n\nBREAKING CHANGES: the format changed.' 'exactly as "BREAKING CHANGE:'

# reverts say which commit
ok $'revert: feat(app): add the changes view\n\nThis reverts commit 0123abc. It drew the tree twice.'
bad "revert: feat(app): add the changes view$BODY" 'This reverts commit'

# merges are left alone; fixups only while working
ok "Merge branch 'master' into feat/changes-view"
bad 'fixup! feat(app): add the changes view' 'is a fixup commit'
checks=$((checks + 1))
lint_message 'fixup! feat(app): add the changes view' 1
[ "${#PROBLEMS[@]}" -eq 0 ] || fail 'the hook allows a fixup commit' "${PROBLEMS[@]}"

# the empty message
bad $'\n# only a comment\n' 'the message is empty'

# a pull request's title, on its own
checks=$((checks + 3))
PROBLEMS=()
lint_title 'feat(app): add the changes view'
[ "${#PROBLEMS[@]}" -eq 0 ] || fail 'a good title has no problems' "${PROBLEMS[@]}"
PROBLEMS=()
lint_title 'feat(app):  '
[ "${PROBLEMS[0]:-}" = 'the summary is empty' ] || fail 'a title with no summary says so' "${PROBLEMS[@]:-none}"
PROBLEMS=()
lint_title 'feat(app): Add the changes view.'
[ "${#PROBLEMS[@]}" -eq 2 ] || fail 'a title can have several problems' "${PROBLEMS[@]}"

if [ "$failures" -gt 0 ]; then
  printf '\n%s of %s checks failed.\n' "$failures" "$checks" >&2
  exit 1
fi
printf 'All %s checks passed.\n' "$checks"

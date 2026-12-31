#!/usr/bin/env bash
# Checks commit messages against the repository's rules (CONTRIBUTING.md),
# adapted from Angular's commit message guidelines. Run by the commit-msg git
# hook (turned on by scripts/setup.sh). Plain bash, so it needs nothing
# installed; it works with the bash 3.2 that macOS ships.
#
#   scripts/commit-lint.sh --file <path>        a message file (the hook)
#   scripts/commit-lint.sh --range <from>..<to> every commit in a range
#   scripts/commit-lint.sh --message "<text>"   one message
#   scripts/commit-lint.sh --title "<text>" <from>..<to>
#                                               a pull request's title, the
#                                               first line of its squash merge
set -u

TYPES="build ci docs feat fix perf refactor test revert"
# The crates, and dev-infra for scripts/ and the hooks. Add a crate's name here when it's created.
SCOPES="app daemon proto term browser extension waxwing testing dev-infra"
MAX_HEADER=100
MIN_BODY=20

HEADER_RE='^([[:lower:]]+)(\(([^()]*)\))?(!)?: (.*)$'
# Common first words that aren't the imperative ("add", not "added" or "adds").
NOT_IMPERATIVE_RE='^(added|adds|adding|fixed|fixes|fixing|changed|changes|changing|updated|updates|updating|removed|removes|removing|moved|moves|renamed|renames|implemented|implements|created|creates|improved|improves|refactored|refactors|replaced|replaces|deleted|deletes|made|makes)([^[:alnum:]_]|$)'
TRAILER_RE='^(BREAKING CHANGE|DEPRECATED|[[:upper:]][[:alpha:]-]+): '
ISSUE_RE='^(Fixes|Closes|Refs) #[0-9]+'
MERGE_RE='^Merge (branch|pull request|remote-tracking branch|commit) '
FIXUP_RE='^(fixup|squash|amend)! '

PROBLEMS=()
T_TYPE='' T_SCOPE='' T_HAS_SCOPE=0 T_BANG='' T_SUMMARY=''

list() { # "a b c" -> "a, b, c"
  printf '%s' "$1" | sed 's/ /, /g'
}

contains() { # contains "<words>" <word>
  case " $1 " in
    *" $2 "*) return 0 ;;
    *) return 1 ;;
  esac
}

# Drops git's comment lines (and everything after a --verbose scissors line),
# trailing spaces, and blank lines at either end.
clean() {
  awk '
    /^# ------------------------ >8 ------------------------/ { exit }
    /^#/ { next }
    { sub(/[ \t\r]+$/, ""); lines[n++] = $0 }
    END {
      s = 0; while (s < n && lines[s] == "") s++
      e = n - 1; while (e >= s && lines[e] == "") e--
      for (i = s; i <= e; i++) print lines[i]
    }'
}

# A first line's parts into T_*, or 1 with what's wrong with its shape in PROBLEMS.
parse_title() {
  local header=$1
  if [[ ! $header =~ $HEADER_RE ]]; then
    PROBLEMS+=("the first line must be \"<type>(<scope>): <summary>\" or \"<type>: <summary>\" (types: $(list "$TYPES")), not \"$header\"")
    return 1
  fi
  T_TYPE=${BASH_REMATCH[1]}
  T_SCOPE=${BASH_REMATCH[3]}
  T_HAS_SCOPE=0
  [ -n "${BASH_REMATCH[2]}" ] && T_HAS_SCOPE=1
  T_BANG=${BASH_REMATCH[4]}
  T_SUMMARY=${BASH_REMATCH[5]}
  return 0
}

# "type(scope)!: summary", as it should have been written
with_bang() {
  if [ "$T_HAS_SCOPE" = 1 ]; then
    printf '%s(%s)!: %s' "$T_TYPE" "$T_SCOPE" "$T_SUMMARY"
  else
    printf '%s!: %s' "$T_TYPE" "$T_SUMMARY"
  fi
}

# The problems with a first line on its own: a commit's, or a pull request's
# title, which becomes the first line of its squash merge.
lint_title() {
  local header=$1 hint='' first
  parse_title "$header" || return 0
  if ! contains "$TYPES" "$T_TYPE"; then
    [ "$T_TYPE" = chore ] && hint=' (there is no "chore": tooling is build(dev-infra), CI is ci, tests are test)'
    PROBLEMS+=("\"$T_TYPE\" isn't a commit type; use one of $(list "$TYPES")$hint")
  fi
  if [ "$T_HAS_SCOPE" = 1 ]; then
    if [ "$T_TYPE" = docs ]; then
      PROBLEMS+=('docs commits have no scope: "docs: …"')
    elif ! contains "$SCOPES" "$T_SCOPE"; then
      PROBLEMS+=("\"$T_SCOPE\" isn't a scope; use a crate ($(list "$SCOPES")), or no scope for changes across crates")
    fi
  fi
  if [ "${#header}" -gt "$MAX_HEADER" ]; then
    PROBLEMS+=("the first line is ${#header} characters; keep it to $MAX_HEADER")
  fi
  if [[ ! $T_SUMMARY =~ [^[:space:]] ]]; then
    PROBLEMS+=('the summary is empty')
  fi
  if [[ $T_SUMMARY =~ ^[[:upper:]] && ! $T_SUMMARY =~ ^[[:upper:]][[:upper:]] ]]; then
    PROBLEMS+=('start the summary with a lowercase letter')
  fi
  if [[ $T_SUMMARY == *. ]]; then
    PROBLEMS+=("don't end the summary with a full stop")
  fi
  shopt -s nocasematch
  if [[ $T_SUMMARY =~ $NOT_IMPERATIVE_RE ]]; then
    first=${T_SUMMARY%% *}
    PROBLEMS+=("write the summary in the imperative (\"add\", not \"added\" or \"adds\"): \"$first\"")
  fi
  shopt -u nocasematch
}

# The problems with a commit message, into PROBLEMS; empty if it follows the rules.
# lint_message "<raw message>" <allow fixups: 0|1>
lint_message() {
  local raw=$1 allow_fixups=${2:-0}
  local message header rest second body prose line
  PROBLEMS=()
  message=$(printf '%s\n' "$raw" | clean)
  if [ -z "$message" ]; then
    PROBLEMS+=('the message is empty')
    return
  fi
  header=${message%%$'\n'*}
  rest=''
  if [[ $message == *$'\n'* ]]; then
    rest=${message#*$'\n'}
  fi
  # merges made by git, and autosquash commits while working, are left alone
  if [[ $header =~ $MERGE_RE ]]; then
    return
  fi
  if [[ $header =~ $FIXUP_RE ]]; then
    [ "$allow_fixups" = 1 ] || PROBLEMS+=("\"$header\" is a fixup commit: squash it before it lands")
    return
  fi

  lint_title "$header"
  # a first line that doesn't parse has its one problem already
  [[ $header =~ $HEADER_RE ]] || return

  # body and footers
  if [ -n "$rest" ]; then
    second=${rest%%$'\n'*}
    [ -n "$second" ] && PROBLEMS+=('leave a blank line after the first line')
  fi
  body=$(printf '%s\n' "$rest" | clean)
  prose=$(
    printf '%s\n' "$body" | while IFS= read -r line; do
      if [[ $line =~ $TRAILER_RE || $line =~ $ISSUE_RE ]]; then
        continue
      fi
      printf '%s\n' "$line"
    done | clean
  )
  if [ "$T_TYPE" != docs ] && [ "${#prose}" -lt "$MIN_BODY" ]; then
    PROBLEMS+=("$T_TYPE commits need a body (at least $MIN_BODY characters) saying why the change was made")
  fi

  # breaking changes: "!" in the title and a BREAKING CHANGE: footer, each requiring the other
  local breaking=0
  printf '%s\n' "$body" | grep -Eq '^BREAKING CHANGE: [^[:space:]]' && breaking=1
  if [ "$breaking" = 0 ] && printf '%s\n' "$body" | grep -Eiq '^BREAKING[ -]CHANGES?:'; then
    PROBLEMS+=('write the breaking change footer exactly as "BREAKING CHANGE: <what breaks>"')
  fi
  if [ -n "$T_BANG" ] && [ "$breaking" = 0 ]; then
    PROBLEMS+=('a breaking change ("!" in the title) needs a "BREAKING CHANGE: <what breaks, and how to migrate>" footer')
  fi
  if [ "$breaking" = 1 ] && [ -z "$T_BANG" ]; then
    PROBLEMS+=("a breaking change needs \"!\" in the title, so it's visible: \"$(with_bang)\"")
  fi

  if [ "$T_TYPE" = revert ] && ! printf '%s\n' "$body" | grep -Eq 'This reverts commit [0-9a-f]{7,40}'; then
    PROBLEMS+=('a revert says which commit: "This reverts commit <sha>." and why')
  fi
}

# The problems with a pull request's title, given the range of its commits. A
# squash merge keeps the commits' messages as its body, so their breaking
# change footers carry over; the title needs a "!" exactly when one of them has
# one.
lint_pull_request_title() {
  local header=$1 range=$2 sha breaking=0
  PROBLEMS=()
  lint_title "$header"
  # a title that doesn't parse has its one problem already
  [[ $header =~ $HEADER_RE ]] || return
  for sha in $(git rev-list --no-merges "$range"); do
    if git log -1 --format=%B "$sha" | clean | grep -Eq '^BREAKING CHANGE: [^[:space:]]'; then
      breaking=1
    fi
  done
  if [ "$breaking" = 1 ] && [ -z "$T_BANG" ]; then
    PROBLEMS+=("a commit here has a breaking change, so the title needs \"!\": \"$(with_bang)\"")
  fi
  if [ -n "$T_BANG" ] && [ "$breaking" = 0 ]; then
    PROBLEMS+=('the title has "!", but no commit here has a "BREAKING CHANGE: …" footer')
  fi
}

report() { # report "<label>", then PROBLEMS
  local p
  printf '✗ %s\n' "$1" >&2
  for p in "${PROBLEMS[@]}"; do
    printf '    %s\n' "$p" >&2
  done
}

usage() {
  echo 'usage: scripts/commit-lint.sh --file <path> | --range <from>..<to> | --message "<text>" | --title "<text>" <from>..<to>' >&2
  exit 2
}

main() {
  local flag=${1:-} failed=0 sha count=0
  case "$flag" in
    --file)
      [ $# -ge 2 ] && [ -r "$2" ] || usage
      lint_message "$(cat "$2")" 1
      if [ "${#PROBLEMS[@]}" -gt 0 ]; then
        report 'this commit message breaks the rules in CONTRIBUTING.md:'
        printf '\nYour message was kept in .git/COMMIT_EDITMSG; fix it and commit again.\n' >&2
        failed=1
      fi
      ;;
    --message)
      [ $# -ge 2 ] || usage
      lint_message "$2" 0
      if [ "${#PROBLEMS[@]}" -gt 0 ]; then
        report 'this message breaks the rules in CONTRIBUTING.md:'
        failed=1
      fi
      ;;
    --title)
      [ $# -ge 3 ] || usage
      lint_pull_request_title "$2" "$3"
      if [ "${#PROBLEMS[@]}" -gt 0 ]; then
        report "the pull request's title, \"$2\", breaks the rules in CONTRIBUTING.md:"
        printf "\nA squash merge makes it the commit's first line. Edit the title, and check it again.\n" >&2
        failed=1
      else
        echo 'The title follows the rules.' >&2
      fi
      ;;
    --range)
      [ $# -ge 2 ] || usage
      for sha in $(git rev-list --no-merges --reverse "$2"); do
        count=$((count + 1))
        lint_message "$(git log -1 --format=%B "$sha")" 0
        if [ "${#PROBLEMS[@]}" -gt 0 ]; then
          report "$(printf '%.7s' "$sha") $(git log -1 --format=%s "$sha")"
          failed=$((failed + 1))
        fi
      done
      if [ "$failed" -gt 0 ]; then
        printf '\n%s of %s commits break the rules in CONTRIBUTING.md.\n' "$failed" "$count" >&2
      else
        printf 'All %s commits follow the rules.\n' "$count" >&2
      fi
      ;;
    *)
      usage
      ;;
  esac
  [ "$failed" -gt 0 ] && exit 1
  exit 0
}

# sourced by scripts/commit-lint.test.sh for its functions; run directly otherwise
if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  main "$@"
fi

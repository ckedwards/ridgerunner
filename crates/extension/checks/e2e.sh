#!/bin/bash
# The extension and its helper end to end, in headless Chromium: the helper
# registered in a throwaway profile, the extension loaded unpacked, and a fake
# GitHub and identity provider (site.py) where github.com and login.example
# would be. The app is stood in for by ask.py, which speaks the helper's
# socket as the app does. Needs chromium, node, openssl and python3.
#
#   crates/extension/checks/e2e.sh
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../.." && pwd)
work=$root/target/extension-e2e
debug_port=9334

cargo build -q -p extension --manifest-path "$root/Cargo.toml"

rm -rf "$work"
mkdir -p "$work/profile/NativeMessagingHosts" "$work/sockets" "$work/helper"
# The helper answers only the program named beside it: here the Python that
# runs ask.py, standing in for the app.
helper=$work/helper/ridgerunner-extension-host
cp "$root/target/debug/ridgerunner-extension-host" "$helper"
realpath "$(command -v python3)" >"$work/helper/app"
cp -R "$root/crates/extension/web" "$work/ext"
# A test can't click the browser's permission prompt: the copy is allowed
# github.com from the start, and the site-access page is checked on another.
python3 - "$work/ext/manifest.json" <<'PY'
import json, sys
p = sys.argv[1]; m = json.load(open(p)); m["host_permissions"] = ["*://*.github.com/*"]; json.dump(m, open(p, "w"))
PY
python3 - "$work/profile/NativeMessagingHosts/ridgerunner.json" "$helper" <<'PY'
import json, sys
json.dump({"name": "ridgerunner", "description": "test", "path": sys.argv[2], "type": "stdio",
           "allowed_origins": ["chrome-extension://obdlgalnlhhdbpfffphpdagodnobofnp/"]}, open(sys.argv[1], "w"))
PY
openssl req -x509 -newkey rsa:2048 -nodes -days 1 -subj /CN=github.com \
    -keyout "$work/key.pem" -out "$work/cert.pem" 2>/dev/null

cleanup() { kill "$site_pid" "$browser_pid" 2>/dev/null || true; }
trap cleanup EXIT
python3 "$here/site.py" "$work/cert.pem" "$work/key.pem" 2>"$work/site.log" &
site_pid=$!
RIDGERUNNER_EXTENSION_SOCKETS=$work/sockets RIDGERUNNER_EXTENSION_LOG=$work/helper.log \
    chromium --headless=new --user-data-dir="$work/profile" --no-first-run --no-default-browser-check \
    --disable-features=DisableLoadExtensionCommandLineSwitch --load-extension="$work/ext" \
    --host-resolver-rules="MAP github.com 127.0.0.1:8443, MAP login.example 127.0.0.1:8443" \
    --ignore-certificate-errors --remote-debugging-port=$debug_port about:blank 2>"$work/chromium.log" &
browser_pid=$!

for _ in $(seq 50); do
    socket=$(ls "$work"/sockets/*.sock 2>/dev/null | head -n 1 || true)
    [ -n "$socket" ] && break
    sleep 0.2
done
[ -n "$socket" ] || { echo "e2e: the extension never started its helper" >&2; tail "$work/chromium.log" >&2; exit 1; }
sleep 1

failures=0
expect() {
    local what=$1 want=$2 got=$3
    if [ "$got" = "$want" ]; then
        echo "ok   $what"
    else
        echo "FAIL $what"; echo "     want: $want" | tr '\n' ' '; echo; echo "     got:  $got" | tr '\n' ' '; echo
        failures=$((failures + 1))
    fi
}
ask() { timeout 60 python3 "$here/ask.py" "$socket" "$@" | tr '\n' '|'; }
lapse() { curl -sk --resolve github.com:8443:127.0.0.1 https://github.com:8443/lapse >/dev/null; }
tabs() { node "$here/tabs.mjs" $debug_port; }
cookies="cookies __Host-user_session_same_site logged_in saved_user_sessions user_session|"

expect "not signed in: a tab, the sign-in, then the cookies" "tab|$cookies" "$(ask https://github.com/private)"
expect "the tab closed itself" "" "$(tabs | grep '^tab https://github.com' || true)"
expect "signed in: the cookies, with no tab" "$cookies" "$(ask https://github.com/private)"
lapse
expect "lapsed: a tab again" "tab|$cookies" "$(ask https://github.com/private)"
lapse
expect "cancelled from the app" "tab|cancelled|" "$(ask https://github.com/private cancel)"
sleep 1
expect "cancelling closed its tab" "badge none" "$(tabs | grep -v '^tab about:blank' | grep -v '^groups' || true)"

# A site not yet allowed: the extension's own page asks, in a tab in the
# Ridgerunner group, counted on its button; the app closing its connection
# cancels it.
timeout 20 python3 -u "$here/ask.py" "$socket" https://app.example.com/ >"$work/access.out" &
ask_pid=$!
sleep 2
shown=$(tabs)
expect "a site not allowed: the access page" "1" "$(grep -c '^tab chrome-extension://obdlgalnlhhdbpfffphpdagodnobofnp/allow.html' <<<"$shown" || true)"
expect "its tab is in the Ridgerunner group" "groups Ridgerunner:blue" "$(grep '^groups' <<<"$shown")"
expect "the button counts it" "badge 1" "$(grep '^badge' <<<"$shown")"
expect "the app was told" "access" "$(head -n 1 "$work/access.out")"
kill "$ask_pid" 2>/dev/null || true
sleep 1
expect "closing the connection closes the tab" "badge none" "$(tabs | grep -v '^tab about:blank' | grep -v '^groups' || true)"

# Any other program is refused, and told why.
echo /bin/sh >"$work/helper/app"
expect "another program is refused" "failed other:" "$(ask https://github.com/private | cut -d' ' -f1,2 | tr -d '|')"
realpath "$(command -v python3)" >"$work/helper/app"

if grep -q 'value-of\|TOKEN-' "$work/helper.log"; then
    echo "FAIL the helper's log holds a cookie's value"; failures=$((failures + 1))
else
    echo "ok   the helper's log holds no cookie values"
fi
[ "$failures" -eq 0 ] && echo "e2e: all passed" || { echo "e2e: $failures failed; see $work" >&2; exit 1; }

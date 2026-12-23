#!/usr/bin/env bash
# Runs the login round trip against a fake Entra on 127.0.0.1: once where the sign-in passes,
# once where Conditional Access refuses it. curl plays the browser.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
bin="$here/../target/release/entra-handoff"
port=47911

run() {
  python3 -I "$here/fake-entra.py" "$port" "$@" &
  local fake=$!
  trap 'kill $fake 2>/dev/null' RETURN
  sleep 0.5
  "$bin" login --client-id spike-check --authority "http://127.0.0.1:$port" \
    --timeout 10 --opener "curl -sSL -o /dev/null" 2>&1
}

echo "== 1 of 2: the fake Entra lets the sign-in through; expect RESULT: PASS"
out="$(run)" || { echo "$out"; echo "FAIL: expected a pass"; exit 1; }
echo "$out"
grep -q '^RESULT: PASS' <<<"$out"
grep -q 'deviceid: "fake-device"' <<<"$out"

echo
echo "== 2 of 2: the fake Entra refuses it with AADSTS53000 on purpose; expect that error"
if out="$(run refuse)"; then echo "$out"; echo "FAIL: expected a refusal"; exit 1; fi
echo "$out"
grep -q 'refused the sign-in with AADSTS53000' <<<"$out"

echo
echo "round trip: ok (both cases did what they should; nothing here talked to Microsoft)"

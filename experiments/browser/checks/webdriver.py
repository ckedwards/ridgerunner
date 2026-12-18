#!/usr/bin/env python3
"""Drives the agent's page through Ladybird's WebDriver, the way an agent's
browser tools would: plain W3C WebDriver over HTTP, nothing else.

Start the app with --webdriver <port> first, then:
  python3 checks/webdriver.py [port] [screenshot.png]

A session opens the agent's window. The script loads a page of its own, reads
its title and text, types into a field, clicks a button, reads what the
page's script did, runs a script, takes a screenshot, and then visits a real
site. Each step prints its time.
"""

import base64
import json
import sys
import time
import urllib.parse
import urllib.request

port = int(sys.argv[1]) if len(sys.argv) > 1 else 4444
shot = sys.argv[2] if len(sys.argv) > 2 else None
base = f"http://127.0.0.1:{port}"
ELEMENT = "element-6066-11e4-a52e-4f735466cecf"


def call(method, path, body=None):
    data = json.dumps(body).encode() if body is not None else None
    request = urllib.request.Request(base + path, data=data, method=method,
                                     headers={"Content-Type": "application/json"})
    with urllib.request.urlopen(request, timeout=60) as response:
        return json.loads(response.read())["value"]


def step(name, fn):
    started = time.monotonic()
    value = fn()
    print(f"{(time.monotonic() - started) * 1000:7.0f} ms  {name}: {str(value)[:100]}")
    return value


page = """<!doctype html><title>Agent check</title>
<h1>Hello from the check</h1>
<input id=name placeholder=name>
<button id=go onclick="document.getElementById('out').textContent = 'hi ' + document.getElementById('name').value">Go</button>
<p id=out></p>"""
url = "data:text/html," + urllib.parse.quote(page)

session = step("new session", lambda: call("POST", "/session", {"capabilities": {}}))["sessionId"]
s = f"/session/{session}"
try:
    step("navigate", lambda: call("POST", f"{s}/url", {"url": url}))
    step("title", lambda: call("GET", f"{s}/title"))
    h1 = step("find h1", lambda: call("POST", f"{s}/element", {"using": "css selector", "value": "h1"}))[ELEMENT]
    step("h1 text", lambda: call("GET", f"{s}/element/{h1}/text"))
    field = call("POST", f"{s}/element", {"using": "css selector", "value": "#name"})[ELEMENT]
    step("type", lambda: call("POST", f"{s}/element/{field}/value", {"text": "agent"}))
    button = call("POST", f"{s}/element", {"using": "css selector", "value": "#go"})[ELEMENT]
    step("click", lambda: call("POST", f"{s}/element/{button}/click", {}))
    out = call("POST", f"{s}/element", {"using": "css selector", "value": "#out"})[ELEMENT]
    result = step("result", lambda: call("GET", f"{s}/element/{out}/text"))
    assert result == "hi agent", result
    step("script", lambda: call("POST", f"{s}/execute/sync",
                                {"script": "return [document.title, location.protocol, 6 * 7]", "args": []}))
    png = step("screenshot", lambda: call("GET", f"{s}/screenshot"))
    if shot:
        open(shot, "wb").write(base64.b64decode(png))
    step("navigate to example.com", lambda: call("POST", f"{s}/url", {"url": "https://example.com"}))
    step("title", lambda: call("GET", f"{s}/title"))
    step("page text", lambda: call("POST", f"{s}/execute/sync",
                                   {"script": "return document.body.innerText", "args": []}))
    print("ok")
finally:
    time.sleep(float(__import__("os").environ.get("HOLD", "0")))
    call("DELETE", s)

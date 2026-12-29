#!/usr/bin/env python3
"""Draws the stores' images into extensions/store/images/, from the extension's
own pages and the identity's logos. Needs chromium and rsvg-convert.

  extensions/store/images.py

  icon-128.png             Chrome's store icon: the art at 96, clear around it
  logo-300.png             Firefox's icon
  tile-440x280.png         Chrome's small promotional tile
  screenshot-*.png         1280x800, for every store

The screenshots are the extension's pages as they ship, in a frame, with the
extension API answered by what's written here, so they need no sign-in and
show only made-up sites. They name no browser, as each serves every store.
"""

import json
import shutil
import subprocess
import tempfile
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
OUT = HERE / "images"
LOGOS = ROOT / "identity/logos"
FONTS = ROOT / "identity/fonts"

STUB = """
globalThis.chrome = {
  tabs: { query: async () => [{ id: 1 }] },
  permissions: { getAll: async () => ({ origins: SHOWN.origins }), request: async () => false },
  runtime: { sendMessage: async (m) => ({
    job: { sites: ["app.example.com"] },
    state: { connected: true, job: SHOWN.job },
  })[m.cmd] },
};
"""

# Each screenshot: its page, what the extension's background would answer, the
# page's size and scale in the picture, and the words beside it.
SHOTS = {
    "screenshot-1-allow": (
        "allow.html", {"origins": [], "job": None}, (560, 440), 1.25,
        "You allow each site",
        "The first time Ridgerunner needs a site’s sign-in, the extension asks. It reads no other site.",
    ),
    "screenshot-2-sign-in": (
        "popup.html",
        {"origins": [], "job": {"id": 1, "sites": ["app.example.com"], "signingIn": True}},
        (348, 215), 1.7,
        "Its tab says what it’s for",
        "If you aren’t signed in yet, a tab opens for it. Finish there, and it closes itself.",
    ),
    "screenshot-3-sites": (
        "popup.html",
        {"origins": ["*://*.example.com/*", "*://*.example.org/*"], "job": None},
        (348, 170), 1.7,
        "See what it may read",
        "The button lists the sites you’ve allowed, and whether the Ridgerunner app is connected.",
    ),
}

BASE = f"""<!doctype html><meta charset="utf-8"><style>
@font-face {{ font-family: Park; font-weight: 800; src: url("{(FONTS / 'national-park-800-normal.ttf').as_uri()}"); }}
@font-face {{ font-family: Atkinson; src: url("{(FONTS / 'atkinson-hyperlegible-next-400-normal.ttf').as_uri()}"); }}
* {{ box-sizing: border-box; }}
body {{ margin: 0; overflow: hidden; color: #c5d0da; font-family: Atkinson;
  background: linear-gradient(160deg, #22303c, #0d1319); }}
h1 {{ font: 800 46px/1.1 Park; color: #eef3f7; margin: 0 0 16px; }}
</style>"""


def shoot(work, name, html, size):
    page = work / f"{name}.html"
    page.write_text(html)
    subprocess.run(
        ["chromium", "--headless=new", f"--user-data-dir={work / 'profile'}", "--hide-scrollbars",
         "--allow-file-access-from-files", "--virtual-time-budget=2000", "--force-device-scale-factor=1",
         f"--window-size={size[0]},{size[1]}", f"--screenshot={OUT / name}.png", page.as_uri()],
        check=True, stderr=subprocess.DEVNULL,
    )


def screenshot(work, name, page, shown, size, scale, title, text):
    folder = work / name
    shutil.copytree(ROOT / "extensions/browser", folder)
    source = folder / page
    stub = f"<script>const SHOWN = {json.dumps(shown)};{STUB}</script>"
    source.write_text(source.read_text().replace("<head>", "<head>" + stub, 1))
    w, h = size
    shoot(work, name, BASE + f"""<style>
body {{ width: 1280px; height: 800px; display: flex; align-items: center; gap: 56px; padding: 0 64px; }}
.words {{ flex: 1; font-size: 23px; line-height: 1.45; }}
.words img {{ width: 250px; margin-bottom: 44px; display: block; }}
.frame {{ flex: none; width: {w * scale}px; height: {h * scale}px; border-radius: 14px; overflow: hidden;
  border: 1px solid #3a4856; box-shadow: 0 24px 70px #0009; background: #131a21; }}
iframe {{ border: 0; width: {w}px; height: {h}px; transform: scale({scale}); transform-origin: 0 0; }}
</style><div class="words"><img src="{(LOGOS / 'lockup-on-dark.svg').as_uri()}"><h1>{title}</h1>{text}</div>
<div class="frame"><iframe src="{source.as_uri()}?id=1"></iframe></div>""", (1280, 800))


def main():
    OUT.mkdir(exist_ok=True)
    icon = str(LOGOS / "icon.svg")
    subprocess.run(["rsvg-convert", "-w", "96", "-h", "96", "--page-width", "128", "--page-height", "128",
                    "--left", "16", "--top", "16", "-o", str(OUT / "icon-128.png"), icon], check=True)
    subprocess.run(["rsvg-convert", "-w", "300", "-o", str(OUT / "logo-300.png"), icon], check=True)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        shoot(work, "tile-440x280", BASE + f"""<style>
body {{ width: 440px; height: 280px; display: grid; place-items: center; }}
</style><img src="{(LOGOS / 'lockup-on-dark.svg').as_uri()}" style="width: 340px">""", (440, 280))
        for name, shot in SHOTS.items():
            screenshot(work, name, *shot)
    for made in sorted(OUT.glob("*.png")):
        print(f"images.py: {made}")


if __name__ == "__main__":
    main()

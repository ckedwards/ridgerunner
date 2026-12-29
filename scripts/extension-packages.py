#!/usr/bin/env python3
"""Packs the browser extension for each store, from extensions/browser/:

  scripts/extension-packages.py [out]     (target/extension-packages)

  ridgerunner-chrome-<version>.zip    Chrome Web Store
  ridgerunner-firefox-<version>.zip   addons.mozilla.org

The repository's manifest serves every browser, loaded from the folder. Each
store gets its own part of it: Chrome's has no `key`, which the store refuses,
as it gives the extension an ID of its own, and nothing of Firefox's;
Firefox's has nothing of Chromium's. setup.html is left out: the app opens
it, from its own copy.

The same files give the same zip, byte for byte. A store takes a version
once: raise `version` in the manifest before the next upload.
"""

import json
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SOURCE = ROOT / "extensions/browser"
# The app's own page, not the extension's
LEFT_OUT = {"manifest.json", "setup.html"}


def chromium(manifest):
    del manifest["key"]
    del manifest["browser_specific_settings"]
    manifest["background"] = {"service_worker": manifest["background"]["service_worker"]}


def firefox(manifest):
    del manifest["key"]
    del manifest["minimum_chrome_version"]
    manifest["background"] = {"scripts": manifest["background"]["scripts"]}


STORES = {"chrome": chromium, "firefox": firefox}


def pack(store, out):
    manifest = json.loads((SOURCE / "manifest.json").read_text())
    STORES[store](manifest)
    files = {"manifest.json": (json.dumps(manifest, indent=2) + "\n").encode()}
    for path in sorted(p for p in SOURCE.rglob("*") if p.is_file()):
        name = path.relative_to(SOURCE).as_posix()
        if name not in LEFT_OUT:
            files[name] = path.read_bytes()
    target = out / f"ridgerunner-{store}-{manifest['version']}.zip"
    with zipfile.ZipFile(target, "w") as zip:
        for name, data in files.items():
            # A fixed date and mode, so the zip depends on the files alone
            info = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_DEFLATED
            info.external_attr = 0o644 << 16
            zip.writestr(info, data)
    print(f"extension-packages.py: {target}")


def main():
    if len(sys.argv) > 2 or sys.argv[1:2] in (["-h"], ["--help"]):
        sys.exit(__doc__)
    out = Path(sys.argv[1]) if len(sys.argv) == 2 else ROOT / "target/extension-packages"
    out.mkdir(parents=True, exist_ok=True)
    for store in STORES:
        pack(store, out)


if __name__ == "__main__":
    main()

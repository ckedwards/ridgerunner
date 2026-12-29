# Releases

A tag `v*` builds the releases on GitHub's runners and publishes them with their checksums,
each attested as built by `release.yml` from its tag: Linux x86_64 and aarch64, and macOS on
Apple silicon. The install script checks the attestation when gh is installed.

- **What one holds:** the app, `ridged` for all three platforms, so any of them reaches a host
  of any other, and the Ladybird install, built for a baseline CPU rather than the runner's.
- **Linux:** a tarball of a prefix, `bin/ridge` with `libexec/ridgerunner/` and `share/`. The
  app finds `ridged` and Ladybird from its own path, so it runs wherever it's unpacked.
- **macOS:** `Ridgerunner.app` in a tarball, signed ad hoc, not with a Developer ID, and not
  notarized. A browser marks what it downloads as quarantined, and Gatekeeper then refuses an
  app signed so; curl marks nothing, so the Mac's install is from Terminal. A company's binary
  allowlisting (Santa, or Jamf or CrowdStrike rules) can still block it.
- **Ladybird's install:** a push to master that changes the engine builds it for each platform,
  publishes it to GitHub's container registry and attests it. A release, CI's other runs and
  `build.py` use a published install only if its attestation says master's run of
  `ladybird.yml` built it, and otherwise build their own: a pull request runs the workflow as
  its branch has it, with a token that can push to the registry, so pull requests never
  publish, and nor does a run started by hand on a branch. A tag that finds none verified builds its
  own from the tag and ships it, rather than failing, as the release is built from the tag
  anyway; only master publishes.
- **macOS in CI:** its jobs, the app's build and tests and Ladybird's build, run on pushes to
  master, nightly, and by hand on a branch that changes Mac code, not on every pull request, as
  they're slow. They aren't required checks. The nightly Ladybird job builds only when master has
  published no install for its engine.
- **The browser extension's releases** are its own, as it's versioned apart from the app: a tag
  `extension-v<version>`, which has to be the manifest's version, builds the stores' packages in
  `extension-release.yml` and publishes them as, say, "Browser extension 0.1.0", with checksums and
  attested as the app's are. It's never marked the latest release, which is where the install
  script finds the app. Mozilla's checks have to pass first; the end-to-end check in Chromium
  runs beside it. A pull request has to pass all of these to merge, through the required check
  "Browser extension", which passes at once when the extension isn't changed. Uploading to the
  stores is by hand. The app's releases still carry the extension's folder, for loading unpacked.

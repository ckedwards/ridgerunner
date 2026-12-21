# Installing Ridgerunner

Releases are on [GitHub](https://github.com/ckedwards/ridgerunner/releases) for macOS on Apple
silicon and for Linux on x86_64 and aarch64. Each holds the app, `ridged` for all three
platforms, which the app copies to each machine it works on, and its own Ladybird for the
browser tabs.

The quickest install, on either system, is the install script, from Terminal:

```sh
curl -fsSL https://raw.githubusercontent.com/ckedwards/ridgerunner/master/scripts/install.sh | sh
```

It downloads the release for the machine it runs on, checks it against the release's
`SHA256SUMS`, and puts it in place. Run it again to update; restart the app to use the new
version. To read it before running it, it's
[`scripts/install.sh`](../scripts/install.sh).

When [gh](https://cli.github.com) is installed, the script also checks the release's
attestation, and won't install one that doesn't verify; see
[Checking a release](#checking-a-release).

## macOS

Ridgerunner needs macOS 14 or later on Apple silicon (M1 or later). Intel Macs have no release.

### Install

1. Open Terminal.
2. Run:

   ```sh
   curl -fsSL https://raw.githubusercontent.com/ckedwards/ridgerunner/master/scripts/install.sh | sh
   ```

3. Open Ridgerunner from Finder (in your home folder's Applications) or Spotlight, or run
   `ridge` in Terminal.

The script puts `Ridgerunner.app` in `~/Applications` and links `~/.local/bin/ridge` to it, so
`ridge ~/code/app` opens a folder from Terminal. If `~/.local/bin` isn't on your `PATH`, add it
to your shell's profile, for zsh in `~/.zshrc`:

```sh
export PATH="$HOME/.local/bin:$PATH"
```

To install by hand instead, download `ridgerunner-macos-aarch64.tar.gz` and `SHA256SUMS` from
the release with curl (not a browser; see below), check it, and unpack it:

```sh
cd /tmp
curl -fLO https://github.com/ckedwards/ridgerunner/releases/latest/download/ridgerunner-macos-aarch64.tar.gz
curl -fLO https://github.com/ckedwards/ridgerunner/releases/latest/download/SHA256SUMS
grep macos-aarch64 SHA256SUMS | shasum -a 256 -c
tar -xzf ridgerunner-macos-aarch64.tar.gz -C ~/Applications
```

### Why from Terminal, and not a download in the browser

The app isn't signed with an Apple Developer ID or notarized by Apple yet; it's signed ad hoc,
which is enough for macOS to run it. A browser marks every file it downloads with the
`com.apple.quarantine` attribute, and Gatekeeper refuses to open a quarantined app that isn't
notarized: "Ridgerunner can't be opened because Apple cannot check it for malicious software",
which a managed Mac often won't let you override. curl doesn't add that attribute, so an app
downloaded and unpacked with curl opens normally.

If you downloaded it in a browser anyway, delete that copy and install with the script.

### On a company Mac

A company that manages its Macs may run binary allowlisting, which decides what runs by who
signed it, whatever Gatekeeper says: Santa, or rules in Jamf Protect or CrowdStrike Falcon. An
ad-hoc signed app has no signer to allow, so such a rule can block Ridgerunner, or `ridged`
when it starts, even installed from Terminal. Typically the app quits as it opens, or a
notification names the tool that blocked it.

To see whether Santa is running, and in which mode:

```sh
santactl status
```

"command not found" means Santa isn't installed. In Lockdown mode, Santa runs only what's
allowed; in Monitor mode, it blocks only what's explicitly blocked. If something blocks
Ridgerunner, ask your IT team to allow it; a release signed with a Developer ID, which
allowlists can name, may come later.

### Remove

```sh
rm -rf ~/Applications/Ridgerunner.app ~/.local/bin/ridge
```

Ridgerunner keeps its state and browser profile apart from the app, in
`~/Library/Application Support/Ridgerunner`, with what it can make again in
`~/Library/Caches/Ridgerunner` and its copies of `ridged` in `~/.cache/ridgerunner`; delete
those too to remove everything.

## Linux

Releases are for x86_64 and aarch64, and need a desktop with Wayland or X11. `ridged` is
static, so the hosts and containers the app reaches need nothing installed.

### Install

```sh
curl -fsSL https://raw.githubusercontent.com/ckedwards/ridgerunner/master/scripts/install.sh | sh
```

The script puts the release in `~/.local/opt/ridgerunner`, links `~/.local/bin/ridge` to it,
and adds Ridgerunner to the desktop's launcher with its icon, in `~/.local/share`. Start it from
the launcher, or run `ridge`, or `ridge ~/code/app` to open a folder.

`RIDGERUNNER_HOME`, `XDG_BIN_HOME` and `XDG_DATA_HOME` move these. `RIDGERUNNER_VERSION=v0.1.0`
installs that release rather than the latest, on macOS too.

A release also runs from wherever it's unpacked, without the script:

```sh
curl -fLO https://github.com/ckedwards/ridgerunner/releases/latest/download/ridgerunner-linux-x86_64.tar.gz
tar -xzf ridgerunner-linux-x86_64.tar.gz
./ridgerunner/bin/ridge
```

### Remove

```sh
rm -rf ~/.local/opt/ridgerunner ~/.local/bin/ridge \
  ~/.local/share/applications/ridgerunner.desktop ~/.local/share/icons/hicolor/*/apps/ridgerunner.*
```

The state is apart, in `~/.local/state/ridgerunner`, with the browser profile in
`~/.local/share/ridgerunner` and copies of `ridged` in `~/.cache/ridgerunner`.

## Checking a release

`SHA256SUMS` comes from the same release as the tarballs, so it shows only that a download
arrived whole. Each tarball from v0.1.3 on is also attested: GitHub signs a record that the
repository's `release.yml` built it, from which tag and commit, on GitHub's own runners. The
install script checks it when gh is installed, and so won't install an earlier release; gh
needn't be signed in, though signed out the script needs `jq` (macOS 15 and later have it). To
check a tarball yourself:

```sh
gh attestation verify ridgerunner-linux-x86_64.tar.gz --repo ckedwards/ridgerunner \
  --cert-identity-regex '^https://github\.com/ckedwards/ridgerunner/\.github/workflows/release\.yml@refs/tags/v' \
  --deny-self-hosted-runners
```

Add `--source-ref refs/tags/v0.1.3` to require that release's tag. gh says which run built it;
`--format json` gives the whole record.

This shows the tarball came from the repository's release workflow, not that the repository
can be trusted: anyone who can push a tag to it could make a release.

## From the repository

To run the repository's own build day to day, `scripts/install-from-source.sh` builds it and
installs it in the same place on Linux; see [AGENTS.md](../AGENTS.md) for building and running
it.

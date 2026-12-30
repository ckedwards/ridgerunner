# Waxwing's engine: goose's loop library, in a binary of its own

Decisions 1, 12, 14 and 18 of the Waxwing plan, grouped as one, since the later ones replace parts
of the earlier. All the user's, on 2026-12-29.

- **Waxwing** is Ridgerunner's own agent harness: the app draws it natively, where other agents
  get a terminal.
- **Engine:** goose first, on the user's own API key; Claude Code over ACP is second, behind the
  same engine seam (decision 1).
- **Built on goose's loop library** (decision 14): `oi-kit-agent`, pinned at `=0.1.0-alpha.16`,
  with no goose program. This replaced decision 12, which had the app carry a goose binary for
  each platform: there's no goose to deliver. Linking goose itself into `ridged` had been weighed
  and left (1,103 locked packages, an API its authors treat as internal, about 160 MB more on
  every host).
- **Its own binary** (decision 18): `ridged` spawns `waxwing` for each session and talks to it
  over pipes in JSON lines, the CLI's JSON output. The same binary is the CLI. `ridged` stays
  free of network code, TLS and C, and a crash in the loop takes down only its own session. The
  app carries `waxwing` for each platform and puts it on each host, as it does `ridged`.

The first run builds the skeleton on this: the `waxwing`, `waxwing-cli` and `waxwing-wire`
crates. The evidence is in the spikes `spike/native-agent` and `spike/waxwing-loop`.

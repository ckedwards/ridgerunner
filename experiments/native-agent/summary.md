# Native-agent spike: summary

## Summary

Research on a native agent, the after-1.0 note that named omp's RPC mode. The spike's README compares the options from their sources and recommends the **Agent Client Protocol (ACP)**. That's the user's decision; no decisions-table row is added.

```mermaid
flowchart LR
    C[native-agent-spike<br/>agent-client-protocol 5.9.0, Apache-2.0] -- ACP over stdio --> O[omp 19.8.9 acp]
    C -- ACP over stdio --> P[copilot 1.0.129 --acp]
    C -- ACP over stdio --> A[claude-agent-acp 0.119.0] --> CC[the user's claude 2.1.337]
    C -- ACP over stdio --> G[goose 1.64.0 acp]
    G -- MCP over stdio --> T[native-agent-spike tools<br/>the app's tools]
```

```diff
 experiments/
+└── native-agent/   # one Rust ACP client: probe, run, resume, cancel, and an MCP tool server; README with the comparison
 docs/design.md     # after-1.0 note: what's known now, pointing to the README
```

## Evidence

- **Before:** the note was checked against pi 1.8.0's RPC docs only.
  **After:** the same client drove all three agents. With Copilot and Claude Code it streamed a reply and tool calls with diffs, approved an edit (`git diff` showed it applied), cancelled a turn (15 ms and 64 ms to `cancelled`), and `session/load`ed the session in a new process, where the agent remembered the edit. omp ran the handshake, a new session and a load; it has no sign-in here, so it ran no turn.
- Startup: 131–520 ms to `initialize`. Memory: 215–383 MiB per agent at idle (the Claude adapter's Node accounts for 136 MiB). The client's own wire-to-handler delay: median 150–550 µs. Full tables are in the README.
- **goose, an open harness on the app's tools:** `native-agent-spike tools` serves read, edit, write, shell and todo tools over MCP. Each edit is reviewed before it's written, and its diagnostics come back after. Given those tools through `_meta.enabledExtensions`, goose listed only them, none of its own. goose took 10 ms to `initialize` and 120 ms to a new session, and sat at 51 MiB at idle. A turn with a model hasn't run yet: it waits on an API key.

## Merge Danger

**Door:** two-way

A spike folder and a paragraph of the design doc; nothing in `crates/` changes.

**Blast Radius:** none

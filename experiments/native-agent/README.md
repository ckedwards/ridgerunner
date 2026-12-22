# Spike: a native agent, driven over a protocol

Research for the "native agent" note in [the design](../../docs/design.md#risks-and-the-order-of-work)'s
after-1.0 list: the app drives an agent over a protocol and draws it in GPUI, with replies as
rendered markdown, edits in the diff view, tool calls linked to their files, permission prompts
as real buttons, and the agent's state known for certain. The note named oh-my-pi (`omp`) and
its RPC mode. The question was whether omp is the right fit against the other options, and then
how the best one would fit the app. Throwaway code: the aim is an answer, not code to keep.

Status, on 2026-12-21: **the Agent Client Protocol (ACP) fits better than omp's own RPC, and
omp is one of the agents it reaches.** One Rust client, on an Apache-2.0 crate, drove three
agents here: omp natively, GitHub Copilot's CLI natively, and Claude Code through an Apache-2.0
adapter. With Copilot and Claude Code it streamed a reply and tool calls, approved an edit,
cancelled a turn, and loaded the session again in a new process. With omp it ran the handshake,
a new session and a load, but no turn, as it has no sign-in here. Which way to go is the user's
decision; the recommendation and its risks are [below](#recommendation).

## Running it

```
cargo build --release
B=target/release/native-agent-spike
env -u RIDGE_SESSION -u RIDGED $B probe  --cwd <repo> -- copilot --acp --stdio
env -u RIDGE_SESSION -u RIDGED $B run    --cwd <repo> --prompt "…" [--mode default] -- <agent>
env -u RIDGE_SESSION -u RIDGED $B resume --cwd <repo> --session <id> --prompt "…" -- <agent>
env -u RIDGE_SESSION -u RIDGED $B cancel --cwd <repo> --after 4000 --prompt "…" -- <agent>
```

`--log <file>` writes every raw frame both ways with a timestamp, and the agent's stderr;
`--approve once|always|reject` picks the answer to permission prompts, by the option's kind;
`--mcp <name>=<command>` hands the agent an MCP server in `session/new`. The three agents:

```
<omp> acp                                  # omp 19.8.9, the release binary
copilot --acp --stdio                      # Copilot CLI 1.0.129
CLAUDE_CODE_EXECUTABLE=$(command -v claude) \
  node <claude-agent-acp>/dist/index.js    # adapter 0.119.0 over the user's claude 2.1.337
```

The agent's stdio goes through a tee that timestamps each frame before the
`agent-client-protocol` crate parses it, as `ridged` would relay it. Memory is the agent's
whole process tree, read from `/proc` every 100 ms. The client clears `RIDGE_SESSION` and
`RIDGED` from the agent's environment, and the commands above do too: see
[the first finding](#findings-from-the-spike).

## Recommendation

**ACP as the app's one protocol for native agents,** with the agent chosen per run as today.

- **It reaches the agents the app already runs:** Copilot natively, Claude Code through an
  Apache-2.0 adapter, and omp natively. Also Codex (adapter), Gemini CLI, goose, opencode,
  Cline and some 40 more in [its registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json).
  omp's RPC, Codex's app-server and Claude Code's stream-json each reach one agent.
- **It covers the vision** in design.md: streamed text and thoughts, tool calls with a kind,
  status, absolute file locations and `diff` content, permission requests with named options,
  plans, cancellation, session load, list and resume, models and modes as config options, and
  MCP servers handed over per session. Each was seen on the wire here.
- **The license is clean:** the spec and every official SDK are Apache-2.0. The Rust crate
  `agent-client-protocol` resolves to 142 packages, all permissive, none GPL. Zed's own GPL
  crates (`acp_thread`, `agent_servers`) depend on it, not the other way round.
- **It's stdio JSON lines with absolute paths,** so it runs where `ridged` runs, on SSH hosts
  and in containers, through the same relay as a terminal.
- **Sessions are the agent's own:** an ACP session id is Claude Code's or Copilot's own id, in
  its own store, so `SavedRun.conversation` carries over, and a conversation can move between
  the terminal and the native view.

The risks:

- **ACP v2 is coming, and it breaks v1.** v2 has been in Preview since 2026-11-20 and isn't
  frozen. It removes `session/load` (use `session/resume` with `replayFrom`), session modes,
  and the client-side `fs/*` and `terminal/*` methods. Every agent speaks v1 today; the crate
  and the adapters serve both. v2 suits the app better: its `state_update` says idle or running
  outright, and it's built for reconnecting. Building on v1 means one migration later, and
  using none of v1's client-side methods keeps it small.
- **The Rust crate's API churns:** majors 1 to 5 between June and November 2026, though the wire
  protocol stayed at 1. Pin it exactly and keep it behind one module.
- **Claude Code's terms are unclear for this.** The adapter is built on Anthropic's Agent SDK,
  whose docs say "Unless previously approved, Anthropic does not allow third party developers to
  offer claude.ai login or rate limits for their products, including agents built on the
  Claude Agent SDK." The legal page carves out "an end user … signing in to the unmodified
  Claude Code binary with their own Claude subscription", and requires the binary unmodified
  and sign-in through Anthropic's own flow. Running the user's own `claude` through the adapter,
  with the app never touching a token, looks like the carve-out, but nothing says so outright.
  Worth asking Anthropic before Claude Code goes native. Until then it can stay in a terminal,
  as it is now.
- **The adapter needs Node 22 on each host,** or its standalone build, which bundles Anthropic's
  proprietary CLI and can't ship with the app. It also costs 136 MiB per run.
- **Agents differ under one protocol.** Copilot sends no diff with its permission request, only
  after the edit; Claude's adapter sends one with the request. omp answers a prompt with no
  model as a generic internal error, not ACP's `auth_required`. A native view must cope with
  what each one leaves out.

Not recommended:

- **omp's own RPC** (`omp --mode rpc`). It's the richest single protocol: approvals carry the
  tool call they gate, a `session_settled` frame, host tools called back over stdio, todos,
  forms. But it reaches one agent, and it moves fast: 121 releases in three months, about six
  wire-level breaks in them, and `docs/rpc.md` changed 207 times. It's a Bun binary of 356 to
  387 MB. omp's ACP mode covers what the app needs from it, and MCP stands in for host tools.
- **Claude Code's stream-json** (`claude -p --input-format stream-json`, with the control
  protocol the SDKs use). Rich, and the agent the user uses most, but its control protocol is
  documented only inside the SDK reference, with no stability promise ("Patch releases can
  include breaking changes"), and the CLI and TypeScript SDK are proprietary. Writing a client
  in Rust means rebuilding the SDK on an internal protocol. If the adapter's Node is the
  problem, this is the fallback, with the same terms question.
- **Codex's app-server.** Well specified, with a stable surface, a generated schema and static
  musl builds, but one agent, no published Rust crate, and no language servers. ACP reaches it
  through `codex-acp`.
- **opencode's HTTP API.** It needs a TCP port, and version 2 broke its API and dropped language
  servers. `opencode acp` speaks ACP over stdio.

## The options compared

Checked on 2026-12-21 against each project's repository, docs and license file, with the
versions in [Sources](#sources).

| | ACP | omp RPC | pi RPC | Claude Code stream-json | Codex app-server | opencode server |
|---|---|---|---|---|---|---|
| Agents reached | ~50: Copilot, Gemini, goose, opencode, Cline, omp native; Claude Code, Codex, pi by adapter | omp | pi | Claude Code | Codex | opencode |
| Transport | JSON-RPC 2.0, stdio lines | own JSON lines, stdio | own JSON lines, stdio | JSON lines, stdio | JSON-RPC, stdio lines (WebSocket experimental) | HTTP + SSE on a TCP port |
| Streaming | text, thought chunks | text, thinking, tool-call deltas | same | raw API deltas | item deltas | text, reasoning deltas |
| Cancel | `session/cancel` | `abort` and variants | `abort` | `interrupt` control request | `turn/interrupt` | `interrupt` |
| Tool approval | `session/request_permission`, named options by kind | approval `select` with its `toolCallId`; default mode never asks | none built in | `can_use_tool` control request | exec and file-change approval requests | `permission.asked`, reply once, always or reject |
| Edits as diffs | `diff` content: path, old, new | unified diff in the edit's result | diff in the result | old and new strings; structured patch after | `fileChange` with diffs, a turn diff | `session.diff`, patches |
| Plan or todos | `plan` entries | `todo_updated`, plan approval | none (extension) | TodoWrite tool calls | `turn/plan/updated` | experimental |
| Resume | `session/load` (replays), `session/resume`, `session/list` | `open_session`, `switch_session`; no list | `switch_session`; no list | `--resume`, SDK lists from internal files | `thread/resume`, `thread/list` | sessions, live events only |
| Runs over `ridged`'s stdio | yes | yes | yes | yes | yes | needs a port forward |
| Language servers | none in the protocol | built in, 50+ servers, stdio, own mux | none | plugins, stdio only | none | none in v2 |
| Providers | the agent's | 60+, OAuth or keys | many | Anthropic, Bedrock, Vertex, Foundry | OpenAI, ChatGPT sign-in | many |
| Stability | protocol v1 unchanged since 2025-09, v2 in Preview | ~6 wire breaks in 3 months | last break 2026-08 | no promise | stable and experimental surfaces | v2 broke the API (2026-09) |
| License | Apache-2.0 (spec, SDKs) | MIT; Rust client MIT, unpublished | MIT | proprietary CLI and TS SDK; Python SDK MIT | Apache-2.0 | MIT |

Notes:

- **GPL agents as a separate process:** none of the candidates is GPL. If one were, running it
  as its own program over pipes is aggregation rather than a combined work, by the FSF's own
  [FAQ](https://www.gnu.org/licenses/gpl-faq.html#MereAggregation), so it wouldn't make the app
  GPL; shipping it with the app would bring the GPL's terms for that program only. Crush is
  FSL-1.1, not open source, and has no embedding protocol worth the trouble.
- **Proprietary agents:** Copilot's CLI, Claude Code, Kiro, Cursor and Augment are proprietary.
  The app doesn't link or ship them; it starts what the user installed, as it does now.
- **Codex** also has an experimental app-server daemon for SSH-launched remote use, and static
  musl builds on every release.

## ACP in depth

### 1. The protocol today, against what design.md assumed

design.md's note assumed "an RPC mode over stdio, JSON lines of commands and events", omp's.
ACP is the same shape, standardized: JSON-RPC 2.0, one message per line over stdio, requests
both ways. Stable v1, from [the schema](https://github.com/agentclientprotocol/agent-client-protocol/tree/main/schema/v1)
at 1.39.0:

- **The client asks:** `initialize` (version and capabilities, both ways), `authenticate`,
  `session/new` (an absolute `cwd`, MCP servers), `session/load`, `session/resume`,
  `session/list`, `session/close`, `session/delete`, `session/prompt`, `session/cancel`,
  `session/set_mode`, `session/set_config_option`, `session/set_title`, `logout`.
- **The agent asks:** `session/request_permission`, and only if the client offers them,
  `fs/read_text_file`, `fs/write_text_file`, `terminal/*` and `elicitation/create` (forms).
- **The agent tells:** `session/update`, one of `agent_message_chunk`, `agent_thought_chunk`,
  `user_message_chunk`, `tool_call`, `tool_call_update`, `plan` (and `plan_update`,
  `plan_removed`), `available_commands_update`, `current_mode_update`, `config_option_update`,
  `session_info_update`, `usage_update`, `notice`, and compaction and subagent updates.
- **A tool call** has an id, a title, a kind (`read`, `edit`, `delete`, `move`, `search`,
  `execute`, `think`, `fetch`, …), a status (`pending`, `in_progress`, `completed`, `failed`),
  absolute `locations` with lines, its raw input and output, and content: text, a `diff`
  (absolute path, old text or none for a new file, new text), a terminal, or a subagent.
- **A permission request** names the tool call and offers options, each with an id, a name and
  a kind (`allow_once`, `allow_always`, `reject_once`, `reject_always`). The answer is an option
  or `cancelled`.
- **A turn ends** when `session/prompt` answers, with a stop reason: `end_turn`, `max_tokens`,
  `max_turn_requests`, `refusal` or `cancelled`.
- **Models** are a config option with category `model`, beside `mode`, `thought_level` and
  `speed`; the unstable `session/set_model` was removed in 2026-06.

Against the vision:

| design.md wants | ACP gives |
|---|---|
| Replies as rendered markdown | text chunks, markdown by convention |
| Edits in the diff view | `diff` content per tool call; Claude's adapter sends it before approval, Copilot only after |
| Each tool call linked to its file | absolute `locations` with lines |
| …or its browser tab | the browser tools are `ridged mcp`'s, so their calls arrive as MCP tool calls with their arguments |
| Extensions' dialogs as real buttons | permission options; `elicitation/create` forms; omp asks plan approval as a form |
| The agent's state known for certain | a pending permission request means needs you; the prompt's answer means done; v2 adds `state_update` |

Missing from v1: a way to reattach to a turn in flight, which v2's `session/resume` with
`replayFrom` and its idempotency keys add; and anything for the agent's current folder.

### 2. Where the agent runs

The agent runs on the workspace's host, beside `ridged`, as Claude Code does in its terminal
now, and the app talks to it through `ridged`:

- **A session of pipes, not a PTY:** `ridged` starts the agent through the user's login shell, as
  `PtyOpen` does, with stdin and stdout as pipes, and relays lines both ways. SSH and
  `docker exec` chains work unchanged, since it's only bytes.
- **It outlives the app,** as terminals do. While no app is attached, `ridged` keeps the frames
  the agent sends, and its requests waiting for an answer, such as a permission prompt, and
  replays them on attach, as a terminal replays its recent output. v1 has nothing for this
  itself.
- **Paths are the host's:** every path in ACP is absolute, in the agent's filesystem, which on a
  remote host is the host's, as `ridged`'s places already are.
- **No client file or terminal methods:** the app offers neither `fs` nor `terminal`, so agents
  use their own tools on the host. v2 drops them anyway. Gemini CLI switches its file access to
  the client when `fs` is offered; omp runs its commands in client terminals when `terminal`
  is.
- **The agent must not inherit the run's identity:** see [the first finding](#findings-from-the-spike).

### 3. Sessions

- **The agent's own store:** Claude Code's ACP sessions are `~/.claude/projects/<folder>/<id>.jsonl`,
  the session id ACP gives is that id, and the app's terminal command already resumes from
  there. Copilot's are `~/.copilot/session-state/<id>/`. omp's are under its agent folder, by
  its own id. So `SavedRun.conversation` (`crates/app/src/state.rs`) holds the ACP session id
  with no new field, and a run could switch between the terminal and the native view without
  losing its conversation.
- **The id is the agent's choice,** returned by `session/new`, as Copilot's is now, not chosen
  by the app as Claude Code's `--session-id` is.
- **After the app restarts or updates,** the agent is still running in `ridged`: the app
  attaches and gets the frames replayed, as above.
- **After `ridged` or the machine restarts,** the app starts the agent and sends `session/load`,
  which replays the conversation as updates before it answers: 6 updates in 639 ms for Claude
  Code, 13 in 421 ms for Copilot, both short conversations. A long one replays everything;
  `session/resume` skips the replay, which then needs a copy of the conversation in the app.
  Not measured on a long conversation.
- **After an update, with a run left in the old `ridged`**
  (`fix/old-ridged-exits-after-update`): the same rule fits. The agent's `ridged mcp` is the
  old build's, so the run shows as still in the old server until Restart here, which ends the
  old agent and starts it in the new server with `session/load`. ACP is the agent's protocol,
  not `ridged`'s, so the old agent's frames could even be relayed to the new app read only
  across builds.

### 4. Language servers

ACP says nothing about them. Each agent has its own way, and all three here take a stdio
command:

- **omp:** `lsp.json` in its agent folder or the project, each server a `command` it runs over
  stdio, 50+ built in. It already shares servers itself, through a per-project mux over a Unix
  socket, and detects `lspmux` for rust-analyzer.
- **Claude Code:** plugins' `lspServers` or `.lsp.json`, loadable for one session with
  `--plugin-dir`; "`transport`: `stdio` (default) or `socket`. Claude Code accepts `socket` but
  runs every server over stdio."
- **Copilot:** `~/.copilot/lsp-config.json` or `.github/lsp.json`, each a `command`.

So one answer serves them all: a `ridged` subcommand that speaks LSP over stdio and connects to
the server `ridged` keeps for the worktree, given to each agent as its server's command. The
hard part is in `ridged`: LSP has one client per server, so sharing one among the app's editor
and an agent means multiplexing, with request ids rewritten, each client's open documents
tracked, and server requests routed, as `lspmux` does. Not tried here.

### 5. Models and sign-in

- **Models:** a config option of category `model` from `session/new`. Claude Code offered its
  models with `opus` current, an effort level and fast mode; Copilot offered `auto`; omp, with
  no sign-in, offered none.
- **Sign-in is the agent's own,** and credentials stay where the agent keeps them, on the host
  it runs on, as now. `initialize` lists the agent's methods: Copilot's is a terminal method,
  `copilot login`, which a client runs in a terminal; omp's is "use existing local
  credentials"; Claude's adapter lists none and uses the CLI's login. So the app signs in by
  running the agent's own login in a `ridged` terminal on the host, and never touches a token,
  which is what Anthropic's terms ask of Claude Code.
- **omp** stores credentials in `~/.omp/agent/agent.db`, and has an auth broker so remote hosts
  never hold refresh tokens. It didn't honor its config folder for its native addon: it
  unpacked that into `~/.omp/natives/` regardless.

### 6. The app's agent features, mapped

| Today | Natively, over ACP |
|---|---|
| **Working,** from hooks (`UserPromptSubmit`, tools) | from `session/prompt` sent until it answers |
| **Needs you,** from `PermissionRequest`, `Notification`, `AskUserQuestion` and `ExitPlanMode` | a pending `session/request_permission` or `elicitation/create`, with the question itself |
| **Done,** from `Stop`, `StopFailure`, `Interrupt` | the answer to `session/prompt`, with its stop reason |
| Hooks written per agent, through `--settings` or Copilot's global file | not needed for state |
| The run following its agent into another worktree (`CwdChanged`) | nothing in ACP; Claude's hooks could still pass through the adapter's `_meta.claudeCode.options.extraArgs`, untested |
| `ridged mcp`, through `--mcp-config` or `--additional-mcp-config` | `mcpServers` in `session/new` and `session/load`: shown here with Copilot, which listed all 14 tools |
| `start_run`'s first prompt, after `--` on the command line | the first `session/prompt` |
| "Claude Code asks before each" tool | the app's own buttons, from the request's options |
| The agent's pane, a terminal | a conversation view: markdown text, collapsible thoughts, tool calls with their files and diffs, permission buttons, the plan as a checklist, model and mode as pickers, the agent's commands for `/` |

Caveat on done: Claude Code's docs warn that a background task's notification can start a turn
after one ends. The adapter queues prompts; v2's `state_update` has a `background` list for it.

## An open harness on the app's tools: goose

Added after the first write-up, at the user's direction. They want an open harness, not a
proprietary one, that does the hard parts (the loop, providers, compaction, sessions) while the
app makes it feel native. The way to get that is for the app to own the tools the agent acts
through: edits reviewed in the diff view before they're written, commands in the app's
terminals, diagnostics from the language server `ridged` keeps, approvals and questions as
buttons. That works with any harness that lets the host switch its own tools off. goose
(Apache-2.0, part of the Linux Foundation's Agentic AI Foundation, Rust) was tried first.

`native-agent-spike tools` is the app's side: an MCP server over stdio, standing in for what
`ridged mcp` would serve, with `read_file`, `edit_file`, `write_file`, `shell` and
`todo_write`. An edit computes its diff and puts it up for review (`--review approve|reject`
here, the diff view in the app) before writing; once written, the file's diagnostics come back
with the result (`--diagnostics "<command with {file}>"`, a stand-in for the language server).
Results carry `_meta.tool_locations`, which goose turns into ACP `locations`. `--app-tools
<command>` on the client sends it as goose's `_meta.enabledExtensions`, the session's whole
tool set.

```
env -u RIDGE_SESSION -u RIDGED GOOSE_PATH_ROOT=<dir> GOOSE_DISABLE_KEYRING=1 \
  GOOSE_PROVIDER=anthropic GOOSE_MODEL=claude-haiku-5-5 GOOSE_MODE=approve \
  ANTHROPIC_API_KEY="$(cat <key file>)" \
  $B run --cwd <repo> --app-tools "$B tools --root <repo> --diagnostics '…'" --prompt "…" -- goose acp
```

Found, on 2026-12-21, with goose 1.64.0 (the static musl release, 160 MB):

- **It's light:** `initialize` in 10 ms, a new session in 120 ms, 51 MiB resident at idle,
  against 215 to 383 MiB for the other three. `GOOSE_PATH_ROOT` keeps its config, data and
  state out of the home folder.
- **The app's tools replace goose's own:** with `enabledExtensions`, goose's tool list was
  exactly `ridgerunner__edit_file`, `read_file`, `shell`, `todo_write` and `write_file`; without
  it, goose's `edit`, `write`, `shell`, `tree`, `analyze`, `delegate` and more. Its subagent
  tool goes too, so the app would list goose's `summon` extension beside its own to keep
  subagents.
- **The tool server works on its own:** an edit's diff came back with its file and line; a
  broken edit came back with its syntax error as diagnostics; a rejected one was refused with
  nothing written.
- **Not run yet:** a turn with a model, which waits on an API key for the user's credits. The
  test will use Claude Haiku 5.5 and stay small: a plan, one edit through review, one command,
  and the session loaded again.

What goose has and lacks against omp, from its source at v1.64.0:

| | goose has | The app would own |
|---|---|---|
| Loop and context | the agent loop, compaction (automatic and `/compact`), goals (`/goal`), steering (unstable) | — |
| Subagents | `delegate`, with a model per call | — |
| Providers | 60+, ChatGPT and Copilot sign-ins, keyring credentials | — |
| Customizing | skills, custom agents, slash commands and recipes, hooks, `AGENTS.md`, MCP | — |
| Approvals | `approve` and `smart_approve` modes, as ACP permission requests | buttons |
| Sessions | load (replays), list, fork, rewind | the tree drawn from fork and rewind |
| Edits | find-and-replace, no diff in ACP | an edit tool with review and a diff |
| Language servers | none | diagnostics from `ridged`'s server, returned by the edit tool |
| Plans and todos | a free-text todo tool, no ACP `plan` updates | a `todo_write` tool drawn as a checklist |
| Plan mode | none | a session with read-only tools and a planning prompt, then the full set |
| Questions | MCP form requests, forwarded to the client | an `ask` tool, or forms |
| Follow-up queue | none | kept by the app |

Against it: every goose-specific ACP method is named unstable, and `enabledExtensions` is
goose's, not ACP's. Two open pull requests matter: one adds a flag that limits a session to the
client's tools (aaif-goose/goose#13641), the other stops client MCP servers restarting on load
(#14277). goose is a general agent, not tuned for code as omp is, so the quality of the edit
tool is the app's to get right.

## What the spike measured

On 2026-12-21, on Linux x86-64, local agents, a two-line Python repository.

| | omp 19.8.9 | Copilot CLI 1.0.129 | Claude Code 2.1.337, adapter 0.119.0 |
|---|---|---|---|
| Spawn to `initialize` answered | 131–170 ms | 207–240 ms (930 cold) | 299–520 ms |
| `session/new` | 287–519 ms (1,672 first run) | 349–876 ms | 475–604 ms |
| `session/load`, short conversation | 396 ms (empty) | 421–447 ms, 13 updates | 639 ms, 6 updates |
| Resident at idle, whole tree | 248–293 MiB | 215–237 MiB | 372–383 MiB (adapter's Node 136) |
| Resident at peak, in a turn | not run | 278–283 MiB | 465–495 MiB |
| Prompt to first update | not run | 17–21 ms | 29–188 ms |
| Approve to the tool's next update | not run | 25 ms | 25 ms |
| `session/cancel` to the turn's end | not run | 15 ms | 64 ms |
| Text chunks | not run | bursts, 0.5–3 ms apart | ~50 ms apart |

- **The client's own share of event latency,** from a frame read off the pipe to the crate's
  handler running: median 150 to 550 µs, 99th percentile 0.5 to 2.4 ms, over 25 to 102 updates
  a run. The spike's client itself was 6 MiB resident.
- **For comparison,** the terminal Claude Code processes running on this machine at the time
  held 273 to 422 MiB each. The native view adds the adapter's 136 MiB per Claude run.
- **First text** came 2.2 to 7.2 s after the prompt, which is the model, not the protocol.
- **omp ran no turn:** it has no sign-in here, and signing in to a model provider for the spike
  wasn't in scope. Its approvals, diffs and plans over ACP were read from its source
  (`packages/coding-agent/src/modes/acp/` at `1559cae`), not seen.

## Findings from the spike

- **A test agent reported itself as the user's run's agent.** Commands run inside a run inherit
  its `RIDGE_SESSION` and `RIDGED`. Copilot's hooks live in one global file,
  `~/.copilot/hooks/ridgerunner.json`, and report to `ridged` whenever those are set, so the
  Copilot this spike started sent the run's "needs you" and "done", and its own session id. The
  saved conversation wasn't changed, but a native harness must start its agents without the
  parent run's identity, and give it only to the processes that should report as the run:
  `ridged mcp`'s environment in `McpServerStdio.env`, not the agent's own.
- **Claude Code's own mode decides whether it asks:** the adapter started in the user's "auto"
  mode, which asks nothing; the spike set "default" with `session/set_mode` to get a permission
  request. The app would pick the mode per session as it does with flags now.
- **Copilot wants to be told it's interactive:** clients it doesn't recognize are treated as
  automation unless `initialize` carries `_meta["github.com/copilot"].interactive`. It asked for
  the edit here regardless.
- **Copilot's permission request carries no diff;** the diff comes with the tool's completion.
  Claude's adapter sends the diff with the request, so the user can see the edit before
  approving it.
- **omp's unsigned prompt fails as `-32603 Internal error`,** with the reason in `data.details`,
  rather than ACP's `auth_required`, so the app can't tell sign-in problems apart from other
  errors without reading text.
- **Model ids and modes are the agent's:** Copilot's modes are URLs
  (`https://agentclientprotocol.com/protocol/session-modes#agent`), Claude's are words
  (`default`, `acceptEdits`, `plan`, `auto`, `bypassPermissions`).
- **The crate works as a client** with one transport, `ByteStreams` over any `AsyncRead` and
  `AsyncWrite`, which fits a stream relayed through `ridged`. It needs no tokio, though the
  spike used it.

## Sources

Checked 2026-12-21 and 22. Versions are the latest at the time unless stated.

- ACP: [spec repository](https://github.com/agentclientprotocol/agent-client-protocol) at
  `9816eee`, schema v1.39.0 and v2.0.0-beta.8 (2026-12-16), [v2 Preview](https://github.com/agentclientprotocol/agent-client-protocol/blob/main/docs/announcements/acp-v2-preview.mdx),
  [v2 migration](https://github.com/agentclientprotocol/agent-client-protocol/blob/main/docs/protocol/v2/migration.mdx),
  [governance](https://github.com/agentclientprotocol/agent-client-protocol/blob/main/docs/community/governance.mdx)
  (Zed and JetBrains), [registry](https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json).
- Rust crate: [`agent-client-protocol` 5.9.0](https://crates.io/crates/agent-client-protocol)
  (2026-12-11, Apache-2.0), [rust-sdk](https://github.com/agentclientprotocol/rust-sdk) at `7eafd8b`.
- Claude Code: CLI 2.1.337 here, npm 2.1.354; [headless](https://code.claude.com/docs/en/headless),
  [CLI reference](https://code.claude.com/docs/en/cli-reference),
  [Agent SDK overview](https://code.claude.com/docs/en/agent-sdk/overview),
  [TypeScript reference](https://code.claude.com/docs/en/agent-sdk/typescript),
  [hosting](https://code.claude.com/docs/en/agent-sdk/hosting),
  [legal and compliance](https://code.claude.com/docs/en/legal-and-compliance),
  [plugins reference](https://code.claude.com/docs/en/plugins-reference);
  `@anthropic-ai/claude-agent-sdk` 0.3.354 ("All rights reserved"),
  [Python SDK](https://github.com/anthropics/claude-agent-sdk-python) 0.2.201 (MIT);
  [`claude-codes`](https://crates.io/crates/claude-codes) 2.1.354, a community Rust crate for
  stream-json (Apache-2.0), not audited.
- Claude Code's adapter: [claude-agent-acp](https://github.com/agentclientprotocol/claude-agent-acp)
  at `53364f5`, npm 0.119.0, Apache-2.0, on the Agent SDK 0.3.353.
- omp: [can1357/oh-my-pi](https://github.com/can1357/oh-my-pi) at `1559cae`, v19.8.9
  (2026-12-22), MIT; [docs/rpc.md](https://github.com/can1357/oh-my-pi/blob/1559cae582e9a6247fbe22de161d9eee3f406086/docs/rpc.md),
  [approval mode](https://github.com/can1357/oh-my-pi/blob/1559cae582e9a6247fbe22de161d9eee3f406086/docs/approval-mode.md),
  [LSP config](https://github.com/can1357/oh-my-pi/blob/1559cae582e9a6247fbe22de161d9eee3f406086/docs/lsp-config.md),
  [auth broker](https://github.com/can1357/oh-my-pi/blob/1559cae582e9a6247fbe22de161d9eee3f406086/docs/auth-broker-gateway.md).
- pi: [earendil-works/pi](https://github.com/earendil-works/pi) v1.11.0 (2026-12-21), MIT;
  1.8.0 installed here, with its docs in `/usr/lib/pi-coding-agent/docs/`.
- Codex: [openai/codex](https://github.com/openai/codex) rust-v0.179.0 (2026-12-17), Apache-2.0;
  [app-server docs](https://learn.chatgpt.com/docs/app-server),
  [schema](https://github.com/openai/codex/tree/main/codex-rs/app-server-protocol/schema);
  [codex-acp](https://github.com/agentclientprotocol/codex-acp) 2.16.2.
- opencode: [anomalyco/opencode](https://github.com/anomalyco/opencode) v2.6.6 (2026-12-20), MIT;
  [OpenAPI](https://github.com/anomalyco/opencode/blob/dev/packages/protocol/openapi.json),
  [v1 migration](https://github.com/anomalyco/opencode/blob/dev/services/site/src/docs/content/migrate-v1.mdx).
- Others: [goose](https://github.com/aaif-goose/goose) v1.64.0 (Apache-2.0, ACP native);
  [Gemini CLI](https://github.com/google-gemini/gemini-cli) v0.74.1 (Apache-2.0, `--acp`);
  [Copilot CLI](https://github.com/github/copilot-cli) 1.0.129 here (proprietary, `--acp`);
  [Cline](https://github.com/cline/cline) 3.0.77 (Apache-2.0, `--acp`);
  [Crush](https://github.com/charmbracelet/crush) v1.1.0 (FSL-1.1-MIT).

Not verified: Anthropic's view of a native client over the user's own `claude`; omp's
approvals, diffs and plans over ACP in a live turn; `session/load` on a long conversation;
sharing one language server between the app and an agent.

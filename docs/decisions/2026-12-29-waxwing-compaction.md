# Compaction in Waxwing

Decisions 20, 21 and 23 of the Waxwing plan, grouped. All the user's, on 2026-12-29.

- **Required** (decision 20): "we will need compaction. that is a rewuirment for a long running
  coding agent". In the spike, the library's in-band compaction compacted a task mid-turn from
  17.6k to 4.8k tokens, and the model still listed every file and bug without rereading.
  Standalone mode took twice as long and cost 2.5 times as much.
- **Configurable, with reasonable defaults** (decisions 21 and 23, "sure"): one setting in the
  first run, the point in tokens at which it compacts, with a default for each model (about 80K
  on Haiku 5.5, below the 100K point where its price per token goes up). It lives in Waxwing's
  config file. `/compact`, to compact by hand, comes with the later settings run.
- **Not settings:** the mode (in-band) and the summary prompt.

The session's log keeps every message for the user: compaction is written as each old message
hidden from the model, then the summary, not as a replaced conversation.

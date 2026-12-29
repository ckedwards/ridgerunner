# Resource rules

The shell itself will be cheap. The real costs are browser pages, language servers and the
agents, so the rules target those:

1. Nothing loads for a run that is not on screen, but for a run set to close when merged,
   whose pull requests are asked about once a minute (see
   [Closing a run once it's merged](workspaces-and-runs.md#closing-a-run-once-its-merged)).
2. Hidden browser tabs are told they're hidden, and dropped after 30 minutes or when memory
   runs low; they load only once shown.
3. Language servers are opt-in and shut down when idle.
4. File trees and diffs are fetched lazily and virtualized.
5. We measure idle memory and CPU from the first spike onward, and treat regressions as bugs.

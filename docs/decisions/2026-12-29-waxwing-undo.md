# Undo in Waxwing

Decisions 8 and 16 of the Waxwing plan, grouped. Both the user's, on 2026-12-29.

- **Undo** (decision 8): the files the turn changed go back (one changed again since is left and
  named), the model is told with the next prompt, and the conversation stays. No fork, since a
  run holds one session. Whether an undo reaches back more than one turn is to be explored when
  it's built.
- **Cutting a turn out of the model's sight** ("take this request back", decision 16) is a
  follow-up, not in the first run. Undo stays as decision 8 has it.

Neither is in the first run. The session's log keeps every message and records what each tool
call changed, for undo to build on.

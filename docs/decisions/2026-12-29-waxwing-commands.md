# How Waxwing runs commands

Decisions 5, 6 and 7 of the Waxwing plan, grouped. All the user's, on 2026-12-29.

- **A terminal per command** (decision 5), shown as one log of the agent's commands with the
  running ones open. A persistent shell session is a later option. The first run runs each
  command in a plain terminal of the run; the terminal per command is a later run.
- **Questions in a terminal** (decision 6): the agent may answer an ordinary one; the user's own
  answer stands; a password prompt is never the agent's to answer.
- **Background starts** (decision 7): `nohup` and a trailing `&` are refused, so what the agent
  starts stays in a terminal of the run and ends with it. The shell tool refuses them from the
  first run.

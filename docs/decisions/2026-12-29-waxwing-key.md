# Waxwing's key

Decision 17 of the Waxwing plan: the user's idea, filled in by the spike's author, and agreed
("that all makes sense") on 2026-12-29.

- Waxwing's config file says where the key comes from, never the key itself: an environment
  variable, the system keychain (macOS Keychain, Linux Secret Service), or a command such as a
  password manager's.
- The app reads it on the user's machine; the `waxwing` CLI reads the same file when run alone.
- The key goes to `ridged` in the message that starts a session, over the link already there
  (local socket, `ssh` stdio, `docker exec`), with no extra encryption: "secure only really
  matters with ssh", and SSH already encrypts.
- On the host it stays in memory: never on disk, never in the environment of the run's terminals
  or the agent's commands, never in logs or `ps`. It reaches the loop over a pipe.
- After `ridged` restarts, a session waits for the app to send it again.

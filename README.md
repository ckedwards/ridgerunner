# Ridgerunner

A lightweight desktop app for running and supervising coding agents across local, SSH and
container workspaces: agent terminals, a code viewer and editor with a clear view of what
changed, good markdown rendering, and an embedded browser for pull requests.

Status: the spikes in the design are done up to the sixth; the app is being built in
`crates/`, and opens a window of workspaces with their terminals and agent.

- [Installing it](docs/install.md), on macOS or Linux:

  ```sh
  curl -fsSL https://raw.githubusercontent.com/ckedwards/ridgerunner/master/scripts/install.sh | sh
  ```

- [Initial design](docs/design/README.md)
- [Contributing](CONTRIBUTING.md)

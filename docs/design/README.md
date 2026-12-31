# Ridgerunner: initial design

Status: spikes 1 to 6 done (their code isn't kept; the browser on Linux only), the window mocked
up (in mockups kept outside the repository), the app being built in `crates/` · Started 2026-12-18

A ridgerunner walks a stretch of the Appalachian Trail, keeps watch over it, and helps hikers along.
This app does the same for coding agents working in their own worktrees.

## What it is

A lightweight desktop app for running and supervising coding agents across many workspaces,
each with one or more runs: an agent in a worktree of its own, started from the workspace's
lookout.
It is inspired by Herdr, but shaped around one person's workflow: terminals for agents, a fast
read-first code and diff viewer, good markdown rendering, and a browser for pull requests, all in
one window.

## Goals

- **Works anywhere the code lives:** local folders, SSH hosts, and containers behave the same.
- **Agent terminals:** real terminals good enough to live in all day.
- **Code viewer and editor:** folder explorer, each file with its type's icon, syntax
  highlighting, a clear view of what changed, and modest editing by 1.0.
- **Markdown that looks right:** GitHub-flavored markdown, tables, task lists, mermaid, live reload,
  and find in what's rendered.
- **PDFs as documents:** a PDF opens in its file tab, from any host, in the browser's own viewer.
- **The pull request in the app:** each run's pushed code, reviewed on GitHub's own page
  in a view of the run's.
- **An agent of its own:** Waxwing, Ridgerunner's own agent on the user's Anthropic API key,
  drawn by the app: its transcript in markdown, with its thinking and its tool calls linked to
  their files, beside Claude Code and GitHub Copilot in their terminals. Its key, model and
  effort are set in Settings, the key kept in the system keychain. An advanced setting shows
  its tool calls as sent, the model's input and the answer whole, for looking into what it
  did.
- **Workspaces and runs:** a workspace opens a folder, on this machine or an SSH host, a
  devcontainer or a container; a run is an agent in it, in a new worktree.
- **The lookout:** the run in a repository's main checkout, which reads, answers and starts
  runs. No code is written there: its files are read only and its agent's edits and commits are
  refused, until the user unlocks it. Its Runs view lists the workspace's runs, each with what
  its agent is doing and its pull request, under a field that starts one from its first prompt,
  on a branch the agent names. It says when there's something to pull on its default branch, and
  runs start from the remote's. What changes in the checkout anyway shows in a bar, to move to a
  run or discard.
- **Picks up where it left off:** a restart reopens the workspaces, their runs and tabs and the agents'
  conversations as they were.
- **Light on resources:** an idle app with ten runs should cost close to nothing.
- **Light and dark:** themes in pairs, a dark one and a light one, following the system's setting.

## Principles

These come from what Herdr gets wrong for this workflow: its interface is limited by being a
terminal UI, and the app has grown more features than one person needs.

- **Use what a desktop window can do:** real markdown, images, a browser, proper fonts, and a
  diff you can work with a mouse. If a terminal UI could do it just as well, it is not the reason
  this app exists.
- **Small on purpose:** the feature list in this document is the product. A new feature needs a
  case made from daily use, and "another tool has it" is not one.
- **One way to do each thing:** no overlapping panels or modes for the same job.

Out of scope: scheduled automations, cloud machine management, remote control from a phone,
checkpoints, and notes.

## Non-goals (for now)

- An IDE. Editing is in for 1.0 but stays modest: no debugger, refactoring tools or project-wide
  rename.
- Vim keys or any other modal editing.
- Windows. Linux and macOS are the targets; Windows is "maybe later".
- A general-purpose browser. A browser tab holds one page: there are no tabs inside it, and no
  bookmarks, history or extensions.
- Reviewing in general. Other people's pull requests are a job for a normal browser.
- Hover docs and jump-to-definition in v1. Planned, but after the basics.

## The design, by area

- [Layout](layout.md): the window, getting your attention, the status bar, themes, the look and settings
- [Workspaces and runs](workspaces-and-runs.md): adding a workspace, the lookout, starting, closing and restoring runs, the agent and commands
- [Stack](stack.md): what it's built with, what was ruled out, and licenses
- [Architecture](architecture.md): the daemon, containers, the browser host, and the agent's tools
- [Terminals](terminals.md)
- [Files](files.md)
- [Changes](changes.md)
- [Pages](pages.md): browser pages, and the cookie handoff
- [Pull requests](pull-requests.md): the pull request view, stacks, `gh` on the host
- [Editing](editing.md): editing files, and choosing the editor component
- [Resource rules](resource-rules.md)
- [Releases](releases.md)

Beside it:

- [Decisions](../decisions/README.md) made but not yet written into the design
- [History](history.md): risks and the order of work, the spikes, open questions, names, what's left to verify, and references; not design, kept for the record

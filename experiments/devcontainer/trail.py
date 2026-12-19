#!/usr/bin/env python3
"""A new trail from a devcontainer project, as the app would make one: a new
worktree on the host, then a container of its own with the worktree as its
workspace, through the reference `devcontainer` CLI.

    trail.py project <dir>                       make a sample project repository
    trail.py new <repo> <name> [options]         a worktree and its container
    trail.py check <repo> <name>                 git inside the container, and on the host
    trail.py down <repo> <name>                  remove the container and the worktree

Options for `new`:
    --git none|same-path|cli    how git reaches the main repository (default same-path)
        none        a plain worktree, nothing more mounted
        same-path   the main repository's git directory mounted at its host path
        cli         a worktree with relative paths, and the CLI's
                    --mount-git-worktree-common-dir
    --config <path>             a devcontainer.json in the project other than the default
    --docker-path <path>        docker or podman
    --no-lock                   leave the worktree unlocked

Worktrees go beside the repository, in `<repo>.worktrees/<name>`, on a branch
named after them. Prints what happened as JSON, with timings.
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
# Commits made in the spike's throwaway repositories, with a made-up identity.
IDENTITY = ["-c", "user.name=Spike", "-c", "user.email=spike@example.invalid"]


def run(*args, cwd=None, check=True, capture=True, input=None):
    result = subprocess.run(
        [str(a) for a in args],
        cwd=cwd,
        check=False,
        text=True,
        capture_output=capture,
        input=input,
    )
    if check and result.returncode != 0:
        sys.exit(f"{' '.join(map(str, args))} failed ({result.returncode}):\n{result.stderr}")
    return result


def worktree_path(repo: Path, name: str) -> Path:
    return repo.parent / f"{repo.name}.worktrees" / name


def project(directory: Path):
    if directory.exists():
        sys.exit(f"{directory} exists")
    shutil.copytree(HERE / "sample", directory)
    run("git", "init", "-q", "-b", "main", cwd=directory)
    run("git", "add", ".", cwd=directory)
    run("git", *IDENTITY, "commit", "-q", "-m", "Sample project", cwd=directory)
    print(directory)


def new(repo: Path, name: str, git: str, config: str | None, docker_path: str | None, lock: bool):
    timings = {}
    worktree = worktree_path(repo, name)
    started = time.monotonic()
    add = ["git", "worktree", "add", "-q", "-b", name]
    if lock:
        # Locked, so git in another trail's container, where this worktree
        # isn't mounted and looks missing, never prunes it.
        add += ["--lock", "--reason", "a Ridgerunner trail"]
    if git == "cli":
        add.append("--relative-paths")
    run(*add, worktree, cwd=repo)
    timings["worktree"] = time.monotonic() - started

    common = Path(run("git", "rev-parse", "--path-format=absolute", "--git-common-dir", cwd=worktree).stdout.strip())
    # No lockfile: the CLI would write .devcontainer/devcontainer-lock.json
    # into the user's worktree, as a file git doesn't know.
    up = ["devcontainer", "up", "--no-lockfile", "--workspace-folder", worktree]
    if config:
        up += ["--config", worktree / config]
    if docker_path:
        up += ["--docker-path", docker_path]
    if git == "same-path":
        up += ["--mount", f"type=bind,source={common},target={common}"]
    elif git == "cli":
        up += ["--mount-git-worktree-common-dir"]
    started = time.monotonic()
    result = run(*up, check=False)
    timings["up"] = time.monotonic() - started
    # The CLI logs to stderr and prints its result as JSON on stdout's last line.
    try:
        outcome = json.loads(result.stdout.strip().splitlines()[-1])
    except (IndexError, json.JSONDecodeError):
        outcome = {"outcome": "error", "log": result.stderr[-2000:]}
    state = {
                "worktree": str(worktree),
                "common_dir": str(common),
                "git": git,
                "container": outcome.get("containerId"),
                "remote_workspace": outcome.get("remoteWorkspaceFolder"),
                "remote_user": outcome.get("remoteUser"),
                "outcome": outcome.get("outcome"),
                "message": outcome.get("message"),
                "seconds": {k: round(v, 1) for k, v in timings.items()},
    }
    state_path(repo, name).write_text(json.dumps(state))
    print(json.dumps(state, indent=2))


def state_path(repo: Path, name: str) -> Path:
    """What `new` learned, for `check`: where the CLI put the workspace."""
    return repo.parent / f"{repo.name}.worktrees" / f".{name}.json"


def container_of(worktree: Path, docker: str) -> str:
    ids = run(docker, "ps", "-q", "--filter", f"label=devcontainer.local_folder={worktree}").stdout.split()
    if not ids:
        sys.exit(f"no container for {worktree}")
    return ids[0]


def check(repo: Path, name: str, docker: str):
    """Git inside the container: does it find the repository, see the
    worktree as clean, commit, and does the host see the commit? And does
    git inside think the worktree is missing, which `git worktree prune`
    would act on?"""
    worktree = worktree_path(repo, name)
    container = container_of(worktree, docker)
    state = json.loads(state_path(repo, name).read_text())
    inside = state["remote_workspace"]
    remote_user = state["remote_user"] or "root"

    def git(*args):
        # safe.directory from the environment, which git takes as if from
        # the command line: a root user doesn't own the mounted repository.
        env = ["-e", "GIT_CONFIG_COUNT=1", "-e", "GIT_CONFIG_KEY_0=safe.directory", "-e", "GIT_CONFIG_VALUE_0=*"]
        return run(docker, "exec", *env, "-u", remote_user, "-w", inside, container, "git", *args, check=False)

    results = {"container": container[:12], "inside": inside, "user": remote_user}
    version = run(docker, "exec", container, "git", "--version", check=False)
    results["git_version"] = version.stdout.strip() or version.stderr.strip()
    status = git("status", "--porcelain", "--branch")
    results["status"] = status.stdout.strip() if status.returncode == 0 else f"FAILED: {status.stderr.strip()}"
    if status.returncode == 0:
        log = git("log", "-1", "--format=%s")
        results["log"] = log.stdout.strip()
        stamp = str(time.time())
        run(docker, "exec", "-u", remote_user, "-w", inside, container, "sh", "-c", f"echo {stamp} >> hello.txt")
        commit = git(*IDENTITY, "commit", "-q", "-am", f"From the container {stamp}")
        results["commit_inside"] = "ok" if commit.returncode == 0 else f"FAILED: {commit.stderr.strip()}"
        seen = run("git", "log", "-1", "--format=%s", name, cwd=repo).stdout.strip()
        results["host_sees_commit"] = seen == f"From the container {stamp}"
        host_status = run("git", "status", "--porcelain", cwd=worktree, check=False)
        results["host_status_clean"] = host_status.returncode == 0 and host_status.stdout.strip() == ""
        owners = run(
            "find", Path(results_common(worktree)) / "objects", "-newer", worktree / "hello.txt",
            "-not", "-user", str(os.getuid()),
        ).stdout.split()
        results["objects_not_ours"] = len(owners)
        listing = git("worktree", "list", "--porcelain")
        results["prunable_inside"] = "prunable" in listing.stdout
        host_commit = run("git", *IDENTITY, "commit", "-q", "--allow-empty", "-m", "From the host", cwd=worktree, check=False)
        results["host_commit_after"] = "ok" if host_commit.returncode == 0 else f"FAILED: {host_commit.stderr.strip()}"
        results["locked"] = "locked" in run("git", "worktree", "list", "--porcelain", cwd=repo).stdout
        prune = git("worktree", "prune", "-n", "-v")
        results["prune_dry_run_inside"] = (prune.stdout + prune.stderr).strip()
    print(json.dumps(results, indent=2))


def results_common(worktree: Path) -> str:
    return run("git", "rev-parse", "--path-format=absolute", "--git-common-dir", cwd=worktree).stdout.strip()


def down(repo: Path, name: str, docker: str):
    worktree = worktree_path(repo, name)
    ids = run(docker, "ps", "-aq", "--filter", f"label=devcontainer.local_folder={worktree}").stdout.split()
    for container in ids:
        run(docker, "rm", "-f", container)
    run("git", "worktree", "remove", "--force", "--force", worktree, cwd=repo, check=False)
    state_path(repo, name).unlink(missing_ok=True)
    run("git", "branch", "-D", name, cwd=repo, check=False)
    print(f"removed {len(ids)} container(s) and {worktree}")


def main():
    parser = argparse.ArgumentParser()
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("project")
    p.add_argument("dir", type=Path)
    for command in ("new", "check", "down"):
        p = sub.add_parser(command)
        p.add_argument("repo", type=Path)
        p.add_argument("name")
        p.add_argument("--docker-path", default=None)
        if command == "new":
            p.add_argument("--git", choices=["none", "same-path", "cli"], default="same-path")
            p.add_argument("--config", default=None)
            p.add_argument("--no-lock", action="store_true", help="leave the worktree unlocked")
    args = parser.parse_args()
    if args.command == "project":
        project(args.dir.resolve())
        return
    repo = args.repo.resolve()
    docker = args.docker_path or "docker"
    if args.command == "new":
        new(repo, args.name, args.git, args.config, args.docker_path, not args.no_lock)
    elif args.command == "check":
        check(repo, args.name, docker)
    else:
        down(repo, args.name, docker)


main()

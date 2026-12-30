//! The tools: read, search, edit, shell and todo_write, in the same process as
//! the loop. Ported from the spikes' rich tools, with their wording kept.
//!
//! What changed from the spikes: every path is resolved inside the worktree,
//! and one outside it, by `..`, an absolute path or a link, is refused; the
//! shell and the problems after an edit go through the [`Host`]; and an edit
//! with an empty `old_string` makes a new file.
//!
//! A command run by the shell can still reach anything the user can: the
//! worktree bounds the file tools, not the commands.

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};

use crate::host::{Command, Host};

/// What a `read` shows of a file that named no range.
const READ_LINES: usize = 400;
/// The most a `read` answers with, in bytes, whatever its ranges.
const READ_BYTES: usize = 50_000;
/// The most of one line a `read` shows: a minified file's lines run long.
const LINE_BYTES: usize = 2_000;
/// The most of a command's output that goes back to the model: its start
/// and, mostly, its end, where summaries and errors are.
pub const OUTPUT_LIMIT: usize = 30_000;

pub const READ: &str = "read";
pub const SEARCH: &str = "search";
pub const EDIT: &str = "edit";
pub const SHELL: &str = "shell";
pub const TODO: &str = "todo_write";

/// Whether a tool changes anything: what a host's policy and the mark that
/// a call has started are about.
pub fn changes(name: &str) -> bool {
    matches!(name, EDIT | SHELL)
}

/// The tools as the model sees them: name, description, input schema.
pub fn definitions() -> Vec<Value> {
    vec![
        json!({
            "name": READ,
            "description": "Read files of the worktree, with line numbers. Give every file you need in one call: `paths` takes many. A path can carry line ranges, as `src/a.py:40-120` or `src/a.py:5-16,200-260`; without one a file is shown whole, up to 400 lines, with a note saying how to get the rest. A folder's path lists what is in it. Read with this tool, never with cat, head, tail or sed in the shell.",
            "inputSchema": {"type": "object", "required": ["paths"], "properties": {
                "paths": {"type": "array", "items": {"type": "string"},
                    "description": "Files or folders, relative to the worktree, each with optional `:ranges`"}
            }}
        }),
        json!({
            "name": SEARCH,
            "description": "Search the worktree's files for a regular expression. Returns matching lines grouped by file, with line numbers. Use this, not grep or find in the shell.",
            "inputSchema": {"type": "object", "required": ["pattern"], "properties": {
                "pattern": {"type": "string", "description": "A regular expression"},
                "path": {"type": "string", "description": "A file or folder to search in; the worktree by default"},
                "glob": {"type": "string", "description": "Only files matching this glob, such as *.py"}
            }}
        }),
        json!({
            "name": EDIT,
            "description": "Make one or more edits, in one or more files, in a single call: send every edit you already know together. Each replaces one exact, unique occurrence of old_string with new_string; an empty old_string makes a new file with new_string as its text. Edits to one file apply in the order given. Nothing is written unless every edit matches. The result shows each file's diff and its diagnostics, so there is no need to read a file again to check an edit.",
            "inputSchema": {"type": "object", "required": ["edits"], "properties": {
                "edits": {"type": "array", "items": {"type": "object",
                    "required": ["path", "old_string", "new_string"], "properties": {
                        "path": {"type": "string"},
                        "old_string": {"type": "string", "description": "Text to replace, matching exactly once; empty to make a new file"},
                        "new_string": {"type": "string"}
                }}}
            }}
        }),
        json!({
            "name": SHELL,
            "description": "Run a shell command in the worktree, in a terminal the user can see. Returns its output and exit status. Don't start anything in the background with & or nohup.",
            "inputSchema": {"type": "object", "required": ["command"], "properties": {
                "command": {"type": "string"}
            }}
        }),
        json!({
            "name": TODO,
            "description": "Replace the plan: the whole list of steps, each pending, in_progress or completed.",
            "inputSchema": {"type": "object", "required": ["items"], "properties": {
                "items": {"type": "array", "items": {"type": "object", "required": ["content", "status"], "properties": {
                    "content": {"type": "string"},
                    "status": {"type": "string", "enum": ["pending", "in_progress", "completed"]}
                }}}
            }}
        }),
    ]
}

/// A tool's answer: its text, and whether it failed.
#[derive(Debug, Clone, PartialEq)]
pub struct Answer {
    pub text: String,
    pub error: bool,
}

fn ok(text: String) -> Answer {
    Answer { text, error: false }
}

fn err(text: String) -> Answer {
    Answer { text, error: true }
}

/// The worktree: the folder the file tools are kept inside.
#[derive(Debug, Clone)]
pub struct Worktree {
    root: PathBuf,
}

impl Worktree {
    pub fn new(root: &Path) -> std::io::Result<Self> {
        Ok(Worktree {
            root: root.canonicalize()?,
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The real path of `p`, relative to the worktree or absolute, if it's
    /// inside the worktree. Links are followed as far as the path exists,
    /// so neither `..` nor a link leads out. The error is the model's to read.
    pub fn resolve(&self, p: &str) -> Result<PathBuf, String> {
        let outside =
            || format!("{p} is outside the worktree. The tools work only on the worktree's files.");
        let given = Path::new(p);
        let joined = if given.is_absolute() {
            given.to_path_buf()
        } else {
            self.root.join(given)
        };
        let mut path = PathBuf::new();
        for c in joined.components() {
            match c {
                Component::ParentDir => {
                    path.pop();
                }
                Component::CurDir => {}
                c => path.push(c),
            }
        }
        if !path.starts_with(&self.root) {
            return Err(outside());
        }
        // The longest part that exists, with links followed; the rest is
        // what a new file would add.
        let mut existing = path.clone();
        let mut rest = Vec::new();
        while existing.symlink_metadata().is_err() {
            match existing.file_name() {
                Some(name) => rest.push(name.to_os_string()),
                None => break,
            }
            existing.pop();
        }
        let real = existing
            .canonicalize()
            .map_err(|_| format!("{p} is a link that leads nowhere."))?;
        if !real.starts_with(&self.root) {
            return Err(outside());
        }
        Ok(rest.into_iter().rev().fold(real, |p, name| p.join(name)))
    }

    /// `path` as the model and the user see it: relative to the worktree.
    pub fn relative(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .unwrap_or(path)
            .display()
            .to_string()
    }
}

/// A line saying what a call does, and the files it names, relative to the
/// worktree: for the transcript, and for the host's review.
pub fn describe(name: &str, input: &Value) -> (String, Vec<String>) {
    let mut files: Vec<String> = Vec::new();
    let mut add = |p: &str| {
        let p = p.strip_prefix("./").unwrap_or(p).to_string();
        if !p.is_empty() && !files.contains(&p) {
            files.push(p);
        }
    };
    if let Some(p) = input["path"].as_str() {
        add(p)
    }
    for p in input["paths"].as_array().into_iter().flatten() {
        add(split_ranges(p.as_str().unwrap_or_default()).0);
    }
    for e in input["edits"].as_array().into_iter().flatten() {
        add(e["path"].as_str().unwrap_or_default());
    }
    let summary = match name {
        SHELL => input["command"].as_str().unwrap_or_default().to_string(),
        SEARCH => format!(
            "{}{}",
            input["pattern"].as_str().unwrap_or_default(),
            input["glob"]
                .as_str()
                .map(|g| format!(" in {g}"))
                .unwrap_or_default()
        ),
        TODO => {
            let items = input["items"].as_array().map_or(0, |v| v.len());
            format!("{items} steps")
        }
        _ => files.join(", "),
    };
    (summary, files)
}

pub struct Tools {
    pub worktree: Worktree,
    pub host: Arc<dyn Host>,
}

impl Tools {
    pub async fn call(&self, id: &str, name: &str, a: &Value) -> Answer {
        match name {
            READ => self.read(a),
            SEARCH => self.search(a).await,
            EDIT => self.edit(a).await,
            SHELL => self.shell(id, a).await,
            TODO => {
                let n = a["items"].as_array().map_or(0, |v| v.len());
                ok(format!("Plan updated: {n} steps."))
            }
            other => err(format!("Tool '{other}' is not available.")),
        }
    }

    async fn shell(&self, id: &str, a: &Value) -> Answer {
        let command = a["command"].as_str().unwrap_or_default().to_string();
        if command.trim().is_empty() {
            return err("command is empty".into());
        }
        if backgrounds(&command) {
            return err("Don't put a command in the background here, with & or nohup: the user can't see it, and it outlives its terminal.".into());
        }
        match self
            .host
            .run(Command {
                call: id.to_string(),
                command,
                dir: self.worktree.root().to_path_buf(),
            })
            .await
        {
            Ok(ran) => {
                let text = keep_ends(&ran.output, OUTPUT_LIMIT);
                let status = match ran.status {
                    Some(s) => format!("exit status {s}"),
                    None => "ended by a signal".into(),
                };
                Answer {
                    text: format!("{text}\n[{status}]"),
                    error: ran.status != Some(0),
                }
            }
            Err(e) => err(format!("The command didn't run: {e}")),
        }
    }

    /// `read`: every path in one answer, each under a header, with line
    /// numbers; a folder's path lists it.
    fn read(&self, a: &Value) -> Answer {
        let paths: Vec<&str> = a["paths"]
            .as_array()
            .map(|v| v.iter().filter_map(|p| p.as_str()).collect())
            .unwrap_or_default();
        if paths.is_empty() {
            return err("paths is empty: name the files to read".into());
        }
        let mut text = String::new();
        let mut failed = 0;
        for spec in &paths {
            let (name, ranges) = split_ranges(spec);
            let path = match self.worktree.resolve(name) {
                Ok(p) => p,
                Err(e) => {
                    failed += 1;
                    text.push_str(&format!("== {name} ==\n{e}\n\n"));
                    continue;
                }
            };
            if path.is_dir() {
                text.push_str(&format!("== {name}/ ==\n{}\n", list_dir(&path, 2)));
                continue;
            }
            let Ok(file) = std::fs::read_to_string(&path) else {
                failed += 1;
                text.push_str(&format!(
                    "== {name} ==\n[doesn't read as text, or isn't there]\n\n"
                ));
                continue;
            };
            let lines: Vec<&str> = file.lines().collect();
            let whole = ranges.is_empty();
            let ranges = if whole { vec![(1, READ_LINES)] } else { ranges };
            text.push_str(&format!("== {name} ({} lines) ==\n", lines.len()));
            let mut full = false;
            'ranges: for (i, (from, to)) in ranges.iter().enumerate() {
                if i > 0 {
                    text.push_str("    …\n");
                }
                for n in *from..=(*to).min(lines.len()) {
                    let line = numbered(n, lines[n - 1]);
                    if text.len() + line.len() > READ_BYTES {
                        text.push_str(&format!(
                            "[the answer reached {READ_BYTES} bytes here. To continue: {name}:{n}-{}]\n",
                            (*to).min(lines.len())
                        ));
                        full = true;
                        break 'ranges;
                    }
                    text.push_str(&line);
                }
            }
            if full {
                for rest in &paths[paths.iter().position(|p| p == spec).unwrap_or(0) + 1..] {
                    text.push_str(&format!("\n== {rest} ==\n[not read: read it on its own]\n"));
                }
                text.push('\n');
                break;
            }
            if whole && lines.len() > READ_LINES {
                text.push_str(&format!(
                    "[{} more lines. To continue: {name}:{}-{}]\n",
                    lines.len() - READ_LINES,
                    READ_LINES + 1,
                    (READ_LINES * 2).min(lines.len())
                ));
            }
            text.push('\n');
        }
        Answer {
            text,
            error: failed == paths.len(),
        }
    }

    /// `search`: ripgrep where it's installed, grep otherwise.
    async fn search(&self, a: &Value) -> Answer {
        use tokio::process::Command;
        let pattern = a["pattern"].as_str().unwrap_or_default();
        let given = a["path"].as_str().unwrap_or(".");
        let path = match self.worktree.resolve(given) {
            Ok(p) => p,
            Err(e) => return err(e),
        };
        let glob = a["glob"].as_str();
        let root = self.worktree.root();
        // Searched relative to the worktree, so results name files as the
        // model does.
        let rel = path.strip_prefix(root).unwrap_or(Path::new("."));
        let rel = if rel.as_os_str().is_empty() {
            Path::new(".")
        } else {
            rel
        };
        let mut rg = Command::new("rg");
        rg.args([
            "-n",
            "--heading",
            "--color",
            "never",
            "--max-columns",
            "300",
            "-e",
            pattern,
        ]);
        if let Some(glob) = glob {
            rg.args(["-g", glob]);
        }
        rg.arg("--").arg(rel).current_dir(root).kill_on_drop(true);
        let out = match rg.output().await {
            Ok(o) => Ok(o),
            Err(_) => {
                let mut grep = Command::new("grep");
                grep.args(["-rnE", "--exclude-dir=.git", "-e", pattern]);
                if let Some(glob) = glob {
                    grep.arg(format!("--include={glob}"));
                }
                grep.arg("--")
                    .arg(rel)
                    .current_dir(root)
                    .kill_on_drop(true)
                    .output()
                    .await
            }
        };
        match out {
            Ok(o) => {
                let mut text = String::from_utf8_lossy(&o.stdout).to_string();
                if text.is_empty() {
                    text = format!(
                        "No matches for {pattern}. {}",
                        String::from_utf8_lossy(&o.stderr)
                    );
                }
                let total = text.lines().count();
                if total > 200 {
                    text = text.lines().take(200).collect::<Vec<_>>().join("\n");
                    text.push_str(&format!(
                        "\n[{} more lines: narrow the pattern, path or glob]",
                        total - 200
                    ));
                }
                ok(text)
            }
            Err(e) => err(e.to_string()),
        }
    }

    /// `edit`: every edit must match before anything is written; then each
    /// file is written, and answered with its diff and problems.
    async fn edit(&self, a: &Value) -> Answer {
        let Some(edits) = a["edits"].as_array().filter(|e| !e.is_empty()) else {
            return err("edits is empty".into());
        };
        // Path, the file as it is (none if it's new), the file as it would be.
        let mut files: Vec<(PathBuf, Option<String>, String)> = Vec::new();
        let mut misses = Vec::new();
        for (i, e) in edits.iter().enumerate() {
            let get = |k: &str| e[k].as_str().unwrap_or_default();
            let name = get("path");
            let path = match self.worktree.resolve(name) {
                Ok(p) => p,
                Err(why) => {
                    misses.push(format!("Edit {}: {why}", i + 1));
                    continue;
                }
            };
            let at = match files.iter().position(|f| f.0 == path) {
                Some(at) => at,
                None => match std::fs::read_to_string(&path) {
                    Ok(old) => {
                        files.push((path, Some(old.clone()), old));
                        files.len() - 1
                    }
                    Err(_) if get("old_string").is_empty() && !path.exists() => {
                        files.push((path, None, String::new()));
                        files.len() - 1
                    }
                    Err(_) => {
                        misses.push(format!("Edit {}: {name} doesn't read.", i + 1));
                        continue;
                    }
                },
            };
            let current = &files[at].2;
            if get("old_string").is_empty() {
                if files[at].1.is_some() || !current.is_empty() {
                    misses.push(format!(
                        "Edit {}: old_string is empty, which makes a new file, but {name} is there already.",
                        i + 1
                    ));
                } else {
                    files[at].2 = get("new_string").to_string();
                }
                continue;
            }
            match current.matches(get("old_string")).count() {
                1 => files[at].2 = current.replacen(get("old_string"), get("new_string"), 1),
                0 => misses.push(format!(
                    "Edit {}: old_string isn't in {name}. The closest text in the file now (no need to read it again):\n{}",
                    i + 1,
                    closest(current, get("old_string"))
                )),
                n => misses.push(format!(
                    "Edit {}: old_string is in {name} {n} times: give more context.",
                    i + 1
                )),
            }
        }
        if !misses.is_empty() {
            return err(format!("Nothing was written.\n\n{}", misses.join("\n\n")));
        }
        let mut text = String::new();
        for (path, old, new) in &files {
            let name = self.worktree.relative(path);
            if old.is_none()
                && let Some(dir) = path.parent()
                && let Err(e) = std::fs::create_dir_all(dir)
            {
                return err(format!("{name}: {e}"));
            }
            if let Err(e) = std::fs::write(path, new) {
                return err(format!("{name}: {e}"));
            }
            let old = old.as_deref().unwrap_or("");
            let diff = similar::TextDiff::from_lines(old, new.as_str())
                .unified_diff()
                .context_radius(3)
                .header(&format!("a/{name}"), &format!("b/{name}"))
                .to_string();
            let problems = self.host.problems(path).await.unwrap_or_default();
            text.push_str(&format!(
                "Written.\n\n{diff}\nDiagnostics after the edit: {}\n\n",
                if problems.trim().is_empty() {
                    "none"
                } else {
                    problems.trim()
                }
            ));
        }
        ok(text)
    }
}

/// Splits `path:40-120,200+20` into the path and its line ranges, from 1 and
/// inclusive. A path with no valid ranges comes back whole.
fn split_ranges(spec: &str) -> (&str, Vec<(usize, usize)>) {
    let Some((path, tail)) = spec.rsplit_once(':') else {
        return (spec, Vec::new());
    };
    let mut ranges = Vec::new();
    for part in tail.split(',') {
        let part = part.trim();
        let range = if let Some((a, b)) = part.split_once('-') {
            let end = if b.is_empty() {
                Some(usize::MAX)
            } else {
                b.parse().ok()
            };
            a.parse().ok().zip(end)
        } else if let Some((a, n)) = part.split_once('+') {
            a.parse::<usize>()
                .ok()
                .zip(n.parse::<usize>().ok())
                .map(|(a, n)| (a, a + n))
        } else {
            part.parse::<usize>().ok().map(|a| (a, a + READ_LINES - 1))
        };
        match range {
            Some((a, b)) if a >= 1 && b >= a => ranges.push((a, b)),
            _ => return (spec, Vec::new()),
        }
    }
    (path, ranges)
}

/// A folder's files and folders, to a depth, skipping what isn't source.
fn list_dir(dir: &Path, depth: usize) -> String {
    const SKIP: [&str; 5] = [".git", "__pycache__", "node_modules", "target", ".venv"];
    let mut names: Vec<(String, bool)> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            let is_dir = e.file_type().is_ok_and(|t| t.is_dir());
            (e.file_name().to_string_lossy().to_string(), is_dir)
        })
        .filter(|(n, _)| !SKIP.contains(&n.as_str()))
        .collect();
    names.sort();
    let mut out = String::new();
    for (name, is_dir) in names {
        if is_dir {
            out.push_str(&format!("{name}/\n"));
            if depth > 1 {
                for line in list_dir(&dir.join(&name), depth - 1).lines() {
                    out.push_str(&format!("  {line}\n"));
                }
            }
        } else {
            out.push_str(&format!("{name}\n"));
        }
    }
    out
}

/// The lines of `text` nearest to what an edit looked for, numbered.
fn closest(text: &str, wanted: &str) -> String {
    let first = wanted
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let lines: Vec<&str> = text.lines().collect();
    let best = lines
        .iter()
        .enumerate()
        .map(|(i, l)| (similar::TextDiff::from_chars(l.trim(), first).ratio(), i))
        .max_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(0, |(_, i)| i);
    let from = best.saturating_sub(2);
    let to = (best + wanted.lines().count() + 2).min(lines.len());
    (from..to)
        .map(|i| format!("{:>5}\t{}\n", i + 1, lines[i]))
        .collect()
}

/// Whether a command starts something and leaves it: `nohup`, `setsid`, or
/// a `&` outside quotes that isn't part of `&&`, `&>`, `>&` or `|&`.
fn backgrounds(command: &str) -> bool {
    let b = command.as_bytes();
    let mut quote = 0u8;
    let mut lone = false;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if quote != 0 {
            if c == b'\\' && quote == b'"' {
                i += 1;
            } else if c == quote {
                quote = 0;
            }
        } else if c == b'\\' {
            i += 1;
        } else if c == b'\'' || c == b'"' {
            quote = c;
        } else if c == b'&' {
            let before = if i > 0 { b[i - 1] } else { b' ' };
            let after = b.get(i + 1).copied().unwrap_or(b' ');
            if after == b'&' {
                i += 1;
            } else if after != b'>' && !matches!(before, b'>' | b'|') {
                lone = true;
            }
        }
        i += 1;
    }
    lone || command
        .split_whitespace()
        .any(|w| w == "nohup" || w == "setsid")
}

/// Line `n` of a file as `read` shows it, with a long line cut.
fn numbered(n: usize, line: &str) -> String {
    if line.len() <= LINE_BYTES {
        return format!("{n:>5}\t{line}\n");
    }
    let cut = floor_char(line, LINE_BYTES);
    format!(
        "{n:>5}\t{}… [{} more bytes on this line]\n",
        &line[..cut],
        line.len() - cut
    )
}

/// `text` within `limit` bytes: its start and its end, with what's cut
/// marked between them. The end gets more, as a command says how it went
/// last.
pub fn keep_ends(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let head = floor_char(text, limit / 4);
    let mut tail = text.len() - (limit - head);
    while !text.is_char_boundary(tail) {
        tail += 1;
    }
    format!(
        "{}\n[… {} bytes cut …]\n{}",
        &text[..head],
        tail - head,
        &text[tail..]
    )
}

/// The largest char boundary in `text` at or under `at`.
fn floor_char(text: &str, mut at: usize) -> usize {
    at = at.min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::{Ran, Review};
    use async_trait::async_trait;

    struct NoHost;

    #[async_trait]
    impl Host for NoHost {
        async fn review(&self, _: &crate::host::Call) -> Review {
            Review::Allow
        }
        async fn run(&self, _: Command) -> Result<Ran, String> {
            Err("no commands here".into())
        }
    }

    fn tools(root: &Path) -> Tools {
        Tools {
            worktree: Worktree::new(root).unwrap(),
            host: Arc::new(NoHost),
        }
    }

    #[test]
    fn paths_outside_the_worktree_are_refused() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("w");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(outer.path().join("secret.txt"), "no").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outer.path(), root.join("out")).unwrap();
        let w = Worktree::new(&root).unwrap();
        assert!(w.resolve("src/a.py").is_ok());
        assert!(w.resolve("src/../new/b.py").is_ok());
        assert!(w.resolve("../secret.txt").is_err());
        assert!(
            w.resolve(outer.path().join("secret.txt").to_str().unwrap())
                .is_err()
        );
        assert!(w.resolve("/etc/passwd").is_err());
        #[cfg(unix)]
        {
            assert!(w.resolve("out/secret.txt").is_err(), "a link out");
            assert!(
                w.resolve("out/new.txt").is_err(),
                "a new file through a link out"
            );
        }
        let abs = root.canonicalize().unwrap().join("src/a.py");
        assert!(w.resolve(abs.to_str().unwrap()).is_ok());
    }

    #[tokio::test]
    async fn every_tool_refuses_outside() {
        let outer = tempfile::tempdir().unwrap();
        let root = outer.path().join("w");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(outer.path().join("secret.txt"), "the secret").unwrap();
        let t = tools(&root);
        let read = t
            .call("1", READ, &json!({"paths": ["../secret.txt"]}))
            .await;
        assert!(read.error && !read.text.contains("the secret"), "{read:?}");
        let search = t
            .call("2", SEARCH, &json!({"pattern": "secret", "path": ".."}))
            .await;
        assert!(search.error, "{search:?}");
        let edit = t
            .call(
                "3",
                EDIT,
                &json!({"edits": [{"path": "../secret.txt", "old_string": "the", "new_string": "a"}]}),
            )
            .await;
        assert!(edit.error, "{edit:?}");
        assert_eq!(
            std::fs::read_to_string(outer.path().join("secret.txt")).unwrap(),
            "the secret"
        );
    }

    #[test]
    fn a_read_stays_within_its_bytes() {
        let dir = tempfile::tempdir().unwrap();
        // A minified file: few lines, each long.
        let long = "x".repeat(100_000);
        std::fs::write(dir.path().join("min.js"), format!("{long}\n{long}\n")).unwrap();
        let big: String = (0..20_000)
            .map(|n| format!("line {n} of the log\n"))
            .collect();
        std::fs::write(dir.path().join("big.log"), big).unwrap();
        let t = tools(dir.path());

        let min = t.read(&json!({"paths": ["min.js"]}));
        assert!(min.text.len() < 2 * LINE_BYTES + 500, "{}", min.text.len());
        assert!(min.text.contains("[98000 more bytes on this line]"));

        let log = t.read(&json!({"paths": ["big.log:1-", "min.js"]}));
        assert!(log.text.len() <= READ_BYTES + 500, "{}", log.text.len());
        let next = log
            .text
            .lines()
            .rev()
            .find(|l| l.contains("To continue"))
            .unwrap();
        let from: usize = next
            .rsplit(':')
            .next()
            .unwrap()
            .split('-')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        assert!(log.text.contains(&format!("line {} of the log", from - 2)));
        assert!(!log.text.contains(&format!("line {} of the log", from - 1)));
        assert!(
            log.text
                .contains("== min.js ==\n[not read: read it on its own]")
        );
    }

    #[test]
    fn long_output_keeps_its_start_and_end() {
        let out: String = (0..10_000).map(|n| format!("{n}é\n")).collect();
        let kept = keep_ends(&out, 3_000);
        assert!(kept.len() <= 3_100, "{}", kept.len());
        assert!(kept.starts_with("0é\n1é\n"));
        assert!(kept.ends_with("9998é\n9999é\n"));
        assert!(kept.contains(" bytes cut …]"));
        assert_eq!(keep_ends("short", 3_000), "short");
    }

    #[tokio::test]
    async fn edits_apply_whole_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), "one\ntwo\n").unwrap();
        let t = tools(dir.path());
        let miss = t
            .call(
                "1",
                EDIT,
                &json!({"edits": [
                    {"path": "a.txt", "old_string": "one", "new_string": "1"},
                    {"path": "a.txt", "old_string": "three", "new_string": "3"}
                ]}),
            )
            .await;
        assert!(miss.error && miss.text.starts_with("Nothing was written"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("a.txt")).unwrap(),
            "one\ntwo\n"
        );
        let made = t
            .call(
                "2",
                EDIT,
                &json!({"edits": [
                    {"path": "a.txt", "old_string": "one", "new_string": "1"},
                    {"path": "new/b.txt", "old_string": "", "new_string": "hello\n"}
                ]}),
            )
            .await;
        assert!(!made.error, "{made:?}");
        assert!(made.text.contains("+1"));
        assert_eq!(
            std::fs::read_to_string(dir.path().join("new/b.txt")).unwrap(),
            "hello\n"
        );
        let again = t
            .call(
                "3",
                EDIT,
                &json!({"edits": [{"path": "new/b.txt", "old_string": "", "new_string": "x"}]}),
            )
            .await;
        assert!(again.error, "an empty old_string doesn't overwrite a file");
    }

    #[test]
    fn calls_say_what_they_touch() {
        let (summary, files) = describe(
            READ,
            &json!({"paths": ["src/a.py:1-20", "./src/b.py", "src/a.py"]}),
        );
        assert_eq!(files, vec!["src/a.py", "src/b.py"]);
        assert_eq!(summary, "src/a.py, src/b.py");
        assert_eq!(
            describe(SHELL, &json!({"command": "make test"})).0,
            "make test"
        );
    }

    #[test]
    fn background_starts_are_spotted() {
        assert!(backgrounds("sleep 9 &"));
        assert!(backgrounds("nohup server"));
        assert!(!backgrounds("a && b"));
        assert!(!backgrounds("cmd 2>&1"));
        assert!(!backgrounds("echo 'a & b'"));
    }
}

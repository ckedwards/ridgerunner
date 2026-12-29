//! The changes view's side in `ridged`, from the sixth spike: a mode's
//! changes, the tree of every file with those changes on it, and one file's
//! diff. Each mode is one `git diff` against its own base, with the
//! untracked files added, as the design counts them as added.
//!
//! | Mode        | git                                   |
//! |-------------|---------------------------------------|
//! | Unstaged    | `git diff` (the index)                |
//! | Uncommitted | `git diff HEAD`                       |
//! | Branch      | `git diff <merge-base of HEAD, base>` |
//!
//! Branch mode's base is the pull request's, when the app knows it, so a
//! branch in a stack is compared with the one below it; else the remote's
//! default branch.

use proto::{Change, ChangeSet, Changed, DiffLine, LineKind, Mode, TreeEntry, WriteRefused};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::Stdio,
};

type Result<T> = std::result::Result<T, String>;

/// What the last look at a folder found: the changes, what they're against,
/// and the tree, for the children and diffs asked for after.
pub struct Look {
    base: Base,
    files: Vec<Changed>,
    untracked: HashSet<String>,
    tree: Tree,
}

/// What a look's diffs are against.
enum Base {
    /// The index, in Unstaged mode.
    Index,
    /// A commit: `HEAD`, or Branch mode's merge-base.
    Commit(String),
    /// Nothing: Branch mode had no merge-base, or the comparison failed.
    /// The tree is there, with no changes on it.
    Nothing,
}

/// A mode's changes in the checkout or worktree at `path`, and the look kept
/// for what is asked next. The diff, after the merge-base in Branch mode,
/// runs alongside the listings of untracked and tracked files.
///
/// The look holds the tree of every file whenever they can be listed, so
/// Files has it even when the comparison fails: then it has no changes on
/// it, and the error is the change set's.
pub fn look(path: &str, mode: Mode, base: Option<&str>) -> (Result<ChangeSet>, Option<Look>) {
    let repo = Repo::new(path);
    let (diffed, untracked, tracked) = std::thread::scope(|scope| {
        let untracked = scope.spawn(|| repo.list(&["--others", "--exclude-standard"]));
        let tracked = scope.spawn(|| repo.list(&[]));
        let diffed = (|| {
            let (base, against) = match mode {
                Mode::Unstaged => (None, "the index".to_string()),
                Mode::Uncommitted => (Some("HEAD".to_string()), "HEAD".to_string()),
                Mode::Branch => {
                    let branch = repo
                        .base_branch(base)
                        .ok_or("no base branch: no origin/HEAD, main or master")?;
                    match repo.fork_point(&branch)? {
                        Some(fork) => (Some(fork), branch),
                        None => {
                            let set = ChangeSet {
                                against: branch,
                                files: Vec::new(),
                                unrelated: Some(repo.unrelated()),
                            };
                            return Ok((Base::Nothing, set));
                        }
                    }
                }
            };
            let mut args = vec!["diff", "-z", "-M", "--no-ext-diff"];
            if let Some(base) = &base {
                args.push(base);
            }
            let (status, counts) = std::thread::scope(|scope| {
                let status = scope.spawn(|| {
                    let mut a = args.clone();
                    a.push("--name-status");
                    repo.run(&a, &[])
                });
                let counts = scope.spawn(|| {
                    let mut a = args.clone();
                    a.push("--numstat");
                    repo.run(&a, &[])
                });
                (status.join().unwrap(), counts.join().unwrap())
            });
            let counts = parse_numstat(&counts?);
            let files: Vec<Changed> = parse_name_status(&status?)
                .into_iter()
                .map(|(path, change)| Changed {
                    lines: counts.get(&path).copied().flatten(),
                    path,
                    change,
                })
                .collect();
            let set = ChangeSet {
                against,
                files,
                unrelated: None,
            };
            Ok::<_, String>((base.map_or(Base::Index, Base::Commit), set))
        })();
        (diffed, untracked.join().unwrap(), tracked.join().unwrap())
    });
    let (tracked, untracked) = match tracked.and_then(|t| untracked.map(|u| (t, u))) {
        Ok(listed) => listed,
        Err(e) => return (Err(diffed.err().unwrap_or(e)), None),
    };
    let (base, set) = match diffed {
        Ok((base, mut set)) => {
            // Untracked files are added, unless there's nothing to compare.
            if set.unrelated.is_none() {
                set.files.extend(untracked.iter().map(|file| Changed {
                    lines: count_lines(&repo.path.join(file)).map(|n| (n, 0)),
                    path: file.clone(),
                    change: Change::Added,
                }));
                set.files.sort_by(|a, b| a.path.cmp(&b.path));
            }
            (base, Ok(set))
        }
        Err(e) => (Base::Nothing, Err(e)),
    };
    let files = set.as_ref().map(|s| s.files.clone()).unwrap_or_default();
    let mut all = tracked;
    all.extend(untracked.iter().cloned());
    let tree = Tree::build(&all, &files);
    let look = Look {
        base,
        files,
        untracked: untracked.into_iter().collect(),
        tree,
    };
    (set, Some(look))
}

impl Look {
    /// A folder's entries, folders first: `""` is the top.
    pub fn children(&self, folder: &str) -> Result<Vec<TreeEntry>> {
        let node = match folder {
            "" => Some(0),
            folder => self.tree.find(folder),
        }
        .ok_or_else(|| format!("{folder} isn't in the tree"))?;
        Ok(self.tree.nodes[node]
            .children
            .iter()
            .map(|&c| {
                let n = &self.tree.nodes[c];
                TreeEntry {
                    name: n.name.clone(),
                    dir: n.dir,
                    change: n.change.clone(),
                    changed: n.changed,
                }
            })
            .collect())
    }

    /// One file's diff, as unified diff lines; an untracked file against
    /// nothing.
    pub fn diff(&self, path: &str, file: &str) -> Result<Vec<DiffLine>> {
        let repo = Repo::new(path);
        let out = if self.untracked.contains(file) && !matches!(self.base, Base::Nothing) {
            let full = repo.path.join(file);
            repo.run(
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-color",
                    "--no-index",
                    "--",
                    "/dev/null",
                    &full.to_string_lossy(),
                ],
                &[1],
            )?
        } else {
            let mut args = vec!["diff", "--no-ext-diff", "--no-color", "-M"];
            match &self.base {
                Base::Index => {}
                Base::Commit(base) => args.push(base),
                // No marks: there's nothing it's changed from.
                Base::Nothing => return Ok(Vec::new()),
            }
            args.push("--");
            let changed = self.files.iter().find(|f| f.path == file);
            if let Some(Changed {
                change: Change::Renamed(from),
                ..
            }) = changed
            {
                args.push(from);
            }
            args.push(file);
            repo.run(&args, &[])?
        };
        Ok(parse_unified(&out))
    }
}

/// A file's contents, for viewing, up to 64 MiB.
/// The branch Branch mode compares the folder at `path` with, given the
/// `wanted` one: see [`Repo::base_branch`].
pub fn base_branch(path: &str, wanted: Option<&str>) -> Option<String> {
    Repo::new(path).base_branch(wanted)
}

pub fn read_file(path: &str) -> Result<proto::FileText> {
    no_larger(path, TEXT_MIB)?;
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    text_not_binary(&bytes)?;
    let digest = proto::digest(&bytes);
    let (text, exact) = match String::from_utf8(bytes) {
        Ok(text) => (text, true),
        Err(e) => (String::from_utf8_lossy(e.as_bytes()).into_owned(), false),
    };
    Ok(proto::FileText {
        text,
        digest,
        exact,
    })
}

/// The file at `path`'s bytes, to show it as an image or a PDF; none if they
/// still have digest `unless`, so one already shown isn't sent again each
/// time something in its worktree changes. Up to 32 MiB, GPUI's own limit
/// for an image from the web, well inside a frame.
pub fn read_bytes(path: &str, unless: Option<u64>) -> Result<proto::FileBytes> {
    no_larger(path, BYTES_MIB)?;
    let bytes = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let digest = proto::digest(&bytes);
    Ok(proto::FileBytes {
        digest,
        bytes: (unless != Some(digest)).then_some(bytes),
    })
}

/// Whether `read_file` would read the file at `path`, or `read_bytes` unless
/// `text`, and why not, without reading all of it.
pub fn can_show(path: &str, text: bool) -> Result<()> {
    use std::io::Read;
    no_larger(path, if text { TEXT_MIB } else { BYTES_MIB })?;
    let mut start = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(BINARY_WITHIN as u64).read_to_end(&mut start))
        .map_err(|e| format!("{path}: {e}"))?;
    match text {
        true => text_not_binary(&start),
        false => Ok(()),
    }
}

/// The largest files read, in MiB: as text, and as an image's or a PDF's
/// bytes.
const TEXT_MIB: u64 = 64;
const BYTES_MIB: u64 = 32;

fn no_larger(path: &str, mib: u64) -> Result<()> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{path}: {e}"))?;
    match meta.len() > mib << 20 {
        true => Err(format!("{path} is over {mib} MiB")),
        false => Ok(()),
    }
}

/// How far into a file a zero byte makes it binary, as git judges it.
const BINARY_WITHIN: usize = 8000;

fn text_not_binary(bytes: &[u8]) -> Result<()> {
    match bytes.iter().take(BINARY_WITHIN).any(|b| *b == 0) {
        true => Err("a binary file".into()),
        false => Ok(()),
    }
}

/// Makes a file that isn't there yet, with the folders on its way that
/// aren't either, and gives the digest of what it holds; one that is there
/// is left as it is, unless `replace`, when `text` is written over it as a
/// save is.
pub fn create_file(path: &str, text: &str, replace: bool) -> std::result::Result<u64, String> {
    use std::io::Write;
    if let Some(folder) = Path::new(path)
        .parent()
        .filter(|f| !f.as_os_str().is_empty())
    {
        std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    }
    if replace && Path::new(path).exists() {
        return replace_file(path, text).map_err(|e| format!("{path}: {e}"));
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| match e.kind() {
            std::io::ErrorKind::AlreadyExists => format!("{path} is there already"),
            _ => format!("{path}: {e}"),
        })?;
    file.write_all(text.as_bytes())
        .map_err(|e| format!("{path}: {e}"))?;
    Ok(proto::digest(text.as_bytes()))
}

/// Writes `text` over the file at `path`, unless its bytes no longer have
/// digest `base`: an agent's change since the app read it is never written
/// over. A file that already holds `text`, as after a save sent again on a
/// new connection, is saved. Written beside it and renamed over it, keeping
/// its permissions, so a crash leaves the old file or the new one; through
/// a link, the file it links to.
pub fn write_file(path: &str, text: &str, base: u64) -> std::result::Result<u64, WriteRefused> {
    let failed = |e: std::io::Error| WriteRefused::Failed(format!("{path}: {e}"));
    let target = std::fs::canonicalize(path).map_err(failed)?;
    let current = std::fs::read(&target).map_err(failed)?;
    let new = proto::digest(text.as_bytes());
    let now = proto::digest(&current);
    if now == new {
        return Ok(new);
    }
    if now != base {
        return Err(WriteRefused::Changed);
    }
    replace_file(path, text).map_err(failed)
}

/// Writes `text` over the file at `path`, beside it and renamed over it,
/// keeping its permissions; through a link, the file it links to. Gives the
/// digest of what it holds now.
fn replace_file(path: &str, text: &str) -> std::io::Result<u64> {
    let target = std::fs::canonicalize(path)?;
    if !target.is_file() {
        return Err(std::io::Error::other("that's a folder, not a file"));
    }
    let permissions = std::fs::metadata(&target)?.permissions();
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned());
    let temp = target.with_file_name(format!(
        ".{}.ridged-{}",
        name.unwrap_or_default(),
        std::process::id()
    ));
    let written = std::fs::write(&temp, text.as_bytes())
        .and_then(|()| std::fs::set_permissions(&temp, permissions))
        .and_then(|()| std::fs::rename(&temp, &target));
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    Ok(proto::digest(text.as_bytes()))
}

/// Lines in a new file, for its count; none for a binary or a large one.
fn count_lines(path: &Path) -> Option<u32> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > 16 << 20 {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return None;
    }
    let lines = bytes.iter().filter(|b| **b == b'\n').count();
    let unterminated = bytes.last().is_some_and(|b| *b != b'\n');
    Some((lines + unterminated as usize) as u32)
}

struct Repo {
    path: PathBuf,
}

impl Repo {
    fn new(path: &str) -> Self {
        let path = PathBuf::from(path);
        // Absolute, as untracked files are named by their path for
        // `git diff --no-index`.
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        Self { path }
    }

    /// Runs git, returning stdout; `ok` lists the exit codes that aren't
    /// failures (`git diff --no-index` exits 1 when files differ).
    fn run(&self, args: &[&str], ok: &[i32]) -> Result<Vec<u8>> {
        let output = crate::git_command()
            .arg("-C")
            .arg(&self.path)
            .args(["-c", "core.quotePath=false"])
            .args(args)
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("git: {e}"))?;
        let code = output.status.code();
        if code.is_some_and(|code| code == 0 || ok.contains(&code)) {
            return Ok(output.stdout);
        }
        Err(failed(args, code, &output.stderr))
    }

    /// `git ls-files`, with `args`.
    fn list(&self, args: &[&str]) -> Result<Vec<String>> {
        let mut all = vec!["ls-files", "-z"];
        all.extend(args);
        Ok(split_z(&self.run(&all, &[])?))
    }

    /// The branch a run is compared with: `wanted`, if it is given and
    /// exists here or on the remote; else the remote's default branch, as
    /// `origin/HEAD` names it, else a local `main` or `master`. Named
    /// without the remote: [`Repo::fork_point`] looks at both copies.
    fn base_branch(&self, wanted: Option<&str>) -> Option<String> {
        if let Some(wanted) = wanted.filter(|b| !self.copies(b).is_empty()) {
            return Some(wanted.to_string());
        }
        if let Ok(out) = self.run(
            &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"],
            &[],
        ) {
            let name = String::from_utf8_lossy(&out).trim().to_string();
            let name = name.strip_prefix("origin/").unwrap_or(&name);
            if !name.is_empty() {
                return Some(name.to_string());
            }
        }
        ["main", "master"]
            .into_iter()
            .find(|b| !self.copies(b).is_empty())
            .map(String::from)
    }

    /// The refs for `branch` that exist: the local one, then the remote's.
    fn copies(&self, branch: &str) -> Vec<String> {
        [
            format!("refs/heads/{branch}"),
            format!("refs/remotes/origin/{branch}"),
        ]
        .into_iter()
        .filter(|r| {
            self.run(
                &["rev-parse", "--verify", "-q", &format!("{r}^{{commit}}")],
                &[],
            )
            .is_ok()
        })
        .collect()
    }

    /// Where `HEAD` left `branch`: the nearer of its merge-bases with the
    /// local branch and with the remote's. In a stack the local branch
    /// below is often ahead of what was pushed, and the branch above was
    /// restacked on it; the trunk is the other way round, the remote's
    /// ahead of a local copy not pulled. Diverged, the local one wins.
    /// None when `HEAD` shares no history with either copy.
    fn fork_point(&self, branch: &str) -> Result<Option<String>> {
        let copies = self.copies(branch);
        if copies.is_empty() {
            return Err(format!("there's no branch {branch}"));
        }
        let mut forks = Vec::new();
        for r in copies {
            // With no commit in common it exits 1, saying nothing.
            let out = self.run(&["merge-base", "HEAD", &r], &[1])?;
            let fork = String::from_utf8_lossy(&out).trim().to_string();
            if !fork.is_empty() {
                forks.push(fork);
            }
        }
        Ok(match forks.as_slice() {
            [] => None,
            [one] => Some(one.clone()),
            [local, remote, ..] => {
                let remote_nearer = local != remote
                    && self
                        .run(&["merge-base", "--is-ancestor", local, remote], &[])
                        .is_ok();
                Some(if remote_nearer { remote } else { local }.clone())
            }
        })
    }

    /// Why there's no fork point: the branch checked out, and whether the
    /// shared history may just not have been fetched.
    fn unrelated(&self) -> proto::Unrelated {
        let said = |args: &[&str]| {
            (self.run(args, &[]).ok())
                .map(|out| String::from_utf8_lossy(&out).trim().to_string())
                .filter(|s| !s.is_empty())
        };
        proto::Unrelated {
            branch: said(&["symbolic-ref", "--short", "-q", "HEAD"]),
            shallow: said(&["rev-parse", "--is-shallow-repository"]).as_deref() == Some("true"),
        }
    }
}

/// Why git failed: what it said, or else a sentence, never a bare command.
fn failed(args: &[&str], code: Option<i32>, stderr: &[u8]) -> String {
    let said = String::from_utf8_lossy(stderr);
    let said = said.trim();
    let command = format!("git {}", args.join(" "));
    match (said.is_empty(), code) {
        (false, _) => format!("{command}: {said}"),
        (true, Some(code)) => format!("{command} failed with exit code {code}, giving no reason"),
        (true, None) => format!("{command} was stopped before it finished"),
    }
}

fn split_z(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).into_owned())
        .collect()
}

/// `git diff --name-status -z`: a status, then one path, or two for a
/// rename or copy.
fn parse_name_status(bytes: &[u8]) -> Vec<(String, Change)> {
    let mut fields = split_z(bytes).into_iter();
    let mut files = Vec::new();
    while let Some(status) = fields.next() {
        let change = match status.as_bytes().first() {
            Some(b'A') => Change::Added,
            Some(b'D') => Change::Deleted,
            Some(b'R') => Change::Renamed(fields.next().unwrap_or_default()),
            // A copy: the new path is what's added.
            Some(b'C') => {
                fields.next();
                Change::Added
            }
            _ => Change::Modified,
        };
        if let Some(path) = fields.next() {
            files.push((path, change));
        }
    }
    files
}

/// `git diff --numstat -z`: lines added and removed by path, `-` for a
/// binary. A rename is `added removed` then an empty path, then the old and
/// new paths, each ended by a NUL.
fn parse_numstat(bytes: &[u8]) -> HashMap<String, Option<(u32, u32)>> {
    let text = String::from_utf8_lossy(bytes);
    let mut fields = text.split('\0');
    let mut counts = HashMap::new();
    while let Some(field) = fields.next() {
        let mut parts = field.splitn(3, '\t');
        let (Some(added), Some(removed), Some(path)) = (parts.next(), parts.next(), parts.next())
        else {
            continue;
        };
        let path = match path {
            "" => {
                fields.next();
                fields.next().unwrap_or_default()
            }
            path => path,
        };
        let lines = added.parse().ok().zip(removed.parse().ok());
        counts.insert(path.to_string(), lines);
    }
    counts
}

fn parse_unified(bytes: &[u8]) -> Vec<DiffLine> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = Vec::new();
    let (mut old, mut new) = (0u32, 0u32);
    let mut in_hunk = false;
    let line = |kind, old, new, text: &str| DiffLine {
        kind,
        old,
        new,
        text: text.to_string(),
    };
    for raw in text.lines() {
        if raw.starts_with("@@") {
            in_hunk = true;
            // @@ -a,b +c,d @@
            let mut parts = raw.split_whitespace().skip(1);
            let start = |s: Option<&str>| {
                s.and_then(|s| s.get(1..)?.split(',').next()?.parse::<u32>().ok())
                    .unwrap_or(0)
            };
            old = start(parts.next());
            new = start(parts.next());
            lines.push(line(LineKind::Hunk, None, None, raw));
            continue;
        }
        if !in_hunk || raw.starts_with("diff --git") {
            in_hunk = false;
            lines.push(line(LineKind::Header, None, None, raw));
            continue;
        }
        let (kind, o, n) = match raw.as_bytes().first() {
            Some(b'+') => (LineKind::Added, None, Some(new)),
            Some(b'-') => (LineKind::Removed, Some(old), None),
            Some(b'\\') => (LineKind::Header, None, None),
            _ => (LineKind::Context, Some(old), Some(new)),
        };
        if o.is_some() {
            old += 1;
        }
        if n.is_some() {
            new += 1;
        }
        lines.push(line(kind, o, n, raw.get(1..).unwrap_or("")));
    }
    lines
}

struct Node {
    name: String,
    parent: Option<usize>,
    children: Vec<usize>,
    dir: bool,
    change: Option<Change>,
    /// Changed files at or below this node.
    changed: u32,
}

/// Every tracked and untracked file there is, and each folder's count of
/// changes below it.
struct Tree {
    nodes: Vec<Node>,
}

impl Tree {
    /// The tree of `files`, with `changes` on it, less the deleted files,
    /// which are among `files` in some modes.
    fn build(files: &[String], changes: &[Changed]) -> Self {
        let mut tree = Tree {
            nodes: vec![Node {
                name: String::new(),
                parent: None,
                children: Vec::new(),
                dir: true,
                change: None,
                changed: 0,
            }],
        };
        let mut index: HashMap<(usize, String), usize> = HashMap::new();
        let mut insert = |tree: &mut Tree, path: &str| -> usize {
            let mut at = 0;
            let mut parts = path.split('/').peekable();
            while let Some(part) = parts.next() {
                let dir = parts.peek().is_some();
                at = match index.get(&(at, part.to_string())) {
                    Some(&child) => child,
                    None => {
                        let child = tree.nodes.len();
                        tree.nodes.push(Node {
                            name: part.to_string(),
                            parent: Some(at),
                            children: Vec::new(),
                            dir,
                            change: None,
                            changed: 0,
                        });
                        tree.nodes[at].children.push(child);
                        index.insert((at, part.to_string()), child);
                        child
                    }
                };
            }
            at
        };
        let deleted: HashSet<&str> = (changes.iter())
            .filter(|c| c.change == Change::Deleted)
            .map(|c| c.path.as_str())
            .collect();
        for file in files.iter().filter(|f| !deleted.contains(f.as_str())) {
            insert(&mut tree, file);
        }
        for changed in changes.iter().filter(|c| c.change != Change::Deleted) {
            let node = insert(&mut tree, &changed.path);
            tree.nodes[node].change = Some(changed.change.clone());
            let mut at = Some(node);
            while let Some(n) = at {
                tree.nodes[n].changed += 1;
                at = tree.nodes[n].parent;
            }
        }
        // Folders first, then by name.
        let order: Vec<(bool, String)> = tree
            .nodes
            .iter()
            .map(|n| (!n.dir, n.name.clone()))
            .collect();
        for node in &mut tree.nodes {
            node.children.sort_by(|a, b| order[*a].cmp(&order[*b]));
        }
        tree
    }

    fn find(&self, path: &str) -> Option<usize> {
        let mut at = 0;
        for part in path.split('/') {
            at = *self.nodes[at]
                .children
                .iter()
                .find(|&&c| self.nodes[c].name == part)?;
        }
        Some(at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_can_be_shown_when_it_can_be_read() {
        let dir = std::env::temp_dir().join(format!("can-show-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = |name: &str| dir.join(name).to_str().unwrap().to_string();
        // Any text, whatever its name.
        let part = file("part.scad");
        std::fs::write(&part, "cube(20);\n").unwrap();
        assert_eq!(can_show(&part, true), Ok(()));
        let empty = file("empty");
        std::fs::write(&empty, "").unwrap();
        assert_eq!(can_show(&empty, true), Ok(()));
        // Bytes with a zero are no text, but may be an image.
        let model = file("part.stl");
        std::fs::write(&model, b"solid\0\x01").unwrap();
        assert_eq!(can_show(&model, true), Err("a binary file".into()));
        assert_eq!(can_show(&model, true), read_file(&model).map(|_| ()));
        assert_eq!(can_show(&model, false), Ok(()));
        // Over an image's limit, under a text's.
        let large = file("large");
        let f = std::fs::File::create(&large).unwrap();
        f.set_len((BYTES_MIB << 20) + 1).unwrap();
        let why = can_show(&large, false).unwrap_err();
        assert!(why.ends_with("is over 32 MiB"), "{why}");
        assert!(can_show(&file("missing"), true).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_is_made_only_where_there_is_none() {
        let dir = std::env::temp_dir().join(format!("create-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(".ridgerunner.yaml");
        let path = path.to_str().unwrap();
        assert_eq!(
            create_file(path, "commands: {}\n", false),
            Ok(proto::digest(b"commands: {}\n"))
        );
        assert_eq!(std::fs::read_to_string(path).unwrap(), "commands: {}\n");
        let again = create_file(path, "other", false).unwrap_err();
        assert!(again.ends_with("is there already"), "{again}");
        assert_eq!(std::fs::read_to_string(path).unwrap(), "commands: {}\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_new_file_makes_the_folders_on_its_way() {
        let dir = std::env::temp_dir().join(format!("create-folders-{}", std::process::id()));
        let path = dir.join("docs/drafts/plan.md");
        let path = path.to_str().unwrap();
        assert_eq!(create_file(path, "", false), Ok(proto::digest(b"")));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "");
        // A folder can't be made where a file is.
        let under_a_file = dir.join("docs/drafts/plan.md/more.md");
        assert!(create_file(under_a_file.to_str().unwrap(), "", false).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_is_replaced_only_when_asked() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("create-replace-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("run.sh");
        std::fs::write(&path, "old").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = path.to_str().unwrap();
        assert!(create_file(path, "new", false).is_err());
        assert_eq!(create_file(path, "new", true), Ok(proto::digest(b"new")));
        assert_eq!(std::fs::read_to_string(path).unwrap(), "new");
        let mode = std::fs::metadata(path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
        // Not a folder, though.
        assert!(create_file(dir.to_str().unwrap(), "x", true).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn name_status() {
        let files = parse_name_status(b"M\0a.rs\0R087\0old.rs\0new.rs\0D\0gone\0A\0added\0");
        assert_eq!(files.len(), 4);
        assert_eq!(
            files[1],
            ("new.rs".into(), Change::Renamed("old.rs".into()))
        );
        assert_eq!(files[2].1, Change::Deleted);
    }

    #[test]
    fn numstat() {
        let counts = parse_numstat(b"3\t1\ta.rs\0-\t-\tbin.png\x002\t0\t\0old.rs\0new.rs\0");
        assert_eq!(counts["a.rs"], Some((3, 1)));
        assert_eq!(counts["bin.png"], None);
        assert_eq!(counts["new.rs"], Some((2, 0)));
    }

    #[test]
    fn unified() {
        let lines = parse_unified(
            b"diff --git a/x b/x\n--- a/x\n+++ b/x\n@@ -3,2 +3,3 @@ fn\n a\n-b\n+c\n+d\n",
        );
        let body: Vec<_> = lines
            .iter()
            .filter(|l| l.kind != LineKind::Header)
            .collect();
        assert_eq!(body[0].kind, LineKind::Hunk);
        assert_eq!((body[1].old, body[1].new), (Some(3), Some(3)));
        assert_eq!((body[2].kind, body[2].old), (LineKind::Removed, Some(4)));
        assert_eq!((body[4].kind, body[4].new), (LineKind::Added, Some(5)));
    }

    #[test]
    fn branch_mode_compares_with_the_branch_below() {
        let dir = std::env::temp_dir().join(format!("ridged-stack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.to_str().unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a"), "a\n").unwrap();
        git(&["add", "a"]);
        git(&["commit", "-q", "-m", "a"]);
        git(&["checkout", "-q", "-b", "below"]);
        std::fs::write(dir.join("b"), "b\n").unwrap();
        git(&["add", "b"]);
        git(&["commit", "-q", "-m", "b"]);
        git(&["checkout", "-q", "-b", "above"]);
        std::fs::write(dir.join("c"), "c\n").unwrap();
        git(&["add", "c"]);
        git(&["commit", "-q", "-m", "c"]);

        let names = |base| {
            let set = look(path, Mode::Branch, base).0.unwrap();
            let mut names: Vec<_> = set.files.iter().map(|f| f.path.clone()).collect();
            names.sort();
            (set.against, names)
        };
        assert_eq!(
            names(Some("below")),
            ("below".into(), vec!["c".to_string()])
        );
        assert_eq!(names(None), ("main".into(), vec!["b".into(), "c".into()]));
        assert_eq!(names(Some("gone")).1, vec!["b", "c"]);

        // The branch below has a commit not yet pushed, and the branch
        // above was restacked on it: the local copy is the nearer.
        git(&["update-ref", "refs/remotes/origin/below", "below"]);
        git(&["checkout", "-q", "below"]);
        std::fs::write(dir.join("d"), "d\n").unwrap();
        git(&["add", "d"]);
        git(&["commit", "-q", "-m", "d"]);
        git(&["checkout", "-q", "above"]);
        git(&["rebase", "-q", "below"]);
        assert_eq!(names(Some("below")).1, vec!["c"]);

        // The trunk's remote copy is ahead of the local one, not pulled,
        // and the branch was rebased on it: the remote's is the nearer.
        git(&["checkout", "-q", "-b", "trunk-ahead", "main"]);
        std::fs::write(dir.join("e"), "e\n").unwrap();
        git(&["add", "e"]);
        git(&["commit", "-q", "-m", "e"]);
        git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
        git(&["checkout", "-q", "-b", "on-trunk"]);
        std::fs::write(dir.join("f"), "f\n").unwrap();
        git(&["add", "f"]);
        git(&["commit", "-q", "-m", "f"]);
        assert_eq!(names(Some("main")).1, vec!["f"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_branch_with_no_shared_history_has_nothing_to_compare_and_its_files_listed() {
        let dir =
            std::env::temp_dir().join(format!("ridged-no-shared-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.to_str().unwrap();
        let git = |args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .current_dir(&dir)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a"), "a\n").unwrap();
        git(&["add", "a"]);
        git(&["commit", "-q", "-m", "a"]);
        // A branch from an orphan checkout, as after the base's history
        // was re-made: no commit in common with main.
        git(&["checkout", "-q", "--orphan", "apart"]);
        git(&["rm", "-q", "--cached", "a"]);
        std::fs::remove_file(dir.join("a")).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/b"), "b\n").unwrap();
        git(&["add", "src/b"]);
        git(&["commit", "-q", "-m", "b"]);
        std::fs::write(dir.join("new"), "new\n").unwrap();

        let (set, look) = look(path, Mode::Branch, None);
        assert_eq!(
            set,
            Ok(ChangeSet {
                against: "main".into(),
                files: Vec::new(),
                unrelated: Some(proto::Unrelated {
                    branch: Some("apart".into()),
                    shallow: false,
                }),
            })
        );
        // Every file is listed, with no changes on any.
        let look = look.unwrap();
        let top = look.children("").unwrap();
        let names: Vec<_> = top.iter().map(|e| (e.name.as_str(), e.dir)).collect();
        assert_eq!(names, vec![("src", true), ("new", false)]);
        assert!(top.iter().all(|e| e.change.is_none() && e.changed == 0));
        assert_eq!(look.children("src").unwrap()[0].name, "b");
        assert_eq!(look.diff(path, "src/b"), Ok(Vec::new()));
        assert_eq!(look.diff(path, "new"), Ok(Vec::new()));

        // The other modes still compare.
        let set = super::look(path, Mode::Uncommitted, None).0.unwrap();
        assert_eq!(set.unrelated, None);
        assert_eq!(set.files.len(), 1);
        assert_eq!(set.files[0].path, "new");

        // A comparison that fails keeps the tree too, with the error.
        git(&["branch", "-q", "-D", "main"]);
        let (set, look) = super::look(path, Mode::Branch, None);
        assert!(set.unwrap_err().starts_with("no base branch"));
        let top = look.unwrap().children("").unwrap();
        assert_eq!(top.len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_shallow_clone_may_lack_the_history_shared() {
        let dir = std::env::temp_dir().join(format!("ridged-shallow-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let git = |at: &Path, args: &[&str]| {
            let ok = std::process::Command::new("git")
                .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
                .args(args)
                .current_dir(at)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "git {args:?}");
        };
        let origin = dir.join("origin");
        std::fs::create_dir_all(&origin).unwrap();
        git(&origin, &["init", "-q", "-b", "main"]);
        for name in ["a", "b"] {
            std::fs::write(origin.join(name), "x\n").unwrap();
            git(&origin, &["add", name]);
            git(&origin, &["commit", "-q", "-m", name]);
            if name == "a" {
                git(&origin, &["branch", "side"]);
            }
        }
        let url = format!("file://{}", origin.display());
        git(
            &dir,
            &[
                "clone",
                "-q",
                "--depth",
                "1",
                "--no-single-branch",
                &url,
                "clone",
            ],
        );
        let clone = dir.join("clone");
        git(&clone, &["checkout", "-q", "side"]);
        let set = look(clone.to_str().unwrap(), Mode::Branch, None).0.unwrap();
        assert_eq!(
            set.unrelated,
            Some(proto::Unrelated {
                branch: Some("side".into()),
                shallow: true,
            })
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_failure_says_why_even_when_git_says_nothing() {
        let quiet = failed(&["merge-base", "HEAD", "main"], Some(1), b"  \n");
        assert_eq!(
            quiet,
            "git merge-base HEAD main failed with exit code 1, giving no reason"
        );
        let said = failed(&["diff"], Some(128), b"fatal: bad revision\n");
        assert_eq!(said, "git diff: fatal: bad revision");
    }

    #[test]
    fn saves_never_write_over_a_change_unseen() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("ridged-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.sh");
        std::fs::write(&file, "one\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o750)).unwrap();
        let path = file.to_str().unwrap();

        let read = read_file(path).unwrap();
        assert!(read.exact);
        let saved = write_file(path, "two\n", read.digest).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two\n");
        assert_eq!(saved, proto::digest(b"two\n"));
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o750);

        // Sent again, as after a reconnect: already saved.
        assert_eq!(write_file(path, "two\n", read.digest), Ok(saved));
        // An agent wrote meanwhile: refused, and the agent's text stays.
        std::fs::write(&file, "agent\n").unwrap();
        assert_eq!(
            write_file(path, "three\n", saved),
            Err(WriteRefused::Changed)
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "agent\n");

        // Through a link, the file linked to is written, and the link stays.
        let link = dir.join("link");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        let base = proto::digest(b"agent\n");
        write_file(link.to_str().unwrap(), "four\n", base).unwrap();
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "four\n");

        // Not UTF-8: read for viewing, marked as not exact.
        std::fs::write(&file, b"caf\xe9\n").unwrap();
        assert!(!read_file(path).unwrap().exact);
        assert_eq!(
            std::fs::read_dir(&dir).unwrap().count(),
            2,
            "no temporary file left"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_tree_has_counts_and_no_deleted_files() {
        let files = ["a/x.rs", "a/y.rs", "c/gone.rs", "top.md"].map(String::from);
        let changed = |path: &str, change| Changed {
            path: path.into(),
            change,
            lines: None,
        };
        let changes = [
            changed("a/y.rs", Change::Modified),
            changed("c/gone.rs", Change::Deleted),
        ];
        let tree = Tree::build(&files, &changes);
        assert_eq!(tree.nodes[0].changed, 1);
        let look = Look {
            base: Base::Index,
            files: changes.to_vec(),
            untracked: HashSet::new(),
            tree,
        };
        let top: Vec<_> = look
            .children("")
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.changed))
            .collect();
        assert_eq!(top, [("a".into(), 1), ("top.md".into(), 0)]);
        assert!(look.children("c").is_err());
    }

    #[test]
    fn an_image_is_sent_again_only_once_it_changes() {
        let dir = std::env::temp_dir().join(format!("ridged-bytes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.png");
        std::fs::write(&file, b"\x89PNG\0one").unwrap();
        let path = file.to_str().unwrap();

        let first = read_bytes(path, None).unwrap();
        assert_eq!(first.bytes.as_deref(), Some(&b"\x89PNG\0one"[..]));
        let same = read_bytes(path, Some(first.digest)).unwrap();
        assert_eq!((same.digest, same.bytes), (first.digest, None));
        std::fs::write(&file, b"\x89PNG\0two").unwrap();
        let changed = read_bytes(path, Some(first.digest)).unwrap();
        assert_eq!(changed.bytes.as_deref(), Some(&b"\x89PNG\0two"[..]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

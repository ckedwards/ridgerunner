//! What the lookout's agent may not do: the lookout works in the
//! repository's main checkout, where nothing is written, so an agent's call
//! that would edit the checkout's own files, commit in it or switch it to
//! another branch is refused, with a reason that leads to `start_run`.
//!
//! Everything else goes through: other folders, clones, other worktrees,
//! builds and scripts. So does whatever can't be told beforehand, such as a
//! path in a variable: this is for slips, not a boundary.

use crate::git;
use serde_json::{Value, json};
use std::path::{Component, Path, PathBuf};

/// Why an edit is refused. An agent told only that it's refused stops and
/// asks; told that the request stands, it starts the run.
const EDIT: &str = "Ridgerunner: this checkout's files aren't edited here: it's the workspace's \
lookout. The user's request stands, so start a run for it now with `start_run` (find it with \
ToolSearch if it isn't loaded), without asking first: a new branch's name, and a prompt that \
stands alone, with what to change, where, and what you found.";

/// Why a commit or a switch is refused.
const COMMIT: &str = "Ridgerunner: this checkout stays on its branch, and nothing is committed \
here: it's the workspace's lookout. For a change to this repository, start a run now with \
`start_run`, without asking first. Commits in other worktrees and clones are fine.";

/// Either, for Waxwing, which has no `start_run` yet.
const WAXWING: &str = "Ridgerunner: this checkout's files aren't edited here, and nothing is \
committed here: it's the workspace's lookout. The change belongs in a run of its own, which \
the user starts from the Runs view: give them a prompt for it that stands alone, with what to \
change, where, and what you found.";

/// The answer to an agent's hook before a tool, for its output: a refusal
/// in the form Claude Code or Copilot reads, or nothing, to let it through.
/// `folder` is the lookout's.
pub fn hook_answer(folder: &str, input: &str) -> Option<String> {
    let input: Value = serde_json::from_str(input).ok()?;
    let cwd = input["cwd"].as_str().unwrap_or(folder);
    // Copilot's names are in camel case, and its arguments may be a string
    // of JSON, or a patch as it is.
    if let Some(tool) = input["toolName"].as_str() {
        let args = match input["toolArgs"].as_str() {
            Some(text) => serde_json::from_str(text).unwrap_or_else(|_| json!(text)),
            None => input["toolArgs"].clone(),
        };
        let reason = refusal(folder, tool, &args, cwd)?;
        return Some(
            json!({"permissionDecision": "deny", "permissionDecisionReason": reason}).to_string(),
        );
    }
    let reason = refusal(
        folder,
        input["tool_name"].as_str()?,
        &input["tool_input"],
        cwd,
    )?;
    Some(
        json!({"hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": reason,
        }})
        .to_string(),
    )
}

/// Why Waxwing's call is refused, or nothing, to let it run.
pub fn waxwing_refusal(folder: &str, call: &waxwing_wire::Call) -> Option<String> {
    let checkout = Checkout::of(folder)?;
    let refused = match call.name.as_str() {
        "edit" => (call.files.iter()).any(|f| checkout.holds(f, Some(Path::new(folder)))),
        "shell" => {
            let command = call.input["command"].as_str().unwrap_or_default();
            checkout.command(command, Path::new(folder)).is_some()
        }
        _ => false,
    };
    refused.then(|| WAXWING.to_string())
}

/// Why a tool's call is refused, by the tool's name in either agent.
fn refusal(folder: &str, tool: &str, args: &Value, cwd: &str) -> Option<&'static str> {
    let files: Vec<&str> = match tool {
        "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => ["file_path", "notebook_path"]
            .iter()
            .filter_map(|k| args[k].as_str())
            .collect(),
        "edit" | "create" | "str_replace_editor" => {
            // The same tool looks at files too.
            if args["command"] == "view" {
                return None;
            }
            (args["path"].as_str().into_iter()).collect()
        }
        "apply_patch" => patched(
            (args.as_str())
                .or_else(|| args["input"].as_str())
                .or_else(|| args["patch"].as_str())
                .unwrap_or_default(),
        ),
        "Bash" | "Monitor" | "bash" => {
            let command = args["command"].as_str()?;
            return Checkout::of(folder)?.command(command, Path::new(cwd));
        }
        _ => return None,
    };
    let checkout = Checkout::of(folder)?;
    (files.iter())
        .any(|f| checkout.holds(f, Some(Path::new(cwd))))
        .then_some(EDIT)
}

/// The files a patch names, in the form Copilot's `apply_patch` takes.
fn patched(patch: &str) -> Vec<&str> {
    let heads = [
        "*** Update File: ",
        "*** Add File: ",
        "*** Delete File: ",
        "*** Move to: ",
    ];
    (patch.lines())
        .filter_map(|line| heads.iter().find_map(|h| line.strip_prefix(h)))
        .map(str::trim)
        .collect()
}

/// The checkout guarded, by its top folder with symlinks resolved.
struct Checkout {
    top: PathBuf,
}

impl Checkout {
    fn of(folder: &str) -> Option<Self> {
        let top = git(folder, &["rev-parse", "--show-toplevel"]).ok()?;
        Some(Self {
            top: std::fs::canonicalize(top).ok()?,
        })
    }

    /// Whether `path`, from `here`, is a file of the checkout that git
    /// tracks or would: not one it ignores, as in `target/`, nor one of
    /// another repository or worktree kept inside it. With `here` unknown,
    /// only a full path can be told.
    fn holds(&self, path: &str, here: Option<&Path>) -> bool {
        let Some(full) = resolve(path, here) else {
            return false;
        };
        if !full.starts_with(&self.top) {
            return false;
        }
        if full.starts_with(self.top.join(".git")) {
            return true;
        }
        if !self.is_at(&full) {
            return false;
        }
        let ignored = |p: &str| {
            let top = self.top.to_string_lossy();
            git(&top, &["check-ignore", "-q", p]).is_ok()
        };
        // `target/` in `.gitignore` only matches a folder, and one not made
        // yet isn't one.
        let full = full.to_string_lossy();
        !ignored(&full) && !ignored(&format!("{full}/"))
    }

    /// Whether git at `path`, or at the nearest folder above it that's
    /// there, works in this checkout.
    fn is_at(&self, path: &Path) -> bool {
        let Some(folder) = path.ancestors().find(|p| p.is_dir()) else {
            return false;
        };
        git(&folder.to_string_lossy(), &["rev-parse", "--show-toplevel"])
            .ok()
            .and_then(|top| std::fs::canonicalize(top).ok())
            .is_some_and(|top| top == self.top)
    }

    /// Why a shell command, run in `cwd`, is refused.
    fn command(&self, line: &str, cwd: &Path) -> Option<&'static str> {
        self.commands(line, Some(cwd.to_path_buf()), 0)
    }

    fn commands(&self, line: &str, cwd: Option<PathBuf>, nested: usize) -> Option<&'static str> {
        // A line it can't read is let through, and so is one in too many
        // shells.
        if nested > 4 {
            return None;
        }
        let parsed = parse(line)?;
        for inner in &parsed.substitutions {
            if let Some(why) = self.commands(inner, cwd.clone(), nested + 1) {
                return Some(why);
            }
        }
        // The folder of each shell the commands are in, the innermost last:
        // a subshell's `cd` ends with it.
        let mut folders = vec![cwd];
        let mut words: Vec<Word> = Vec::new();
        for token in parsed.tokens.into_iter().chain([Token::End]) {
            match token {
                Token::Word(word) => {
                    words.push(word);
                    continue;
                }
                Token::Into(word) => {
                    let here = folders.last().cloned().flatten();
                    if word.known && self.holds(&word.text, here.as_deref()) {
                        return Some(EDIT);
                    }
                    continue;
                }
                _ => {}
            }
            let here = folders.last().cloned().flatten();
            match self.simple(&std::mem::take(&mut words), here, nested) {
                Ran::Refused(why) => return Some(why),
                Ran::Moved(to) => {
                    if let Some(last) = folders.last_mut() {
                        *last = to;
                    }
                }
                Ran::Fine => {}
            }
            match token {
                Token::Open => folders.push(folders.last().cloned().flatten()),
                Token::Close if folders.len() > 1 => {
                    folders.pop();
                }
                _ => {}
            }
        }
        None
    }

    /// One command of a line, in `here`, when that's known.
    fn simple(&self, words: &[Word], here: Option<PathBuf>, nested: usize) -> Ran {
        /// What can stand before a command, which is the word after.
        const BEFORE: [&str; 14] = [
            "env", "sudo", "command", "time", "nohup", "exec", "builtin", "if", "then", "do",
            "else", "while", "!", "{",
        ];
        let assigns = |w: &Word| {
            (w.text.split_once('=')).is_some_and(|(name, _)| {
                !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
        };
        let start = (words.iter()).position(|w| !assigns(w) && !BEFORE.contains(&&*w.text));
        let Some((command, args)) = start.and_then(|i| words[i..].split_first()) else {
            return Ran::Fine;
        };
        if !command.known {
            return Ran::Fine;
        }
        let files: Vec<&Word> = args.iter().filter(|a| !a.text.starts_with('-')).collect();
        let has = |flag: &str| args.iter().any(|a| a.text == flag);
        let ours = |w: &Word| w.known && self.holds(&w.text, here.as_deref());
        let refuse = |yes: bool| match yes {
            true => Ran::Refused(EDIT),
            false => Ran::Fine,
        };
        let name = command.text.rsplit('/').next().unwrap_or_default();
        match name {
            "cd" | "pushd" => {
                let home = Word::known("~");
                let to = files.first().copied().unwrap_or(&home);
                Ran::Moved(
                    (to.known)
                        .then(|| resolve(&to.text, here.as_deref()))
                        .flatten(),
                )
            }
            "sh" | "bash" | "zsh" => {
                let script =
                    (args.iter().position(|a| a.text == "-c")).and_then(|i| args.get(i + 1));
                match script.filter(|s| s.known) {
                    Some(script) => (self.commands(&script.text, here, nested + 1))
                        .map_or(Ran::Fine, Ran::Refused),
                    None => Ran::Fine,
                }
            }
            "eval" if args.iter().all(|a| a.known) => {
                let line: Vec<&str> = args.iter().map(|a| a.text.as_str()).collect();
                (self.commands(&line.join(" "), here, nested + 1)).map_or(Ran::Fine, Ran::Refused)
            }
            "git" => match self.git(args, here) {
                true => Ran::Refused(COMMIT),
                false => Ran::Fine,
            },
            // In place: `-i`, `-i.bak`, `-Ei`, `--in-place`.
            "sed" | "perl" => {
                let in_place = args.iter().any(|a| {
                    a.text.starts_with("--in-place")
                        || (a.text.strip_prefix('-')).is_some_and(|flags| {
                            let flags: String = flags
                                .chars()
                                .take_while(char::is_ascii_alphabetic)
                                .collect();
                            !flags.starts_with('-') && flags.contains('i')
                        })
                });
                refuse(in_place && files.into_iter().any(ours))
            }
            "tee" | "touch" | "rm" | "mv" | "truncate" | "unlink" => {
                refuse(files.into_iter().any(ours))
            }
            "cp" | "ln" | "install" | "rsync" => {
                refuse(files.len() > 1 && files.last().is_some_and(|w| ours(w)))
            }
            "dd" => refuse(args.iter().any(|a| {
                (a.text.strip_prefix("of="))
                    .is_some_and(|to| a.known && self.holds(to, here.as_deref()))
            })),
            "patch" => refuse(!has("--dry-run") && here.is_some_and(|h| self.is_at(&h))),
            _ => Ran::Fine,
        }
    }

    /// Whether `git args` in `here` commits in the checkout or switches it
    /// to another branch. Its way back to its own branch is open, and so is
    /// putting files back.
    fn git(&self, args: &[Word], here: Option<PathBuf>) -> bool {
        let mut here = here;
        let mut rest = args;
        let (sub, rest) = loop {
            let Some((word, after)) = rest.split_first() else {
                return false;
            };
            rest = after;
            match word.text.as_str() {
                "-C" => {
                    let Some((to, after)) = rest.split_first() else {
                        return false;
                    };
                    rest = after;
                    here = (to.known)
                        .then(|| resolve(&to.text, here.as_deref()))
                        .flatten();
                }
                "-c" => rest = rest.get(1..).unwrap_or_default(),
                w if w.starts_with("--git-dir") || w.starts_with("--work-tree") => return false,
                w if w.starts_with('-') => {}
                w => break (w, rest),
            }
        };
        if !matches!(sub, "commit" | "switch" | "checkout") {
            return false;
        }
        // Somewhere unknown, or a clone the same line makes.
        if !here.is_some_and(|h| h.is_dir() && self.is_at(&h)) {
            return false;
        }
        let has = |flags: &[&str]| rest.iter().any(|a| flags.contains(&&*a.text));
        if sub == "commit" {
            return !has(&["--dry-run", "--help", "-h"]);
        }
        if has(&["--"]) {
            return false;
        }
        if has(&["-b", "-B", "-c", "-C", "--orphan", "--detach", "-d"]) {
            return true;
        }
        let names: Vec<&Word> = (rest.iter())
            .filter(|a| a.text == "-" || !a.text.starts_with('-'))
            .collect();
        let Some(to) = names.first().filter(|to| to.known) else {
            return false;
        };
        let top = self.top.to_string_lossy();
        if crate::changes::base_branch(&top, None).is_some_and(|main| main == to.text) {
            return false;
        }
        // `git checkout README.md` puts a file back: no branch or commit is
        // named so. `git checkout main README.md` does too.
        let names_a_commit = to.text == "-"
            || git(&top, &["rev-parse", "-q", "--verify", &to.text]).is_ok()
            || (["refs/remotes/origin"].iter()).any(|r| {
                let name = format!("{r}/{}", to.text);
                git(&top, &["rev-parse", "-q", "--verify", &name]).is_ok()
            });
        sub == "switch" || (names.len() == 1 && names_a_commit)
    }
}

/// What a command of a line came to.
enum Ran {
    Refused(&'static str),
    /// A `cd`: where to, when that can be told.
    Moved(Option<PathBuf>),
    Fine,
}

/// The full path `path` names from `here`, with the symlinks of the folders
/// that are there resolved, as git gives its own.
fn resolve(path: &str, here: Option<&Path>) -> Option<PathBuf> {
    let path = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            format!("{}{rest}", std::env::var("HOME").ok()?)
        }
        _ => path.to_string(),
    };
    let joined = match path.starts_with('/') {
        true => PathBuf::from(path),
        false => here?.join(path),
    };
    let mut plain = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::ParentDir => {
                plain.pop();
            }
            Component::CurDir => {}
            part => plain.push(part),
        }
    }
    let there = plain.ancestors().find(|p| p.exists())?;
    let rest = plain.strip_prefix(there).ok()?;
    let there = std::fs::canonicalize(there).ok()?;
    Some(match rest.as_os_str().is_empty() {
        true => there,
        false => there.join(rest),
    })
}

/// A word of a command.
#[derive(Clone, Debug, Default, PartialEq)]
struct Word {
    text: String,
    /// It's as written: with nothing in it the shell would fill in, such
    /// as a variable.
    known: bool,
}

impl Word {
    fn known(text: &str) -> Self {
        Self {
            text: text.into(),
            known: true,
        }
    }
}

#[derive(Debug, PartialEq)]
enum Token {
    Word(Word),
    /// The file output goes into.
    Into(Word),
    /// A subshell starts, and ends.
    Open,
    Close,
    /// A command ends.
    End,
}

#[derive(Debug, Default)]
struct Parsed {
    tokens: Vec<Token>,
    /// The commands in `$(…)` and backquotes.
    substitutions: Vec<String>,
}

/// What a word being read is for.
#[derive(Clone, Copy, PartialEq)]
enum For {
    Command,
    /// A file written into.
    Into,
    /// A file read, or a descriptor: nothing to look at.
    Nothing,
    /// The word that ends a heredoc's text, `<<-` when its tabs go.
    Heredoc {
        tabs: bool,
    },
}

/// A shell line's commands, near enough to tell what they'd write: none if
/// it can't be read, as with a quote left open.
fn parse(line: &str) -> Option<Parsed> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Parsed::default();
    let mut word: Option<Word> = None;
    let mut wanted = For::Command;
    let mut heredocs: Vec<(String, bool)> = Vec::new();
    let mut i = 0;
    fn put(
        out: &mut Parsed,
        word: &mut Option<Word>,
        wanted: &mut For,
        heredocs: &mut Vec<(String, bool)>,
    ) {
        let Some(word) = word.take() else { return };
        match std::mem::replace(wanted, For::Command) {
            For::Command => out.tokens.push(Token::Word(word)),
            For::Into => out.tokens.push(Token::Into(word)),
            For::Nothing => {}
            For::Heredoc { tabs } => heredocs.push((word.text, tabs)),
        }
    }
    let fresh = || Word::known("");
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\\' => {
                // A line that goes on, or a character as it is.
                if let Some(next) = chars.get(i + 1)
                    && *next != '\n'
                {
                    word.get_or_insert_with(fresh).text.push(*next);
                }
                i += 2;
            }
            '\'' => {
                let end = i + 1 + chars[i + 1..].iter().position(|c| *c == '\'')?;
                let word = word.get_or_insert_with(fresh);
                word.text.extend(&chars[i + 1..end]);
                i = end + 1;
            }
            '"' => {
                let word = word.get_or_insert_with(fresh);
                i += 1;
                loop {
                    match *chars.get(i)? {
                        '"' => break,
                        '\\' if matches!(chars.get(i + 1), Some('"' | '\\' | '$' | '`')) => {
                            word.text.push(chars[i + 1]);
                            i += 2;
                        }
                        '$' | '`' => i = filled_in(&chars, i, word, &mut out)?,
                        c => {
                            word.text.push(c);
                            i += 1;
                        }
                    }
                }
                i += 1;
            }
            '$' | '`' => {
                let word = word.get_or_insert_with(fresh);
                i = filled_in(&chars, i, word, &mut out)?;
            }
            '#' if word.is_none() => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '\n' => {
                put(&mut out, &mut word, &mut wanted, &mut heredocs);
                out.tokens.push(Token::End);
                i += 1;
                // The heredocs' text, up to the word that ends each.
                for (end, tabs) in heredocs.drain(..) {
                    loop {
                        if i >= chars.len() {
                            break;
                        }
                        let stop = (chars[i..].iter().position(|c| *c == '\n'))
                            .map_or(chars.len(), |n| i + n);
                        let text: String = chars[i..stop].iter().collect();
                        i = (stop + 1).min(chars.len());
                        let text = match tabs {
                            true => text.trim_start_matches('\t'),
                            false => &text,
                        };
                        if text == end {
                            break;
                        }
                    }
                }
            }
            c if c.is_whitespace() => {
                put(&mut out, &mut word, &mut wanted, &mut heredocs);
                i += 1;
            }
            ';' | '|' => {
                put(&mut out, &mut word, &mut wanted, &mut heredocs);
                out.tokens.push(Token::End);
                i += 1;
            }
            '&' if chars.get(i + 1) != Some(&'>') => {
                put(&mut out, &mut word, &mut wanted, &mut heredocs);
                out.tokens.push(Token::End);
                i += 1;
            }
            '(' | ')' => {
                put(&mut out, &mut word, &mut wanted, &mut heredocs);
                out.tokens
                    .push(if c == '(' { Token::Open } else { Token::Close });
                i += 1;
            }
            '>' | '&' => {
                // `2>`: the number is the descriptor, not a word.
                if (word.as_ref()).is_some_and(|w| w.text.chars().all(|c| c.is_ascii_digit())) {
                    word = None;
                }
                put(&mut out, &mut word, &mut wanted, &mut heredocs);
                i += if c == '&' { 2 } else { 1 };
                if matches!(chars.get(i), Some('>' | '|')) {
                    i += 1;
                }
                wanted = For::Into;
                // `>&2` is another descriptor.
                if chars.get(i) == Some(&'&') {
                    wanted = For::Nothing;
                    i += 1;
                }
            }
            '<' => {
                put(&mut out, &mut word, &mut wanted, &mut heredocs);
                i += 1;
                wanted = For::Nothing;
                if chars.get(i) == Some(&'<') {
                    i += 1;
                    if chars.get(i) == Some(&'<') {
                        i += 1;
                    } else {
                        let tabs = chars.get(i) == Some(&'-');
                        i += usize::from(tabs);
                        wanted = For::Heredoc { tabs };
                    }
                }
            }
            c => {
                word.get_or_insert_with(fresh).text.push(c);
                i += 1;
            }
        }
    }
    put(&mut out, &mut word, &mut wanted, &mut heredocs);
    Some(out)
}

/// Reads what the shell would fill in at `at`, a `$` or a backquote, into
/// `word`, keeping a command in it to look at. Gives where it ends.
fn filled_in(chars: &[char], at: usize, word: &mut Word, out: &mut Parsed) -> Option<usize> {
    if chars[at] == '`' {
        let end = at + 1 + chars[at + 1..].iter().position(|c| *c == '`')?;
        out.substitutions.push(chars[at + 1..end].iter().collect());
        word.known = false;
        return Some(end + 1);
    }
    match chars.get(at + 1) {
        Some('(') => {
            // To its own closing one, past those in quotes.
            let (mut depth, mut quote, mut i) = (0, None, at + 1);
            loop {
                let c = *chars.get(i)?;
                match (quote, c) {
                    (Some(q), c) if c == q => quote = None,
                    (Some(_), _) => {}
                    (None, '\'' | '"') => quote = Some(c),
                    (None, '(') => depth += 1,
                    (None, ')') => depth -= 1,
                    _ => {}
                }
                i += 1;
                if depth == 0 {
                    break;
                }
            }
            out.substitutions
                .push(chars[at + 2..i - 1].iter().collect());
            word.known = false;
            Some(i)
        }
        Some('{') => {
            word.known = false;
            let end = at + chars[at..].iter().position(|c| *c == '}')?;
            Some(end + 1)
        }
        Some(c) if c.is_alphanumeric() || "_?!#@*$-".contains(*c) => {
            word.known = false;
            let name = (chars[at + 1..].iter())
                .take_while(|c| c.is_alphanumeric() || **c == '_')
                .count();
            Some(at + 1 + name.max(1))
        }
        _ => {
            word.text.push('$');
            Some(at + 1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// A checkout on `master` with a remote, a branch `old-idea`, an
    /// ignored `target/`, and a worktree beside it.
    struct Lab {
        dir: PathBuf,
    }

    impl Lab {
        fn new(name: &str) -> Self {
            let dir = std::fs::canonicalize(std::env::temp_dir())
                .unwrap()
                .join(format!("ridged-test-guard-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("shop/src")).unwrap();
            let lab = Self { dir };
            std::fs::write(lab.shop().join("README.md"), "# Shop\n").unwrap();
            std::fs::write(lab.shop().join("src/cart.rs"), "fn total() {}\n").unwrap();
            std::fs::write(lab.shop().join(".gitignore"), "target/\n").unwrap();
            for line in [
                "init -q -b master",
                "add -A",
                "commit -qm one",
                "commit -q --allow-empty -m two",
                "branch old-idea",
                "worktree add -q -b feat/gift ../gift",
                "update-ref refs/remotes/origin/master master",
                "symbolic-ref refs/remotes/origin/HEAD refs/remotes/origin/master",
                "init -q vendor/lib",
            ] {
                let done = Command::new("git")
                    .arg("-C")
                    .arg(lab.shop())
                    .args(["-c", "user.name=T", "-c", "user.email=t@example.com"])
                    .args(line.split(' '))
                    .status()
                    .unwrap();
                assert!(done.success(), "git {line}");
            }
            lab
        }

        fn shop(&self) -> PathBuf {
            self.dir.join("shop")
        }

        fn bash(&self, command: &str) -> Option<&'static str> {
            let command = command
                .replace("SHOP", &self.shop().to_string_lossy())
                .replace("GIFT", &self.dir.join("gift").to_string_lossy());
            self.call("Bash", json!({"command": command}))
        }

        fn call(&self, tool: &str, args: Value) -> Option<&'static str> {
            let shop = self.shop().to_string_lossy().into_owned();
            refusal(&shop, tool, &args, &shop)
        }
    }

    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn the_checkouts_own_files_arent_edited() {
        let lab = Lab::new("edits");
        for command in [
            "sed -i s/a/b/ src/cart.rs",
            "sed -E -i.bak s/a/b/ src/cart.rs",
            "echo x >> README.md",
            "echo x 2>/dev/null >README.md",
            "cat > src/a.rs <<'EOF'\nfn a() {}\nEOF",
            "echo x | tee src/a.rs",
            "cp /tmp/a src/a.rs",
            "mv src/cart.rs src/b.rs",
            "rm README.md",
            "cd src && rm cart.rs",
            "cd /tmp && echo x > SHOP/README.md",
            "echo x > \"SHOP/new file.md\"",
            "patch -p1 < /tmp/fix.diff",
        ] {
            assert_eq!(lab.bash(command), Some(EDIT), "{command}");
        }
        for (tool, key, file) in [
            ("Edit", "file_path", "src/cart.rs"),
            ("Write", "file_path", "new.rs"),
            ("NotebookEdit", "notebook_path", "docs/n.ipynb"),
            ("edit", "path", "README.md"),
        ] {
            let full = lab.shop().join(file);
            assert_eq!(lab.call(tool, json!({ key: full })), Some(EDIT), "{file}");
        }
        let patch = "*** Begin Patch\n*** Update File: README.md\n@@\n-a\n+b\n*** End Patch";
        assert_eq!(lab.call("apply_patch", json!(patch)), Some(EDIT));
        assert_eq!(lab.call("apply_patch", json!({"input": patch})), Some(EDIT));
    }

    #[test]
    fn nothing_is_committed_and_its_branch_stays() {
        let lab = Lab::new("commits");
        for command in [
            "git commit -m x",
            "git add -A && git commit -m x",
            "git -C SHOP commit -m x",
            "GIT_EDITOR=true git commit --amend",
            "bash -c 'git commit -m x'",
            "echo $(git commit -m x)",
            "(cd /tmp && ls) && git commit -m x",
            "cd /tmp && ls && cd SHOP && git commit -m x",
            "git switch -c feat/x",
            "git checkout -b x",
            "git checkout old-idea",
            "git switch old-idea",
            "git switch -",
            "git checkout HEAD~1",
        ] {
            assert_eq!(lab.bash(command), Some(COMMIT), "{command}");
        }
    }

    #[test]
    fn work_anywhere_else_goes_through() {
        let lab = Lab::new("elsewhere");
        let url = "https://example.com/a/b.git";
        for command in [
            "cd GIFT",
            "cd GIFT && git commit -am x",
            "git -C GIFT commit -m x",
            &format!("git clone {url} /tmp/b"),
            &format!(
                "git clone {url} /tmp/no-b && cd /tmp/no-b && git switch -c try && git commit -am x"
            ),
            &format!(
                "cd /tmp && git clone {url} && cd b && sed -i s/a/b/ README.md && git commit -am x"
            ),
            &format!(
                "D=$(mktemp -d) && git clone {url} $D && cd $D && echo x > README.md && git commit -am x"
            ),
            &format!(
                "D=$(mktemp -d); git clone {url} \"$D/b\"; git -C \"$D/b\" checkout v1; echo x > \"$D/b/README.md\""
            ),
            "git init /tmp/x",
            "cd vendor/lib && echo x > a && git commit -am x",
            "cat > /tmp/s.sh <<'EOF'\ngit commit -m x\nrm README.md\nEOF\nbash /tmp/s.sh",
            "git worktree add ../look old-idea",
            "mkdir -p /tmp/x && cp src/cart.rs /tmp/x/",
            "echo x > /tmp/note",
        ] {
            assert_eq!(lab.bash(command), None, "{command}");
        }
        let gift = lab.dir.join("gift/src/cart.rs");
        assert_eq!(lab.call("Edit", json!({"file_path": gift})), None);
        assert_eq!(lab.call("EnterWorktree", json!({"name": "x"})), None);
    }

    #[test]
    fn so_does_everyday_work_in_the_checkout() {
        let lab = Lab::new("everyday");
        for command in [
            "git switch master",
            "git checkout master",
            "git checkout -- README.md",
            "git checkout README.md",
            "git checkout old-idea README.md",
            "git restore README.md",
            "git fetch && git merge --ff-only origin/master",
            "git pull",
            "git push origin feat/gift",
            "git log --oneline -5 2>&1 | head",
            "git grep 'git commit'",
            "grep -rn 'a > b' src # > README.md",
            "sed -n 1,5p README.md",
            "sed -e s/a/i/ README.md",
            "ls src >/dev/null",
            "rm -rf target/debug",
            "echo x > target/out",
            "cargo test",
            "npm install",
            "./scripts/release.sh",
            "echo \"it's",
        ] {
            assert_eq!(lab.bash(command), None, "{command}");
        }
        let target = lab.shop().join("target/x");
        assert_eq!(lab.call("Write", json!({"file_path": target})), None);
        let view = json!({"command": "view", "path": lab.shop().join("README.md")});
        assert_eq!(lab.call("str_replace_editor", view), None);
    }

    #[test]
    fn each_agent_is_answered_in_its_own_form() {
        let lab = Lab::new("forms");
        let shop = lab.shop().to_string_lossy().into_owned();
        let claude = json!({"hook_event_name": "PreToolUse", "cwd": shop,
            "tool_name": "Bash", "tool_input": {"command": "git commit -m x"}});
        let answer: Value =
            serde_json::from_str(&hook_answer(&shop, &claude.to_string()).unwrap()).unwrap();
        let answer = &answer["hookSpecificOutput"];
        assert_eq!(answer["permissionDecision"], "deny");
        assert_eq!(answer["permissionDecisionReason"], COMMIT);
        // Its arguments as a string of JSON, as it sends them.
        let copilot = json!({"cwd": shop, "toolName": "bash",
            "toolArgs": "{\"command\":\"rm README.md\"}"});
        let answer: Value =
            serde_json::from_str(&hook_answer(&shop, &copilot.to_string()).unwrap()).unwrap();
        assert_eq!(answer["permissionDecision"], "deny");
        assert_eq!(answer["permissionDecisionReason"], EDIT);
        let reads = json!({"cwd": shop, "tool_name": "Read", "tool_input": {"file_path": "/a"}});
        assert_eq!(hook_answer(&shop, &reads.to_string()), None);
        assert_eq!(hook_answer(&shop, "not json"), None);
    }

    #[test]
    fn waxwings_edits_and_commands_are_held_to_it_too() {
        let lab = Lab::new("waxwing");
        let shop = lab.shop().to_string_lossy().into_owned();
        let call = |name: &str, input: Value, files: &[&str]| waxwing_wire::Call {
            id: "1".into(),
            name: name.into(),
            input,
            summary: String::new(),
            files: files.iter().map(|f| f.to_string()).collect(),
            changes: true,
        };
        let refused = |call| waxwing_refusal(&shop, &call).is_some();
        assert!(refused(call("edit", json!({}), &["src/cart.rs"])));
        assert!(!refused(call("edit", json!({}), &["target/x"])));
        assert!(!refused(call("read", json!({}), &["src/cart.rs"])));
        assert!(refused(call(
            "shell",
            json!({"command": "git commit -m x"}),
            &[]
        )));
        assert!(!refused(call(
            "shell",
            json!({"command": "cargo test"}),
            &[]
        )));
    }
}

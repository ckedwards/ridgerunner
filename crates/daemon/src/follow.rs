//! Files followed on disk wherever they are, for a client's file tabs on
//! files outside its worktrees: a handoff doc, `~/notes.md`, `/tmp/plan.md`.
//!
//! Only the folders the files are in are watched, without recursion, so one
//! in `~` costs one inotify watch, and only changes to the files themselves
//! are passed on. It's the folder that's watched, not the file, as editors
//! and agents often save by renaming a new file over the old one, and a
//! watch on the old would end with it.
//!
//! One watcher and one thread do for all of a client's files, and files in
//! the same folder share its watch.

use notify::{RecursiveMode, Watcher, event::ModifyKind};
use proto::Event;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant},
};

/// How long changes are gathered before they're passed on.
const GATHER: Duration = Duration::from_millis(50);

/// How many links are followed from a file to the one it stands for, as
/// many as Linux does.
const LINKS: usize = 40;

/// Follows a client's files until it's dropped.
pub struct Follower(Sender<Message>);

enum Message {
    Follow(Vec<String>),
    Heard(notify::Result<notify::Event>),
    End,
}

impl Follower {
    /// Tells `tx` of the changes, as `Event::FilesChanged`.
    pub fn new(tx: Sender<Event>) -> Self {
        let (messages, inbox) = mpsc::channel();
        let heard = messages.clone();
        std::thread::spawn(move || {
            let watcher = notify::recommended_watcher(move |event| {
                let _ = heard.send(Message::Heard(event));
            });
            match watcher {
                Ok(watcher) => run(&inbox, Followed::new(watcher, tx)),
                Err(e) => {
                    let message = format!("can't follow files: {e}");
                    let _ = tx.send(Event::Error { message });
                }
            }
        });
        Self(messages)
    }

    /// Follows `files`, by their full paths, in place of those before. Each
    /// new one is told of once it's followed, as it may have changed since
    /// it was read.
    pub fn follow(&self, files: Vec<String>) {
        let _ = self.0.send(Message::Follow(files));
    }
}

impl Drop for Follower {
    fn drop(&mut self) {
        // The watcher holds a sender too, so the inbox never closes.
        let _ = self.0.send(Message::End);
    }
}

fn run(inbox: &Receiver<Message>, mut followed: Followed) {
    while let Ok(first) = inbox.recv() {
        let (mut asked, mut heard) = (None, Heard::default());
        let deadline = Instant::now() + GATHER;
        let mut next = Some(first);
        while let Some(message) = next {
            match message {
                Message::Follow(files) => asked = Some(files),
                Message::Heard(Ok(event)) => heard.take(event),
                Message::Heard(Err(_)) => {}
                Message::End => return,
            }
            next = (deadline.checked_duration_since(Instant::now()))
                .and_then(|left| inbox.recv_timeout(left).ok());
        }
        let paths = followed.update(asked, &heard);
        if !paths.is_empty() && followed.tx.send(Event::FilesChanged { paths }).is_err() {
            return;
        }
    }
}

/// A batch of what the watcher said.
#[derive(Default)]
struct Heard {
    changed: HashSet<PathBuf>,
    /// Those of them removed or renamed: a folder among them isn't the one
    /// watched any more, whatever is there now.
    gone: HashSet<PathBuf>,
    /// Some changes were lost, as there were too many at once.
    lost: bool,
}

impl Heard {
    fn take(&mut self, event: notify::Event) {
        use notify::EventKind::{Modify, Remove};
        self.lost |= event.need_rescan();
        if !crate::is_change(&event.kind) {
            return;
        }
        if matches!(event.kind, Remove(_) | Modify(ModifyKind::Name(_))) {
            self.gone.extend(event.paths.iter().cloned());
        }
        self.changed.extend(event.paths);
    }
}

struct Followed {
    watcher: notify::RecommendedWatcher,
    tx: Sender<Event>,
    /// Each file, as asked for, with where its changes show ([`spots`]).
    files: HashMap<String, Vec<PathBuf>>,
    /// The folders watched.
    folders: HashSet<PathBuf>,
}

impl Followed {
    fn new(watcher: notify::RecommendedWatcher, tx: Sender<Event>) -> Self {
        let (files, folders) = Default::default();
        Self {
            watcher,
            tx,
            files,
            folders,
        }
    }

    /// Takes the files `asked` for, if they were, and what was `heard`.
    /// Returns the files to look at again.
    fn update(&mut self, asked: Option<Vec<String>>, heard: &Heard) -> Vec<String> {
        // Gone with a folder it was in, too.
        let gone = |path: &Path| path.ancestors().any(|p| heard.gone.contains(p));
        let mut told: HashSet<String> = (self.files.iter())
            .filter(|(_, spots)| {
                heard.lost || (spots.iter()).any(|s| heard.changed.contains(s) || gone(s))
            })
            .map(|(file, _)| file.clone())
            .collect();
        let gone: Vec<PathBuf> = (self.folders.iter()).filter(|f| gone(f)).cloned().collect();
        for folder in &gone {
            self.unwatch(folder);
        }
        if told.is_empty() && gone.is_empty() && asked.is_none() {
            return Vec::new();
        }
        if let Some(asked) = asked {
            let mut before = std::mem::take(&mut self.files);
            for file in asked {
                let spots = before.remove(&file).unwrap_or_else(|| {
                    told.insert(file.clone());
                    Vec::new()
                });
                self.files.insert(file, spots);
            }
        }
        // What changed in a folder before it was watched wasn't heard.
        let new = self.place();
        for (file, spots) in &self.files {
            if spots.iter().any(|s| in_one_of(s, &new)) {
                told.insert(file.clone());
            }
        }
        told.retain(|file| self.files.contains_key(file));
        told.into_iter().collect()
    }

    /// Watches the folders the files' changes show in, and no others.
    /// Returns those that weren't watched before.
    fn place(&mut self) -> HashSet<PathBuf> {
        let (mut tried, mut new) = (HashSet::new(), HashSet::new());
        loop {
            // Looked at again after each round: a folder may have come or
            // gone before its watch was in place.
            for (file, at) in &mut self.files {
                *at = spots(Path::new(file));
            }
            let wanted: HashSet<PathBuf> = (self.files.values().flatten())
                .filter_map(|s| s.parent().map(Path::to_path_buf))
                .collect();
            let missing: Vec<PathBuf> = (wanted.iter())
                .filter(|f| !self.folders.contains(*f) && !tried.contains(*f))
                .cloned()
                .collect();
            if missing.is_empty() {
                let unwanted: Vec<PathBuf> = self.folders.difference(&wanted).cloned().collect();
                for folder in unwanted {
                    self.unwatch(&folder);
                }
                return new;
            }
            for folder in missing {
                match self.watcher.watch(&folder, RecursiveMode::NonRecursive) {
                    Ok(()) => {
                        self.folders.insert(folder.clone());
                        new.insert(folder.clone());
                    }
                    // Gone meanwhile: the next round has the one above it.
                    Err(_) if !folder.is_dir() => {}
                    Err(e) => {
                        let message = format!("can't watch {}: {e}", folder.display());
                        let _ = self.tx.send(Event::Error { message });
                    }
                }
                tried.insert(folder);
            }
        }
    }

    fn unwatch(&mut self, folder: &Path) {
        self.folders.remove(folder);
        // It fails when the watch ended with its folder.
        let _ = self.watcher.unwatch(folder);
    }
}

fn in_one_of(spot: &Path, folders: &HashSet<PathBuf>) -> bool {
    spot.parent().is_some_and(|f| folders.contains(f))
}

/// Where changes to `file` show, as the watcher names them: the file, and
/// where it's a link, each file on the way to the one it stands for, as
/// that's the one written, in its own folder.
fn spots(file: &Path) -> Vec<PathBuf> {
    let mut spots = Vec::new();
    let mut at = file.to_path_buf();
    for _ in 0..LINKS {
        spots.extend(spot(&at));
        let Ok(to) = std::fs::read_link(&at) else {
            break;
        };
        // From the link's folder, unless it's a full path.
        at.pop();
        at.push(to);
    }
    spots
}

/// `path` with its folder's links resolved. If its folder isn't there, the
/// first folder missing on the way to it instead, which shows in the one
/// above it when it's made.
fn spot(path: &Path) -> Option<PathBuf> {
    let mut path = path;
    loop {
        let (folder, name) = (path.parent()?, path.file_name()?);
        if let Ok(real) = folder.canonicalize()
            && real.is_dir()
        {
            return Some(real.join(name));
        }
        path = folder;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    /// A folder of its own, removed when dropped, with a follower.
    struct Trial {
        dir: PathBuf,
        follower: Follower,
        events: Receiver<Event>,
    }

    impl Trial {
        fn new(name: &str) -> Self {
            let name = format!("ridged-follow-{name}-{}", std::process::id());
            let dir = fs::canonicalize(std::env::temp_dir()).unwrap().join(name);
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let (tx, events) = mpsc::channel();
            let follower = Follower::new(tx);
            Self {
                dir,
                follower,
                events,
            }
        }

        fn path(&self, name: &str) -> String {
            self.dir.join(name).to_string_lossy().into_owned()
        }

        /// Follows `names` and waits to be told of the new ones, `new`.
        fn follow(&self, names: &[&str], new: &[&str]) {
            self.follower
                .follow(names.iter().map(|n| self.path(n)).collect());
            let mut told: Vec<String> = new.iter().map(|n| self.path(n)).collect();
            let deadline = Instant::now() + Duration::from_secs(10);
            while !told.is_empty() && Instant::now() < deadline {
                let now = self.quiet();
                told.retain(|name| !now.contains(name));
            }
            assert_eq!(told, [""; 0], "not told of once followed");
            self.quiet();
        }

        /// Whether `name` is told of, within ten seconds.
        fn told(&self, name: &str) -> bool {
            let wanted = self.path(name);
            let deadline = Instant::now() + Duration::from_secs(10);
            while let Some(left) = deadline.checked_duration_since(Instant::now()) {
                match self.events.recv_timeout(left) {
                    Ok(Event::FilesChanged { paths }) if paths.contains(&wanted) => return true,
                    Ok(Event::Error { message }) => panic!("{message}"),
                    Ok(_) => {}
                    Err(_) => break,
                }
            }
            false
        }

        /// Waits for what's under way to be told, and says what was.
        fn quiet(&self) -> Vec<String> {
            let mut told = Vec::new();
            while let Ok(event) = self.events.recv_timeout(Duration::from_millis(300)) {
                if let Event::FilesChanged { paths } = event {
                    told.extend(paths);
                }
            }
            told
        }
    }

    impl Drop for Trial {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn a_file_is_told_of_however_it_is_saved() {
        let t = Trial::new("saved");
        fs::write(t.path("plan.md"), "one").unwrap();
        t.follow(&["plan.md"], &["plan.md"]);
        fs::write(t.path("plan.md"), "two").unwrap();
        assert!(t.told("plan.md"), "written in place");
        t.quiet();
        // As editors save, twice: a watch on the file would end with the
        // first.
        for _ in 0..2 {
            fs::write(t.path("plan.md.tmp"), "three").unwrap();
            fs::rename(t.path("plan.md.tmp"), t.path("plan.md")).unwrap();
            assert!(t.told("plan.md"), "renamed over");
            t.quiet();
        }
        fs::remove_file(t.path("plan.md")).unwrap();
        assert!(t.told("plan.md"), "removed");
        t.quiet();
        fs::write(t.path("plan.md"), "four").unwrap();
        assert!(t.told("plan.md"), "made again");
    }

    #[test]
    fn only_the_files_followed_are_told_of() {
        let t = Trial::new("others");
        fs::create_dir(t.path("deeper")).unwrap();
        for name in ["a.md", "b.md", "c.md"] {
            fs::write(t.path(name), "one").unwrap();
        }
        t.follow(&["a.md", "b.md"], &["a.md", "b.md"]);
        fs::write(t.path("c.md"), "two").unwrap();
        fs::write(t.path("deeper/a.md"), "two").unwrap();
        assert_eq!(t.quiet(), [""; 0]);
        // Reading isn't a change, or each look would bring another.
        fs::read(t.path("a.md")).unwrap();
        assert_eq!(t.quiet(), [""; 0]);

        // One let go; the other, in the same folder, isn't.
        t.follow(&["b.md"], &[]);
        fs::write(t.path("a.md"), "two").unwrap();
        assert_eq!(t.quiet(), [""; 0]);
        fs::write(t.path("b.md"), "two").unwrap();
        assert!(t.told("b.md"));
    }

    #[test]
    fn a_file_is_followed_through_its_folders_going_and_coming_back() {
        let t = Trial::new("folders");
        fs::create_dir_all(t.path("a/b")).unwrap();
        fs::write(t.path("a/b/plan.md"), "one").unwrap();
        // The folder above the file's is watched for another file.
        fs::write(t.path("a/beside.md"), "one").unwrap();
        let both = ["a/b/plan.md", "a/beside.md"];
        t.follow(&both, &both);
        for around in 0..2 {
            fs::remove_dir_all(t.path("a")).unwrap();
            assert!(t.told("a/b/plan.md"), "removed, {around}");
            t.quiet();
            fs::create_dir_all(t.path("a/b")).unwrap();
            t.quiet();
            fs::write(t.path("a/b/plan.md"), "two").unwrap();
            assert!(t.told("a/b/plan.md"), "made again, {around}");
            fs::write(t.path("a/beside.md"), "two").unwrap();
            t.quiet();
        }
        // Moved away, and another put in its place.
        fs::rename(t.path("a/b"), t.path("a/c")).unwrap();
        assert!(t.told("a/b/plan.md"), "moved away");
        t.quiet();
        fs::write(t.path("a/c/plan.md"), "three").unwrap();
        assert_eq!(t.quiet(), [""; 0]);
        fs::rename(t.path("a/c"), t.path("a/b")).unwrap();
        assert!(t.told("a/b/plan.md"), "moved back");
        t.quiet();
        fs::write(t.path("a/b/plan.md"), "four").unwrap();
        assert!(t.told("a/b/plan.md"), "written after");
    }

    /// As dotfiles often are: what's written is the file it stands for, in
    /// another folder.
    #[test]
    fn a_linked_file_is_followed_where_it_leads() {
        let t = Trial::new("links");
        fs::create_dir_all(t.path("dotfiles")).unwrap();
        fs::create_dir_all(t.path("home")).unwrap();
        fs::write(t.path("dotfiles/rc"), "one").unwrap();
        fs::write(t.path("dotfiles/other"), "one").unwrap();
        let link = t.path("home/.rc");
        std::os::unix::fs::symlink("../dotfiles/rc", &link).unwrap();
        // And one by way of a folder that's a link.
        std::os::unix::fs::symlink(t.path("dotfiles"), t.path("dots")).unwrap();
        let both = ["home/.rc", "dots/rc"];
        t.follow(&both, &both);
        fs::write(t.path("dotfiles/rc"), "two").unwrap();
        assert!(t.told("home/.rc"), "the file it stands for, written");
        t.quiet();
        fs::write(t.path("dotfiles/rc"), "three").unwrap();
        assert!(t.told("dots/rc"), "written in the folder linked to");
        t.quiet();
        fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink("../dotfiles/other", &link).unwrap();
        assert!(t.told("home/.rc"), "linked elsewhere");
        t.quiet();
        fs::write(t.path("dotfiles/other"), "two").unwrap();
        assert!(t.told("home/.rc"), "where it leads now, written");
    }
}

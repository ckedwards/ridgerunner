//! A new file's name, typed in the files tab's tree: judged before anything
//! is made on the host, so a name that would leave the worktree, or name a
//! file that's there, is refused under the field as it's typed.

/// Why what was typed doesn't make a new file.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum Refused {
    /// Nothing typed, or only folders that come back to where they began.
    Empty,
    /// It ends in `/`: a folder, not a file.
    Folder,
    /// It leads out of the worktree: from the host's root or home, or up
    /// past the worktree's own folder.
    Outside,
    /// A file or folder is there with that name.
    There(String),
}

impl Refused {
    /// What the field says under it.
    pub fn says(&self) -> String {
        match self {
            Refused::Empty => "Type a name, or a path such as docs/notes.md".into(),
            Refused::Folder => "That names a folder: end it with a file's name".into(),
            Refused::Outside => "That's outside the run's worktree: a new file goes in it".into(),
            Refused::There(path) => format!("{path} is there already"),
        }
    }
}

/// The path from the worktree's root of the file typed as `typed` in
/// `folder`, a folder's path from the root, or "" for the root itself.
/// Folders named on the way are made with it. `.` and `..` are taken as
/// they come, and an empty part, as in `a//b`, is skipped, but nothing may
/// go above the root.
pub fn typed_path(folder: &str, typed: &str) -> Result<String, Refused> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err(Refused::Empty);
    }
    if typed.starts_with('/') || typed.starts_with('~') {
        return Err(Refused::Outside);
    }
    if typed.ends_with('/') {
        return Err(Refused::Folder);
    }
    let mut parts: Vec<&str> = Vec::new();
    for part in folder.split('/').chain(typed.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(Refused::Outside);
                }
            }
            part => parts.push(part),
        }
    }
    // `docs/..` comes back to the root, and a file can't be named that.
    if parts.is_empty() || matches!(typed.rsplit('/').next(), Some("." | "..")) {
        return Err(Refused::Empty);
    }
    Ok(parts.join("/"))
}

/// The folder a new file starts in: the folder a right-click was on, or a
/// file's own folder; "" for the root.
pub fn folder_of(path: &str, dir: bool) -> String {
    match (dir, path.rsplit_once('/')) {
        (true, _) => path.to_string(),
        (false, Some((folder, _))) => folder.to_string(),
        (false, None) => String::new(),
    }
}

/// What the header's "+" writes in the field, selected, to type over or
/// after: the shown file's folder, ending in `/`, or nothing at the root.
pub fn header_start(shown: Option<&str>) -> String {
    match shown.and_then(|f| f.rsplit_once('/')) {
        Some((folder, _)) => format!("{folder}/"),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_goes_in_the_folder_it_is_typed_in() {
        assert_eq!(typed_path("", "notes.md").as_deref(), Ok("notes.md"));
        assert_eq!(
            typed_path("docs", "notes.md").as_deref(),
            Ok("docs/notes.md")
        );
        assert_eq!(
            typed_path("src/app", "  view.rs ").as_deref(),
            Ok("src/app/view.rs")
        );
    }

    #[test]
    fn a_path_names_the_folders_to_make() {
        assert_eq!(
            typed_path("", "docs/drafts/plan.md").as_deref(),
            Ok("docs/drafts/plan.md")
        );
        assert_eq!(
            typed_path("docs", "drafts/plan.md").as_deref(),
            Ok("docs/drafts/plan.md")
        );
        assert_eq!(typed_path("", "a//b/./c.txt").as_deref(), Ok("a/b/c.txt"));
    }

    #[test]
    fn going_up_stays_in_the_worktree() {
        assert_eq!(typed_path("docs", "../notes.md").as_deref(), Ok("notes.md"));
        assert_eq!(typed_path("a/b", "../../c.md").as_deref(), Ok("c.md"));
        assert_eq!(typed_path("", "../notes.md"), Err(Refused::Outside));
        assert_eq!(typed_path("docs", "../../notes.md"), Err(Refused::Outside));
        assert_eq!(typed_path("", "a/../../b"), Err(Refused::Outside));
    }

    #[test]
    fn a_path_from_the_hosts_root_or_home_is_outside() {
        assert_eq!(typed_path("", "/etc/notes.md"), Err(Refused::Outside));
        assert_eq!(typed_path("docs", "~/notes.md"), Err(Refused::Outside));
    }

    #[test]
    fn nothing_or_a_folder_is_no_file() {
        assert_eq!(typed_path("docs", ""), Err(Refused::Empty));
        assert_eq!(typed_path("docs", "   "), Err(Refused::Empty));
        assert_eq!(typed_path("", "docs/.."), Err(Refused::Empty));
        assert_eq!(typed_path("docs", "."), Err(Refused::Empty));
        assert_eq!(typed_path("", "drafts/"), Err(Refused::Folder));
    }

    #[test]
    fn a_new_file_starts_in_the_folder_clicked_or_the_files_own() {
        assert_eq!(folder_of("docs", true), "docs");
        assert_eq!(folder_of("src/app/view.rs", false), "src/app");
        assert_eq!(folder_of("README.md", false), "");
    }

    #[test]
    fn the_header_starts_with_the_shown_files_folder() {
        assert_eq!(header_start(Some("src/app/view.rs")), "src/app/");
        assert_eq!(header_start(Some("README.md")), "");
        assert_eq!(header_start(None), "");
    }

    #[test]
    fn a_refusal_says_why() {
        assert_eq!(
            Refused::There("docs/notes.md".into()).says(),
            "docs/notes.md is there already"
        );
    }
}

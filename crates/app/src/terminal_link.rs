//! Where a path or an address in a terminal's text opens, held with Ctrl and
//! clicked: a file of the run's worktree in its files tab, any other file in
//! a tab of its own, images among them, and a web address or an HTML page in
//! a page tab. What an agent opens with `show` goes the same way.

use term::{Link, links::Found};

/// A run, as far as its terminals' links, and the files its agent names,
/// need it.
pub struct RunPaths {
    /// The run's worktree on the workspace's host.
    pub path: String,
    /// The folder its terminals start in: a relative path with no folder
    /// from the shell is taken from here.
    pub cwd: String,
    /// Its terminals are in a container, whose folder `cwd` is the
    /// worktree's.
    pub container: bool,
    /// The folder the program in front in the terminal is in, as `ridged`
    /// read it, for a relative path the shell gave no folder for; or the
    /// worktree, for a path the agent names.
    pub folder: Option<String>,
    /// The workspace is on this machine, where the browser can load its
    /// files.
    pub local: bool,
}

/// What a link asks for before it can open.
#[derive(Debug, PartialEq, Eq)]
pub enum Wanted {
    /// A web page: it opens as it is.
    Page(String),
    /// A file, if the host has one at this full path or path from `~`.
    File {
        path: String,
        line: Option<u32>,
        column: Option<u32>,
    },
}

/// Where a link opens.
#[derive(Debug, PartialEq, Eq)]
pub enum Opening {
    /// In the files tab, by the file's path in the worktree.
    RunFile {
        file: String,
        line: Option<u32>,
        column: Option<u32>,
    },
    /// In a file tab of its own, by its full path.
    File {
        path: String,
        line: Option<u32>,
        column: Option<u32>,
    },
    /// In a page tab.
    Page(String),
}

impl RunPaths {
    /// What `link` asks for: a page, or a file to look for.
    /// Whether `link` is a relative path the shell gave no folder for, to be
    /// read from the one its program is in: not in a container, whose
    /// folders aren't the host's.
    pub fn wants_folder(&self, link: &Link) -> bool {
        let relative = matches!(&link.found, Found::Path { path, .. }
            if !path.starts_with('/') && path != "~" && !path.starts_with("~/"));
        relative && link.pwd.is_none() && !self.container
    }

    pub fn wanted(&self, link: &Link) -> Option<Wanted> {
        let (path, line, column) = match &link.found {
            Found::Url(url) if url.starts_with("http://") || url.starts_with("https://") => {
                return Some(Wanted::Page(url.clone()));
            }
            Found::Url(url) => (from_file_url(url)?, None, None),
            Found::Path { path, line, column } => (path.clone(), *line, *column),
        };
        let path = if path.starts_with('/') {
            path
        } else if path == "~" || path.starts_with("~/") {
            return Some(Wanted::File { path, line, column });
        } else {
            let base = (link.pwd.as_deref())
                .and_then(from_file_url)
                .or_else(|| self.folder.clone())
                .unwrap_or_else(|| self.cwd.clone());
            format!("{}/{path}", base.trim_end_matches('/'))
        };
        let path = self.on_host(&normalize(&path));
        Some(Wanted::File { path, line, column })
    }

    /// A path in the run's container as the host has it: the container's
    /// folder for the worktree is the worktree.
    fn on_host(&self, path: &str) -> String {
        let cwd = self.cwd.trim_end_matches('/');
        match path.strip_prefix(cwd) {
            Some(rest) if self.container && (rest.is_empty() || rest.starts_with('/')) => {
                format!("{}{rest}", self.path)
            }
            _ => path.to_string(),
        }
    }

    /// Where the file the host found at `path` opens. An image or a PDF shows
    /// in its file tab, from bytes `ridged` reads, on any host. An HTML page outside
    /// the worktree shows only where the browser can load it, on this
    /// machine; elsewhere it opens as its source.
    pub fn opening(&self, path: &str, line: Option<u32>, column: Option<u32>) -> Opening {
        let root = format!("{}/", self.path.trim_end_matches('/'));
        if let Some(file) = path.strip_prefix(&root) {
            return Opening::RunFile {
                file: file.to_string(),
                line,
                column,
            };
        }
        if self.local && is_page(path) {
            return Opening::Page(crate::markdown::file_url(path.as_ref()));
        }
        Opening::File {
            path: path.to_string(),
            line,
            column,
        }
    }
}

fn is_page(path: &str) -> bool {
    let ext = (path.rsplit('/').next().unwrap_or(path))
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase());
    matches!(ext.as_deref(), Some("html" | "htm" | "xhtml"))
}

/// The path in a `file:` URL, its host left out: OSC 7's
/// `file://box/home/me` is `/home/me`.
pub fn from_file_url(url: &str) -> Option<String> {
    let rest = url.strip_prefix("file://")?;
    let path = &rest[rest.find('/')?..];
    let path = path.split(['#', '?']).next().unwrap_or(path);
    Some(crate::markdown::url_path(path))
}

/// `a/./b/../c` as `a/c`.
fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            part => parts.push(part),
        }
    }
    format!("/{}", parts.join("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(local: bool) -> RunPaths {
        RunPaths {
            path: "/srv/app".into(),
            cwd: "/srv/app".into(),
            container: false,
            folder: None,
            local,
        }
    }

    fn path_link(path: &str, pwd: Option<&str>) -> Link {
        Link {
            found: Found::Path {
                path: path.into(),
                line: Some(3),
                column: None,
            },
            pwd: pwd.map(String::from),
        }
    }

    fn file(path: &str) -> Option<Wanted> {
        Some(Wanted::File {
            path: path.into(),
            line: Some(3),
            column: None,
        })
    }

    #[test]
    fn a_relative_path_is_from_the_shells_folder() {
        let p = place(true);
        assert_eq!(
            p.wanted(&path_link("src/a.rs", None)),
            file("/srv/app/src/a.rs")
        );
        let pwd = Some("file://box/srv/app/crates");
        assert_eq!(
            p.wanted(&path_link("../docs/x.md", pwd)),
            file("/srv/app/docs/x.md")
        );
        assert_eq!(
            p.wanted(&path_link("./b.rs", Some("file:///srv/my%20app"))),
            file("/srv/my app/b.rs")
        );
    }

    #[test]
    fn a_relative_path_is_from_the_programs_folder_without_the_shells() {
        let mut p = place(true);
        assert!(p.wants_folder(&path_link("out.log", None)));
        assert!(!p.wants_folder(&path_link("out.log", Some("file:///srv"))));
        assert!(!p.wants_folder(&path_link("/tmp/out.log", None)));
        assert!(!p.wants_folder(&path_link("~/out.log", None)));
        p.folder = Some("/tmp/links".into());
        assert_eq!(
            p.wanted(&path_link("out.log", None)),
            file("/tmp/links/out.log")
        );
        let pwd = Some("file:///srv/app/docs");
        assert_eq!(
            p.wanted(&path_link("x.md", pwd)),
            file("/srv/app/docs/x.md")
        );
    }

    #[test]
    fn home_paths_are_the_hosts_to_expand() {
        assert_eq!(
            place(true).wanted(&path_link("~/notes.txt", None)),
            file("~/notes.txt")
        );
    }

    #[test]
    fn a_containers_worktree_is_the_hosts() {
        let p = RunPaths {
            path: "/home/me/wt/feat".into(),
            cwd: "/workspaces/feat".into(),
            container: true,
            folder: None,
            local: true,
        };
        assert_eq!(
            p.wanted(&path_link("src/a.rs", None)),
            file("/home/me/wt/feat/src/a.rs")
        );
        assert_eq!(p.wanted(&path_link("/tmp/x.log", None)), file("/tmp/x.log"));
    }

    #[test]
    fn web_and_file_addresses() {
        let p = place(true);
        let link = |url: &str| Link {
            found: Found::Url(url.into()),
            pwd: None,
        };
        assert_eq!(
            p.wanted(&link("https://example.com")),
            Some(Wanted::Page("https://example.com".into()))
        );
        assert_eq!(
            p.wanted(&link("file://box/srv/app/a.rs")),
            Some(Wanted::File {
                path: "/srv/app/a.rs".into(),
                line: None,
                column: None
            })
        );
    }

    fn other_file(path: &str) -> Opening {
        Opening::File {
            path: path.into(),
            line: None,
            column: None,
        }
    }

    fn run_file(file: &str) -> Opening {
        Opening::RunFile {
            file: file.into(),
            line: None,
            column: None,
        }
    }

    #[test]
    fn where_each_opens() {
        let p = place(true);
        assert_eq!(
            p.opening("/srv/app/src/a.rs", Some(4), Some(2)),
            Opening::RunFile {
                file: "src/a.rs".into(),
                line: Some(4),
                column: Some(2)
            }
        );
        assert_eq!(
            p.opening("/srv/app/index.html", None, None),
            run_file("index.html")
        );
        assert_eq!(
            p.opening("/srv/application/a.rs", None, None),
            other_file("/srv/application/a.rs")
        );
        assert_eq!(
            p.opening("/tmp/report.html", None, None),
            Opening::Page("file:///tmp/report.html".into())
        );
    }

    /// Drawn in the file tab from the bytes `ridged` reads, an image shows
    /// as well from another machine as from this one.
    #[test]
    fn an_image_opens_in_its_file_tab_on_any_host() {
        for local in [true, false] {
            let p = place(local);
            assert_eq!(
                p.opening("/srv/app/shot.png", None, None),
                run_file("shot.png")
            );
            assert_eq!(
                p.opening("/tmp/Shot.PNG", None, None),
                other_file("/tmp/Shot.PNG")
            );
            assert_eq!(
                p.opening("/tmp/logo.svg", None, None),
                other_file("/tmp/logo.svg")
            );
        }
    }

    /// Shown in its file tab, from a copy of the bytes `ridged` reads, a PDF
    /// is no page tab's, though this machine's browser could load it.
    #[test]
    fn a_pdf_opens_in_its_file_tab_on_any_host() {
        for local in [true, false] {
            let p = place(local);
            assert_eq!(
                p.opening("/srv/app/docs/spec.pdf", None, None),
                run_file("docs/spec.pdf")
            );
            assert_eq!(
                p.opening("/tmp/Report.PDF", None, None),
                other_file("/tmp/Report.PDF")
            );
        }
    }

    #[test]
    fn a_remote_hosts_page_opens_as_its_source() {
        let p = place(false);
        assert_eq!(
            p.opening("/tmp/report.html", None, None),
            other_file("/tmp/report.html")
        );
    }
}

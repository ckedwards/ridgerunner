//! A PDF, shown as a document in its file tab: the browser's own viewer,
//! pdf.js, which Ladybird bundles, over a copy of the file on this machine.
//! `ridged` reads the file, so one on a remote host or in a container shows
//! as one here does, and the copy goes when its tab does.

use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::sync::atomic::{AtomicU64, Ordering};

/// Whether the file at `path` is a PDF, from its name's extension.
pub fn is_pdf(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    (name.rsplit_once('.')).is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("pdf"))
}

/// A copy of a PDF for the viewer to load, in a folder of its own only the
/// user can read. Dropped, it's deleted.
pub struct Copy {
    folder: PathBuf,
    file: PathBuf,
    /// Its size, in bytes.
    pub size: usize,
}

impl Copy {
    /// Copies `bytes`, the PDF at `path` on its host, into the app's cache
    /// folder. Each copy has a URL of its own, so the page loads a changed
    /// file rather than taking it for the one it shows.
    pub fn write(path: &str, bytes: &[u8]) -> std::io::Result<Self> {
        static SWEPT: Once = Once::new();
        let copies = crate::state::cache_dir()
            .unwrap_or_else(|| std::env::temp_dir().join("ridgerunner"))
            .join("pdf");
        SWEPT.call_once(|| sweep(&copies, running));
        Self::write_in(&copies, path, bytes)
    }

    fn write_in(copies: &Path, path: &str, bytes: &[u8]) -> std::io::Result<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let folder = copies.join(format!("{}-{n}", std::process::id()));
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&folder)?;
        // Made first, so what's written so far goes if the rest can't be.
        let copy = Self {
            file: folder.join(copy_name(path)),
            folder,
            size: bytes.len(),
        };
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&copy.file)?
            .write_all(bytes)?;
        Ok(copy)
    }

    /// Its URL, opening at `place`, as the viewer's `PLACE` gave it.
    pub fn url(&self, place: Option<&str>) -> String {
        crate::markdown::file_url(&self.file) + place.unwrap_or_default()
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// The copy's name: the file's own, which the viewer's document properties
/// show. It ends in `.pdf` whatever the file's case, as the browser goes by
/// the name for what a file is.
fn copy_name(path: &str) -> String {
    let name = path.rsplit('/').next().unwrap_or(path);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    format!("{stem}.pdf")
}

/// Deletes the copies an app that ended without closing its tabs left in
/// `copies`: those of a process that isn't `running`, and those of one that
/// had this one's number.
fn sweep(copies: &Path, running: impl Fn(u32) -> bool) {
    for entry in std::fs::read_dir(copies).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let owner = (name.to_str())
            .and_then(|n| n.split_once('-'))
            .and_then(|(pid, _)| pid.parse::<u32>().ok());
        if owner.is_some_and(|pid| pid == std::process::id() || !running(pid)) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether process `pid` is running, as this user or another.
fn running(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    // SAFETY: signal 0 is never sent; it only checks that `pid` is there.
    let signaled = unsafe { libc::kill(pid, 0) } == 0;
    signaled || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// The script that answers where the viewer is, as the fragment that opens
/// it there: its page, zoom and place on the page. Empty until it shows a
/// document.
pub const PLACE: &str = "String(window.PDFViewerApplication?.pdfViewer?._location?.pdfOpenParams \
                         ?? '')";

/// What [`PLACE`] answered, if it's a place: it goes in a URL, and comes
/// from a page showing a file that can be anyone's.
pub fn place(answer: &str) -> Option<String> {
    let known = |c: char| c.is_ascii_alphanumeric() || "=&,.-".contains(c);
    (answer.strip_prefix("#page="))
        .is_some_and(|rest| rest.len() < 100 && rest.chars().all(known))
        .then(|| answer.to_string())
}

/// The script that fits the viewer to a file tab, run once it loads. What
/// changes the document, prints it or opens another in its place is left
/// out, with its keys: the viewer works on a copy, so an edit saved there
/// would never reach the file. A link to the web asks for a new window,
/// which is a page tab of the run, rather than taking the document's place.
pub const FIT: &str = r#"(() => {
  // A sheet made here, as the viewer's content security policy refuses a <style>.
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(`#editorModeButtons, #editorModeSeparator, #printButton, #downloadButton,
    #secondaryOpenFile, #secondaryPrint, #secondaryDownload { display: none !important; }`);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
  addEventListener("keydown", e => {
    if ((e.ctrlKey || e.metaKey) && !e.altKey && ["s", "p", "o"].includes(e.key.toLowerCase())) {
      e.preventDefault();
      e.stopImmediatePropagation();
    }
  }, true);
  for (const kind of ["dragover", "drop"]) {
    addEventListener(kind, e => { e.preventDefault(); e.stopImmediatePropagation(); }, true);
  }
  addEventListener("click", e => {
    const link = e.target.closest?.("a[href]");
    if (link && /^https?:/.test(link.href)) link.target = "_blank";
  }, true);
})()"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdfs_are_known_by_their_extension() {
        assert!(is_pdf("/w/report.pdf"));
        assert!(is_pdf("/w/Report.PDF"));
        assert!(!is_pdf("/w/pdf"));
        assert!(!is_pdf("/w.pdf/notes"));
        assert!(!is_pdf("/w/report.pdf.txt"));
    }

    #[test]
    fn a_copy_goes_when_dropped() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir("copy");
        let copy = Copy::write_in(&dir, "/srv/My report.PDF", b"%PDF-1").unwrap();
        let again = Copy::write_in(&dir, "/srv/My report.PDF", b"%PDF-2").unwrap();
        assert_ne!(copy.url(None), again.url(None), "taken for the one shown");
        assert!(copy.url(None).ends_with("/My%20report.pdf"));
        assert!(
            copy.url(Some("#page=2"))
                .ends_with("/My%20report.pdf#page=2")
        );
        assert_eq!(std::fs::read(&copy.file).unwrap(), b"%PDF-1");
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!((mode(&copy.folder), mode(&copy.file)), (0o700, 0o600));

        let folder = copy.folder.clone();
        drop(copy);
        assert!(!folder.exists());
        assert!(again.file.exists());
        drop(again);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn copies_left_by_an_app_that_ended_go() {
        let dir = tempdir("sweep");
        let own = format!("{}-7", std::process::id());
        for folder in ["11-0", "22-3", &own, "other"] {
            std::fs::create_dir_all(dir.join(folder)).unwrap();
        }
        sweep(&dir, |pid| pid == 22);
        let there = |folder: &str| dir.join(folder).exists();
        assert!(!there("11-0") && !there(&own));
        assert!(there("22-3") && there("other"));
        assert!(running(std::process::id()));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn only_a_place_goes_in_the_url() {
        let at = "#page=3&zoom=page-width,-12,792";
        assert_eq!(place(at), Some(at.into()));
        assert_eq!(
            place("#page=1&zoom=133.33,0,0").as_deref().map(str::len),
            Some(23)
        );
        assert_eq!(place(""), None);
        assert_eq!(place("undefined"), None);
        assert_eq!(place("#page=1#x"), None);
        assert_eq!(place("/../a#page=1"), None);
    }

    fn tempdir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("ridge-pdf-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}

//! A page's title, and the address it belongs to.
//!
//! Ladybird keeps no page without a title: as a new page takes the last
//! one's place, a reload's too, it says the address for a title, until the
//! page gives its own. And it can say the next address while the last page
//! is still there. So a title is kept with the address it's for, through a
//! reload, and shown only while the page is at that address.

use std::cell::Cell;

use gpui::SharedString;

#[derive(Default)]
pub struct Title {
    text: SharedString,
    /// The address `text` is the title of.
    of: SharedString,
    /// Whether the page now loaded gave `text`, rather than the one before
    /// it or before a restart: its title follows it to an address its
    /// script goes to.
    given: bool,
    /// On its way to another page, so an address said now isn't the one
    /// `text` is for. A cell, as pages are sent elsewhere by `&self`.
    leaving: Cell<bool>,
}

impl Title {
    /// The title last known of the page at `url`, not loaded yet.
    pub fn restore(&mut self, title: &str, url: &str) {
        self.text = title.to_string().into();
        self.of = url.to_string().into();
        self.given = false;
    }

    /// The title of the page at `url`; empty if none is known.
    pub fn at(&self, url: &str) -> &str {
        match self.of == url {
            true => &self.text,
            false => "",
        }
    }

    /// The app sends the page at `from` to `to`: elsewhere, unless `to` is
    /// a part of the same page.
    pub fn sent(&self, from: &str, to: &str) {
        if !is_part_of(from, to) {
            self.leaving.set(true);
        }
    }

    /// A page began to load.
    pub fn load_started(&self) {
        self.leaving.set(true);
    }

    /// The load ended, in a new page or not, as a download's does.
    pub fn load_ended(&self) {
        self.leaving.set(false);
    }

    /// The address is `url` now.
    pub fn moved(&mut self, url: &str) {
        if self.given && !self.leaving.get() {
            self.of = url.to_string().into();
        }
    }

    /// Ladybird said `title`, with the page at `url`.
    pub fn said(&mut self, title: String, url: &str) {
        if is_address(&title) {
            self.given = false;
            self.leaving.set(false);
            return;
        }
        self.text = title.into();
        // One changed by a page on its way out is still for that page.
        if !(self.given && self.leaving.get()) {
            self.of = url.to_string().into();
            self.given = true;
        }
    }
}

/// Whether going from `from` to `to` stays on the page, at a part of it.
fn is_part_of(from: &str, to: &str) -> bool {
    to.contains('#') && from.split('#').next() == to.split('#').next()
}

/// Whether a title is only an address, as Ladybird gives a page with none.
/// Not compared with the page's, which Ladybird says after it.
fn is_address(title: &str) -> bool {
    let schemes = ["http://", "https://", "file://", "about:", "data:", "blob:"];
    title.is_empty()
        || (schemes.iter().any(|s| title.starts_with(s)) && !title.contains(char::is_whitespace))
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "https://a.test/";
    const B: &str = "https://b.test/";

    /// The page at `A`, loaded and titled.
    fn loaded() -> Title {
        let mut title = Title::default();
        title.sent(A, A);
        title.moved(A);
        title.load_started();
        title.said(A.into(), A);
        title.said("Page A".into(), A);
        title.load_ended();
        title
    }

    #[test]
    fn a_kept_title_stands_until_the_page_gives_its_own() {
        let mut title = Title::default();
        title.restore("Page A", A);
        title.moved(A);
        title.load_started();
        assert_eq!(title.at(A), "Page A");
        title.said(A.into(), A);
        assert_eq!(title.at(A), "Page A", "the address isn't a title");
        title.said("New A".into(), A);
        assert_eq!(title.at(A), "New A");
    }

    #[test]
    fn a_reload_keeps_the_title() {
        let mut title = loaded();
        title.load_started();
        title.said(A.into(), A);
        assert_eq!(title.at(A), "Page A");
    }

    /// Sent from the address bar, the new address comes while the old page
    /// is still there; followed from a link, once it's gone.
    #[test]
    fn a_navigation_drops_the_old_title() {
        let mut title = loaded();
        title.sent(A, B);
        title.moved(B);
        assert_eq!(title.at(B), "");
        title.load_started();
        title.said("Page A, still".into(), B);
        assert_eq!(title.at(B), "", "the old page's");
        title.said(B.into(), B);
        assert_eq!(title.at(B), "");
        title.said("Page B".into(), B);
        assert_eq!(title.at(B), "Page B");

        let mut title = loaded();
        title.load_started();
        title.said(B.into(), A);
        title.moved(B);
        assert_eq!(title.at(B), "");
        // It has none of its own.
        title.load_ended();
        assert_eq!(title.at(B), "");
    }

    /// A page's script, or a link to a part of it, changes its address and
    /// says no title again.
    #[test]
    fn a_title_follows_its_page_to_another_address() {
        let mut title = loaded();
        title.moved("https://a.test/list?page=2");
        assert_eq!(title.at("https://a.test/list?page=2"), "Page A");

        let part = "https://a.test/#part";
        let mut title = loaded();
        title.sent(A, part);
        title.moved(part);
        assert_eq!(title.at(part), "Page A");
        title.load_started();
        title.said(part.into(), part);
        assert_eq!(title.at(part), "Page A", "through a reload there");

        // A download leaves the page where it is.
        let mut title = loaded();
        title.load_started();
        title.load_ended();
        title.moved(part);
        assert_eq!(title.at(part), "Page A");
    }

    #[test]
    fn only_a_whole_address_is_no_title() {
        for no in [A, "", "about:blank", "file:///srv/a.html"] {
            assert!(is_address(no), "{no}");
        }
        for yes in ["Page", "todo:list", "https://a.test/ is down", "about: us"] {
            assert!(!is_address(yes), "{yes}");
        }
    }
}

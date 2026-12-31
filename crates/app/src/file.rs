//! A file of the run, in a tab: gpui-component's code editor, as the second
//! spike chose it. Markdown opens rendered, as a page in the browser
//! (`markdown.rs`), with its source a click away. An image opens as a
//! picture, drawn by GPUI from its bytes, and an SVG as a picture of its
//! buffer, with its source a click away too. A PDF opens in the browser's
//! viewer (`pdf.rs`), from a copy of it here.
//!
//! Agents edit the same files, so the file is followed on disk. A buffer
//! without edits takes each change as it comes, as edits from a line diff.
//! One with edits is never written over: a bar says the file changed, with
//! a diff, a reload and a save over it. A save names the file it is based
//! on, and `ridged` refuses it if that changed since.

use crate::clipped::Clipped;
use crate::find::FindBox;
use crate::host::Host;
use crate::menu::{self, Dropdown, context_menu};
use crate::page_tab::{button, chip, rule};
use crate::shortcuts::{Id, Keys, Place as KeyPlace};
use crate::source_find::SourceFind;
use crate::state;
use crate::theme::Theme;
use crate::zoom::{self, PADDING, Zoom};
use browser::{Engine, PageEvent, PageView};
use futures::future::{Either, select};
use gpui::{
    AnyWindowHandle, App, Context, Entity, FocusHandle, Focusable, ScrollHandle,
    UniformListScrollHandle, Window, actions, div, prelude::*, px, uniform_list,
};
use gpui_kit::component::highlighter::SyntaxHighlighter;
use gpui_kit::component::input::{
    Editor, EditorState, GutterColumn, GutterDecoration, GutterDecorationCollection, InputEvent,
    InputHitArea, Position, ReplaceAll, ReplaceNext, Rope, RopeExt, TabSize,
};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{Sizable, Size};
use proto::{FileText, WriteRefused};
use std::sync::Arc;
use std::time::Duration;

// Bound to their keys, and the find bar's replace buttons to theirs, from
// the shortcuts' table, in `crate::shortcuts`.
actions!(
    file,
    [Save, SaveAs, Find, FindNext, FindPrevious, FindAndReplace]
);

/// The file view asks for Save As: its keys, or a scratchpad's first save.
/// The window, which knows where the view is, opens the dialog.
pub struct SaveAsWanted;

impl gpui::EventEmitter<SaveAsWanted> for FileView {}

/// What the user picks after typing in a file that's read only, as it's in
/// the lookout's checkout.
pub enum LockedWanted {
    /// Edit it in a run of its own.
    NewRun,
    /// Unlock the lookout, once they agree.
    Unlock,
}

impl gpui::EventEmitter<LockedWanted> for FileView {}

/// The browser's engine, which rendered markdown is a page in: the window
/// sets it, for Files' editors.
pub struct PageEngine(pub Entity<Engine>);

impl gpui::Global for PageEngine {}

/// A link the rendered markdown followed: for the run to open.
pub struct OpenLink(pub String);

impl gpui::EventEmitter<OpenLink> for FileView {}

/// Where find finds, in a file tab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Finding {
    Rendered,
    Source,
}

/// What a file is shown as, for the agent that opened it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShownAs {
    Picture,
    Pdf,
    Markdown,
    Source,
}

impl ShownAs {
    /// The file at `path` when it first opens, before its Source button.
    pub fn at_first(path: &str) -> ShownAs {
        match (image_format(path), language_for(path)) {
            (Some(_), _) => ShownAs::Picture,
            _ if crate::pdf::is_pdf(path) => ShownAs::Pdf,
            (None, "markdown") => ShownAs::Markdown,
            _ => ShownAs::Source,
        }
    }

    pub fn says(self) -> &'static str {
        match self {
            ShownAs::Picture => "as a picture",
            ShownAs::Pdf => "as a PDF document",
            ShownAs::Markdown => "as rendered markdown",
            ShownAs::Source => "as its source text",
        }
    }
}

/// Where in a file to go: a line and column, from 1.
#[derive(Clone, Copy)]
pub struct Spot {
    pub line: u32,
    pub column: u32,
    /// The editor takes the keys there, as for a link the user clicked. Not
    /// for a file an agent opens: they may be typing elsewhere.
    pub takes_keys: bool,
}

pub struct FileView {
    host: Entity<Host>,
    /// The file's path on the host.
    path: String,
    editor: Entity<EditorState>,
    /// Find and replace in the source.
    source_find: Entity<SourceFind>,
    window: AnyWindowHandle,
    /// Markdown or an SVG, shown rendered rather than as its source.
    rendered: Option<bool>,
    /// An image's format, from its name: shown as a picture.
    format: Option<gpui::ImageFormat>,
    /// The picture, once read: the file's bytes, or an SVG's buffer.
    picture: Option<Picture>,
    /// How large the picture is drawn, and where it's scrolled.
    zoom: Zoom,
    /// The zoom's menu is open, under its chip.
    zoom_menu: Dropdown,
    /// Has the keys while the picture is shown.
    picture_focus: FocusHandle,
    /// A PDF's, shown as a document.
    pdf: Option<Pdf>,
    /// The rendered markdown or the PDF's viewer, while shown, and the
    /// engine it is a page in.
    page: Option<Entity<PageView>>,
    /// Where the rendered page was scrolled when it was last dropped.
    page_scroll: PageScroll,
    /// Find in the rendered markdown.
    find: Entity<FindBox>,
    engine: Entity<Engine>,
    /// The file's folder, for the page's relative links and images, when
    /// the file is on this machine.
    folder: Option<String>,
    _page_events: Option<gpui::Subscription>,
    /// Why it couldn't be read.
    error: Option<String>,
    /// The file the buffer is based on: as last read or saved.
    base: Option<FileText>,
    /// The buffer as it was at `base`, to tell whether it has edits.
    clean: Rope,
    dirty: bool,
    /// A newer file on disk, held back while the buffer has edits.
    disk: Option<FileText>,
    /// The digest of the text being saved, whose change on disk isn't news.
    saving: Option<u64>,
    /// Saved again once the save in flight is answered.
    save_again: bool,
    /// The buffer against the file on disk, while shown.
    diff: Option<Vec<(char, String)>>,
    diff_scroll: UniformListScrollHandle,
    /// The last save's trouble.
    message: Option<String>,
    /// Typed in while it's locked: the line that says so shows.
    refused: bool,
    /// What its unsaved edits are kept under, across a quit.
    key: String,
    /// Keeps the edits once typing pauses.
    keeping: Option<gpui::Task<()>>,
    _edits: gpui::Subscription,
    _quit: gpui::Subscription,
    _theme: gpui::Subscription,
    /// The lines changed in Files' mode, marked in the gutter: as
    /// asked for, and as drawn.
    marked: Vec<(std::ops::Range<u32>, gpui::Hsla)>,
    marks: Option<GutterDecorationCollection>,
    /// The file's language, as the editor highlights it.
    language: &'static str,
    /// The lines pinned over the editor as it scrolls, with their text as
    /// highlighted; and how far it's scrolled sideways.
    sticky: Vec<Pinned>,
    sticky_x: f32,
    /// Highlights the pinned lines, made when first needed.
    sticky_highlighter: Option<SyntaxHighlighter>,
    /// Where the editor drew its text and line numbers, as last laid out.
    gutter: std::rc::Rc<std::cell::Cell<Option<Gutter>>>,
    _scroll: gpui::Subscription,
    /// Where to put the cursor once the file is read: a link to it
    /// followed, or its agent opened it there.
    go_to: Option<Spot>,
    /// Going there, once the editor is laid out.
    going: Option<gpui::Task<()>>,
}

/// An image to show, with its decoded frames kept in GPUI's cache while
/// claimed: they're let go while its tab is hidden, as the resource rules
/// ask, and decoded again when shown.
struct Picture {
    image: Arc<gpui::Image>,
    claimed: bool,
    /// Its digest as `ridged` reads the file: none for an SVG's buffer.
    digest: Option<u64>,
    /// The size of its frames, once decoded.
    decoded: Option<gpui::Size<gpui::DevicePixels>>,
}

impl Picture {
    fn new(image: gpui::Image, digest: Option<u64>) -> Self {
        Self {
            image: Arc::new(image),
            claimed: false,
            digest,
            decoded: None,
        }
    }

    /// The size it's drawn at unzoomed, a pixel of it to one of the
    /// window's: GPUI decodes an SVG at twice its size, to scale it smoothly.
    fn drawn_size(&self) -> Option<gpui::Size<gpui::Pixels>> {
        let scale = match self.image.format() {
            gpui::ImageFormat::Svg => gpui::SMOOTH_SVG_SCALE_FACTOR,
            _ => 1.,
        };
        (self.decoded).map(|d| d.map(|n| px(n.0 as f32 / scale)))
    }

    /// Its size in pixels.
    fn size(&self) -> Option<(u32, u32)> {
        let side = |n: gpui::Pixels| f32::from(n).round() as u32;
        (self.drawn_size()).map(|d| (side(d.width), side(d.height)))
    }

    fn release(&mut self, cx: &mut App) {
        if std::mem::take(&mut self.claimed) {
            self.image.clone().release_asset(cx);
        }
    }
}

/// A PDF to show: its copy on this machine, which the viewer loads.
#[derive(Default)]
struct Pdf {
    /// The copy, once written, and the digest of the file it's of, known
    /// from when it's read.
    copy: Option<crate::pdf::Copy>,
    digest: Option<u64>,
    /// Writes a copy and shows it.
    copying: Option<gpui::Task<()>>,
    /// Where the viewer was when last asked, for the next copy, or the next
    /// page made, to open at.
    place: Option<String>,
}

/// The editor's size, which sets the padding around its text.
const EDITOR_SIZE: Size = Size::Medium;

/// Where the editor draws, from the top left of its area, measured as it's
/// laid out, for the pinned lines to line up with it.
#[derive(Clone, Copy)]
struct Gutter {
    /// Where its text starts, scrolled back to the start.
    text: gpui::Pixels,
    /// Where its line numbers end, short of the text by the gutter's other
    /// columns: the fold arrows and change marks.
    numbers: gpui::Pixels,
    /// How far down its text area starts: under its find bar, while that's
    /// open, which is drawn above the text area rather than over it.
    area: gpui::Pixels,
    /// How far down its text area its first line starts: its padding.
    top: gpui::Pixels,
}

impl Gutter {
    /// Measured just after the editor is laid out, with `area` its area:
    /// the text's place includes the scroll it was laid out with, which is
    /// the one in effect only until the next scroll.
    fn measure(e: &EditorState, area: gpui::Bounds<gpui::Pixels>) -> Option<Self> {
        let bounds = e.text_bounds()?;
        let text = bounds.origin.x + e.text_origin_offset()? - e.scroll_offset().x - area.origin.x;
        // The editor's own bounds are inside its padding, but text scrolled
        // up is drawn in the padding too: the text area starts above it.
        let view = e.input_bounds().origin.y - EDITOR_SIZE.input_py();
        Some(Self {
            text,
            numbers: numbers_end(e, area.origin.x)
                .unwrap_or(e.line_number_width())
                .min(text),
            area: view - area.origin.y,
            top: bounds.origin.y - view,
        })
    }
}

/// A line pinned over the editor.
struct Pinned {
    line: usize,
    /// Where it's drawn, in lines from the top: less than its place while
    /// its scope's end pushes it away.
    at: f32,
    /// As in the buffer, to tell when it's edited.
    source: String,
    text: gpui::SharedString,
    styles: Vec<(std::ops::Range<usize>, gpui::HighlightStyle)>,
}

impl FileView {
    /// The file at `path` on `host`, in the worktree at `root`, which is
    /// watched for its changes. A file outside any worktree has no `root`,
    /// and is followed on its own.
    pub fn new(
        host: Entity<Host>,
        engine: Entity<Engine>,
        root: Option<String>,
        path: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let key = state::unsaved_key(&host.read(cx).target.to_string(), &path);
        let mut this = Self::made(host, engine, path, key, window, cx);
        this.restore_unsaved(window, cx);
        this.follow(root, cx);
        this.read(cx);
        this
    }

    /// A scratchpad: plain text in no file, until Save As gives it one. Its
    /// text is kept by `key` across a quit, as a file's unsaved edits are,
    /// and it's dirty while it has any.
    pub fn scratch(
        host: Entity<Host>,
        engine: Entity<Engine>,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self::made(host, engine, String::new(), key, window, cx);
        this.base = Some(FileText {
            text: String::new(),
            digest: proto::digest(b""),
            exact: true,
        });
        this.restore_unsaved(window, cx);
        this
    }

    /// A scratchpad, not saved to a file yet.
    pub fn is_scratch(&self) -> bool {
        self.path.is_empty()
    }

    fn made(
        host: Entity<Host>,
        engine: Entity<Engine>,
        path: String,
        key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let language = language_for(&path);
        let format = image_format(&path);
        let pdf = crate::pdf::is_pdf(&path).then(Pdf::default);
        let editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language)
                .line_number(true)
                .soft_wrap(false)
                // Its own find bar is off, for `SourceFind` in its place.
                .searchable(false)
                .tab_size(TabSize {
                    tab_size: 4,
                    hard_tabs: false,
                })
        });
        let edits = cx.subscribe(&editor, |this, editor, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                let dirty = *editor.read(cx).text() != this.clean;
                if dirty != this.dirty {
                    this.dirty = dirty;
                    cx.notify();
                }
                this.keep_soon(cx);
                this.update_page(cx);
            }
        });
        // Typed just before quitting: kept too.
        let quit = cx.on_app_quit(|this: &mut Self, cx| {
            this.keep_now(cx);
            // Its copy goes with it.
            this.pdf = None;
            async {}
        });
        // Its scrolling moves the pinned lines.
        let scroll = cx.observe(&editor, |this, _, cx| this.follow_scroll(cx));
        let folder = (host.read(cx).target.hops.is_empty())
            .then(|| path.rsplit_once('/').map(|(f, _)| f.to_string()))
            .flatten();
        // Its decoded picture leaves GPUI's cache with it.
        cx.on_release(|this: &mut Self, cx| {
            if let Some(p) = &mut this.picture {
                p.release(cx);
            }
        })
        .detach();
        let source_find = cx.new(|cx| SourceFind::new(editor.clone(), window, cx));
        Self {
            host,
            path,
            editor,
            source_find,
            window: window.window_handle(),
            rendered: (language == "markdown" || format == Some(gpui::ImageFormat::Svg))
                .then_some(true),
            format,
            picture: None,
            zoom: Zoom::default(),
            zoom_menu: Dropdown::default(),
            picture_focus: cx.focus_handle(),
            pdf,
            page: None,
            page_scroll: PageScroll::default(),
            find: cx.new(|cx| FindBox::new(None, window, cx)),
            engine,
            folder,
            _page_events: None,
            error: None,
            base: None,
            clean: Rope::new(),
            dirty: false,
            disk: None,
            saving: None,
            save_again: false,
            diff: None,
            diff_scroll: UniformListScrollHandle::new(),
            message: None,
            refused: false,
            key,
            keeping: None,
            _edits: edits,
            _quit: quit,
            _theme: cx.observe_global::<Theme>(|this, cx| this.retheme(cx)),
            marked: Vec::new(),
            marks: None,
            language,
            sticky: Vec::new(),
            sticky_x: 0.,
            sticky_highlighter: None,
            gutter: Default::default(),
            _scroll: scroll,
            go_to: None,
            going: None,
        }
    }

    /// Edits kept from before a quit come back over the file they were made
    /// on; if it has changed since, reading it shows the bar.
    fn restore_unsaved(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(kept) = state::unsaved(&self.key) else {
            return;
        };
        self.editor.update(cx, |e, cx| {
            e.set_value(kept.base.text.clone(), window, cx);
        });
        self.clean = self.editor.read(cx).text().clone();
        self.editor
            .update(cx, |e, cx| e.set_value(kept.text, window, cx));
        self.dirty = *self.editor.read(cx).text() != self.clean;
        self.base = Some(kept.base);
    }

    /// Keeps the edits half a second after the last.
    fn keep_soon(&mut self, cx: &mut Context<Self>) {
        if !self.dirty {
            self.keeping = None;
            state::forget_unsaved(&self.key);
            return;
        }
        self.keeping = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(500))
                .await;
            let _ = this.update(cx, |v, cx| v.keep_now(cx));
        }));
    }

    fn keep_now(&mut self, cx: &mut Context<Self>) {
        self.keeping = None;
        let Some(base) = self.base.clone().filter(|_| self.dirty) else {
            return;
        };
        let text = self.editor.read(cx).value().to_string();
        state::keep_unsaved(&self.key, &state::Unsaved { base, text });
    }

    /// Drops the edits kept for it: closed without saving.
    pub fn forget_unsaved(&mut self) {
        self.keeping = None;
        state::forget_unsaved(&self.key);
    }

    /// Keeps a scratchpad's text by `key` from now on, as it's in another
    /// run; what's kept by the old key goes there, over any that was.
    pub fn move_unsaved(&mut self, key: String, cx: &mut Context<Self>) {
        // What was typed last first, under the old key.
        self.keep_now(cx);
        state::move_unsaved(&self.key, &key);
        self.key = key;
    }

    /// Follows the file on disk: with the rest of its worktree, at `root`,
    /// or on its own if it's in none.
    fn follow(&self, root: Option<String>, cx: &mut Context<Self>) {
        match root {
            Some(root) => Host::watch(&self.host, root, cx, |v, cx| v.read(cx)),
            None => Host::follow(&self.host, self.path.clone(), cx, |v, cx| v.read(cx)),
        }
    }

    pub fn focus(&self, cx: &App) -> FocusHandle {
        if self.diff.is_none() && self.shows_picture() {
            return self.picture_focus.clone();
        }
        match &self.page {
            Some(page) if self.rendered == Some(true) || self.pdf.is_some() => {
                page.read(cx).focus_handle(cx)
            }
            _ => self.editor.read(cx).focus_handle(cx),
        }
    }

    /// An image with no source to show: shown only as a picture.
    fn raster(&self) -> bool {
        self.format.is_some_and(|f| f != gpui::ImageFormat::Svg)
    }

    pub fn shown_as(&self) -> ShownAs {
        match self.rendered {
            _ if self.shows_picture() => ShownAs::Picture,
            _ if self.pdf.is_some() => ShownAs::Pdf,
            Some(true) => ShownAs::Markdown,
            _ => ShownAs::Source,
        }
    }

    /// Shown as a picture: a raster image, or an SVG rendered.
    fn shows_picture(&self) -> bool {
        self.raster() || (self.format.is_some() && self.rendered == Some(true))
    }

    /// Drops the rendered page and the decoded picture, which are made
    /// again when next shown: for a tab not on screen, as the resource
    /// rules ask. The page made again opens where this one was scrolled,
    /// asked of it as it goes, so the wheel's last moment counts too.
    pub fn discard_page(&mut self, cx: &mut Context<Self>) {
        self._page_events = None;
        // The find stays open, to be found again in the page made next.
        self.find.update(cx, |f, cx| f.set_page(None, cx));
        if self.pdf.is_some() {
            return self.discard_viewer(cx);
        }
        if let Some(page) = self.page.take() {
            let (known, asked) = page.update(cx, |p, cx| {
                p.set_on_screen(false, cx);
                (p.scrolled(), p.ask_scrolled())
            });
            let dropped = self.page_scroll.dropped(known);
            cx.spawn(async move |this, cx| {
                // Kept until it answers, for a moment at most.
                let timer = cx.background_executor().timer(Duration::from_secs(1));
                let at = match select(Box::pin(asked), timer).await {
                    Either::Left((at, _)) => Some(at),
                    Either::Right(_) => None,
                };
                drop(page);
                if let Some(at) = at {
                    let _ = this.update(cx, |v, _| v.page_scroll.answered(dropped, at));
                }
            })
            .detach();
        }
        if let Some(p) = &mut self.picture {
            if p.claimed {
                self.zoom.keep_place();
            }
            p.release(cx);
        }
    }

    /// Drops the PDF's viewer, which is made again from its copy when next
    /// shown, where this one was: kept until it answers, for a moment at
    /// most.
    fn discard_viewer(&mut self, cx: &mut Context<Self>) {
        let Some(page) = self.page.take() else { return };
        page.update(cx, |p, cx| p.set_on_screen(false, cx));
        cx.spawn(async move |this, cx| {
            let place = ask_place(&page, cx).await;
            drop(page);
            let _ = this.update(cx, |v, _| {
                // One made since is somewhere of its own.
                if let Some(pdf) = v.pdf.as_mut().filter(|_| v.page.is_none()) {
                    pdf.place = place.or(pdf.place.take());
                }
            });
        })
        .detach();
    }

    /// The PDF in the browser's viewer, made if it isn't, once its copy is
    /// written.
    fn viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<PageView>> {
        if self.page.is_none() {
            let pdf = self.pdf.as_ref()?;
            let url = pdf.copy.as_ref()?.url(pdf.place.as_deref());
            self.open_page(url, None, Some(crate::pdf::FIT), window, cx);
        }
        self.page.clone()
    }

    /// Makes the page at `url`, shown in the theme's background until it
    /// has loaded, is scrolled to `at` and has run `at_load`.
    fn open_page(
        &mut self,
        url: String,
        at: Option<(f64, f64)>,
        at_load: Option<&'static str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = cx.new(|cx| {
            let mut page = PageView::new(&self.engine, url, window, cx);
            page.cover_until_loaded(at, cx);
            if let Some(script) = at_load {
                page.at_load(script);
            }
            page
        });
        self._page_events = Some(cx.subscribe(&page, |_, _, event, cx| {
            if let PageEvent::NewWindow { url, .. } = event {
                cx.emit(OpenLink(url.clone()));
            }
        }));
        let found_in = page.clone();
        self.find.update(cx, |f, cx| f.set_page(Some(found_in), cx));
        // A find left open as the page before it was dropped is found
        // again in this one once it has loaded.
        let load = page.update(cx, |p, _| p.next_load());
        cx.spawn(async move |this, cx| {
            if load.await.is_ok() {
                let _ = this.update(cx, |v, cx| v.find.update(cx, |f, cx| f.run(cx)));
            }
        })
        .detach();
        self.page = Some(page);
    }

    /// Closes the find, and lets its page go: for a page not shown again.
    fn drop_find(&mut self, cx: &mut Context<Self>) {
        self.find.update(cx, |f, cx| {
            f.hide(cx);
            f.set_page(None, cx);
        });
    }

    /// Esc in the rendered markdown's find box, taken before the page's.
    fn rendered_key(
        &mut self,
        ev: &gpui::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.find.update(cx, |f, cx| f.escape(ev, window, cx)) {
            cx.stop_propagation();
        }
    }

    /// What find finds in, as shown now: the rendered markdown, with its
    /// find box, or the source, with its find bar. Neither for a
    /// picture, a PDF (pdf.js has its own) or a conflict's list.
    fn finds_in(&self) -> Option<Finding> {
        if self.diff.is_some() || self.shows_picture() || self.pdf.is_some() {
            return None;
        }
        Some(match self.rendered {
            Some(true) => Finding::Rendered,
            _ => Finding::Source,
        })
    }

    /// Find: the find box, or the source's find bar, opened with the text
    /// selected, or the text it had.
    fn find_action(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        match self.finds_in() {
            Some(Finding::Rendered) => self.find.update(cx, |f, cx| f.open(window, cx)),
            Some(Finding::Source) => {
                (self.source_find).update(cx, |f, cx| f.open(false, window, cx));
            }
            None => cx.propagate(),
        }
    }

    /// Find and replace: the source's find bar with its replace field.
    fn replace_action(&mut self, _: &FindAndReplace, window: &mut Window, cx: &mut Context<Self>) {
        match self.finds_in() {
            Some(Finding::Source) => {
                (self.source_find).update(cx, |f, cx| f.open(true, window, cx));
            }
            _ => cx.propagate(),
        }
    }

    /// Find next, or Find previous, the keys staying where they are; a
    /// closed find opens again with what it had.
    fn find_next(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        match self.finds_in() {
            Some(Finding::Rendered) => self.find.update(cx, |f, cx| f.next(forward, window, cx)),
            Some(Finding::Source) => {
                (self.source_find).update(cx, |f, cx| f.next(forward, window, cx));
            }
            None => cx.propagate(),
        }
    }

    /// Replaces the source's current match, or every one, while its find
    /// bar has its replace field.
    fn replace_match(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.locked(cx) {
            self.refused = true;
            return cx.notify();
        }
        let replaced = self.finds_in() == Some(Finding::Source)
            && (self.source_find).update(cx, |f, cx| f.replace(all, window, cx));
        if !replaced {
            cx.propagate();
        }
    }

    /// Shows `picture` in place of the one shown, letting that one's
    /// decoded frames go.
    fn set_picture(&mut self, picture: Option<Picture>, cx: &mut Context<Self>) {
        if let Some(mut old) = std::mem::replace(&mut self.picture, picture) {
            // The file changed: the next is shown where this one was.
            if old.claimed {
                self.zoom.keep_place();
            }
            old.release(cx);
        }
        cx.notify();
    }

    /// The SVG's buffer as a picture, made if it isn't, once the file is
    /// read.
    fn svg_picture(&mut self, cx: &mut Context<Self>) {
        if self.picture.is_none() && self.base.is_some() {
            let bytes = self.editor.read(cx).value().as_bytes().to_vec();
            let image = gpui::Image::from_bytes(gpui::ImageFormat::Svg, bytes);
            self.set_picture(Some(Picture::new(image, None)), cx);
        }
    }

    /// The picture, decoded, fitted to the tab or at its zoom; or why it
    /// can't be drawn.
    fn picture_view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = Theme::get(cx);
        let Some(p) = &mut self.picture else {
            return div().flex_1().into_any_element();
        };
        if !p.claimed {
            p.image.claim_asset(cx);
            p.claimed = true;
        }
        let render = p.image.clone().use_render_image(window, cx);
        if p.decoded.is_none() {
            p.decoded = render.as_ref().map(|r| r.size(0));
        }
        self.zoom.picture = p.drawn_size();
        if render.is_some() {
            self.zoom.put_back();
        }
        let decoded = p.decoded;
        let image = gpui::img(p.image.clone()).with_fallback(move || {
            div()
                .p(px(12.))
                .text_size(px(12.))
                .text_color(t.deleted)
                .child("Can't draw this image")
                .into_any_element()
        });
        let area = div()
            .id("picture")
            .flex_1()
            .min_h_0()
            .bg(t.bg)
            .on_click(cx.listener(|v, ev: &gpui::ClickEvent, _, cx| {
                v.zoom.toggle(ev.position());
                cx.notify();
            }));
        // On what's in the area rather than on it, as it would scroll before
        // it could be stopped.
        let zooms = zoom::zooms(div(), |v: &mut Self| &mut v.zoom, cx);
        let shown = match self.zoom.own().zip(self.zoom.picture) {
            Some((zoom, size)) => scrolled(
                area,
                &self.zoom.scroll,
                div()
                    .relative()
                    .w(size.width * zoom)
                    .h(size.height * zoom)
                    .child(checks(None).absolute().size_full())
                    .child(image.size_full().object_fit(gpui::ObjectFit::Fill)),
                zooms,
            ),
            None => fitted(area, decoded, image, zooms),
        };
        // The bar says how large fitted is, so it's drawn again once the
        // tab's size has changed.
        let (tab, view) = (self.zoom.tab.clone(), cx.entity().downgrade());
        let measure = gpui::canvas(
            move |area, window, _| {
                if tab.replace(area).size != area.size {
                    window.on_next_frame(move |_, cx| {
                        let _ = view.update(cx, |_, cx| cx.notify());
                    });
                }
            },
            |_, _, _, _| {},
        );
        shown
            .child(measure.absolute().size_full())
            .into_any_element()
    }

    /// The keys while a picture is shown: its zoom's, and Esc for its menu.
    fn picture_key(&mut self, ev: &gpui::KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.zoom_menu.is_open() && ev.keystroke.key == "escape" {
            self.zoom_menu.close();
        } else {
            match cx.global::<Keys>().find(KeyPlace::File, &ev.keystroke) {
                Some(Id::PictureZoomIn) => self.zoom.step(true),
                Some(Id::PictureZoomOut) => self.zoom.step(false),
                Some(Id::PictureFit) => self.zoom.set(None, None),
                _ => return,
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// The chip that says how large the picture is, and its menu.
    fn zoom_chip(&self, t: &Theme, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        chip(t, "picture-zoom", format!("{} ▾", self.zoom.label()))
            .when(self.zoom_menu.is_open(), |d| {
                d.bg(t.hover).text_color(t.bright)
            })
            .on_click(cx.listener(|v, ev: &gpui::ClickEvent, _, cx| {
                v.zoom_menu.toggle((), menu::pressed(ev));
                cx.notify();
            }))
    }

    fn zoom_menu(&self, t: &Theme, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if !self.zoom_menu.is_open() {
            return None;
        }
        let keys = cx.global::<Keys>().clone();
        let step = |closer: bool, cx: &mut Context<Self>| {
            let (id, icon, name, key) = match closer {
                true => (
                    "picture-zoom-in",
                    "icons/plus.svg",
                    "Zoom in",
                    Id::PictureZoomIn,
                ),
                false => (
                    "picture-zoom-out",
                    "icons/minus.svg",
                    "Zoom out",
                    Id::PictureZoomOut,
                ),
            };
            let tip = format!("{name}  {}", keys.label(key));
            button(t, id, icon, tip, self.zoom.can_step(closer)).on_click(cx.listener(
                move |v, _, _, cx| {
                    v.zoom.step(closer);
                    cx.notify();
                },
            ))
        };
        let steps = div()
            .flex()
            .items_center()
            .justify_between()
            .pl(px(10.))
            .pr(px(4.))
            .py(px(2.))
            .text_color(t.text)
            .child("Zoom")
            .child(
                div()
                    .flex()
                    .items_center()
                    .child(step(false, cx))
                    .child(
                        div()
                            .w(px(46.))
                            .text_center()
                            .text_color(t.bright)
                            .children(self.zoom.drawn().map(zoom::percent)),
                    )
                    .child(step(true, cx)),
            );
        let sizes = [
            ("picture-fit", "Fit", None),
            ("picture-actual", "Actual size", Some(1.)),
            ("picture-200", "200%", Some(2.)),
            ("picture-400", "400%", Some(4.)),
        ];
        let items = sizes.map(|(id, label, zoom)| {
            let key = (zoom.is_none()).then(|| keys.label(Id::PictureFit));
            let on = self.zoom.own() == zoom;
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_between()
                .px(px(10.))
                .py(px(5.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_color(if on { t.accent } else { t.text })
                .hover(|s| s.bg(t.hover).text_color(t.bright))
                .child(label)
                .children(key.map(|k| div().text_size(px(11.)).text_color(t.faint).child(k)))
                .on_click(cx.listener(move |v, _, _, cx| {
                    v.zoom.set(zoom, None);
                    v.zoom_menu.close();
                    cx.notify();
                }))
        });
        let menu = context_menu(t)
            .absolute()
            .top(px(28.))
            .right(px(8.))
            .w(px(210.))
            .on_mouse_down_out(cx.listener(|v, ev: &gpui::MouseDownEvent, _, cx| {
                v.zoom_menu.press_outside(ev);
                cx.notify();
            }))
            .child(steps)
            .child(rule(t))
            .children(items);
        // Deferred, so it paints over the picture, which comes after it.
        Some(gpui::deferred(menu).with_priority(1).into_any_element())
    }

    /// The rendered markdown as a page, made if it isn't, once the file is
    /// read.
    fn page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<PageView>> {
        if self.page.is_none() && self.base.is_some() {
            let body = crate::markdown::to_html(&self.editor.read(cx).value());
            let css = Theme::get(cx).page_css();
            let written = cx.update_default_global(|pages: &mut crate::markdown::Pages, _| {
                pages.write(&self.path, self.folder.as_deref(), &body, &css)
            });
            match written {
                Ok(url) => {
                    // Opened where the one before it was scrolled.
                    let at = self.page_scroll.made();
                    self.open_page(url, Some(at), None, window, cx);
                }
                Err(e) => self.message = Some(format!("Can't show it rendered: {e}")),
            }
        }
        self.page.clone()
    }

    /// Shows the buffer in the rendered page, in place, so its scroll
    /// position is kept; and in its file, for when it loads again.
    fn update_page(&mut self, cx: &mut Context<Self>) {
        if self.format.is_some() {
            // Made again from the buffer when next drawn.
            self.set_picture(None, cx);
            return;
        }
        let Some(page) = &self.page else { return };
        let body = crate::markdown::to_html(&self.editor.read(cx).value());
        page.read(cx)
            .run_script(&crate::markdown::update_script(&body));
        // Found again in what's shown now.
        self.find.update(cx, |f, cx| f.run(cx));
        let css = Theme::get(cx).page_css();
        let _ = cx.update_default_global(|pages: &mut crate::markdown::Pages, _| {
            pages.write(&self.path, self.folder.as_deref(), &body, &css)
        });
    }

    /// Restyles the rendered page in the theme now in use, in place. A
    /// PDF's viewer follows light and dark by itself.
    fn retheme(&mut self, cx: &mut Context<Self>) {
        // Highlighted again in the new colors.
        self.sticky.clear();
        self.follow_scroll(cx);
        let Some(page) = self.page.as_ref().filter(|_| self.pdf.is_none()) else {
            return;
        };
        let css = Theme::get(cx).page_css();
        page.read(cx)
            .run_script(&crate::markdown::theme_script(&css));
        self.find.update(cx, |f, cx| f.run(cx));
    }

    /// Pins the first lines of the scopes the top of the editor is in, as
    /// it scrolls: redrawn only when they change or move, or it scrolls
    /// sideways under them.
    fn follow_scroll(&mut self, cx: &mut Context<Self>) {
        let e = self.editor.read(cx);
        let shown = self.diff.is_none() && self.rendered != Some(true);
        let (Some(height), true) = (e.line_height(), shown) else {
            if !self.sticky.is_empty() {
                self.sticky.clear();
                cx.notify();
            }
            return;
        };
        // Rows scrolled past the top of the editor's text area, where the
        // pinned lines are drawn, rather than past the top of its text: a line
        // reaches its place under them when it's drawn there.
        let padding = self.padding();
        let scrolled = ((-e.scroll_y_f64() - padding) / f64::from(f32::from(height))) as f32;
        let map = e.display_map();
        let lines = crate::sticky::lines(
            e.fold_candidates(),
            scrolled,
            |line| map.buffer_line_to_display_row(line),
            |line| crate::sticky::is_bracket(e.text().slice_line(line).chars()),
            crate::sticky::MOST,
        );
        let sources: Vec<(usize, f32, String)> = (lines.into_iter())
            .map(|(line, at)| (line, at, e.text().slice_line(line).to_string()))
            .collect();
        let x = f32::from(e.scroll_offset().x);
        let same = sources.len() == self.sticky.len()
            && (sources.iter().zip(&self.sticky))
                .all(|((l, _, s), p)| *l == p.line && *s == p.source);
        let moved = !(sources.iter().zip(&self.sticky)).all(|((_, at, _), p)| *at == p.at);
        if same && !moved && x == self.sticky_x {
            return;
        }
        if same {
            for (pinned, (_, at, _)) in self.sticky.iter_mut().zip(&sources) {
                pinned.at = *at;
            }
        } else {
            let language = self.language;
            let highlighter = self
                .sticky_highlighter
                .get_or_insert_with(|| SyntaxHighlighter::new(language));
            self.sticky = (sources.into_iter())
                .map(|(line, at, source)| {
                    let (text, styles) = crate::sticky::highlight(highlighter, &source, cx);
                    Pinned {
                        line,
                        at,
                        source,
                        text,
                        styles,
                    }
                })
                .collect();
        }
        self.sticky_x = x;
        cx.notify();
    }

    /// How far below the top of the editor's text area its text starts.
    fn padding(&self) -> f64 {
        self.gutter
            .get()
            .map_or(0., |g| f64::from(f32::from(g.top)))
    }

    /// Scrolls to a pinned line, clicked: it comes to just under the lines
    /// pinned over it.
    fn scroll_to_pinned(&mut self, at: usize, cx: &mut Context<Self>) {
        let Some(line) = self.sticky.get(at).map(|p| p.line) else {
            return;
        };
        let padding = self.padding();
        self.editor.update(cx, |e, cx| {
            let Some(height) = e.line_height() else {
                return;
            };
            let row = e.display_map().buffer_line_to_display_row(line) as f64 - at as f64;
            let y = row * f64::from(f32::from(height)) + padding;
            e.set_scroll_y_f64(-y.max(0.), cx);
        });
    }

    /// The pinned lines, over the editor's top: each with its number, and
    /// its text where the editor draws text, scrolled sideways with it.
    fn sticky_lines(&self, t: &Theme, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.sticky.is_empty() {
            return None;
        }
        let e = self.editor.read(cx);
        let height = e.line_height()?;
        let Gutter {
            text: origin,
            numbers,
            area,
            ..
        } = self.gutter.get()?;
        let bottom = (self.sticky.iter()).fold(0f32, |most, p| most.max(p.at + 1.));
        // Drawn innermost first, so a line pushed away slides under the
        // lines over it.
        let rows = self.sticky.iter().enumerate().rev().map(|(at, pinned)| {
            div()
                .id(("sticky", at))
                .absolute()
                .top(height * pinned.at)
                .left_0()
                .right_0()
                .h(height)
                .bg(t.bg)
                .flex()
                .items_center()
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(|s| s.bg(t.hover))
                .on_click(cx.listener(move |this, _, _, cx| this.scroll_to_pinned(at, cx)))
                .child(
                    div()
                        .w(numbers)
                        .flex_none()
                        .flex()
                        .justify_end()
                        .text_color(t.faint)
                        .child((pinned.line + 1).to_string()),
                )
                .child(div().w(origin - numbers).flex_none())
                .child(
                    div().flex_1().min_w_0().overflow_hidden().child(
                        div().ml(px(self.sticky_x)).child(
                            gpui::StyledText::new(pinned.text.clone())
                                .with_highlights(pinned.styles.clone()),
                        ),
                    ),
                )
        });
        Some(
            div()
                .absolute()
                .top(area)
                .left_0()
                .right_0()
                .h(height * bottom)
                .overflow_hidden()
                .bg(t.bg)
                .shadow(crate::sticky::shadow(t))
                .font_family(crate::theme::mono())
                .text_size(px(12.))
                .text_color(t.text)
                .children(rows)
                .into_any_element(),
        )
    }

    /// Marks lines in the gutter, by their numbers from 1, each in a color:
    /// a range of lines added or changed, or an empty range where lines went.
    /// The marks follow edits until marked again.
    pub fn mark_lines(&mut self, lines: Vec<(std::ops::Range<u32>, gpui::Hsla)>, cx: &mut App) {
        self.marked = lines;
        // Before the file is read, the lines aren't there to mark.
        if self.base.is_some() {
            self.draw_marks(cx);
        }
    }

    fn draw_marks(&mut self, cx: &mut App) {
        let text = self.editor.read(cx).value();
        // Where each line starts, and the end, for the line after the last.
        let starts: Vec<usize> = std::iter::once(0)
            .chain(text.match_indices('\n').map(|(i, _)| i + 1))
            .chain(std::iter::once(text.len()))
            .collect();
        let at = |line: u32| starts[(line.max(1) as usize - 1).min(starts.len() - 1)];
        let marks: Vec<GutterDecoration> = (self.marked.iter())
            .map(|(lines, color)| {
                GutterDecoration::new(at(lines.start)..at(lines.end)).with_color(*color)
            })
            .collect();
        match &self.marks {
            Some(collection) => collection.set(marks, cx),
            None => {
                let collection = self.editor.update(cx, |e, cx| {
                    e.create_gutter_decorations_collection(marks, cx)
                });
                self.marks = Some(collection);
            }
        }
    }

    /// The buffer has edits not saved.
    pub fn dirty(&self) -> bool {
        self.dirty
    }

    /// What of it is on screen, for the agent: the file, the lines shown and
    /// the selection, with its text, by line number from 1.
    pub fn viewing(&self, cx: &App) -> String {
        let mut out = match self.is_scratch() {
            true => "A scratchpad, its text in no file yet".to_string(),
            false => format!("The file {}", self.path),
        };
        if self.dirty && !self.is_scratch() {
            out.push_str(", with edits not saved");
        }
        if self.shows_picture() {
            out.push_str(", shown as an image");
            if let Some((w, h)) = self.picture.as_ref().and_then(|p| p.size()) {
                out.push_str(&format!(" of {w}×{h} pixels"));
            }
            match self.zoom.own() {
                Some(1.) => out.push_str(" at its own size"),
                Some(zoom) => out.push_str(&format!(" zoomed to {}", zoom::percent(zoom))),
                None => {}
            }
            return out;
        }
        if let Some(pdf) = &self.pdf {
            out.push_str(", a PDF shown as a document");
            if let Some(copy) = &pdf.copy {
                out.push_str(&format!(" of {}", human_bytes(copy.size)));
            }
            return out;
        }
        if self.rendered == Some(true) {
            out.push_str(", shown as rendered markdown");
            return out;
        }
        let e = self.editor.read(cx);
        let text = e.value();
        let line_of = |offset: usize| {
            let offset = offset.min(text.len());
            text.as_bytes()[..offset]
                .iter()
                .filter(|b| **b == b'\n')
                .count()
                + 1
        };
        let lines = text.lines().count().max(1);
        // Rows are lines: the editor doesn't wrap them.
        if let Some(rows) = e.visible_row_range() {
            let last = rows.end.min(lines).max(rows.start + 1);
            out.push_str(&format!(
                "\nLines {}–{last} of {lines} on screen",
                rows.start + 1
            ));
        }
        let selected = e.selected_range();
        if selected.is_empty() {
            out.push_str(&format!("\nCursor on line {}", line_of(selected.start)));
        } else {
            let (first, last) = (line_of(selected.start), line_of(selected.end));
            let lines = match first == last {
                true => format!("line {first}"),
                false => format!("lines {first}–{last}"),
            };
            let chosen = text.get(selected.clone()).unwrap_or_default();
            out.push_str(&format!("\nSelected, {lines}:\n{chosen}"));
        }
        out
    }

    /// Puts the cursor on `spot`, now or once the file is read, and scrolls
    /// to it.
    pub fn go_to(&mut self, spot: Spot, cx: &mut Context<Self>) {
        self.go_to = Some(spot);
        if self.base.is_some() {
            self.apply_go_to(cx);
        }
    }

    /// Goes to the line asked for, once the editor is laid out. Rendered
    /// markdown has no lines to go to.
    fn apply_go_to(&mut self, cx: &mut Context<Self>) {
        let Some(spot) = self.go_to.take() else {
            return;
        };
        if self.rendered == Some(true) {
            return;
        }
        let (editor, padding) = (self.editor.clone(), self.padding());
        self.going = Some(go_to_when_laid_out(editor, self.window, spot, padding, cx));
    }

    fn read(&mut self, cx: &mut Context<Self>) {
        let view = cx.entity().downgrade();
        if let Some(format) = self.format.filter(|_| self.raster()) {
            let unless = self.picture.as_ref().and_then(|p| p.digest);
            self.host.update(cx, |h, _| {
                h.read_bytes(self.path.clone(), unless, move |result, cx| {
                    let _ = view.update(cx, |v, cx| v.bytes_loaded(format, result, cx));
                })
            });
            return;
        }
        if let Some(pdf) = &self.pdf {
            let unless = pdf.digest;
            self.host.update(cx, |h, _| {
                h.read_bytes(self.path.clone(), unless, move |result, cx| {
                    let _ = view.update(cx, |v, cx| v.pdf_loaded(result, cx));
                })
            });
            return;
        }
        self.host.update(cx, |h, _| {
            h.read_file(self.path.clone(), move |result, cx| {
                let _ = view.update(cx, |v, cx| v.loaded(result, cx));
            })
        });
    }

    fn loaded(&mut self, result: Result<FileText, String>, cx: &mut Context<Self>) {
        let file = match result {
            Ok(file) => file,
            Err(e) => {
                self.error = Some(e);
                cx.notify();
                return;
            }
        };
        self.error = None;
        if self.saving == Some(file.digest) {
            return;
        }
        match &self.base {
            None => {
                self.show(&file.text, true, cx);
                self.base = Some(file);
            }
            Some(base) if base.digest == file.digest => {
                self.disk = None;
                self.diff = None;
            }
            Some(_) if !self.dirty => {
                self.show(&file.text, false, cx);
                self.base = Some(file);
                self.disk = None;
            }
            Some(_) => {
                self.disk = Some(file);
                if self.diff.is_some() {
                    self.diff = Some(self.conflict(cx));
                }
            }
        }
        cx.notify();
    }

    /// An image's bytes, read: shown, unless unchanged.
    fn bytes_loaded(
        &mut self,
        format: gpui::ImageFormat,
        result: Result<proto::FileBytes, String>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Err(e) => self.error = Some(e),
            Ok(proto::FileBytes { digest, bytes }) => {
                self.error = None;
                let shown = self.picture.as_ref().and_then(|p| p.digest);
                if let Some(bytes) = bytes.filter(|_| shown != Some(digest)) {
                    let image = gpui::Image::from_bytes(format, bytes);
                    self.set_picture(Some(Picture::new(image, Some(digest))), cx);
                }
            }
        }
        cx.notify();
    }

    /// A PDF's bytes, read: copied here for the viewer, unless unchanged,
    /// and shown in place of the copy before it, where that one was.
    fn pdf_loaded(&mut self, result: Result<proto::FileBytes, String>, cx: &mut Context<Self>) {
        let Some(pdf) = &mut self.pdf else { return };
        cx.notify();
        let proto::FileBytes { digest, bytes } = match result {
            Ok(read) => read,
            Err(e) => {
                self.error = Some(e);
                return;
            }
        };
        self.error = None;
        let Some(bytes) = bytes.filter(|_| pdf.digest != Some(digest)) else {
            return;
        };
        pdf.digest = Some(digest);
        let path = self.path.clone();
        let written =
            (cx.background_executor()).spawn(async move { crate::pdf::Copy::write(&path, &bytes) });
        pdf.copying = Some(cx.spawn(async move |this, cx| {
            let written = written.await;
            let page = this.read_with(cx, |v, _| v.page.clone()).ok().flatten();
            let place = match &page {
                Some(page) => ask_place(page, cx).await,
                None => None,
            };
            drop(page);
            let _ = this.update(cx, |v, cx| v.pdf_copied(written, place, cx));
        }));
    }

    /// The PDF's new copy, written: shown, at `place` if the viewer said
    /// where it is.
    fn pdf_copied(
        &mut self,
        written: std::io::Result<crate::pdf::Copy>,
        place: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(pdf) = &mut self.pdf else { return };
        cx.notify();
        match written {
            Ok(copy) => {
                pdf.place = place.or(pdf.place.take());
                if let Some(page) = &self.page {
                    let url = copy.url(pdf.place.as_deref());
                    page.update(cx, |p, cx| {
                        p.cover_until_loaded(None, cx);
                        p.load(&url);
                    });
                }
                pdf.copy = Some(copy);
            }
            Err(e) => {
                // Read again with the next change.
                pdf.digest = None;
                self.error = Some(format!("Can't copy it here to show it: {e}"));
            }
        }
    }

    /// Puts `text` in the buffer, whole the first time, after that as edits,
    /// and takes it as the buffer without edits.
    fn show(&mut self, text: &str, first: bool, cx: &mut Context<Self>) {
        let editor = self.editor.clone();
        let text = text.to_string();
        let _ = cx.update_window(self.window, |_, window, cx| {
            editor.update(cx, |e, cx| match first {
                true => e.set_value(text, window, cx),
                false => apply_change(e, &text, window, cx),
            });
        });
        self.clean = self.editor.read(cx).text().clone();
        self.dirty = false;
        self.forget_unsaved();
        self.update_page(cx);
        if first {
            self.draw_marks(cx);
            self.apply_go_to(cx);
        }
    }

    fn save(&mut self, _: &Save, _: &mut Window, cx: &mut Context<Self>) {
        // A scratchpad's first save names its file.
        if self.is_scratch() {
            cx.emit(SaveAsWanted);
            return;
        }
        let Some(base) = &self.base else { return };
        if self.locked(cx) {
            self.refused = true;
        } else if !base.exact {
            self.message = Some("Not saved: the file isn't UTF-8, so it opens to view only".into());
        } else if self.disk.is_some() {
            self.message =
                Some("Not saved: the file changed on disk. Reload, or keep yours over it".into());
        } else if self.saving.is_some() {
            self.save_again = true;
        } else if self.dirty {
            self.write(base.digest, cx);
        }
        cx.notify();
    }

    /// In the checkout of a lookout that's locked, so it's read only.
    fn locked(&self, cx: &App) -> bool {
        !self.is_scratch() && self.host.read(cx).is_locked(&self.path)
    }

    /// A key pressed in the source: one that would type or delete, in a file
    /// that's locked, shows the line that says why it does nothing.
    fn locked_key(&mut self, ev: &gpui::KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let typing = self.editor.read(cx).focus_handle(cx).is_focused(window);
        if typing && writes(&ev.keystroke) && self.locked(cx) {
            self.refused = true;
            cx.notify();
        }
    }

    /// Writes the buffer over the file with digest `base`.
    fn write(&mut self, base: u64, cx: &mut Context<Self>) {
        let editor = self.editor.read(cx);
        let (text, rope) = (editor.value().to_string(), editor.text().clone());
        let digest = proto::digest(text.as_bytes());
        self.saving = Some(digest);
        self.message = None;
        let view = cx.entity().downgrade();
        self.host.update(cx, |h, _| {
            h.write_file(self.path.clone(), text.clone(), base, move |result, cx| {
                let _ = view.update(cx, |v, cx| v.written(result, text, rope, cx));
            })
        });
    }

    fn written(
        &mut self,
        result: Result<u64, WriteRefused>,
        text: String,
        rope: Rope,
        cx: &mut Context<Self>,
    ) {
        self.saving = None;
        match result {
            Ok(digest) => {
                self.base = Some(FileText {
                    text,
                    digest,
                    exact: true,
                });
                self.dirty = *self.editor.read(cx).text() != rope;
                self.clean = rope;
                match self.dirty {
                    true => self.keep_soon(cx),
                    false => self.forget_unsaved(),
                }
                self.disk = None;
                self.diff = None;
                if std::mem::take(&mut self.save_again) && self.dirty {
                    self.write(digest, cx);
                }
            }
            Err(WriteRefused::Changed) => {
                self.save_again = false;
                self.message = Some("Not saved: the file changed on disk".into());
                self.read(cx);
            }
            Err(WriteRefused::Failed(e)) => {
                self.save_again = false;
                self.message = Some(format!("Not saved: {e}"));
            }
        }
        cx.notify();
    }

    /// The file it shows, by its full path on the host.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The buffer's text, to save it as another file.
    pub fn text(&self, cx: &App) -> (String, Rope) {
        let editor = self.editor.read(cx);
        (editor.value().to_string(), editor.text().clone())
    }

    /// It's now the file at `path`, just written with `text` (as `rope`),
    /// whose digest is `digest`: Save As done. The buffer stays as it is,
    /// with its undo; edits made since `text` was taken stay unsaved. The
    /// file is followed on disk, in `root` if that's its worktree; markdown
    /// and SVG show their source, being typed in.
    pub fn saved_as(
        &mut self,
        path: String,
        root: Option<String>,
        digest: u64,
        text: String,
        rope: Rope,
        cx: &mut Context<Self>,
    ) {
        self.forget_unsaved();
        let target = self.host.read(cx).target.clone();
        self.key = state::unsaved_key(&target.to_string(), &path);
        self.folder = (target.hops.is_empty())
            .then(|| path.rsplit_once('/').map(|(f, _)| f.to_string()))
            .flatten();
        let language = language_for(&path);
        if language != self.language {
            self.language = language;
            self.sticky_highlighter = None;
            self.sticky.clear();
            self.editor
                .update(cx, |e, cx| e.set_highlighter(language, cx));
        }
        self.format = image_format(&path);
        self.pdf = None;
        self.rendered = (language == "markdown" || self.format == Some(gpui::ImageFormat::Svg))
            .then_some(false);
        self.drop_find(cx);
        self.page = None;
        self._page_events = None;
        self.path = path;
        self.base = Some(FileText {
            text,
            digest,
            exact: true,
        });
        self.dirty = *self.editor.read(cx).text() != rope;
        self.clean = rope;
        self.disk = None;
        self.diff = None;
        self.error = None;
        self.message = None;
        self.saving = None;
        self.save_again = false;
        if self.dirty {
            self.keep_soon(cx);
        }
        self.follow(root, cx);
        cx.notify();
    }

    /// Takes the file on disk, dropping the buffer's edits; an undo brings
    /// them back.
    fn reload(&mut self, cx: &mut Context<Self>) {
        if let Some(disk) = self.disk.take() {
            self.show(&disk.text, false, cx);
            self.base = Some(disk);
            self.diff = None;
            self.message = None;
            cx.notify();
        }
    }

    /// Saves the buffer over the file on disk, as seen.
    fn keep_mine(&mut self, cx: &mut Context<Self>) {
        if self.locked(cx) {
            self.refused = true;
            cx.notify();
        } else if let Some(disk) = self.disk.take() {
            self.diff = None;
            self.write(disk.digest, cx);
            cx.notify();
        }
    }

    fn toggle_diff(&mut self, cx: &mut Context<Self>) {
        self.diff = match self.diff {
            Some(_) => None,
            None => Some(self.conflict(cx)),
        };
        cx.notify();
    }

    /// The buffer against the file on disk.
    fn conflict(&self, cx: &App) -> Vec<(char, String)> {
        let mine = self.editor.read(cx).value().to_string();
        let theirs = self.disk.as_ref().map_or("", |d| d.text.as_str());
        diff_lines(&mine, theirs)
    }
}

/// Whether a key pressed in the source would change it: one that types,
/// with no shortcut's modifier, or deletes.
fn writes(key: &gpui::Keystroke) -> bool {
    let m = key.modifiers;
    match key.key.as_str() {
        "escape" => false,
        "backspace" | "delete" | "enter" | "tab" => true,
        _ => key.key_char.is_some() && !(m.control || m.platform || m.function),
    }
}

/// Two texts' differing lines, with three around each change: `-` only in
/// `a`, `+` only in `b`, `@` a group's first line number in `a`.
fn diff_lines(a: &str, b: &str) -> Vec<(char, String)> {
    let diff = similar::TextDiff::from_lines(a, b);
    let mut out = Vec::new();
    for group in diff.grouped_ops(3) {
        let line = group.first().map_or(0, |op| op.old_range().start + 1);
        out.push(('@', format!("line {line}")));
        for op in &group {
            for change in diff.iter_changes(op) {
                let tag = match change.tag() {
                    similar::ChangeTag::Delete => '-',
                    similar::ChangeTag::Insert => '+',
                    similar::ChangeTag::Equal => ' ',
                };
                let text = change.value().trim_end_matches(['\n', '\r']).to_string();
                out.push((tag, text));
            }
        }
    }
    out
}

/// Where a file's rendered page was scrolled when it was last dropped, in
/// CSS pixels, for the next page made to open at.
#[derive(Default)]
struct PageScroll {
    at: (f64, f64),
    /// Pages made: a page dropped is answered for as the count was then,
    /// so a late answer doesn't move a page made since.
    made: u64,
}

impl PageScroll {
    /// A page is made: where it opens.
    fn made(&mut self) -> (f64, f64) {
        self.made += 1;
        self.at
    }

    /// The page is dropped, scrolled to `known` as last asked: what its
    /// answer, asked as it goes, is to be given with.
    fn dropped(&mut self, known: (f64, f64)) -> u64 {
        self.at = known;
        self.made
    }

    /// The page dropped when the count was `dropped` answered that it was
    /// scrolled to `at`: kept, unless a page has been made since.
    fn answered(&mut self, dropped: u64, at: (f64, f64)) {
        if dropped == self.made {
            self.at = at;
        }
    }
}

/// Where the PDF's viewer in `page` is, if it answers within a second.
async fn ask_place(page: &Entity<PageView>, cx: &mut gpui::AsyncApp) -> Option<String> {
    let answer = page.update(cx, |p, _| p.evaluate(crate::pdf::PLACE));
    let timer = cx.background_executor().timer(Duration::from_secs(1));
    match select(answer, timer).await {
        Either::Left((Ok(Ok(at)), _)) => crate::pdf::place(&at),
        _ => None,
    }
}

impl Focusable for FileView {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.focus(cx)
    }
}

impl Render for FileView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page = match (self.rendered, &self.diff, self.format) {
            _ if self.pdf.is_some() => self.viewer(window, cx),
            (Some(true), None, None) => self.page(window, cx),
            _ => None,
        };
        // Given the keys before its page was made, as when its tab is shown
        // again, the editor had them, and isn't drawn.
        if let Some(page) = &page
            && self.editor.read(cx).focus_handle(cx).is_focused(window)
        {
            window.focus(&page.read(cx).focus_handle(cx), cx);
        }
        if self.format == Some(gpui::ImageFormat::Svg) && self.rendered == Some(true) {
            self.svg_picture(cx);
        }
        let picture =
            (self.diff.is_none() && self.shows_picture()).then(|| self.picture_view(window, cx));
        let shows_picture = picture.is_some();
        let t = Theme::get(cx);
        let name = self.path.rsplit('/').next().unwrap_or("").to_string();
        let link = |id: &'static str| {
            div()
                .id(id)
                .cursor_pointer()
                .text_color(t.bright)
                .hover(|s| s.text_color(t.input))
        };
        let bar = |d: gpui::Div| {
            d.h(px(30.))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(14.))
                .px(px(12.))
                .border_b_1()
                .border_color(t.border)
                .text_size(px(12.))
        };
        let changed = self.disk.as_ref().map(|_| {
            bar(div())
                .bg(t.chrome)
                .text_color(t.input)
                .child("Changed on disk while you were editing.")
                .child(div().flex_1())
                .child(
                    link("conflict-diff")
                        .on_click(cx.listener(|v, _, _, cx| v.toggle_diff(cx)))
                        .child(if self.diff.is_some() {
                            "Hide diff"
                        } else {
                            "Show diff"
                        }),
                )
                .child(
                    link("conflict-reload")
                        .on_click(cx.listener(|v, _, _, cx| v.reload(cx)))
                        .child("Reload"),
                )
                .child(
                    link("conflict-keep")
                        .on_click(cx.listener(|v, _, _, cx| v.keep_mine(cx)))
                        .child("Keep mine"),
                )
        });
        // What the picture is: its size in pixels, once decoded, and bytes.
        let about = (self.picture.as_ref())
            .filter(|_| picture.is_some())
            .map(|p| {
                let bytes = human_bytes(p.image.bytes().len());
                match p.size() {
                    Some((w, h)) => format!(" · {w} × {h} · {bytes}"),
                    None => format!(" · {bytes}"),
                }
            })
            .unwrap_or_default();
        // One that can't be drawn has no size to zoom.
        let zooms = picture.is_some() && self.zoom.picture.is_some();
        let header = (self.rendered.is_some() || self.raster()).then(|| {
            bar(div())
                .bg(t.chrome)
                .text_color(t.muted)
                .relative()
                .child(
                    Clipped::new(format!("↻ live · {name}{about}"))
                        .el("file-about")
                        .flex_1(),
                )
                .children(zooms.then(|| self.zoom_chip(&t, cx)))
                .children(self.rendered.map(|rendered| {
                    let other = match self.format {
                        Some(_) => "Image",
                        None => "Rendered",
                    };
                    link("markdown-toggle")
                        .text_color(t.muted)
                        .on_click(cx.listener(|v, _, window, cx| {
                            v.rendered = v.rendered.map(|r| !r);
                            v.zoom_menu.close();
                            if v.rendered == Some(false) {
                                v.drop_find(cx);
                                v.discard_page(cx);
                            }
                            // The keys go with it: the page and its find
                            // box that had them are gone.
                            window.focus(&v.focus(cx), cx);
                            cx.notify();
                        }))
                        .child(if rendered { "Source" } else { other })
                }))
                .children(zooms.then(|| self.zoom_menu(&t, cx)).flatten())
        });
        let problem = self.error.clone().or(self.message.clone()).map(|text| {
            div()
                .px(px(12.))
                .py(px(6.))
                .flex_none()
                .text_size(px(12.))
                .text_color(t.deleted)
                .child(text)
        });
        let locked = self.locked(cx);
        self.refused &= locked;
        let refused = self.refused.then(|| {
            bar(div())
                .bg(t.chrome)
                .text_color(t.text)
                .child(
                    Clipped::new("Read only: nothing is written in the lookout's checkout.")
                        .el("file-locked")
                        .flex_1(),
                )
                .child(
                    link("locked-run")
                        .flex_none()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(LockedWanted::NewRun)))
                        .child("Edit it in a new run"),
                )
                .child(
                    link("locked-unlock")
                        .flex_none()
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(LockedWanted::Unlock)))
                        .child("Unlock…"),
                )
        });
        let editable = !locked && self.base.as_ref().is_some_and(|b| b.exact);
        let body = match (&self.diff, self.rendered) {
            (Some(rows), _) => {
                let rows = rows.clone();
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .font_family(crate::theme::mono())
                    .text_size(px(12.))
                    .child(
                        div()
                            .px(px(12.))
                            .py(px(4.))
                            .flex_none()
                            .text_color(t.muted)
                            .child("− yours   + on disk"),
                    )
                    .child(
                        uniform_list(
                            "conflict-rows",
                            rows.len(),
                            cx.processor(move |_, range: std::ops::Range<usize>, _, _| {
                                rows[range]
                                    .iter()
                                    .map(|(tag, text)| {
                                        let row = div().px(px(12.)).h(px(18.)).whitespace_nowrap();
                                        match tag {
                                            '@' => row.text_color(t.muted).child(text.clone()),
                                            '-' => row
                                                .bg(t.deleted_bg)
                                                .text_color(t.text)
                                                .child(format!("− {text}")),
                                            '+' => row
                                                .bg(t.added_bg)
                                                .text_color(t.text)
                                                .child(format!("+ {text}")),
                                            _ => row.text_color(t.muted).child(format!("  {text}")),
                                        }
                                    })
                                    .collect()
                            }),
                        )
                        .track_scroll(&self.diff_scroll)
                        .flex_1(),
                    )
                    .child(Scrollbar::vertical(&self.diff_scroll).id("conflict-scrollbar"))
                    .into_any_element()
            }
            (None, _) if picture.is_some() => picture.unwrap(),
            // The page's own background, before its view first draws.
            (None, rendered) if rendered == Some(true) || self.pdf.is_some() => {
                let markdown = self.pdf.is_none();
                let find = (markdown && self.find.read(cx).is_open()).then(|| {
                    // At the page's top right, as a page tab's.
                    div()
                        .absolute()
                        .top(px(4.))
                        .right(px(12.))
                        .child(self.find.clone())
                });
                (div().relative().flex_1().min_h_0().bg(t.bg))
                    .when(markdown, |d| {
                        d.capture_key_down(cx.listener(Self::rendered_key))
                    })
                    .children(page)
                    .children(find)
                    .into_any_element()
            }
            _ => div()
                .relative()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(self.source_find.clone())
                .child(
                    Editor::new(&self.editor)
                        .with_size(EDITOR_SIZE)
                        .bordered(false)
                        .readonly(!editable)
                        .flex_1(),
                )
                .child({
                    // Drawn after the editor, so it's laid out by then.
                    let (gutter, editor) = (self.gutter.clone(), self.editor.clone());
                    let view = cx.entity_id();
                    gpui::canvas(
                        move |area, _, cx| {
                            let measured = Gutter::measure(editor.read(cx), area);
                            let was = gutter.replace(measured);
                            // The find bar opening or closing moves the text
                            // area without changing this view: drawn again,
                            // the pinned lines move with it.
                            if was.map(|g| g.area) != measured.map(|g| g.area) {
                                cx.defer(move |cx| cx.notify(view));
                            }
                        },
                        |_, _, _, _| {},
                    )
                    .absolute()
                    .size_full()
                })
                .children(self.sticky_lines(&t, cx))
                .into_any_element(),
        };
        // Code's characters stay as typed: two characters stay two.
        div()
            .when(shows_picture, |d| {
                d.track_focus(&self.picture_focus)
                    .on_key_down(cx.listener(Self::picture_key))
            })
            .size_full()
            .flex()
            .flex_col()
            .font_features(gpui::FontFeatures::disable_ligatures())
            .key_context("FileView")
            .capture_key_down(cx.listener(Self::locked_key))
            .on_action(cx.listener(Self::save))
            .on_action(cx.listener(|_, _: &SaveAs, _, cx| cx.emit(SaveAsWanted)))
            .on_action(cx.listener(Self::find_action))
            .on_action(cx.listener(Self::replace_action))
            .on_action(cx.listener(|v, _: &FindNext, window, cx| v.find_next(true, window, cx)))
            .on_action(
                cx.listener(|v, _: &FindPrevious, window, cx| v.find_next(false, window, cx)),
            )
            .on_action(
                cx.listener(|v, _: &ReplaceNext, window, cx| v.replace_match(false, window, cx)),
            )
            .on_action(
                cx.listener(|v, _: &ReplaceAll, window, cx| v.replace_match(true, window, cx)),
            )
            .children(changed)
            .children(header)
            .children(refused)
            .children(problem)
            .child(body)
    }
}

/// `image` in all of `area` but its padding, scaled down to fit there, over
/// a checkerboard once it's decoded, to a size. `content` is what it's put in.
fn fitted(
    area: gpui::Stateful<gpui::Div>,
    decoded: Option<gpui::Size<gpui::DevicePixels>>,
    image: gpui::Img,
    content: gpui::Div,
) -> gpui::Div {
    // Placed over its box rather than in it: in it, the picture would take
    // its height from its width, whatever height it's given.
    let image = image
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .object_fit(gpui::ObjectFit::ScaleDown);
    div().relative().flex_1().min_h_0().flex().flex_col().child(
        area.child(
            content.size_full().p(px(PADDING)).child(
                div()
                    .relative()
                    .size_full()
                    .children(decoded.map(|d| checks(Some(d)).absolute().size_full()))
                    .child(image),
            ),
        ),
    )
}

/// `picture` at its zoom in `area`: centered while it's smaller than the tab,
/// scrolled both ways once larger. `content` is what it's put in, as wide and
/// tall as the area at least.
fn scrolled(
    area: gpui::Stateful<gpui::Div>,
    scroll: &ScrollHandle,
    picture: gpui::Div,
    content: gpui::Div,
) -> gpui::Div {
    div()
        .relative()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            // A row, so what's in it is as wide as the picture: in a block it
            // would be as wide as the tab, with nothing to scroll sideways.
            area.track_scroll(scroll)
                .overflow_scroll()
                .flex()
                .items_start()
                .child(
                    content
                        .flex_none()
                        .min_w_full()
                        .min_h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .p(px(PADDING))
                        .child(picture.flex_none()),
                ),
        )
        // Beside the picture rather than in it, so a click on it doesn't fit
        // the picture again.
        .child(Scrollbar::new(scroll).id("picture-scrollbar"))
}

/// A checkerboard under a picture, so what's transparent in it shows as
/// such: in GIMP's mid-tone grays, which dark and light pictures both stand
/// out on. Under the whole area, or, given the picture's decoded size, under
/// where GPUI draws it scaled down to fit.
fn checks(fit: Option<gpui::Size<gpui::DevicePixels>>) -> gpui::Canvas<()> {
    const SIDE: f32 = 12.;
    gpui::canvas(
        |_, _, _| {},
        move |area, _, window, _| {
            let bounds = match fit {
                Some(size) => gpui::ObjectFit::ScaleDown.get_bounds(area, size),
                None => area,
            };
            window.paint_quad(gpui::fill(bounds, gpui::rgb(0x999999)));
            let dark = gpui::rgb(0x666666);
            // Only what's in view: a picture zoomed in has far more squares.
            let seen = bounds.intersect(&window.content_mask().bounds);
            let squares = |from: gpui::Pixels, to: gpui::Pixels| {
                let at = |n: gpui::Pixels| (f32::from(n) / SIDE).max(0.);
                at(from).floor() as usize..at(to).ceil() as usize
            };
            let columns = squares(seen.left() - bounds.left(), seen.right() - bounds.left());
            for row in squares(seen.top() - bounds.top(), seen.bottom() - bounds.top()) {
                for column in columns.clone().filter(|c| c % 2 == row % 2) {
                    let origin =
                        bounds.origin + gpui::point(px(column as f32), px(row as f32)) * SIDE;
                    let square = gpui::Bounds::new(origin, gpui::size(px(SIDE), px(SIDE)));
                    window.paint_quad(gpui::fill(square.intersect(&bounds), dark));
                }
            }
        },
    )
}

/// Where the line numbers end, from `left`, the left of the editor's area
/// in the window: found by asking the editor what is under each point
/// across its gutter, as it lays the gutter's columns out on its own.
fn numbers_end(e: &EditorState, left: gpui::Pixels) -> Option<gpui::Pixels> {
    let bounds = e.input_bounds();
    let y = bounds.origin.y + bounds.size.height / 2.;
    let width = f32::from(e.line_number_width()) as i32;
    (0..width).rev().find_map(|x| {
        let x = bounds.origin.x + px(x as f32 + 0.5);
        let hit = e.hit_test(gpui::point(x, y))?;
        matches!(
            hit.area,
            InputHitArea::Gutter {
                column: Some(GutterColumn::LineNumbers),
                ..
            }
        )
        .then(|| x + px(0.5) - left)
    })
}

/// Applies the difference between the buffer and `new` as edits, one per
/// changed run of lines, as the second spike found: the syntax tree is
/// updated rather than rebuilt, so the unchanged text keeps its colors; the
/// selection moves with the text around it; and the view stays on the same
/// text when lines are added or removed above it.
fn apply_change(
    state: &mut EditorState,
    new: &str,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let old = state.value();
    let diff = similar::TextDiff::configure()
        .algorithm(similar::Algorithm::Myers)
        .timeout(std::time::Duration::from_millis(100))
        .diff_lines(old.as_str(), new);
    // Byte offset of the start of each line, and one past the end.
    fn starts(lines: &[&str]) -> Vec<usize> {
        let mut at = vec![0];
        for line in lines {
            at.push(at.last().unwrap() + line.len());
        }
        at
    }
    let old_at = starts(diff.old_slices());
    let new_at = starts(diff.new_slices());
    // (old byte range, new byte range, old lines, new lines) per change.
    let changes: Vec<_> = diff
        .ops()
        .iter()
        .filter(|op| op.tag() != similar::DiffTag::Equal)
        .map(|op| {
            let (o, n) = (op.old_range(), op.new_range());
            (
                old_at[o.start]..old_at[o.end],
                new_at[n.start]..new_at[n.end],
                o,
                n,
            )
        })
        .collect();
    if changes.is_empty() {
        return;
    }
    let selection = state.selected_range();
    let mut scroll = state.scroll_offset();
    let top_line = state.visible_row_range().map_or(0, |rows| rows.start);
    let line_height = state.line_height().unwrap_or_default();
    // Lines added or removed above the first visible line shift the view.
    let shift: isize = changes
        .iter()
        .filter(|(_, _, o, _)| o.end <= top_line)
        .map(|(_, _, o, n)| n.len() as isize - o.len() as isize)
        .sum();
    scroll.y -= line_height * shift as f32;
    // From the end, so the offsets of earlier changes stay valid.
    for (old_range, new_range, _, _) in changes.iter().rev() {
        state.set_selected_range(old_range.clone(), cx);
        state.replace(&new[new_range.clone()], window, cx);
    }
    let map = |at: usize| {
        let mut moved = at as isize;
        for (o, n, _, _) in &changes {
            if at >= o.end {
                moved += n.len() as isize - o.len() as isize;
            } else if at > o.start {
                return n.end;
            }
        }
        moved as usize
    };
    state.set_selected_range(map(selection.start)..map(selection.end), cx);
    state.set_scroll_offset(scroll, cx);
}

/// Whether the file at `path` is read as text, which can be saved as another
/// file: an image or a PDF has none, and would be saved empty.
pub fn has_text(path: &str) -> bool {
    let image = image_format(path).is_some_and(|f| f != gpui::ImageFormat::Svg);
    !image && !crate::pdf::is_pdf(path)
}

/// An image's format, from its name's extension: those GPUI draws.
fn image_format(path: &str) -> Option<gpui::ImageFormat> {
    use gpui::ImageFormat::*;
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.')?.1.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => Png,
        "jpg" | "jpeg" => Jpeg,
        "webp" => Webp,
        "gif" => Gif,
        "svg" => Svg,
        "bmp" => Bmp,
        "tif" | "tiff" => Tiff,
        "ico" => Ico,
        "pbm" | "pgm" | "ppm" | "pnm" => Pnm,
        _ => return None,
    })
}

/// A count of bytes, as people read it.
fn human_bytes(n: usize) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.0} KB", n as f64 / 1024.),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.),
    }
}

/// [`go_to_line`], once `editor` is laid out: a file just opened waits a
/// little for it. Looked at from a task, outside any update of the window,
/// which can't be reached from within one: a link is clicked inside one,
/// and a frame's callbacks run inside one.
fn go_to_when_laid_out(
    editor: Entity<EditorState>,
    window: AnyWindowHandle,
    spot: Spot,
    padding: f64,
    cx: &mut App,
) -> gpui::Task<()> {
    cx.spawn(async move |cx| {
        for _ in 0..20 {
            let done = cx.update_window(window, |_, window, cx| {
                let laid_out = editor.read(cx).line_height().is_some();
                if laid_out {
                    editor.update(cx, |e, cx| go_to_line(e, spot, padding, window, cx));
                }
                laid_out
            });
            if matches!(done, Ok(true)) {
                return;
            }
            cx.background_executor()
                .timer(std::time::Duration::from_millis(16))
                .await;
        }
    })
}

/// Puts the cursor on `spot`, and scrolls its line a quarter of the way
/// down, below the pinned lines; `padding` is how far below the top the
/// text starts. The cursor's own scroll only just shows
/// the line, at the bottom, and goes no further than the text last laid
/// out, which for a file just read is none of it: this scroll waits for the
/// next frame's layout.
fn go_to_line(
    e: &mut EditorState,
    spot: Spot,
    padding: f64,
    window: &mut Window,
    cx: &mut Context<EditorState>,
) {
    let line = spot.line.saturating_sub(1);
    let column = spot.column.saturating_sub(1);
    // Setting the cursor gives the editor the keys.
    let had_keys = window.focused(cx);
    e.set_cursor_position(Position::new(line, column), window, cx);
    if !spot.takes_keys {
        match had_keys {
            Some(focus) => window.focus(&focus, cx),
            None => window.blur(cx),
        }
    }
    let Some(height) = e.line_height().map(|h| f64::from(f32::from(h))) else {
        return;
    };
    let view = f64::from(f32::from(e.input_bounds().size.height));
    let above = (view / 4.).max(height * 6.).min(view / 2.);
    let row = e.display_map().buffer_line_to_display_row(line as usize) as f64;
    e.set_scroll_y_f64(-(row * height + padding - above).max(0.), cx);
}

/// The editor's language name for a file, from its extension.
fn language_for(path: &str) -> &'static str {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ext = name.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "rs" => "rust",
        "py" => "python",
        "js" | "mjs" | "cjs" => "javascript",
        "ts" => "typescript",
        "tsx" => "tsx",
        "json" => "json",
        "md" => "markdown",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "go" => "go",
        "sh" | "bash" => "bash",
        "c" | "h" => "c",
        "cpp" | "cc" | "hpp" => "cpp",
        "zig" => "zig",
        "html" => "html",
        "css" => "css",
        _ => "text",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_file_answers_the_keys_that_would_change_it() {
        let key = |k: &'static str| {
            let mut key = gpui::Keystroke::parse(k).unwrap();
            // As the platform fills it in, a Ctrl press's too on some.
            key.key_char = (key.key.len() == 1).then(|| key.key.clone());
            writes(&key)
        };
        for k in ["a", "shift-a", "backspace", "delete", "enter", "tab"] {
            assert!(key(k), "{k}");
        }
        for k in ["ctrl-c", "ctrl-f", "escape", "down", "home"] {
            assert!(!key(k), "{k}");
        }
    }

    fn spot(line: u32) -> Spot {
        Spot {
            line,
            column: 1,
            takes_keys: true,
        }
    }

    /// An editor drawn in a window 600 pixels high, with `lines` lines.
    struct Shown(Entity<EditorState>);

    impl Render for Shown {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let editor = Editor::new(&self.0).with_size(EDITOR_SIZE);
            (div().size_full().flex().flex_col()).child(editor.bordered(false).flex_1())
        }
    }

    fn shown(cx: &mut gpui::TestAppContext) -> (Entity<EditorState>, &mut gpui::VisualTestContext) {
        cx.update(gpui_kit::init);
        let editor = std::cell::RefCell::new(None);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let state = cx.new(|cx| {
                let state = EditorState::new(window, cx);
                state.line_number(true).searchable(true)
            });
            *editor.borrow_mut() = Some(state.clone());
            let view = cx.new(|_| Shown(state));
            gpui_kit::base::Root::new(view, window, cx)
        });
        cx.simulate_resize(gpui::size(px(800.), px(600.)));
        cx.run_until_parked();
        (editor.into_inner().unwrap(), cx)
    }

    /// A rendered page dropped and made again opens where the one before
    /// was scrolled, as it answered when dropped; an answer that comes
    /// after the next is made moves nothing.
    #[test]
    fn a_page_made_again_opens_where_it_was_scrolled() {
        let mut scroll = PageScroll::default();
        assert_eq!(scroll.made(), (0., 0.));
        let dropped = scroll.dropped((0., 1200.));
        assert_eq!(scroll.made(), (0., 1200.), "as last asked");

        let dropped_again = scroll.dropped((0., 1400.));
        assert_ne!(dropped, dropped_again);
        scroll.answered(dropped_again, (0., 1460.));
        assert_eq!(scroll.made(), (0., 1460.), "as it answered when dropped");

        let late = scroll.dropped((0., 300.));
        scroll.made();
        scroll.answered(late, (0., 900.));
        assert_eq!(scroll.at, (0., 300.), "moved by a late answer");
    }

    /// A picture at its own size, in a tab 400 by 300, with where it was
    /// drawn.
    struct AtSize {
        image: std::sync::Arc<gpui::Image>,
        size: gpui::Size<gpui::Pixels>,
        zoom: Zoom,
        drawn: Drawn,
    }

    type Drawn = std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>;

    impl Render for AtSize {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let drawn = self.drawn.clone();
            let area = div().id("picture").flex_1().min_h_0();
            let zoom = self.zoom.own().unwrap_or(1.);
            let picture = div()
                .relative()
                .w(self.size.width * zoom)
                .h(self.size.height * zoom)
                .child(
                    gpui::canvas(|_, _, _| {}, move |at, _, _, _| drawn.set(at))
                        .absolute()
                        .size_full(),
                )
                .child(gpui::img(self.image.clone()).size_full());
            let zooms = zoom::zooms(div(), |v: &mut Self| &mut v.zoom, cx);
            div().size_full().flex().flex_col().child(scrolled(
                area,
                &self.zoom.scroll,
                picture,
                zooms,
            ))
        }
    }

    fn svg(width: u32, height: u32) -> std::sync::Arc<gpui::Image> {
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}"/>"#
        );
        let bytes = svg.into_bytes();
        std::sync::Arc::new(gpui::Image::from_bytes(gpui::ImageFormat::Svg, bytes))
    }

    fn at_size(
        cx: &mut gpui::TestAppContext,
        (width, height): (u32, u32),
    ) -> (ScrollHandle, Drawn, &mut gpui::VisualTestContext) {
        cx.update(gpui_kit::init);
        let image = svg(width, height);
        let size = gpui::size(px(width as f32), px(height as f32));
        let tab = gpui::size(px(400.), px(300.));
        let mut zoom = Zoom::default();
        zoom.picture = Some(size);
        zoom.tab.set(gpui::Bounds::new(gpui::Point::default(), tab));
        zoom.set(Some(1.), Some(gpui::Point::default()));
        zoom.scroll.set_offset(gpui::Point::default());
        let (scroll, drawn) = (zoom.scroll.clone(), Drawn::default());
        let at = drawn.clone();
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| AtSize {
                image,
                size,
                zoom,
                drawn: at,
            });
            gpui_kit::base::Root::new(view, window, cx)
        });
        cx.simulate_resize(tab);
        cx.run_until_parked();
        (scroll, drawn, cx)
    }

    #[gpui::test]
    fn a_picture_larger_than_the_tab_scrolls_both_ways(cx: &mut gpui::TestAppContext) {
        let (scroll, drawn, cx) = at_size(cx, (1000, 800));
        let (tab, padding) = (gpui::point(px(400.), px(300.)), px(24.));
        let size = drawn.get().size;
        assert!(size.width > tab.x && size.height > tab.y, "{size:?}");
        let past = gpui::point(size.width + padding, size.height + padding) - tab;
        assert_eq!(scroll.max_offset(), past);

        cx.simulate_event(gpui::ScrollEvent {
            position: gpui::point(px(200.), px(150.)),
            delta: gpui::ScrollDelta::Pixels(gpui::point(px(-90.), px(0.))),
            ..Default::default()
        });
        assert_eq!(scroll.offset(), gpui::point(px(-90.), px(0.)));

        // As a picture shown again is put back where it was.
        let kept = gpui::point(px(-120.), px(-70.));
        scroll.set_offset(kept);
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        assert_eq!(scroll.offset(), kept);
        assert_eq!(drawn.get().origin, kept + gpui::point(px(12.), px(12.)));
    }

    /// Where a point of the window is on the picture, from 0 to 1.
    fn part(drawn: &Drawn, at: gpui::Point<gpui::Pixels>) -> (f32, f32) {
        let (from, size) = (at - drawn.get().origin, drawn.get().size);
        let part = |n: gpui::Pixels, of: gpui::Pixels| (n / of * 1000.).round() / 1000.;
        (part(from.x, size.width), part(from.y, size.height))
    }

    #[gpui::test]
    fn ctrl_and_the_wheel_zoom_around_the_pointer_and_dont_scroll(cx: &mut gpui::TestAppContext) {
        let (scroll, drawn, cx) = at_size(cx, (1000, 800));
        scroll.set_offset(gpui::point(px(-300.), px(-200.)));
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let (at, before) = (gpui::point(px(250.), px(100.)), drawn.get());
        let held = part(&drawn, at);
        let turn = |modifiers, cx: &mut gpui::VisualTestContext| {
            cx.simulate_event(gpui::ScrollEvent {
                position: at,
                delta: gpui::ScrollDelta::Lines(gpui::point(0., 3.)),
                modifiers,
                ..Default::default()
            });
            cx.run_until_parked();
        };
        let ctrl = cx.update(|_, cx| gpui::Modifiers::secondary_key(cx));
        turn(ctrl, cx);
        assert!(drawn.get().size.width > before.size.width * 1.2);
        assert_eq!(part(&drawn, at), held);

        // Without it, the wheel scrolls.
        let zoomed = drawn.get();
        turn(gpui::Modifiers::default(), cx);
        assert_eq!(drawn.get().size, zoomed.size);
        assert!(drawn.get().origin.y > zoomed.origin.y);
    }

    #[gpui::test]
    fn a_pinch_zooms_around_the_fingers(cx: &mut gpui::TestAppContext) {
        let (_, drawn, cx) = at_size(cx, (1000, 800));
        let (at, before) = (gpui::point(px(250.), px(100.)), drawn.get());
        let held = part(&drawn, at);
        for (delta, phase) in [
            (0., gpui::TouchPhase::Started),
            (0.5, gpui::TouchPhase::Moved),
            (0.5, gpui::TouchPhase::Moved),
            (0., gpui::TouchPhase::Ended),
        ] {
            cx.simulate_event(gpui::PinchEvent {
                position: at,
                delta,
                phase,
                ..Default::default()
            });
            cx.run_until_parked();
        }
        assert_eq!(drawn.get().size, before.size.map(|n| n * 2.));
        assert_eq!(part(&drawn, at), held);
    }

    /// A picture fitted to a tab 400 by 300.
    struct Fitted(std::sync::Arc<gpui::Image>);

    impl Render for Fitted {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let image = gpui::img(self.0.clone()).debug_selector(|| "image".into());
            let area = div().id("picture").flex_1().min_h_0();
            let view = fitted(area, None, image, div());
            // In as many boxes as the app has it in.
            let tab = div()
                .size_full()
                .child(div().size_full().flex().flex_col().child(view));
            let run = (div().flex_1().min_w_0().flex().flex_col())
                .child(div().flex_1().min_h_0().child(tab));
            let body = div().flex_1().min_h_0().flex().child(run);
            div().size_full().flex().flex_col().child(body)
        }
    }

    #[gpui::test]
    fn a_fitted_picture_has_the_tab_but_its_padding(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_kit::init);
        for (width, height) in [(1000, 800), (1000, 40), (40, 1000)] {
            let image = svg(width, height);
            let (_, cx) = cx.add_window_view(|window, cx| {
                let view = cx.new(|_| Fitted(image));
                gpui_kit::base::Root::new(view, window, cx)
            });
            cx.simulate_resize(gpui::size(px(400.), px(300.)));
            cx.run_until_parked();
            let room = gpui::Bounds::new(
                gpui::point(px(12.), px(12.)),
                gpui::size(px(376.), px(276.)),
            );
            assert_eq!(cx.debug_bounds("image"), Some(room), "{width} by {height}");
        }
    }

    #[gpui::test]
    fn a_picture_wide_but_low_scrolls_sideways_only(cx: &mut gpui::TestAppContext) {
        let (scroll, drawn, _) = at_size(cx, (1000, 40));
        assert!(scroll.max_offset().x > px(0.));
        assert_eq!(scroll.max_offset().y, px(0.));
        assert_eq!(drawn.get().center().y, px(150.));
    }

    #[gpui::test]
    fn a_picture_smaller_than_the_tab_is_centered(cx: &mut gpui::TestAppContext) {
        let (scroll, drawn, _) = at_size(cx, (100, 40));
        assert_eq!(scroll.max_offset(), gpui::Point::default());
        assert_eq!(drawn.get().center(), gpui::point(px(200.), px(150.)));
    }

    fn text(lines: usize) -> String {
        (1..=lines).map(|i| format!("line {i}\n")).collect()
    }

    /// Where line `line`, from 0, is drawn, in lines from the top.
    fn drawn_at(
        editor: &Entity<EditorState>,
        line: usize,
        cx: &mut gpui::VisualTestContext,
    ) -> f64 {
        editor.read_with(cx, |e, _| {
            let height = f64::from(f32::from(e.line_height().unwrap()));
            line as f64 - (-e.scroll_y_f64()) / height
        })
    }

    /// A file just read: the text and the jump in one go, before the editor
    /// has laid the text out. The line was left off screen.
    #[gpui::test]
    fn goes_to_a_line_in_a_file_just_read(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = shown(cx);
        cx.update(|window, cx| {
            editor.update(cx, |e, cx| {
                e.set_value(text(500), window, cx);
                go_to_line(e, spot(300), 0., window, cx);
            })
        });
        cx.run_until_parked();
        assert_eq!(editor.read_with(cx, |e, _| e.cursor_position().line), 299);
        let at = drawn_at(&editor, 299, cx);
        assert!((5.0..12.0).contains(&at), "line 300 drawn {at} lines down");
    }

    /// A file read before its editor was ever drawn, as a file tab opened
    /// from a link can be: the jump waits for the first layout, from inside
    /// the window's update, as frames run.
    #[gpui::test]
    fn goes_to_a_line_once_the_editor_is_first_drawn(cx: &mut gpui::TestAppContext) {
        cx.update(gpui_kit::init);
        let shown = std::cell::RefCell::new(None);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| Later(None));
            *shown.borrow_mut() = Some(view.clone());
            gpui_kit::base::Root::new(view, window, cx)
        });
        cx.simulate_resize(gpui::size(px(800.), px(600.)));
        cx.run_until_parked();
        let shown = shown.into_inner().unwrap();
        let (editor, _going) = cx.update(|window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).line_number(true));
            editor.update(cx, |e, cx| e.set_value(text(500), window, cx));
            assert!(editor.read(cx).line_height().is_none());
            let handle = window.window_handle();
            let going = go_to_when_laid_out(editor.clone(), handle, spot(300), 0., cx);
            (editor, going)
        });
        cx.run_until_parked();
        assert_eq!(editor.read_with(cx, |e, _| e.cursor_position().line), 0);
        shown.update(cx, |s, cx| {
            s.0 = Some(editor.clone());
            cx.notify();
        });
        cx.run_until_parked();
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(16));
        cx.run_until_parked();
        assert_eq!(editor.read_with(cx, |e, _| e.cursor_position().line), 299);
        let at = drawn_at(&editor, 299, cx);
        assert!((5.0..12.0).contains(&at), "line 300 drawn {at} lines down");
    }

    /// A window that shows an editor only once given one.
    struct Later(Option<Entity<EditorState>>);

    impl Render for Later {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .children(self.0.as_ref().map(|e| Editor::new(e).size_full()))
        }
    }

    /// A file open already: the line goes near the top, not to the bottom
    /// edge, as the cursor's own scroll leaves it.
    #[gpui::test]
    fn a_line_goes_near_the_top(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = shown(cx);
        cx.update(|window, cx| editor.update(cx, |e, cx| e.set_value(text(500), window, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| editor.update(cx, |e, cx| go_to_line(e, spot(60), 0., window, cx)));
        cx.run_until_parked();
        let at = drawn_at(&editor, 59, cx);
        assert!((5.0..12.0).contains(&at), "line 60 drawn {at} lines down");
        // Near the start, it stays where it is.
        cx.update(|window, cx| editor.update(cx, |e, cx| go_to_line(e, spot(3), 0., window, cx)));
        cx.run_until_parked();
        assert_eq!(drawn_at(&editor, 2, cx), 2.);
    }

    /// The pinned lines are drawn from the top of what the editor paints its
    /// text in, its padding included, so no text shows over them; and under
    /// the find bar, while it's open.
    #[gpui::test]
    fn the_pinned_lines_leave_no_text_over_them(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = shown(cx);
        cx.update(|window, cx| editor.update(cx, |e, cx| e.set_value(text(500), window, cx)));
        cx.run_until_parked();
        let window = gpui::Bounds::new(gpui::Point::default(), gpui::size(px(800.), px(600.)));
        let measured = |cx: &mut gpui::VisualTestContext| {
            editor.read_with(cx, |e, _| {
                let gutter = Gutter::measure(e, window).unwrap();
                // Whether the editor's text can be at `y`.
                let text_at = |y| e.hit_test(gpui::point(px(400.), y)).is_some();
                assert!(text_at(gutter.area + px(0.5)), "pinned under the top");
                assert!(
                    !text_at(gutter.area - px(0.5)),
                    "text over the pinned lines"
                );
                gutter
            })
        };
        let closed = measured(cx);
        assert_eq!(closed.area, px(0.));
        assert!(closed.top > px(0.), "no padding");

        // Scrolled as for a pinned line, a line is drawn in its place.
        editor.update(cx, |e, cx| {
            let height = f64::from(f32::from(e.line_height().unwrap()));
            e.set_scroll_y_f64(-(100. * height + f64::from(f32::from(closed.top))), cx);
        });
        cx.run_until_parked();
        let line = editor.read_with(cx, |e, _| e.row_bounds(100).unwrap());
        assert!((line.origin.y - closed.area).abs() < px(0.1), "{line:?}");

        editor.update(cx, |e, cx| e.open_search(false, cx));
        cx.run_until_parked();
        let open = measured(cx);
        assert!(open.area > px(20.), "over the find bar: {:?}", open.area);
        assert_eq!(open.top, closed.top);

        // A line gone to is below them, however many there are.
        let padding = f64::from(f32::from(open.top));
        cx.update(|window, cx| {
            editor.update(cx, |e, cx| go_to_line(e, spot(300), padding, window, cx))
        });
        cx.run_until_parked();
        let (line, height) = editor.read_with(cx, |e, _| {
            (e.row_bounds(299).unwrap(), e.line_height().unwrap())
        });
        let pinned = open.area + height * crate::sticky::MOST as f32;
        assert!(line.origin.y >= pinned, "{line:?} under the pinned lines");
    }

    /// A file an agent opens at a line: what the user is typing elsewhere
    /// doesn't go into it.
    #[gpui::test]
    fn a_line_leaves_the_keys_where_they_were_unless_it_takes_them(cx: &mut gpui::TestAppContext) {
        let (editor, cx) = shown(cx);
        cx.update(|window, cx| editor.update(cx, |e, cx| e.set_value(text(500), window, cx)));
        cx.run_until_parked();
        cx.update(|window, cx| {
            let elsewhere = cx.focus_handle();
            window.focus(&elsewhere, cx);
            let quiet = Spot {
                takes_keys: false,
                ..spot(60)
            };
            editor.update(cx, |e, cx| go_to_line(e, quiet, 0., window, cx));
            assert_eq!(editor.read(cx).cursor_position().line, 59);
            assert!(elsewhere.is_focused(window));
            editor.update(cx, |e, cx| go_to_line(e, spot(60), 0., window, cx));
            assert!(editor.read(cx).focus_handle(cx).is_focused(window));
        });
    }

    #[test]
    fn a_file_is_first_shown_as_the_best_the_app_has() {
        use ShownAs::*;
        for (path, shown) in [
            ("/w/shot.PNG", Picture),
            ("/w/logo.svg", Picture),
            ("/w/spec.pdf", Pdf),
            ("/w/plan.md", Markdown),
            ("/w/main.rs", Source),
            // A type it doesn't know is text, until it proves binary.
            ("/w/part.scad", Source),
            ("/w/Makefile", Source),
        ] {
            assert_eq!(ShownAs::at_first(path), shown, "{path}");
        }
    }

    #[test]
    fn images_are_known_by_their_extension() {
        use gpui::ImageFormat::*;
        assert_eq!(image_format("/w/shot.PNG"), Some(Png));
        assert_eq!(image_format("/w/logo.svg"), Some(Svg));
        assert_eq!(image_format("/w/a.jpeg"), Some(Jpeg));
        assert_eq!(image_format("/w/png"), None);
        assert_eq!(image_format("/w/main.rs"), None);
        assert!(!has_text("/w/shot.PNG") && !has_text("/w/report.pdf"));
        assert!(has_text("/w/logo.svg") && has_text("/w/main.rs") && has_text(""));
        assert_eq!(human_bytes(512), "512 B");
        assert_eq!(human_bytes(250_000), "244 KB");
        assert_eq!(human_bytes(3 << 20), "3.0 MB");
    }

    #[test]
    fn a_conflict_shows_yours_against_the_disk() {
        let mine = "a\nb\nmine\nc\n";
        let theirs = "a\nb\ntheirs\nc\nd\n";
        let rows = diff_lines(mine, theirs);
        assert_eq!(rows[0], ('@', "line 1".into()));
        assert!(rows.contains(&('-', "mine".into())));
        assert!(rows.contains(&('+', "theirs".into())));
        assert!(rows.contains(&('+', "d".into())));
        assert!(diff_lines(mine, mine).is_empty());
    }
}

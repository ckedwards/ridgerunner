//! The messages between the app and its Ladybird host (`zgx-ladybird-host`),
//! over one stream socket; the host's `engine/host/Protocol.h` is this file's
//! twin. Copied from zgx (`crates/zgx-desktop/src/native_host/ladybird/`),
//! MIT, like the host; see `engine/README.md`.
//!
//! A message is a little-endian `u32` length (of what follows), a `u8` kind
//! and its fields: integers and floats as themselves, strings as a `u32` byte
//! count and UTF-8. A message carrying a file descriptor (`Store`) sends it
//! with its first byte (`SCM_RIGHTS`).

/// What zgx asks of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
#[allow(dead_code)]
pub(crate) enum ToHost {
    CreateView = 1,
    CloseView = 2,
    LoadUrl = 3,
    LoadHtml = 4,
    Reload = 5,
    Stop = 6,
    Traverse = 7,
    Resize = 8,
    Mouse = 9,
    Wheel = 10,
    Key = 11,
    Focus = 12,
    Done = 13,
    Zoom = 14,
    RunScript = 15,
    ImeMark = 16,
    ImeCommit = 17,
    ImeUnmark = 18,
    Visible = 19,
    Snapshot = 20,
    ReloadIgnoringCache = 21,
    Edit = 22,
    ClipboardData = 23,
    /// Added for Ridgerunner: answers to Ladybird's passkey prompts.
    PasskeyChoice = 24,
    Pin = 25,
    SecurityKeyCancel = 26,
    /// Added for Ridgerunner: the color scheme pages are told, for all.
    ColorScheme = 27,
    /// Added for Ridgerunner: a script to evaluate in the page, answered by
    /// `FromHost::Evaluated`, for the agent to read the run's pages.
    Evaluate = 28,
    /// Added for Ridgerunner: find in page, through Ladybird's: a query,
    /// the next or previous match, or done. Answered by `FromHost::Found`.
    Find = 29,
    /// Added for Ridgerunner: mute or unmute the page, through Ladybird's
    /// own per-tab mute, which the page can't tell.
    Mute = 30,
    /// Added for Ridgerunner: cookies for the jar every page uses, for a
    /// cookie handoff: a `u32` count, then each one's URL and `Set-Cookie`
    /// line. To no view in particular.
    SetCookies = 31,
    /// Added for Ridgerunner: one cookie's value, by a request id, URL and
    /// name, answered by `FromHost::Cookie`. To no view in particular.
    GetCookie = 32,
    /// Added for Ridgerunner: shows the page's source in its place, as a new
    /// entry in its history, whose address is `view-source:` and the page's,
    /// and whose title is the page's.
    Source = 33,
    /// Added for Ridgerunner: whether the app takes the page's console: what
    /// it logged before first, then each line as it comes
    /// (`FromHost::Console`), for each page it goes on to load.
    Console = 34,
    /// Added for Ridgerunner: closes the page's dialog (`FromHost::Dialog`),
    /// with OK or Cancel; nothing if none is open.
    DialogAnswer = 35,
}

/// A message to the host, written field by field.
pub(crate) struct Message(Vec<u8>);
impl Message {
    pub(crate) fn new(kind: ToHost, view: u64) -> Self {
        let mut bytes = Vec::with_capacity(32);
        bytes.extend_from_slice(&[0; 4]);
        bytes.push(kind as u8);
        bytes.extend_from_slice(&view.to_le_bytes());
        Self(bytes)
    }
    pub(crate) fn u8(mut self, value: u8) -> Self {
        self.0.push(value);
        self
    }
    pub(crate) fn u32(mut self, value: u32) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }
    pub(crate) fn u64(mut self, value: u64) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }
    pub(crate) fn i32(mut self, value: i32) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }
    pub(crate) fn f64(mut self, value: f64) -> Self {
        self.0.extend_from_slice(&value.to_le_bytes());
        self
    }
    pub(crate) fn str(mut self, value: &str) -> Self {
        self.0
            .extend_from_slice(&(value.len() as u32).to_le_bytes());
        self.0.extend_from_slice(value.as_bytes());
        self
    }
    /// The message's bytes, its length filled in.
    pub(crate) fn finish(mut self) -> Vec<u8> {
        let length = (self.0.len() - 4) as u32;
        self.0[..4].copy_from_slice(&length.to_le_bytes());
        self.0
    }
}

/// What the host tells zgx.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FromHost {
    Ready,
    /// A backing store of the view's (its descriptor came with it).
    Store {
        view: u64,
        id: i32,
        width: u32,
        height: u32,
        pitch: u32,
        format: u8,
        premultiplied: bool,
        size: u64,
    },
    /// Backing stores of the view's that Ladybird let go of for good: a
    /// store sent later under one of these ids is a new one.
    Retire {
        view: u64,
        ids: Vec<i32>,
    },
    /// Whether the page is playing sound, muted or not; it stays true a few
    /// seconds after the sound stops.
    Audible {
        view: u64,
        audible: bool,
    },
    /// The backing store `id` shows the view's new frame, changed in `damage`
    /// from the one before.
    Present {
        view: u64,
        id: i32,
        damage: (i32, i32, i32, i32),
        width: u32,
        height: u32,
        scale: f64,
    },
    Title {
        view: u64,
        title: String,
    },
    Url {
        view: u64,
        url: String,
    },
    Loading {
        view: u64,
        loading: bool,
    },
    LoadFinished {
        view: u64,
        url: String,
    },
    History {
        view: u64,
        back: bool,
        forward: bool,
    },
    Cursor {
        view: u64,
        cursor: u8,
    },
    /// The page opened a window, which is given its address here; `popup`
    /// if it was a pop-up that could talk to the page.
    NewWindow {
        view: u64,
        url: String,
        popup: bool,
    },
    /// The page opened a window that has no address to show it by. It can
    /// still be given one, told by `NewWindow`.
    WindowUnshown {
        view: u64,
    },
    /// A download of the page's was refused, as pages can't download: its
    /// address, or none where that alone wouldn't get it again.
    DownloadRefused {
        view: u64,
        url: Option<String>,
    },
    /// WebContent ended: 0 crashed, 1 out of memory, 2 killed.
    Crashed {
        view: u64,
        reason: u8,
    },
    /// A page copied: the app's clipboard takes it.
    ClipboardWrite {
        text: String,
        html: String,
    },
    /// The page's icon: width, height, pitch, format, premultiplied and its
    /// bytes, or none.
    Favicon {
        view: u64,
        image: Option<(u32, u32, u32, u8, bool, Vec<u8>)>,
    },
    /// A page pastes: the app answers `request` with its clipboard
    /// (`ToHost::ClipboardData`).
    ClipboardRead {
        request: u64,
    },
    /// Added for Ridgerunner, from here: Ladybird's passkey prompts. Choose one
    /// of `options` for `rp_id`, answered by `ToHost::PasskeyChoice`.
    PasskeyChoice {
        view: u64,
        request: u64,
        kind: u8,
        rp_id: String,
        options: Vec<String>,
    },
    /// A PIN, answered by `ToHost::Pin`.
    Pin {
        view: u64,
        request: u64,
        reason: u8,
        rp_id: String,
    },
    /// Touch a security key or use a phone, until dismissed; the answer is
    /// only a cancel, `ToHost::SecurityKeyCancel`.
    SecurityKeyPrompt {
        view: u64,
        request: u64,
        kind: u8,
        rp_id: String,
    },
    PasskeyMessage {
        view: u64,
        message: u8,
        rp_id: String,
    },
    /// Take away the open prompt, unanswered.
    PasskeyDismiss {
        view: u64,
    },
    Editing {
        view: u64,
        editing: bool,
    },
    /// The link under the pointer; empty off links.
    LinkHovered {
        view: u64,
        url: String,
    },
    /// The page's theme color, or none.
    ThemeColor {
        view: u64,
        color: Option<(u8, u8, u8, u8)>,
    },
    /// An evaluation asked for (`ToHost::Evaluate`): the string the script
    /// gave, or what it gave instead.
    Evaluated {
        view: u64,
        request: u64,
        result: Result<String, String>,
    },
    /// Where a find is (`ToHost::Find`): the current match's index from 0,
    /// and the count, once known.
    Found {
        view: u64,
        current: u64,
        total: Option<u64>,
    },
    /// A snapshot asked for (`ToHost::Snapshot`): its buffer (whose
    /// descriptor came with it), or none.
    Snapshot {
        view: u64,
        request: u64,
        image: Option<SnapshotImage>,
    },
    /// A top-level navigation began, for the address it was asked for,
    /// before any redirect.
    LoadStart {
        view: u64,
        url: String,
    },
    /// A cookie asked for (`ToHost::GetCookie`): its value, if the jar has it.
    Cookie {
        request: u64,
        value: Option<String>,
    },
    /// A right click in the page that the page didn't take for itself, for
    /// the app's menu: where, in the view's device pixels.
    ContextMenu {
        view: u64,
        at: (i32, i32),
    },
    /// What the page logged to its console, while the app takes it
    /// (`ToHost::Console`): the level, and the values, a JSON array of them
    /// as Ladybird describes them to developer tools (`console::line`).
    Console {
        view: u64,
        level: String,
        values: String,
    },
    /// The page waits on a dialog, 0 an `alert`, 1 a `confirm` or 2 a
    /// `prompt`, until the app answers it (`ToHost::DialogAnswer`).
    Dialog {
        view: u64,
        kind: u8,
        text: String,
    },
}

impl FromHost {
    /// The page it is about; none for what belongs to the whole host.
    pub(crate) fn view(&self) -> Option<u64> {
        use FromHost::*;
        match self {
            Ready | ClipboardWrite { .. } | ClipboardRead { .. } | Cookie { .. } => None,
            Store { view, .. }
            | Retire { view, .. }
            | Audible { view, .. }
            | Present { view, .. }
            | Title { view, .. }
            | Url { view, .. }
            | Loading { view, .. }
            | LoadFinished { view, .. }
            | History { view, .. }
            | Cursor { view, .. }
            | NewWindow { view, .. }
            | WindowUnshown { view }
            | DownloadRefused { view, .. }
            | Crashed { view, .. }
            | Favicon { view, .. }
            | PasskeyChoice { view, .. }
            | Pin { view, .. }
            | SecurityKeyPrompt { view, .. }
            | PasskeyMessage { view, .. }
            | PasskeyDismiss { view, .. }
            | Editing { view, .. }
            | LinkHovered { view, .. }
            | ThemeColor { view, .. }
            | Evaluated { view, .. }
            | Found { view, .. }
            | LoadStart { view, .. }
            | ContextMenu { view, .. }
            | Console { view, .. }
            | Dialog { view, .. }
            | Snapshot { view, .. } => Some(*view),
        }
    }
}

/// A snapshot's shared buffer, as the host describes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SnapshotImage {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) pitch: u32,
    pub(crate) format: u8,
    pub(crate) premultiplied: bool,
    pub(crate) size: u64,
}

struct Fields<'a>(&'a [u8]);
impl Fields<'_> {
    fn take<const N: usize>(&mut self) -> Option<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>()?;
        self.0 = rest;
        Some(*head)
    }
    fn u8(&mut self) -> Option<u8> {
        self.take::<1>().map(|b| b[0])
    }
    fn u32(&mut self) -> Option<u32> {
        self.take().map(u32::from_le_bytes)
    }
    fn i32(&mut self) -> Option<i32> {
        self.take().map(i32::from_le_bytes)
    }
    fn u64(&mut self) -> Option<u64> {
        self.take().map(u64::from_le_bytes)
    }
    fn f64(&mut self) -> Option<f64> {
        self.take().map(f64::from_le_bytes)
    }
    fn bytes(&mut self, length: usize) -> Option<Vec<u8>> {
        if self.0.len() < length {
            return None;
        }
        let (bytes, rest) = self.0.split_at(length);
        self.0 = rest;
        Some(bytes.to_vec())
    }
    fn str(&mut self) -> Option<String> {
        let length = self.u32()? as usize;
        if self.0.len() < length {
            return None;
        }
        let (text, rest) = self.0.split_at(length);
        self.0 = rest;
        Some(String::from_utf8_lossy(text).into_owned())
    }
}

/// The message of `kind` with `fields`; `None` for one this zgx doesn't know
/// or a malformed one (which the reader skips).
pub(crate) fn parse(kind: u8, fields: &[u8]) -> Option<FromHost> {
    let mut f = Fields(fields);
    if kind == 101 {
        return Some(FromHost::Ready);
    }
    let view = f.u64()?;
    Some(match kind {
        102 => FromHost::Store {
            view,
            id: f.i32()?,
            width: f.u32()?,
            height: f.u32()?,
            pitch: f.u32()?,
            format: f.u8()?,
            premultiplied: f.u8()? != 0,
            size: f.u64()?,
        },
        103 => FromHost::Present {
            view,
            id: f.i32()?,
            damage: (f.i32()?, f.i32()?, f.i32()?, f.i32()?),
            width: f.u32()?,
            height: f.u32()?,
            scale: f.f64()?,
        },
        104 => FromHost::Title {
            view,
            title: f.str()?,
        },
        105 => FromHost::Url {
            view,
            url: f.str()?,
        },
        106 => FromHost::Loading {
            view,
            loading: f.u8()? != 0,
        },
        107 => FromHost::LoadFinished {
            view,
            url: f.str()?,
        },
        108 => FromHost::History {
            view,
            back: f.u8()? != 0,
            forward: f.u8()? != 0,
        },
        109 => FromHost::Cursor {
            view,
            cursor: f.u8()?,
        },
        110 => FromHost::NewWindow {
            view,
            url: f.str()?,
            popup: f.u8()? != 0,
        },
        128 => FromHost::WindowUnshown { view },
        131 => FromHost::DownloadRefused {
            view,
            url: Some(f.str()?).filter(|url| !url.is_empty()),
        },
        111 => FromHost::Crashed {
            view,
            reason: f.u8().unwrap_or(0),
        },
        116 => FromHost::ClipboardWrite {
            text: f.str()?,
            html: f.str()?,
        },
        117 => FromHost::ClipboardRead { request: f.u64()? },
        119 => {
            let (request, kind, rp_id) = (f.u64()?, f.u8()?, f.str()?);
            let count = f.u32()?;
            let options = (0..count).map(|_| f.str()).collect::<Option<_>>()?;
            FromHost::PasskeyChoice {
                view,
                request,
                kind,
                rp_id,
                options,
            }
        }
        120 => FromHost::Pin {
            view,
            request: f.u64()?,
            reason: f.u8()?,
            rp_id: f.str()?,
        },
        121 => FromHost::SecurityKeyPrompt {
            view,
            request: f.u64()?,
            kind: f.u8()?,
            rp_id: f.str()?,
        },
        122 => FromHost::PasskeyMessage {
            view,
            message: f.u8()?,
            rp_id: f.str()?,
        },
        123 => FromHost::PasskeyDismiss { view },
        118 => FromHost::Favicon {
            view,
            image: if f.u8()? != 0 {
                let (width, height, pitch, format, premultiplied) =
                    (f.u32()?, f.u32()?, f.u32()?, f.u8()?, f.u8()? != 0);
                let length = f.u32()? as usize;
                let bytes = f.bytes(length)?;
                Some((width, height, pitch, format, premultiplied, bytes))
            } else {
                None
            },
        },
        112 => FromHost::Editing {
            view,
            editing: f.u8()? != 0,
        },
        115 => {
            let request = f.u64()?;
            let image = if f.u8()? != 0 {
                Some(SnapshotImage {
                    width: f.u32()?,
                    height: f.u32()?,
                    pitch: f.u32()?,
                    format: f.u8()?,
                    premultiplied: f.u8()? != 0,
                    size: f.u64()?,
                })
            } else {
                None
            };
            FromHost::Snapshot {
                view,
                request,
                image,
            }
        }
        124 => {
            let request = f.u64()?;
            let given = f.u8()? != 0;
            let text = f.str()?;
            FromHost::Evaluated {
                view,
                request,
                result: if given { Ok(text) } else { Err(text) },
            }
        }
        125 => {
            let current = f.u64()?;
            let known = f.u8()? != 0;
            let total = f.u64()?;
            FromHost::Found {
                view,
                current,
                total: known.then_some(total),
            }
        }
        126 => {
            let count = f.u32()?;
            let ids = (0..count).map(|_| f.i32()).collect::<Option<_>>()?;
            FromHost::Retire { view, ids }
        }
        127 => FromHost::Audible {
            view,
            audible: f.u8()? != 0,
        },
        129 => FromHost::LoadStart {
            view,
            url: f.str()?,
        },
        130 => {
            let request = f.u64()?;
            let has = f.u8()? != 0;
            let value = f.str()?;
            FromHost::Cookie {
                request,
                value: has.then_some(value),
            }
        }
        132 => FromHost::ContextMenu {
            view,
            at: (f.i32()?, f.i32()?),
        },
        134 => FromHost::Console {
            view,
            level: f.str()?,
            values: f.str()?,
        },
        135 => FromHost::Dialog {
            view,
            kind: f.u8()?,
            text: f.str()?,
        },
        113 => FromHost::LinkHovered {
            view,
            url: f.str()?,
        },
        114 => {
            let has = f.u8()? != 0;
            let color = (f.u8()?, f.u8()?, f.u8()?, f.u8()?);
            FromHost::ThemeColor {
                view,
                color: has.then_some(color),
            }
        }
        _ => return None,
    })
}

/// Whether `message` came with a file descriptor.
pub(crate) fn carries_fd(message: &FromHost) -> bool {
    matches!(
        message,
        FromHost::Store { .. } | FromHost::Snapshot { image: Some(_), .. }
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_its_length_kind_view_and_fields() {
        let bytes = Message::new(ToHost::LoadUrl, 7)
            .str("https://a.test/")
            .finish();
        assert_eq!(
            u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize,
            bytes.len() - 4
        );
        assert_eq!(bytes[4], 3);
        assert_eq!(u64::from_le_bytes(bytes[5..13].try_into().unwrap()), 7);
        assert_eq!(&bytes[17..], b"https://a.test/");
    }

    #[test]
    fn host_messages_parse_and_bad_ones_dont() {
        let mut fields = 9u64.to_le_bytes().to_vec();
        for value in [4i32, 1, 2, 30, 40] {
            fields.extend_from_slice(&value.to_le_bytes());
        }
        fields.extend_from_slice(&800u32.to_le_bytes());
        fields.extend_from_slice(&600u32.to_le_bytes());
        fields.extend_from_slice(&2f64.to_le_bytes());
        assert_eq!(
            parse(103, &fields),
            Some(FromHost::Present {
                view: 9,
                id: 4,
                damage: (1, 2, 30, 40),
                width: 800,
                height: 600,
                scale: 2.,
            })
        );
        assert_eq!(parse(103, &fields[..20]), None, "cut short");
        assert_eq!(parse(250, &fields), None, "unknown");
        let mut title = 9u64.to_le_bytes().to_vec();
        title.extend_from_slice(&3u32.to_le_bytes());
        title.extend_from_slice(b"Hi!");
        assert_eq!(
            parse(104, &title),
            Some(FromHost::Title {
                view: 9,
                title: "Hi!".into()
            })
        );
    }

    #[test]
    fn an_evaluation_answers_by_its_request() {
        let answer = |given: u8, text: &[u8]| {
            let mut fields = 9u64.to_le_bytes().to_vec();
            fields.extend_from_slice(&5u64.to_le_bytes());
            fields.push(given);
            fields.extend_from_slice(&(text.len() as u32).to_le_bytes());
            fields.extend_from_slice(text);
            parse(124, &fields)
        };
        let evaluated = |result| FromHost::Evaluated {
            view: 9,
            request: 5,
            result,
        };
        assert_eq!(answer(1, b"text"), Some(evaluated(Ok("text".into()))));
        assert_eq!(answer(0, b"Object"), Some(evaluated(Err("Object".into()))));
    }

    #[test]
    fn a_new_window_says_whether_it_is_a_pop_up() {
        let window = |popup: &[u8]| {
            let mut fields = 9u64.to_le_bytes().to_vec();
            fields.extend_from_slice(&3u32.to_le_bytes());
            fields.extend_from_slice(b"a:b");
            fields.extend_from_slice(popup);
            parse(110, &fields)
        };
        let opened = |popup| FromHost::NewWindow {
            view: 9,
            url: "a:b".into(),
            popup,
        };
        assert_eq!(window(&[1]), Some(opened(true)));
        assert_eq!(window(&[0]), Some(opened(false)));
        assert_eq!(window(&[]), None, "cut short");
        assert_eq!(
            parse(128, &9u64.to_le_bytes()),
            Some(FromHost::WindowUnshown { view: 9 })
        );
    }

    #[test]
    fn a_refused_download_has_an_address_if_that_gets_it() {
        let refused = |url: &[u8]| {
            let mut fields = 9u64.to_le_bytes().to_vec();
            fields.extend_from_slice(&(url.len() as u32).to_le_bytes());
            fields.extend_from_slice(url);
            parse(131, &fields)
        };
        let download = |url: Option<&str>| FromHost::DownloadRefused {
            view: 9,
            url: url.map(String::from),
        };
        let url = "https://a.test/b.zip";
        assert_eq!(refused(url.as_bytes()), Some(download(Some(url))));
        assert_eq!(refused(b""), Some(download(None)));
        assert_eq!(parse(131, &9u64.to_le_bytes()), None, "cut short");
    }

    #[test]
    fn a_retirement_names_its_stores() {
        let mut fields = 9u64.to_le_bytes().to_vec();
        fields.extend_from_slice(&2u32.to_le_bytes());
        fields.extend_from_slice(&4i32.to_le_bytes());
        fields.extend_from_slice(&7i32.to_le_bytes());
        assert_eq!(
            parse(126, &fields),
            Some(FromHost::Retire {
                view: 9,
                ids: vec![4, 7]
            })
        );
        assert_eq!(parse(126, &fields[..16]), None, "cut short");
    }

    #[test]
    fn a_page_reports_its_sound_and_is_muted_by_its_view() {
        let mut fields = 9u64.to_le_bytes().to_vec();
        fields.push(1);
        assert_eq!(
            parse(127, &fields),
            Some(FromHost::Audible {
                view: 9,
                audible: true
            })
        );
        assert_eq!(parse(127, &fields[..8]), None, "cut short");
        let mute = Message::new(ToHost::Mute, 9).u8(1).finish();
        assert_eq!((mute[4], mute[13]), (30, 1));
    }

    #[test]
    fn a_cookie_answers_by_its_request_with_no_view() {
        let answer = |has: u8, text: &[u8]| {
            let mut fields = 0u64.to_le_bytes().to_vec();
            fields.extend_from_slice(&3u64.to_le_bytes());
            fields.push(has);
            fields.extend_from_slice(&(text.len() as u32).to_le_bytes());
            fields.extend_from_slice(text);
            parse(130, &fields)
        };
        let cookie = |value| FromHost::Cookie { request: 3, value };
        assert_eq!(answer(1, b"1%3Aa"), Some(cookie(Some("1%3Aa".into()))));
        assert_eq!(answer(0, b""), Some(cookie(None)));
        assert_eq!(cookie(None).view(), None);
    }

    #[test]
    fn a_load_start_names_its_page() {
        let mut fields = 4u64.to_le_bytes().to_vec();
        fields.extend_from_slice(&(3u32).to_le_bytes());
        fields.extend_from_slice(b"a:b");
        assert_eq!(
            parse(129, &fields),
            Some(FromHost::LoadStart {
                view: 4,
                url: "a:b".into()
            })
        );
    }

    #[test]
    fn a_right_click_says_where_it_was() {
        let mut fields = 9u64.to_le_bytes().to_vec();
        fields.extend_from_slice(&120i32.to_le_bytes());
        fields.extend_from_slice(&(-3i32).to_le_bytes());
        let menu = FromHost::ContextMenu {
            view: 9,
            at: (120, -3),
        };
        assert_eq!(menu.view(), Some(9));
        assert_eq!(parse(132, &fields), Some(menu));
        assert_eq!(parse(132, &fields[..12]), None, "cut short");
    }

    #[test]
    fn a_page_tells_its_console_and_its_dialogs() {
        let mut fields = 9u64.to_le_bytes().to_vec();
        fields.extend_from_slice(&3u32.to_le_bytes());
        fields.extend_from_slice(b"a:b");
        let text = fields[8..].to_vec();
        fields.extend_from_slice(&text);
        let logged = FromHost::Console {
            view: 9,
            level: "a:b".into(),
            values: "a:b".into(),
        };
        assert_eq!(logged.view(), Some(9));
        assert_eq!(parse(134, &fields), Some(logged));
        fields.truncate(15);
        fields.insert(8, 1);
        let dialog = FromHost::Dialog {
            view: 9,
            kind: 1,
            text: "a:b".into(),
        };
        assert_eq!(dialog.view(), Some(9));
        assert_eq!(parse(135, &fields), Some(dialog));
        assert_eq!(parse(135, &fields[..10]), None, "cut short");
    }

    #[test]
    fn a_find_says_its_match_and_count_once_known() {
        let found = |known: u8| {
            let mut fields = 9u64.to_le_bytes().to_vec();
            fields.extend_from_slice(&2u64.to_le_bytes());
            fields.push(known);
            fields.extend_from_slice(&7u64.to_le_bytes());
            parse(125, &fields)
        };
        let at = |total| FromHost::Found {
            view: 9,
            current: 2,
            total,
        };
        assert_eq!(found(1), Some(at(Some(7))));
        assert_eq!(found(0), Some(at(None)));
    }
}

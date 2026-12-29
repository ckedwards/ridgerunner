//! What the browser tools do in a page the agent may use, its own or one of
//! the user's they handed over, through the page's Ladybird host: scripts
//! evaluated to find elements and read text, the mouse and keys sent to click
//! and type, and the page's newest frame for a screenshot. Which page a tool
//! is for is `agent_browser`'s. See "The agent and the browser" in
//! `docs/design/architecture.md`.
//!
//! And `size`: the page's size is the app's, set as the size button on its
//! bar sets it.

use super::agent_browser::{self, Target};
use super::run_tools::{PAGE_SCRIPT, page_text};
use super::*;
use futures::channel::oneshot;
use futures::future::{Either, select};
use proto::ToolContent;
use serde_json::Value;
use std::time::Duration;

/// The most page text a read gives back.
pub(super) const READ_CHARS: usize = 40_000;

/// How long a tool waits for the page to answer a script, or to load.
const ANSWER_WAIT: Duration = Duration::from_secs(15);
const LOAD_WAIT: Duration = Duration::from_secs(30);
/// How long `size` and a screenshot wait for a frame of the page's size: Ladybird lays the
/// page out at once, but draws it smaller only about three seconds later.
const RESIZE_WAIT: Duration = Duration::from_secs(5);
/// How long after a click or typing the page is given before saying where
/// it is, for what the click started.
const SETTLE: Duration = Duration::from_millis(400);
/// How long a screenshot of a page woken for it waits for a new frame: a
/// hidden page draws none, so its newest is from before it slept.
const WAKE_WAIT: Duration = Duration::from_secs(1);

impl Root {
    /// Runs a browser tool in a page the agent may use, and answers it.
    pub(super) fn page_call(
        &mut self,
        host: Entity<Host>,
        call: u64,
        tool: &str,
        arguments: Value,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        let tool = tool.to_string();
        let page = target.page.clone();
        // Woken for the call, and kept awake a while after.
        let id = page.entity_id();
        let returning = self.agent_browser.call_started(id);
        let (asleep, frames, earlier) = page.update(cx, |p, cx| {
            // Refused since the last call: told with this one's answer, and not
            // taken for what this one leads to. One before the agent came to
            // the page was the user's.
            let earlier = p.take_refused_download().filter(|_| returning);
            p.set_acting(true, cx);
            let asleep = !p.visible();
            p.set_visible(true);
            (asleep, p.frames(), earlier)
        });
        cx.spawn(async move |this, cx| {
            if asleep && tool == "screenshot" {
                new_frame(&page, WAKE_WAIT, |p| p.frames() > frames, cx).await;
            }
            let hidden = target.hidden;
            let result = page_tool(target, &tool, &arguments, cx).await;
            let refused = page.update(cx, |p, _| p.take_refused_download());
            let mut result = with_refused(result, refused.or(earlier));
            let dialogs = page.update(cx, |p, cx| {
                p.set_acting(false, cx);
                // Clicking scrolls the element into view.
                p.check_scroll_soon(cx);
                p.take_dialogs()
            });
            let opened = this.update(cx, |root, cx| {
                root.rest_later(hidden, cx);
                root.agent_browser.call_answered(id)
            });
            let also: Vec<String> = (dialogs_text(&dialogs).into_iter())
                .chain(opened.unwrap_or_default())
                .collect();
            if !also.is_empty() {
                let also = also.join("\n");
                match &mut result {
                    Ok(content) => content.push(ToolContent::Text(also)),
                    Err(error) => *error = format!("{error}\n{also}"),
                }
            }
            host.read_with(cx, |host, _| host.answer_tool(call, result));
        })
        .detach();
    }
}

/// Waits up to `wait` for a frame of the page's that's `new`.
async fn new_frame(
    page: &Entity<PageView>,
    wait: Duration,
    new: impl Fn(&PageView) -> bool,
    cx: &mut gpui::AsyncApp,
) {
    let started = std::time::Instant::now();
    while started.elapsed() < wait && !page.read_with(cx, |p, _| new(p)) {
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
}

/// What `tool` does in `page`.
async fn page_tool(
    target: Target,
    tool: &str,
    arguments: &Value,
    cx: &mut gpui::AsyncApp,
) -> Result<Vec<ToolContent>, String> {
    let text = |t: String| Ok(vec![ToolContent::Text(t)]);
    let argument = |name: &str| {
        arguments[name]
            .as_str()
            .map(String::from)
            .ok_or_else(|| format!("`{name}` is missing"))
    };
    let Target {
        page,
        number,
        hidden,
        loading,
    } = target;
    let page = &page;
    let mine = match hidden {
        true => format!("hidden page {number}"),
        false => format!("tab {number}"),
    };
    if tool == "open" {
        let url = agent_browser::address(arguments)?;
        let loaded = match loading {
            // A page made for it, or loaded again, is on its way to it.
            Some(loading) if arguments["tab"].is_null() => Some(loading),
            // The tab's own address first, as it wasn't loaded, or its load
            // would be taken for this one's.
            Some(loading) => {
                let _ = wait_for(page, loading, "The tab's page", cx).await;
                page.update(cx, |p, _| p.take_refused_download());
                open(page, &url, cx)
            }
            None => open(page, &url, cx),
        };
        match loaded {
            Some(loaded) => wait_for(page, loaded, &url, cx)
                .await
                .map_err(|e| format!("In {mine}: {e}"))?,
            None => settle(page, cx).await,
        }
        // A page that has loaded nothing yet has no place to give.
        if page.read_with(cx, |p, _| p.refused_download().is_some()) {
            return Err(format!(
                "{url} is a download, not a page, so {mine} didn't open it."
            ));
        }
        return match place(page, cx).await? {
            Place::Failed(why) => Err(format!("{url} didn't load, in {mine}: {why}")),
            Place::At(at) => text(format!("Opened in {mine}: {at}")),
        };
    }
    if let Some(loading) = loading {
        wait_for(page, loading, "The page, loaded again for this,", cx).await?;
    }
    match tool {
        "read" => match arguments["selector"].as_str() {
            Some(selector) => {
                let script = format!(
                    "JSON.stringify((() => {{ const e = document.querySelector({}); \
                     return e ? e.innerText : null; }})())",
                    js_string(selector)
                );
                match serde_json::from_str::<Value>(&evaluate(page, &script, cx).await?) {
                    Ok(Value::String(s)) => text(s),
                    Ok(Value::Null) => Err(format!("nothing matches {selector}")),
                    _ => Err("The page's answer wasn't text.".into()),
                }
            }
            None => {
                let json = evaluate(page, PAGE_SCRIPT, cx).await?;
                let read = page_text(&json)?;
                let cut: String = read.chars().take(READ_CHARS).collect();
                text(if cut.len() < read.len() {
                    format!("{cut}\n\n[cut short: read an element with `selector` for the rest]")
                } else {
                    cut
                })
            }
        },
        "screenshot" => {
            new_frame(page, RESIZE_WAIT, PageView::drawn, cx).await;
            let frame = page
                .read_with(cx, |p, _| p.frame_rgba())
                .ok_or("The page hasn't drawn anything yet.")?;
            let (width, height, rgba) = frame;
            let png = cx
                .background_executor()
                .spawn(async move { browser::png_base64(width, height, rgba) })
                .await?;
            Ok(vec![ToolContent::Png(png)])
        }
        "click" => {
            let selector = argument("selector")?;
            let done = click(page, &selector, cx).await?;
            settle(page, cx).await;
            text(place(page, cx).await?.after(&done))
        }
        "type" => {
            let selector = argument("selector")?;
            let mut typed = argument("text")?;
            if arguments["submit"].as_bool() == Some(true) {
                typed.push('\n');
            }
            click(page, &selector, cx).await?;
            page.update(cx, |p, _| p.type_text(&typed));
            settle(page, cx).await;
            text(place(page, cx).await?.after("Typed"))
        }
        "console" => {
            let lines = page.update(cx, |p, _| p.take_console());
            text(match lines.is_empty() {
                true => "Nothing logged since the last read.".into(),
                false => lines.join("\n"),
            })
        }
        tool => Err(format!("There's no browser tool {tool}.")),
    }
}

/// Loads `url` in the page: answered once it has, or none if nothing
/// loads, as the address is another place in the page shown.
fn open(
    page: &Entity<PageView>,
    url: &str,
    cx: &mut gpui::AsyncApp,
) -> Option<oneshot::Receiver<()>> {
    page.update(cx, |p, _| match in_page(p.url(), url) {
        // Only the fragment changes, so nothing loads.
        InPage::Moves => {
            p.load(url);
            None
        }
        // Nothing would happen: loaded again, as another address is.
        InPage::Stays => {
            p.reload();
            Some(p.next_load())
        }
        InPage::No => {
            p.load(url);
            Some(p.next_load())
        }
    })
}

/// Waits for `what` to load in the page, or to be refused as a download,
/// which its answer then says (`with_refused`).
async fn wait_for(
    page: &Entity<PageView>,
    mut loaded: oneshot::Receiver<()>,
    what: &str,
    cx: &mut gpui::AsyncApp,
) -> Result<(), String> {
    let started = std::time::Instant::now();
    while started.elapsed() < LOAD_WAIT {
        let tick = cx.background_executor().timer(Duration::from_millis(50));
        match select(&mut loaded, Box::pin(tick)).await {
            Either::Left((Ok(()), _)) => return Ok(()),
            Either::Left((Err(_), _)) => return Err(gone()),
            Either::Right(_) if page.read_with(cx, |p, _| p.refused_download().is_some()) => {
                return Ok(());
            }
            Either::Right(_) => {}
        }
    }
    Err(format!("{what} didn't finish loading in 30 seconds."))
}

/// Gives a page `SETTLE` for what a tool started in it, or less if that
/// was a download, refused.
async fn settle(page: &Entity<PageView>, cx: &mut gpui::AsyncApp) {
    let started = std::time::Instant::now();
    while started.elapsed() < SETTLE && page.read_with(cx, |p, _| p.refused_download().is_none()) {
        cx.background_executor()
            .timer(Duration::from_millis(20))
            .await;
    }
}

/// A tool's answer, saying too that a download was refused since the last
/// one, if it was: the page only shows the user that.
fn with_refused(
    result: Result<Vec<ToolContent>, String>,
    refused: Option<Option<String>>,
) -> Result<Vec<ToolContent>, String> {
    let Some(url) = refused else {
        return result;
    };
    let file = url.unwrap_or_else(|| "a file".into());
    let refused = format!(
        "The page tried to download {file}, and it was refused: downloads aren't supported in \
         Ridgerunner's browser. Nothing was saved."
    );
    match result {
        Ok(mut content) => {
            content.push(ToolContent::Text(refused));
            Ok(content)
        }
        Err(error) => Err(format!("{error}\n{refused}")),
    }
}

/// Whether an address is within the page shown: another place in it, or the
/// very one shown.
#[derive(Debug, PartialEq)]
enum InPage {
    Moves,
    Stays,
    No,
}

fn in_page(shown: &str, url: &str) -> InPage {
    let (Ok(mut shown), Ok(mut url)) = (url::Url::parse(shown), url::Url::parse(url)) else {
        return InPage::No;
    };
    if url.fragment().is_none() {
        return InPage::No;
    }
    if shown == url {
        return InPage::Stays;
    }
    shown.set_fragment(None);
    url.set_fragment(None);
    match shown == url {
        true => InPage::Moves,
        false => InPage::No,
    }
}

/// Clicks the element `selector` finds first, scrolled into view, at its
/// middle, as the mouse would, or chooses it if it's an option of a list:
/// what was done. An error, and no click, if something else is there.
async fn click(
    page: &Entity<PageView>,
    selector: &str,
    cx: &mut gpui::AsyncApp,
) -> Result<String, String> {
    let script = format!("{}({})", include_str!("click.js"), js_string(selector));
    let answer: Value = serde_json::from_str(&evaluate(page, &script, cx).await?)
        .map_err(|e| format!("The page's answer: {e}"))?;
    if let Some(error) = answer["error"].as_str() {
        return Err(error.to_string());
    }
    if let Some(chosen) = answer["chosen"].as_str() {
        return Ok(chosen.to_string());
    }
    let (Some(x), Some(y)) = (answer["at"][0].as_f64(), answer["at"][1].as_f64()) else {
        return Err("The page didn't say where the element is.".into());
    };
    page.update(cx, |p, _| p.click_at(x, y));
    Ok("Clicked".into())
}

/// What the dialogs the page put up said, and how each was closed; none if
/// it put up none.
fn dialogs_text(dialogs: &[browser::Dialog]) -> Option<String> {
    let lines: Vec<String> = (dialogs.iter())
        .map(|d| {
            let what = match d.kind {
                "alert" => "an alert, which was closed",
                "confirm" => "a confirm, which was canceled",
                _ => "a prompt, which was canceled",
            };
            format!("The page showed {what}: {}", d.text)
        })
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Where a tool left the page.
enum Place {
    /// Its title and address.
    At(String),
    /// At Ladybird's own page for one that couldn't be loaded: why.
    Failed(String),
}

impl Place {
    /// After what a tool did, as `done` says it.
    fn after(self, done: &str) -> String {
        match self {
            Place::At(at) => format!("{done}; now at {at}"),
            Place::Failed(why) => format!("{done}; the page it led to didn't load: {why}"),
        }
    }
}

async fn place(page: &Entity<PageView>, cx: &mut gpui::AsyncApp) -> Result<Place, String> {
    let script = "JSON.stringify([location.href, document.title, \
                  location.href === 'about:error' && document.body \
                  ? document.body.innerText : ''])";
    let json = evaluate(page, script, cx).await?;
    let v: Value = serde_json::from_str(&json).map_err(|e| format!("The page's answer: {e}"))?;
    let text = |i: usize| v[i].as_str().unwrap_or_default();
    Ok(match text(0) {
        "about:error" => Place::Failed(failure(text(1), text(2))),
        url => Place::At(format!("{} ({url})", text(1))),
    })
}

/// Why a page didn't load, from Ladybird's page for it: its title, and the
/// line under it.
fn failure(title: &str, text: &str) -> String {
    let more = (text.lines().map(str::trim)).find(|l| !l.is_empty() && *l != title);
    match more {
        Some(more) => format!("{title}. {more}"),
        None => title.to_string(),
    }
}

/// Evaluates `script` in the page, for the string it gives.
async fn evaluate(
    page: &Entity<PageView>,
    script: &str,
    cx: &mut gpui::AsyncApp,
) -> Result<String, String> {
    let answer = page.update(cx, |p, _| p.evaluate(script));
    let timer = Box::pin(cx.background_executor().timer(ANSWER_WAIT));
    match select(answer, timer).await {
        Either::Left((Ok(Ok(text)), _)) => Ok(text),
        Either::Left((Ok(Err(what)), _)) => Err(format!("The page gave {what}.")),
        Either::Left((Err(_), _)) => Err(gone()),
        Either::Right(_) => Err("The page didn't answer: it may still be loading.".into()),
    }
}

impl Root {
    /// The `size` tool: forces the size asked, or fits the tab again, then
    /// answers once a frame of that size has come, so a screenshot after
    /// shows it. A hidden page has no tab to fit: it goes back to the size
    /// it began at.
    pub(super) fn size_call(
        &mut self,
        host: Entity<Host>,
        call: u64,
        arguments: &Value,
        target: Target,
        cx: &mut Context<Self>,
    ) {
        let number = |key: &str| arguments.get(key).and_then(Value::as_u64);
        let size = match (
            arguments.get("fit").and_then(Value::as_bool),
            number("width"),
            number("height"),
        ) {
            (Some(true), _, _) => target.hidden.then_some(agent_browser::TAB_SIZE),
            (_, Some(w), Some(h)) => {
                Some((w.min(u32::MAX as u64) as u32, h.min(u32::MAX as u64) as u32))
            }
            _ => {
                let error = "Give `width` and `height`, or `fit`.".to_string();
                return host.read(cx).answer_tool(call, Err(error));
            }
        };
        let (page, hidden) = (target.page, target.hidden);
        // Woken, as a page told it's hidden draws nothing at the new size.
        let id = page.entity_id();
        self.agent_browser.call_started(id);
        page.update(cx, |p, cx| {
            p.set_visible(true);
            p.set_forced_size(size, cx)
        });
        cx.spawn(async move |this, cx| {
            let started = std::time::Instant::now();
            while started.elapsed() < RESIZE_WAIT {
                let ready = page.read_with(cx, |p, _| size.is_none() || p.laid_out().is_some());
                if ready {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(50))
                    .await;
            }
            let answer = page.read_with(cx, |p, _| {
                size_answer(p.forced_size(), p.laid_out(), p.drawn_at(), p.zoom())
            });
            let _ = this.update(cx, |root, cx| {
                root.agent_browser.call_answered(id);
                root.rest_later(hidden, cx);
            });
            host.read_with(cx, |host, _| host.answer_tool(call, Ok(answer)));
        })
        .detach();
    }
}

/// What `size` tells the agent: the size the page has now.
fn size_answer(
    forced: Option<(u32, u32)>,
    laid_out: Option<(u32, u32)>,
    drawn_at: f32,
    zoom: f64,
) -> Vec<ToolContent> {
    let text = match (forced, laid_out) {
        (None, _) => "The page fits its tab again.".to_string(),
        (Some((w, h)), laid_out) => {
            let mut text = format!("The page is laid out at {w} × {h} CSS pixels");
            if zoom != 1. {
                let at = |n: u32| (n as f64 / zoom).floor();
                text.push_str(&format!(
                    "; at the user's {}% zoom, the page sees {} × {}",
                    (zoom * 100.).round(),
                    at(w),
                    at(h)
                ));
            }
            if drawn_at < 0.995 {
                text.push_str(&format!(
                    ". It's drawn at {}% to fit its tab",
                    (drawn_at * 100.).round()
                ));
            }
            text.push('.');
            if laid_out.is_none() {
                text.push_str(" Its tab hasn't drawn it at that size yet, so a screenshot may still show the old one.");
            }
            text
        }
    };
    vec![ToolContent::Text(text)]
}

fn gone() -> String {
    "The page's browser ended.".into()
}

/// `s` as a JavaScript string literal.
fn js_string(s: &str) -> String {
    Value::String(s.to_string()).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_says_a_download_was_refused() {
        let text = |t: &str| ToolContent::Text(t.to_string());
        let clicked = || Ok(vec![text("Clicked; now at A (https://a.test/)")]);
        assert_eq!(with_refused(clicked(), None), clicked());
        let url = "https://a.test/b.zip";
        let said = with_refused(clicked(), Some(Some(url.into()))).unwrap();
        let [ToolContent::Text(first), ToolContent::Text(second)] = &said[..] else {
            panic!("{said:?}");
        };
        assert!(first.starts_with("Clicked"));
        assert!(
            second.contains("refused") && second.contains(url),
            "{second}"
        );
        // Neither what a script made, nor a tool that failed, loses it.
        let failed = with_refused(Err("It didn't load.".into()), Some(None)).unwrap_err();
        assert!(failed.starts_with("It didn't load.\n"), "{failed}");
        assert!(failed.ends_with("Nothing was saved."), "{failed}");
    }

    #[test]
    fn a_selector_goes_into_a_script_as_a_string() {
        assert_eq!(js_string("#a"), "\"#a\"");
        assert_eq!(js_string("input[name=\"q\"]"), "\"input[name=\\\"q\\\"]\"");
        assert_eq!(js_string("</script>"), "\"</script>\"");
    }

    #[test]
    fn an_address_within_the_page_shown_loads_nothing() {
        let shown = "http://localhost:3000/#a";
        for (url, within) in [
            ("http://localhost:3000#b", InPage::Moves),
            ("http://localhost:3000/#a", InPage::Stays),
            // Without a fragment it loads, even the page shown.
            ("http://localhost:3000/", InPage::No),
            ("http://localhost:3000/x#a", InPage::No),
            ("not an address", InPage::No),
        ] {
            assert_eq!(in_page(shown, url), within, "{url}");
        }
    }

    #[test]
    fn a_page_that_did_not_load_says_why() {
        let text = "Can’t reach a.test\n\nLoad failed: Unable to resolve host\n\nTry again";
        assert_eq!(
            failure("Can’t reach a.test", text),
            "Can’t reach a.test. Load failed: Unable to resolve host"
        );
        assert_eq!(failure("Can’t reach a.test", ""), "Can’t reach a.test");
    }

    #[test]
    fn a_tool_says_what_dialogs_were_closed() {
        let dialog = |kind, text: &str| browser::Dialog {
            kind,
            text: text.into(),
        };
        assert_eq!(dialogs_text(&[]), None);
        assert_eq!(
            dialogs_text(&[dialog("alert", "Saved"), dialog("confirm", "Sure?")]).unwrap(),
            "The page showed an alert, which was closed: Saved\n\
             The page showed a confirm, which was canceled: Sure?"
        );
    }

    #[test]
    fn size_says_what_the_page_is_laid_out_at() {
        let text = |c: Vec<ToolContent>| match &c[0] {
            ToolContent::Text(t) => t.clone(),
            _ => panic!(),
        };
        assert_eq!(
            text(size_answer(None, None, 1., 1.)),
            "The page fits its tab again."
        );
        assert_eq!(
            text(size_answer(Some((390, 844)), Some((390, 844)), 0.89, 1.)),
            "The page is laid out at 390 × 844 CSS pixels. It's drawn at 89% to fit its tab."
        );
        assert_eq!(
            text(size_answer(Some((1280, 800)), Some((1280, 800)), 1., 1.25)),
            "The page is laid out at 1280 × 800 CSS pixels; at the user's 125% zoom, the page \
             sees 1024 × 640."
        );
    }
}

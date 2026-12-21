//! The browser tools in one of the user's pages, which the user handed to
//! the agent ("Let the agent use this page", on its bar). These pages aren't
//! WebDriver's, so the tools go through the host: scripts evaluated to find
//! elements and read text, the mouse and keys sent to click and type, and
//! the frame on screen for a screenshot. See "The agent and the browser" in
//! `docs/design.md`.
//!
//! And `size`, in this page or the agent's own: the page's size is the
//! app's, set as the size button on its bar sets it.

use super::run_tools::{PAGE_SCRIPT, page_text, tab_number};
use super::*;
use futures::future::{Either, select};
use proto::ToolContent;
use serde_json::Value;
use std::time::Duration;

/// How long a tool waits for the page to answer a script, or to load.
const ANSWER_WAIT: Duration = Duration::from_secs(15);
const LOAD_WAIT: Duration = Duration::from_secs(30);
/// How long `size` waits for a frame of the new size: Ladybird lays the
/// page out at once, but draws it smaller only about three seconds later.
const RESIZE_WAIT: Duration = Duration::from_secs(5);
/// How long after a click or typing the page is given before saying where
/// it is, for what the click started.
const SETTLE: Duration = Duration::from_millis(400);
/// How long a screenshot of a page woken for it waits for a new frame: a
/// hidden page draws none, so its newest is from before it slept.
const WAKE_WAIT: Duration = Duration::from_secs(1);

/// Where the tool runs: the agent's own page, or a page of the user's.
pub(super) enum Target {
    Own,
    Handed(Entity<PageView>),
}

impl Root {
    /// The page a browser tool's `tab` names, if it names one: none for the
    /// agent's own page, as without a `tab`.
    pub(super) fn browser_target(
        &self,
        session: &str,
        arguments: &Value,
        cx: &App,
    ) -> Result<Target, String> {
        if arguments.get("tab").is_none_or(Value::is_null) {
            return Ok(Target::Own);
        }
        let run = (self.workspaces.iter())
            .flat_map(|ws| ws.runs.iter())
            .find(|r| r.agent.session == session)
            .ok_or("This agent's run isn't open in Ridgerunner.")?;
        let tab = tab_number(arguments, run)?;
        match &run.tabs[tab - 1] {
            Tab::Agent { .. } => Ok(Target::Own),
            Tab::Page { view: Some(v), .. } if v.read(cx).agent_may_use() => {
                Ok(Target::Handed(v.clone()))
            }
            Tab::Page { view: Some(_), .. } => Err(format!(
                "Tab {tab} isn't shared with you. The user can turn on \"Let the agent use \
                 this page\" on its bar; until then `page` reads it."
            )),
            Tab::Page { url, .. } => Err(format!(
                "Tab {tab} hasn't loaded since Ridgerunner restarted, and isn't loaded for \
                 you: it's {url}"
            )),
            _ => Err(format!("Tab {tab} isn't a page: `run` lists the tabs.")),
        }
    }

    /// Runs a browser tool in a page the user handed over, and answers it.
    pub(super) fn handed_call(
        &mut self,
        host: Entity<Host>,
        call: u64,
        tool: &str,
        arguments: &str,
        page: Entity<PageView>,
        cx: &mut Context<Self>,
    ) {
        let arguments: Value = serde_json::from_str(arguments).unwrap_or_default();
        let tool = tool.to_string();
        // Woken for the call, and kept awake a while after, as the agent's
        // own page is.
        let id = page.entity_id();
        self.agent_browser.handed.entry(id).or_default().started();
        let (asleep, frames) = page.update(cx, |p, cx| {
            p.set_acting(true, cx);
            let asleep = !p.visible();
            p.set_visible(true);
            (asleep, p.frames())
        });
        cx.spawn(async move |this, cx| {
            if asleep && tool == "screenshot" {
                let started = std::time::Instant::now();
                while started.elapsed() < WAKE_WAIT
                    && page.read_with(cx, |p, _| p.frames()) == frames
                {
                    cx.background_executor()
                        .timer(Duration::from_millis(20))
                        .await;
                }
            }
            let result = handed_tool(&page, &tool, &arguments, cx).await;
            let _ = page.update(cx, |p, cx| {
                p.set_acting(false, cx);
                // Clicking scrolls the element into view.
                p.check_scroll_soon(cx);
            });
            let _ = host.read_with(cx, |host, _| host.answer_tool(call, result));
            let _ = this.update(cx, |root, cx| {
                let handed = &mut root.agent_browser.handed;
                handed.entry(id).or_default().answered();
                handed.retain(|_, used| used.in_use());
                root.sleep_later(cx);
            });
        })
        .detach();
    }
}

/// What `tool` does in `page`.
async fn handed_tool(
    page: &Entity<PageView>,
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
    match tool {
        "open" => {
            let url = argument("url")?;
            let loaded = page.update(cx, |p, _| {
                p.load(&url);
                p.next_load()
            });
            let timer = Box::pin(cx.background_executor().timer(LOAD_WAIT));
            match select(loaded, timer).await {
                Either::Left((Ok(()), _)) => text(format!("Opened {}", place(page, cx).await?)),
                Either::Left((Err(_), _)) => Err(gone()),
                Either::Right(_) => Err(format!("{url} didn't finish loading in 30 seconds.")),
            }
        }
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
                let cut: String = read.chars().take(agent_browser::READ_CHARS).collect();
                text(if cut.len() < read.len() {
                    format!("{cut}\n\n[cut short: read an element with `selector` for the rest]")
                } else {
                    cut
                })
            }
        },
        "screenshot" => {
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
            click(page, &selector, cx).await?;
            cx.background_executor().timer(SETTLE).await;
            text(format!("Clicked; now at {}", place(page, cx).await?))
        }
        "type" => {
            let selector = argument("selector")?;
            let mut typed = argument("text")?;
            if arguments["submit"].as_bool() == Some(true) {
                typed.push('\n');
            }
            click(page, &selector, cx).await?;
            page.update(cx, |p, _| p.type_text(&typed));
            cx.background_executor().timer(SETTLE).await;
            text(format!("Typed; now at {}", place(page, cx).await?))
        }
        "console" => {
            let json = evaluate(page, PageView::TAKE_CONSOLE, cx).await?;
            match serde_json::from_str::<Value>(&json) {
                Ok(Value::Array(lines)) if lines.is_empty() => {
                    text("Nothing logged since the last read.".into())
                }
                Ok(Value::Array(lines)) => text(
                    lines
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                _ => text(
                    "Nothing kept yet: what the page logs is kept from when it was handed \
                     to you, or last loaded."
                        .into(),
                ),
            }
        }
        tool => Err(format!("There's no browser tool {tool}.")),
    }
}

/// Clicks the element `selector` finds first, scrolled into view, at its
/// middle, as the mouse would.
async fn click(
    page: &Entity<PageView>,
    selector: &str,
    cx: &mut gpui::AsyncApp,
) -> Result<(), String> {
    // The middle of the element in device pixels: CSS pixels times the
    // page's ratio, which includes its zoom.
    let script = format!(
        "JSON.stringify((() => {{ const e = document.querySelector({}); if (!e) return null; \
         e.scrollIntoView({{block: 'center', inline: 'center'}}); \
         const r = e.getBoundingClientRect(); \
         return [(r.left + r.width / 2) * devicePixelRatio, \
                 (r.top + r.height / 2) * devicePixelRatio]; }})())",
        js_string(selector)
    );
    let at: Value = serde_json::from_str(&evaluate(page, &script, cx).await?)
        .map_err(|e| format!("The page's answer: {e}"))?;
    let (Some(x), Some(y)) = (at[0].as_f64(), at[1].as_f64()) else {
        return Err(format!("nothing matches {selector}"));
    };
    page.update(cx, |p, _| p.click_at(x, y));
    Ok(())
}

/// The page's title and address, as the tools say where they left it.
async fn place(page: &Entity<PageView>, cx: &mut gpui::AsyncApp) -> Result<String, String> {
    let json = evaluate(page, "JSON.stringify([location.href, document.title])", cx).await?;
    let v: Value = serde_json::from_str(&json).map_err(|e| format!("The page's answer: {e}"))?;
    Ok(format!(
        "{} ({})",
        v[1].as_str().unwrap_or_default(),
        v[0].as_str().unwrap_or_default()
    ))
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

/// The `size` tool in `page`: forces the size asked, or fits the tab
/// again, then answers once a frame of that size has come, so a screenshot
/// after shows it.
pub(super) fn size_call(
    host: Entity<Host>,
    call: u64,
    arguments: &Value,
    page: Entity<PageView>,
    cx: &mut Context<Root>,
) {
    let number = |key: &str| arguments.get(key).and_then(Value::as_u64);
    let size = match (
        arguments.get("fit").and_then(Value::as_bool),
        number("width"),
        number("height"),
    ) {
        (Some(true), _, _) => None,
        (_, Some(w), Some(h)) => {
            Some((w.min(u32::MAX as u64) as u32, h.min(u32::MAX as u64) as u32))
        }
        _ => {
            let error = "Give `width` and `height`, or `fit`.".to_string();
            return host.read(cx).answer_tool(call, Err(error));
        }
    };
    page.update(cx, |p, cx| p.set_forced_size(size, cx));
    cx.spawn(async move |_, cx| {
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
        host.read_with(cx, |host, _| host.answer_tool(call, Ok(answer)));
    })
    .detach();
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
    fn a_selector_goes_into_a_script_as_a_string() {
        assert_eq!(js_string("#a"), "\"#a\"");
        assert_eq!(js_string("input[name=\"q\"]"), "\"input[name=\\\"q\\\"]\"");
        assert_eq!(js_string("</script>"), "\"</script>\"");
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

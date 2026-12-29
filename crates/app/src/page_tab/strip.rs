//! A page tab's cookie handoff: asking the extension in the user's browser
//! for the site's session, through its helper, and the strip under the bar
//! that says how it's going. See "Cookie handoff" in `docs/design/pages.md`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use browser::sign_in;
use extension::link::{Answer, Ask, Asking, Control, Reason};
use futures::StreamExt;
use futures::channel::mpsc;
use gpui::{AnyElement, Context, FontWeight, Hsla, SharedString, Task, div, prelude::*, px};

use super::{PageTab, TabAsk};
use crate::handoff;
use crate::theme::Theme;

/// How long the extension may take to answer at all: it tests the page in
/// a moment, and says so once it opens a tab, after which there's no limit.
const FIRST_ANSWER: Duration = Duration::from_secs(20);

pub(super) struct Handoff {
    plan: sign_in::Handoff,
    /// The browser it goes through, as the strip names it.
    browser: &'static str,
    stage: Stage,
    control: Option<Arc<Mutex<Control>>>,
    /// Which handoff this is, for the answers and the timer of one ended.
    generation: u64,
    _task: Option<Task<()>>,
}

#[derive(Clone, PartialEq)]
enum Stage {
    /// Not started: the page at this address was a 404, which may be one
    /// the site shows only signed in (GitHub's private pages are), so the
    /// strip offers a handoff until the page moves on.
    Offer(String),
    /// Asking the extension, which tests the page with no tab.
    Asking,
    /// A tab asks the user for the site.
    Access,
    /// A tab is open for the user to sign in.
    Tab,
    Failed(Failure),
}

#[derive(Clone, PartialEq)]
enum Failure {
    NoExtension,
    /// The pane was sent to sign in again right after a handoff.
    StillSent,
    Closed,
    Refused,
    Message(String),
}

impl PageTab {
    /// A sign-in the page was stopped at, or one started by hand: hands it
    /// off, unless the page was sent to sign in again right after one for
    /// the same site, which a second wouldn't mend.
    pub(super) fn sign_in(
        &mut self,
        plan: sign_in::Handoff,
        by_hand: bool,
        cx: &mut Context<Self>,
    ) {
        let browser = self.handoff_browser();
        self.end_handoff();
        self.generation += 1;
        let generation = self.generation;
        if !by_hand && self.handed.as_deref() == Some(plan.site.as_str()) {
            self.handed = None;
            self.handoff = Some(Handoff {
                plan,
                browser,
                stage: Stage::Failed(Failure::StillSent),
                control: None,
                generation,
                _task: None,
            });
            cx.notify();
            return;
        }
        self.handed = None;
        // The browser signs in from where the request said, else where
        // Settings says, else the page itself.
        let start = (plan.start.clone())
            .or_else(|| {
                let starts = cx.try_global::<handoff::Starts>()?;
                handoff::start_for(&starts.0, &plan.wanted)
            })
            .unwrap_or_else(|| plan.wanted.clone());
        let (wanted, site) = (plan.wanted.clone(), plan.site.clone());
        let task = cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move {
                let ask = Ask {
                    url: start,
                    check: wanted,
                    sites: vec![site],
                };
                let (helper, name) = handoff::helper().ok_or(Failure::NoExtension)?;
                let asking =
                    Asking::start(&helper.socket, &ask).map_err(|_| Failure::NoExtension)?;
                Ok((asking, name))
            });
            let (mut asking, name) = match found.await {
                Ok(found) => found,
                Err(failure) => {
                    let _ = this.update(cx, |this, cx| this.failed(generation, failure, cx));
                    return;
                }
            };
            let control = asking.control().ok().map(|c| Arc::new(Mutex::new(c)));
            let (tx, mut rx) = mpsc::unbounded();
            // The answers come as the user signs in, minutes apart maybe.
            std::thread::spawn(move || {
                loop {
                    let answer = asking.answer();
                    let last = answer.is_last();
                    if tx.unbounded_send(answer).is_err() || last {
                        return;
                    }
                }
            });
            let named = this.update(cx, |this, cx| {
                let Some(h) = this.handoff.as_mut().filter(|h| h.generation == generation) else {
                    return false;
                };
                h.browser = name;
                h.control = control;
                this.handoff_name = Some(name);
                cx.notify();
                true
            });
            if !named.unwrap_or(false) {
                return;
            }
            let timer = cx.background_executor().timer(FIRST_ANSWER);
            let waiting = this.clone();
            cx.spawn(async move |cx| {
                timer.await;
                let _ = waiting.update(cx, |this, cx| {
                    if this
                        .handoff
                        .as_ref()
                        .is_some_and(|h| h.generation == generation && h.stage == Stage::Asking)
                    {
                        let message = format!("{name} didn't answer.");
                        this.failed(generation, Failure::Message(message), cx);
                    }
                });
            })
            .detach();
            while let Some(answer) = rx.next().await {
                let going = this.update(cx, |this, cx| this.answered(generation, answer, cx));
                if !going.unwrap_or(false) {
                    return;
                }
            }
        });
        self.handoff = Some(Handoff {
            plan,
            browser,
            stage: Stage::Asking,
            control: None,
            generation,
            _task: Some(task),
        });
        cx.notify();
    }

    /// One of the extension's answers; whether to wait for more.
    fn answered(&mut self, generation: u64, answer: Answer, cx: &mut Context<Self>) -> bool {
        let Some(h) = self.handoff.as_mut().filter(|h| h.generation == generation) else {
            return false;
        };
        match answer {
            Answer::Tab => h.stage = Stage::Tab,
            Answer::Access => h.stage = Stage::Access,
            Answer::Cookies(cookies) => {
                let (site, wanted) = (h.plan.site.clone(), h.plan.wanted.clone());
                if cookies.iter().all(|c| !c.applies_to(&site)) {
                    let message = format!("{} has no cookies for {site}.", h.browser);
                    self.failed(generation, Failure::Message(message), cx);
                    return false;
                }
                self.handoff = None;
                self.give_cookies(cookies, site, wanted, cx);
                return false;
            }
            Answer::Failed(reason, error) => {
                let failure = match reason {
                    Reason::Cancelled => {
                        self.handoff = None;
                        cx.notify();
                        return false;
                    }
                    Reason::Closed => Failure::Closed,
                    Reason::Access => Failure::Refused,
                    Reason::Gone | Reason::Other => Failure::Message(error),
                };
                self.failed(generation, failure, cx);
                return false;
            }
        }
        cx.notify();
        true
    }

    /// Puts the cookies in the pane's jar, GitHub's account list keeping the
    /// pane's accounts, then opens the page wanted.
    fn give_cookies(
        &mut self,
        cookies: Vec<extension::cookie::Cookie>,
        site: String,
        wanted: String,
        cx: &mut Context<Self>,
    ) {
        self.handed = Some(site.clone());
        let saved = handoff::wants_saved_accounts(&cookies, &site).then(|| {
            self.page.update(cx, |p, _| {
                p.get_cookie(&format!("https://{site}/"), extension::github::SAVED)
            })
        });
        let page = self.page.clone();
        cx.spawn(async move |_, cx| {
            let ours = match saved {
                Some(rx) => rx.await.ok().flatten(),
                None => None,
            };
            let lines = handoff::lines(cookies, &site, ours.as_deref());
            page.update(cx, |p, _| {
                p.set_cookies(&lines);
                p.load(&wanted);
            });
        })
        .detach();
        cx.notify();
    }

    fn failed(&mut self, generation: u64, failure: Failure, cx: &mut Context<Self>) {
        if let Some(h) = self.handoff.as_mut().filter(|h| h.generation == generation) {
            if let Some(control) = h.control.take() {
                control.lock().unwrap().cancel();
            }
            h.stage = Stage::Failed(failure);
            cx.notify();
        }
    }

    /// The page was a 404: offers a handoff for it, unless one is under way.
    pub(super) fn offer_handoff(&mut self, cx: &mut Context<Self>) {
        if self.handoff.is_some() {
            return;
        }
        let page = self.page.read(cx);
        let Some(plan) = page.handoff_by_hand() else {
            return;
        };
        if quiet(&plan.site, cx) {
            return;
        }
        let shown = page.url().to_string();
        self.generation += 1;
        let generation = self.generation;
        // The strip names the browser it would go through, once known.
        let named = cx.spawn(async move |this, cx| {
            let found = cx.background_spawn(async move { handoff::helper() });
            let Some((_, name)) = found.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.handoff_name = Some(name);
                if let Some(h) = this.handoff.as_mut().filter(|h| h.generation == generation) {
                    h.browser = name;
                }
                cx.notify();
            });
        });
        self.handoff = Some(Handoff {
            plan,
            browser: self.handoff_browser(),
            stage: Stage::Offer(shown),
            control: None,
            generation,
            _task: Some(named),
        });
        cx.notify();
    }

    /// Ends the handoff under way, if any, closing its tab in the browser.
    pub(super) fn end_handoff(&mut self) {
        if let Some(control) = self.handoff.take().and_then(|h| h.control) {
            control.lock().unwrap().cancel();
        }
    }

    /// An offer on a 404 taken away, as its Dismiss does, once its site is
    /// one offered no more.
    pub(super) fn drop_quiet_offer(&mut self, cx: &mut Context<Self>) {
        if let Some(Handoff {
            stage: Stage::Offer(_),
            plan,
            ..
        }) = &self.handoff
            && quiet(&plan.site, cx)
        {
            self.handoff = None;
            cx.notify();
        }
    }

    /// The page changed: once a page of the site handed off has loaded, the
    /// handoff worked, and a later sign-in there is a new one. An offer ends
    /// once the page moves on.
    pub(super) fn handoff_page_changed(&mut self, cx: &mut Context<Self>) {
        let page = self.page.read(cx);
        let moved = |shown: &String| page.loading() || page.url() != shown;
        if let Some(Handoff {
            stage: Stage::Offer(shown),
            ..
        }) = &self.handoff
            && moved(shown)
        {
            self.handoff = None;
            cx.notify();
        }
        let Some(site) = &self.handed else { return };
        let page = self.page.read(cx);
        let on_site = url::Url::parse(page.url())
            .ok()
            .is_some_and(|u| u.host_str() == Some(site.as_str()));
        if on_site && !page.loading() {
            self.handed = None;
        }
    }

    /// The browser a handoff goes through, for the menu.
    pub(super) fn handoff_browser(&self) -> &'static str {
        self.handoff_name.unwrap_or("your browser")
    }

    pub(super) fn render_strip(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let h = self.handoff.as_ref()?;
        let (b, site) = (h.browser, h.plan.site.as_str());
        let failed = matches!(h.stage, Stage::Failed(_));
        let offer = matches!(h.stage, Stage::Offer(_));
        let (title, detail): (String, String) = match &h.stage {
            Stage::Offer(_) => (
                "This page wasn't found. You may need to sign in.".into(),
                format!("Sign in here or through {b} using the Ridgerunner browser extension."),
            ),
            Stage::Asking => (format!("Signing in through {b}…"), String::new()),
            Stage::Access => (
                format!("Allow {site} in {b}."),
                format!("Ridgerunner asks for it in the tab {b} opened."),
            ),
            Stage::Tab => (
                format!("Signing in through {b}."),
                format!("Finish it in the tab {b} opened."),
            ),
            Stage::Failed(Failure::NoExtension) => (
                "No browser has the Ridgerunner extension connected.".into(),
                String::new(),
            ),
            Stage::Failed(Failure::StillSent) => (
                "Still sent to sign in after the handoff.".into(),
                format!("The session for {site} from {b} didn't carry over here."),
            ),
            Stage::Failed(Failure::Closed) => (
                "The sign-in tab was closed before it finished.".into(),
                String::new(),
            ),
            Stage::Failed(Failure::Refused) => {
                (format!("{b} wasn't allowed to read {site}."), String::new())
            }
            Stage::Failed(Failure::Message(e)) => ("The handoff failed.".into(), e.clone()),
        };
        let edge = if failed || offer { t.input } else { t.accent };
        let mut actions = div().flex().flex_none().items_center().gap(px(6.));
        let show = SharedString::from(format!("Show {b}"));
        match &h.stage {
            Stage::Offer(_) => {
                let label = SharedString::from(format!("Sign in through {b}"));
                actions = actions.child(text_button(t, "handoff-offer", label, false).on_click(
                    cx.listener(|this, _, _, cx| {
                        if let Some(h) = this.handoff.take() {
                            this.sign_in(h.plan, true, cx);
                        }
                    }),
                ));
                actions = actions.child(
                    text_button(t, "handoff-no-offers", "Don't show again".into(), true).on_click(
                        cx.listener(|this, _, _, cx| {
                            if let Some(h) = &this.handoff {
                                cx.emit(TabAsk::Quiet(h.plan.site.clone()));
                            }
                        }),
                    ),
                );
            }
            Stage::Asking => {}
            Stage::Access | Stage::Tab => {
                actions = actions.child(text_button(t, "handoff-show", show, false).on_click(
                    cx.listener(|this, _, _, _| {
                        if let Some(h) = &this.handoff {
                            if let Some(control) = &h.control {
                                control.lock().unwrap().show();
                            }
                            handoff::raise(h.browser);
                        }
                    }),
                ));
            }
            Stage::Failed(Failure::NoExtension) => {
                actions = actions.child(open_elsewhere(t, cx)).child(
                    text_button(t, "handoff-set-up", "Set it up".into(), false).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.handoff = None;
                            cx.emit(TabAsk::SetUpHandoff);
                            cx.notify();
                        }),
                    ),
                );
            }
            Stage::Failed(Failure::StillSent) => actions = actions.child(open_elsewhere(t, cx)),
            Stage::Failed(_) => {}
        }
        let close = if failed || offer { "Dismiss" } else { "Cancel" };
        actions = actions.child(text_button(t, "handoff-end", close.into(), true).on_click(
            cx.listener(|this, _, _, cx| {
                this.end_handoff();
                cx.notify();
            }),
        ));
        Some(
            div()
                .flex()
                .flex_none()
                .bg(t.raised)
                .border_b_1()
                .border_color(t.border)
                .text_size(px(13.))
                .child(div().w(px(3.)).flex_none().bg(edge))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(10.))
                        .py(px(6.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.bright)
                                        .child(title),
                                )
                                .when(!detail.is_empty(), |d| {
                                    d.child(div().text_color(t.text).child(detail))
                                }),
                        )
                        .child(actions),
                )
                .into_any_element(),
        )
    }
}

/// "Open in your browser", for a page the pane can't sign in to.
fn open_elsewhere(t: &Theme, cx: &mut Context<PageTab>) -> gpui::Stateful<gpui::Div> {
    text_button(t, "handoff-open", "Open in your browser".into(), false).on_click(cx.listener(
        |this, _, _, cx| {
            if let Some(h) = this.handoff.take() {
                cx.open_url(&h.plan.wanted);
            }
            cx.notify();
        },
    ))
}

fn text_button(
    t: &Theme,
    id: &'static str,
    label: SharedString,
    quiet: bool,
) -> gpui::Stateful<gpui::Div> {
    let color: Hsla = if quiet { t.muted } else { t.text };
    div()
        .id(id)
        .px(px(10.))
        .py(px(3.))
        .rounded(px(5.))
        .when(!quiet, |d| d.border_1().border_color(t.border).bg(t.bg))
        .text_color(color)
        .cursor_pointer()
        .hover(|s| s.bg(t.hover).text_color(t.bright))
        .child(label)
}

/// Whether a site's pages that load as a 404 offer no handoff, from its
/// strip's "Don't show again".
fn quiet(site: &str, cx: &gpui::App) -> bool {
    cx.try_global::<handoff::Quiet>()
        .is_some_and(|q| q.0.contains(site))
}

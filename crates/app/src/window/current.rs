//! How the lookout's default branch stands beside the remote's: checked as the
//! lookout is shown, which `ridged` does, said on the chip, and pulled from the
//! chip's panel, or by itself when Settings has it so.

use super::*;
use proto::Current;

/// How long after asking the lookout asks again as it's shown.
const FRESH: Duration = Duration::from_secs(60);

/// How long after an answer a lookout left on screen is checked again.
const AGAIN: Duration = Duration::from_secs(5 * 60);

/// How a workspace's lookout stands, as last asked.
pub(super) struct Kept {
    /// When it was last answered, or first asked.
    at: Instant,
    waiting: bool,
    /// The user pressed Pull, and it isn't done.
    pulling: bool,
    says: Option<Current>,
    /// Keeps it from going out of date on screen.
    _aging: Option<gpui::Task<()>>,
}

/// What the chip says after the branch, and what its tooltip and panel say.
#[derive(Debug, PartialEq)]
struct Says {
    mark: String,
    title: String,
    /// What's in the way, or what it means.
    why: Option<String>,
    kind: Kind,
}

#[derive(Debug, PartialEq)]
enum Kind {
    /// Nothing to do.
    Fine,
    /// There are commits to pull.
    New,
    /// Commits were just pulled.
    Came,
    /// Something's in the way.
    Off,
}

fn commits(n: u32) -> String {
    match n {
        1 => "1 commit".into(),
        n => format!("{n} commits"),
    }
}

/// What to say of `now`, asked for `ago` ago; nothing with no remote, or on
/// another branch, which is another matter.
fn says(now: &Current, branch: &str, ago: Duration) -> Option<Says> {
    let trunk = now
        .trunk
        .as_deref()
        .filter(|t| now.remote && *t == branch)?;
    let say = |mark: String, title: String, why: Option<String>, kind| {
        Some(Says {
            mark,
            title,
            why,
            kind,
        })
    };
    if let Some(why) = &now.unfetched {
        let title = "Couldn't check origin for new commits".into();
        return say("can't check".into(), title, Some(why.clone()), Kind::Off);
    }
    if now.ahead > 0 {
        let title = format!("{} not pushed", commits(now.ahead));
        let why = match now.behind {
            0 => format!("New runs start from origin's {trunk}, without them."),
            n => format!(
                "So the {} new on origin can't be pulled. New runs start from origin's {trunk}.",
                commits(n)
            ),
        };
        return say(
            format!("{} not pushed", now.ahead),
            title,
            Some(why),
            Kind::Off,
        );
    }
    if now.behind > 0 {
        let mark = format!("{} to pull", now.behind);
        return match &now.stuck {
            Some(why) => {
                let title = format!("{} couldn't be pulled", commits(now.behind));
                say(mark, title, Some(why.clone()), Kind::Off)
            }
            None => say(
                mark,
                format!("{} to pull from origin", commits(now.behind)),
                None,
                Kind::New,
            ),
        };
    }
    if now.came > 0 && ago < FRESH {
        return say(
            format!("pulled {}", now.came),
            format!("Pulled {} from origin", commits(now.came)),
            None,
            Kind::Came,
        );
    }
    say(
        "up to date".into(),
        "Up to date with origin".into(),
        None,
        Kind::Fine,
    )
}

fn since(ago: Duration) -> String {
    match ago.as_secs() / 60 {
        0 => "just now".into(),
        1 => "a minute ago".into(),
        m @ 2..60 => format!("{m} minutes ago"),
        m if m < 120 => "an hour ago".into(),
        m => format!("{} hours ago", m / 60),
    }
}

/// Keeps workspace `id`'s lookout from going out of date on screen, as the
/// window can be in front with nothing going on in it. A minute after its
/// answer it's drawn again, when what was pulled is no longer news, and then
/// each minute its chip's panel is open, which says how long ago that was.
/// While it's shown, in the window in front, it's checked again in time.
fn aging(id: u64, cx: &mut Context<Root>) -> gpui::Task<()> {
    cx.spawn(async move |this, cx| {
        let mut first = true;
        loop {
            cx.background_executor().timer(FRESH).await;
            let on = this.update(cx, |root, cx| {
                let open = root.chip_panel.get().is_some_and(|opened| opened.ws == id);
                if first || open {
                    cx.notify();
                }
                let shown = root.in_front && root.shown_lookout() == Some(id);
                if shown && root.kept.get(&id).is_some_and(|k| k.at.elapsed() >= AGAIN) {
                    root.keep_current(id, true, cx);
                }
                shown || open
            });
            // Shown again, it's checked, and this starts over.
            if !matches!(on, Ok(true)) {
                return;
            }
            first = false;
        }
    })
}

impl Root {
    /// Checks how the default branch of workspace `id`'s lookout stands,
    /// unless that was asked in the last minute and not `at_once`. What's new
    /// is pulled only when Settings has the lookout pull by itself, and never
    /// while it's unlocked: the checkout is the user's then.
    pub(super) fn keep_current(&mut self, id: u64, at_once: bool, cx: &mut Context<Self>) {
        let last = self.kept.get(&id);
        if last.is_some_and(|k| k.waiting || !at_once && k.at.elapsed() < FRESH) {
            return;
        }
        let unlocked = (self.workspaces.iter()).any(|ws| ws.id == id && ws.unlocked);
        self.ask_current(id, self.auto_pull && !unlocked, cx);
    }

    /// Pulls workspace `id`'s lookout, as the user asked: at once, or after a
    /// check that's on its way.
    fn pull(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(kept) = self.kept.get_mut(&id).filter(|k| !k.pulling) else {
            return;
        };
        kept.pulling = true;
        if !kept.waiting {
            self.ask_current(id, true, cx);
        }
        cx.notify();
    }

    /// The lookouts now pull by themselves: each does.
    pub(super) fn pull_all(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self.workspaces.iter().map(|ws| ws.id).collect();
        for id in ids {
            self.keep_current(id, true, cx);
        }
    }

    fn ask_current(&mut self, id: u64, forward: bool, cx: &mut Context<Self>) {
        let Some(ws) = (self.workspaces.iter()).find(|ws| ws.id == id && ws.lookout().is_some())
        else {
            return;
        };
        let (host, path) = (ws.host.clone(), ws.path.clone());
        let last = self.kept.remove(&id);
        let kept = Kept {
            at: last.as_ref().map_or_else(Instant::now, |k| k.at),
            waiting: true,
            pulling: last.as_ref().is_some_and(|k| k.pulling),
            says: last.and_then(|k| k.says),
            _aging: None,
        };
        self.kept.insert(id, kept);
        cx.notify();
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.keep_current(path.clone(), forward, move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    let Some(kept) = root.kept.get_mut(&id) else {
                        return;
                    };
                    (kept.at, kept.waiting) = (Instant::now(), false);
                    match result {
                        Ok(now) => kept.says = Some(now),
                        Err(e) => {
                            eprintln!("ridge: {path}: checking its default branch: {e}");
                            if let Some(says) = kept.says.as_mut().filter(|_| forward) {
                                says.stuck = Some(e);
                            }
                        }
                    }
                    // Pull was pressed during a check that didn't.
                    if kept.pulling && !forward {
                        root.ask_current(id, true, cx);
                    } else {
                        kept.pulling = false;
                        kept._aging = Some(aging(id, cx));
                    }
                    cx.notify();
                });
            })
        });
    }

    /// The run on screen, or the window, has just come up, or the chip's panel
    /// has opened: a lookout is checked.
    pub(super) fn keep_shown_current(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.shown_lookout() {
            self.keep_current(id, false, cx);
        }
    }

    /// The workspace whose lookout is on screen, if one is.
    fn shown_lookout(&self) -> Option<u64> {
        (self.workspace().filter(|_| !self.overview))
            .filter(|ws| ws.run().is_some_and(|run| ws.is_lookout(run.id)))
            .map(|ws| ws.id)
    }

    /// The default branch of workspace `id`'s repository, as last told; or
    /// else whether it may still be, as it's being asked.
    pub(super) fn trunk_of(&self, id: u64) -> Result<String, bool> {
        let kept = self.kept.get(&id).ok_or(true)?;
        let trunk = kept.says.as_ref().and_then(|now| now.trunk.clone());
        trunk.ok_or(kept.waiting)
    }

    /// How the lookout's default branch stands, in words; none for another
    /// run, or on another branch.
    fn current_says(&self, ws: &Workspace, run: &Run, cx: &App) -> Option<(&Kept, Says)> {
        let kept = self.kept.get(&ws.id).filter(|_| ws.is_lookout(run.id))?;
        let branch = ws.host.read(cx).branch(&run.path)?;
        let says = says(kept.says.as_ref()?, branch, kept.at.elapsed())?;
        Some((kept, says))
    }

    /// The chip's words on how the lookout's branch stands, their color and
    /// the tooltip's; none for another run.
    pub(super) fn current_mark(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &App,
    ) -> Option<(String, Hsla, String)> {
        let (_, says) = self.current_says(ws, run, cx)?;
        let tip = match &says.why {
            Some(why) => format!("{}: {why}", says.title),
            None => says.title,
        };
        Some((says.mark, says.kind.color(t), tip))
    }

    /// The same in the chip's panel: the commits to pull or just pulled, what
    /// stops them, and Pull.
    pub(super) fn current_card(
        &self,
        ws: &Workspace,
        run: &Run,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let (kept, says) = self.current_says(ws, run, cx)?;
        let now = kept.says.as_ref()?;
        let id = ws.id;
        let listed = match says.kind {
            Kind::New => now.behind,
            Kind::Came => now.came,
            // Titles left from before, or not what it's about.
            Kind::Off if now.ahead == 0 && now.unfetched.is_none() => now.behind,
            Kind::Fine | Kind::Off => 0,
        } as usize;
        let titles = now.titles.iter().take(listed).enumerate();
        let more = listed.saturating_sub(now.titles.len());
        // One it can't pull may go once what's in the way is gone.
        let can_pull = now.behind > 0 && now.ahead == 0;
        let checked = match kept.waiting {
            true if !kept.pulling => "Checking…".into(),
            _ => format!("Checked {}", since(kept.at.elapsed())),
        };
        let small = || div().text_size(px(12.)).text_color(t.muted);
        let pull = can_pull.then(|| match kept.pulling {
            true => button(t, "current-pull", "Pulling…", true)
                .opacity(0.5)
                .into_any_element(),
            false => button(t, "current-pull", "Pull", true)
                .on_click(cx.listener(move |this, _, _, cx| this.pull(id, cx)))
                .into_any_element(),
        });
        let title = match says.kind {
            Kind::Off => says.kind.color(t),
            _ => t.bright,
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .px(px(14.))
                .py(px(11.))
                .child(div().text_color(title).child(says.title))
                .children(says.why.map(|why| small().child(why)))
                .children(titles.map(|(i, title)| {
                    Clipped::new(title.clone())
                        .el(("current-commit", i))
                        .text_color(t.text)
                }))
                .children((more > 0).then(|| small().child(format!("and {more} more"))))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .pt(px(2.))
                        .child(small().text_color(t.faint).child(checked))
                        .children(pull),
                ),
        )
    }
}

impl Kind {
    fn color(&self, t: &Theme) -> Hsla {
        match self {
            Kind::Fine => t.muted,
            Kind::New => t.accent,
            Kind::Came => t.added,
            Kind::Off => t.input,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_chip_says_how_the_default_branch_stands() {
        let even = Current {
            trunk: Some("main".into()),
            remote: true,
            ..Default::default()
        };
        let say = |now: &Current, secs| says(now, "main", Duration::from_secs(secs));
        let mark = |now: &Current, secs| say(now, secs).map(|s| (s.mark, s.kind));
        assert_eq!(mark(&even, 130), Some(("up to date".into(), Kind::Fine)));
        let new = Current {
            behind: 3,
            ..even.clone()
        };
        assert_eq!(mark(&new, 90), Some(("3 to pull".into(), Kind::New)));
        let came = Current {
            came: 3,
            ..even.clone()
        };
        assert_eq!(mark(&came, 5), Some(("pulled 3".into(), Kind::Came)));
        assert_eq!(mark(&came, 90), Some(("up to date".into(), Kind::Fine)));
        let stuck = Current {
            behind: 1,
            stuck: Some("a.txt changed here too".into()),
            ..even.clone()
        };
        assert_eq!(mark(&stuck, 5), Some(("1 to pull".into(), Kind::Off)));
        let stuck = say(&stuck, 5).unwrap();
        assert_eq!(stuck.title, "1 commit couldn't be pulled");
        assert_eq!(stuck.why.as_deref(), Some("a.txt changed here too"));
        let ahead = Current {
            ahead: 2,
            behind: 1,
            ..even.clone()
        };
        assert_eq!(mark(&ahead, 5), Some(("2 not pushed".into(), Kind::Off)));
        let gone = Current {
            unfetched: Some("no network".into()),
            ..even.clone()
        };
        assert_eq!(mark(&gone, 5), Some(("can't check".into(), Kind::Off)));
        // With no remote, or on another branch, it says nothing.
        let alone = Current {
            remote: false,
            ..even.clone()
        };
        assert_eq!(mark(&alone, 5), None);
        assert_eq!(says(&even, "old-idea", Duration::ZERO), None);
    }
}

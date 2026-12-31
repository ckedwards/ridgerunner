//! Keeping the lookout's checkout current: when its default branch is fetched
//! and fast-forwarded, which `ridged` does, and what the chip says of it.

use super::*;
use proto::Current;

/// How long after asking the lookout asks again as it's shown.
const FRESH: Duration = Duration::from_secs(60);

/// How a workspace's lookout stands, as last asked.
pub(super) struct Kept {
    /// When it was asked, or answered.
    at: Instant,
    waiting: bool,
    says: Option<Current>,
}

/// What the chip says after the branch, and in its tooltip.
#[derive(Debug, PartialEq)]
struct Says {
    mark: String,
    tip: String,
    kind: Kind,
}

#[derive(Debug, PartialEq)]
enum Kind {
    /// Nothing to do.
    Fine,
    /// Commits just came in.
    New,
    /// It isn't kept current: why is in the tooltip.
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
fn says(now: &Current, branch: &str, unlocked: bool, ago: Duration) -> Option<Says> {
    let trunk = now
        .trunk
        .as_deref()
        .filter(|t| now.remote && *t == branch)?;
    let off = |mark: String, tip: String| {
        Some(Says {
            mark,
            tip,
            kind: Kind::Off,
        })
    };
    if let Some(why) = &now.unfetched {
        return off(
            "not fetched".into(),
            format!("Couldn't fetch {trunk}: {why}"),
        );
    }
    let behind = commits(now.behind);
    if now.ahead > 0 {
        let ahead = commits(now.ahead);
        let tip = match now.behind {
            0 => format!(
                "{trunk} has {ahead} here that origin doesn't. New runs start from origin's {trunk}, without them."
            ),
            _ => format!(
                "{trunk} has {ahead} here that origin doesn't, so the {behind} new there can't come in. New runs start from origin's {trunk}."
            ),
        };
        return off(format!("↑ {}", now.ahead), tip);
    }
    if let Some(why) = &now.stuck {
        return off(
            format!("↓ {}", now.behind),
            format!("{behind} can't come in: {why}"),
        );
    }
    if now.behind > 0 {
        let when = match unlocked {
            true => "They come in once the lookout is locked",
            false => "They come in as the lookout is shown",
        };
        return Some(Says {
            mark: format!("↓ {}", now.behind),
            tip: format!("{trunk} is {behind} behind origin. {when}."),
            kind: Kind::Fine,
        });
    }
    if now.came > 0 && ago < FRESH {
        return Some(Says {
            mark: format!("↓ {} just now", now.came),
            tip: format!(
                "{} came in on {trunk}, by a fast-forward.",
                commits(now.came)
            ),
            kind: Kind::New,
        });
    }
    Some(Says {
        mark: "up to date".into(),
        tip: format!("{trunk}, as origin has it, fetched {}.", since(ago)),
        kind: Kind::Fine,
    })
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

impl Root {
    /// Brings the default branch of workspace `id`'s lookout up to the
    /// remote's, unless it was asked for in the last minute and not `at_once`.
    /// While it's unlocked it's only fetched: the checkout is the user's.
    pub(super) fn keep_current(&mut self, id: u64, at_once: bool, cx: &mut Context<Self>) {
        let Some(ws) = (self.workspaces.iter()).find(|ws| ws.id == id && ws.lookout().is_some())
        else {
            return;
        };
        let last = self.kept.get(&id);
        if last.is_some_and(|k| k.waiting || !at_once && k.at.elapsed() < FRESH) {
            return;
        }
        let kept = Kept {
            at: Instant::now(),
            waiting: true,
            says: last.and_then(|k| k.says.clone()),
        };
        let (host, path, forward) = (ws.host.clone(), ws.path.clone(), !ws.unlocked);
        self.kept.insert(id, kept);
        let this = cx.entity().downgrade();
        host.update(cx, |host, _| {
            host.keep_current(path.clone(), forward, move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    if let Err(e) = &result {
                        eprintln!("ridge: {path}: keeping it current: {e}");
                    }
                    if let Some(kept) = root.kept.get_mut(&id) {
                        (kept.at, kept.waiting) = (Instant::now(), false);
                        kept.says = result.ok();
                    }
                    cx.notify();
                });
            })
        });
    }

    /// The run on screen, or the window, has just come up: a lookout is
    /// brought up to date.
    pub(super) fn keep_shown_current(&mut self, cx: &mut Context<Self>) {
        let shown = (self.workspace().filter(|_| !self.overview))
            .filter(|ws| ws.run().is_some_and(|run| ws.is_lookout(run.id)))
            .map(|ws| ws.id);
        if let Some(id) = shown {
            self.keep_current(id, false, cx);
        }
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
        let kept = self.kept.get(&ws.id).filter(|_| ws.is_lookout(run.id))?;
        let branch = ws.host.read(cx).branch(&run.path)?;
        let says = says(kept.says.as_ref()?, branch, ws.unlocked, kept.at.elapsed())?;
        let color = match says.kind {
            Kind::Fine => t.muted,
            Kind::New => t.added,
            Kind::Off => t.input,
        };
        Some((says.mark, color, says.tip))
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
        let say = |now: &Current, secs| says(now, "main", false, Duration::from_secs(secs));
        let mark = |now: &Current, secs| say(now, secs).map(|s| (s.mark, s.kind));
        assert_eq!(mark(&even, 130), Some(("up to date".into(), Kind::Fine)));
        assert!(say(&even, 130).unwrap().tip.ends_with("2 minutes ago."));
        let came = Current {
            came: 3,
            ..even.clone()
        };
        assert_eq!(mark(&came, 5), Some(("↓ 3 just now".into(), Kind::New)));
        assert_eq!(mark(&came, 90), Some(("up to date".into(), Kind::Fine)));
        let stuck = Current {
            behind: 1,
            stuck: Some("a.txt changed here too".into()),
            ..even.clone()
        };
        assert_eq!(mark(&stuck, 5), Some(("↓ 1".into(), Kind::Off)));
        let tip = say(&stuck, 5).unwrap().tip;
        assert_eq!(tip, "1 commit can't come in: a.txt changed here too");
        let ahead = Current {
            ahead: 2,
            behind: 1,
            ..even.clone()
        };
        assert_eq!(mark(&ahead, 5), Some(("↑ 2".into(), Kind::Off)));
        let gone = Current {
            unfetched: Some("no network".into()),
            ..even.clone()
        };
        assert_eq!(mark(&gone, 5), Some(("not fetched".into(), Kind::Off)));
        // With no remote, or on another branch, it says nothing.
        let alone = Current {
            remote: false,
            ..even.clone()
        };
        assert_eq!(mark(&alone, 5), None);
        assert_eq!(says(&even, "old-idea", false, Duration::ZERO), None);
    }
}

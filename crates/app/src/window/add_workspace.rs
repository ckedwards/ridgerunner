//! The add-workspace dialog, in steps: where the workspace is (this
//! machine, an SSH host or a container), which host or container, then its
//! folder, typed or browsed for. Browse is the system's folder picker here;
//! elsewhere, which it can't see, a small browser of the app's own pops up
//! over the dialog, listing folders through the host's `ridged`. Create
//! looks at the folder and adds it; one with a devcontainer asks first
//! whether to open in it. The places added before are on the first step, to
//! add again in one go.

use super::*;
use crate::field::Field;
use crate::link::Hop;
use gpui::ScrollHandle;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use proto::{Kind, Listing, RunningContainer};

/// The recent places on the first step, and the known hosts on the second.
const LISTED: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Where {
    Local,
    Remote,
    Container,
}

const WHERES: [Where; 3] = [Where::Local, Where::Remote, Where::Container];

pub(super) struct AddWorkspace {
    step: Step,
    /// A folder with a devcontainer, looked at: open it in its devcontainer
    /// (true) or as a plain folder. Shown over the step it came from.
    choose: Option<(Entity<Host>, String, Place, bool)>,
    error: Option<String>,
    /// Looking at the place to add.
    busy: bool,
}

// There's one step, in one dialog, so its size doesn't matter, and boxing
// the folder step would break the matches on its fields.
#[allow(clippy::large_enum_variant)]
enum Step {
    /// Where the workspace is, then the recent places: `pick` runs over
    /// both.
    Where {
        pick: usize,
    },
    /// Which SSH host: typed, or picked from those known.
    Host {
        field: Field,
        pick: Option<usize>,
        known: Vec<String>,
    },
    /// Which container running on this machine, whose host lists them.
    Container {
        host: Entity<Host>,
        /// None while they're listed.
        list: Option<Result<Vec<RunningContainer>, String>>,
        pick: usize,
        scroll: ScrollHandle,
    },
    Folder(Folder),
}

/// The folder step: the folder on the host, typed or browsed for.
struct Folder {
    from: Where,
    host: Entity<Host>,
    /// What goes before the folder in the place's text: nothing here,
    /// `ssh:devbox:`, `docker:web:`.
    prefix: String,
    field: Field,
    /// Browsing an SSH host's folders or a container's, over the dialog.
    browser: Option<Browser>,
}

/// The browser that pops up over the folder step: a folder on the host,
/// its folders listed to go into.
struct Browser {
    /// The folder shown, as `ridged` resolved it; None until it answers.
    path: Option<String>,
    folders: Vec<String>,
    /// The folder asked for and not yet listed.
    going: Option<String>,
    /// Typed: narrows the folders, or a path to go to.
    field: Field,
    pick: Option<usize>,
    scroll: ScrollHandle,
}

impl AddWorkspace {
    pub(super) fn new() -> Self {
        Self {
            step: Step::Where { pick: 0 },
            choose: None,
            error: None,
            busy: false,
        }
    }

    fn folder(&mut self) -> Option<&mut Folder> {
        match &mut self.step {
            Step::Folder(folder) => Some(folder),
            _ => None,
        }
    }

    fn browser(&mut self) -> Option<&mut Browser> {
        self.folder()?.browser.as_mut()
    }

    fn host(&self) -> Option<Entity<Host>> {
        self.step.host()
    }
}

impl Step {
    /// The host the step holds, which goes when the step does unless a
    /// workspace uses it.
    fn host(&self) -> Option<Entity<Host>> {
        match self {
            Step::Container { host, .. } => Some(host.clone()),
            Step::Folder(folder) => Some(folder.host.clone()),
            _ => None,
        }
    }
}

impl Browser {
    fn new() -> Self {
        Self {
            path: None,
            folders: Vec::new(),
            going: None,
            field: Field::new("", "Type to narrow the folders, or a path to go to"),
            pick: None,
            scroll: ScrollHandle::new(),
        }
    }

    /// Typed as a path to go to, rather than to narrow the folders.
    fn typed_path(&self) -> Option<&str> {
        let text = self.field.text.trim();
        (text.starts_with('/') || text.starts_with('~')).then_some(text)
    }

    /// The folders that match what is typed; those starting with `.` only
    /// when it does too.
    fn shown(&self) -> Vec<&str> {
        if self.typed_path().is_some() {
            return Vec::new();
        }
        let text = self.field.text.to_lowercase();
        (self.folders.iter())
            .filter(|name| !name.starts_with('.') || text.starts_with('.'))
            .filter(|name| name.to_lowercase().contains(&text))
            .map(String::as_str)
            .collect()
    }

    /// The row the list's ".." takes before the folders, out of the root.
    fn up_row(&self) -> usize {
        usize::from(self.path.as_deref().is_some_and(|p| p != "/"))
    }

    fn repick(&mut self) {
        let any = !self.field.text.is_empty() && !self.shown().is_empty();
        self.pick = any.then_some(0);
        self.scroll.scroll_to_item(0);
    }
}

fn child_path(path: &str, name: &str) -> String {
    match path {
        "/" => format!("/{name}"),
        _ => format!("{path}/{name}"),
    }
}

fn parent_path(path: &str) -> Option<String> {
    let (head, _) = path.rsplit_once('/').filter(|_| path != "/")?;
    Some(if head.is_empty() { "/" } else { head }.to_string())
}

/// The hosts named in an SSH config's `Host` lines, leaving out patterns.
fn ssh_config_hosts(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|line| {
            let (key, rest) = line
                .trim()
                .split_once(|c: char| c.is_whitespace() || c == '=')?;
            key.eq_ignore_ascii_case("host").then_some(rest)
        })
        .flat_map(|rest| {
            rest.trim_start_matches(|c: char| c.is_whitespace() || c == '=')
                .split_whitespace()
                .filter(|host| !host.contains(['*', '?', '!']))
                .map(String::from)
        })
        .collect()
}

impl Root {
    pub(super) fn open_add_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.add_workspace = Some(AddWorkspace::new());
        window.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn close_add_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(host) = self.add_workspace.take().and_then(|d| d.host()) {
            self.forget_host(&host, cx);
        }
        self.focus_active(window, cx);
        cx.notify();
    }

    /// Stops a host the dialog reached, unless a workspace or run uses it.
    fn forget_host(&mut self, host: &Entity<Host>, cx: &mut Context<Self>) {
        let used = self
            .workspaces
            .iter()
            .any(|ws| ws.host == *host || ws.runs.iter().any(|run| run.place.host == *host));
        if !used {
            self.hosts.retain(|h| h != host);
            host.update(cx, |h, _| h.stop());
        }
    }

    /// Goes to another step, leaving the host of the one it was on.
    fn add_step(&mut self, step: Step, cx: &mut Context<Self>) {
        let Some(dialog) = self.add_workspace.as_mut() else {
            return;
        };
        let old = std::mem::replace(&mut dialog.step, step);
        dialog.error = None;
        if let Some(host) = old
            .host()
            .filter(|host| dialog.host().as_ref() != Some(host))
        {
            self.forget_host(&host, cx);
        }
        cx.notify();
    }

    fn choose_where(&mut self, place: Where, cx: &mut Context<Self>) {
        match place {
            Where::Local => self.open_folder(Target { hops: Vec::new() }, Where::Local, cx),
            Where::Remote => self.open_hosts(String::new(), cx),
            Where::Container => self.list_containers(cx),
        }
    }

    /// The SSH host step: the hosts of places added before, then those in
    /// `~/.ssh/config`.
    fn open_hosts(&mut self, text: String, cx: &mut Context<Self>) {
        let mut known: Vec<String> = (self.recent.iter())
            .filter_map(|place| match parse_place(place).ok()?.0.hops.as_slice() {
                [Hop::Ssh(host)] => Some(host.clone()),
                _ => None,
            })
            .collect();
        if let Some(home) = std::env::var_os("HOME") {
            let config = std::path::Path::new(&home).join(".ssh/config");
            if let Ok(text) = std::fs::read_to_string(config) {
                known.extend(ssh_config_hosts(&text));
            }
        }
        let mut seen = std::collections::HashSet::new();
        known.retain(|host| seen.insert(host.clone()));
        let step = Step::Host {
            field: Field::new(text, "devbox, user@devbox"),
            pick: None,
            known,
        };
        self.add_step(step, cx);
    }

    fn matching_hosts<'a>(text: &str, known: &'a [String]) -> Vec<&'a str> {
        let text = text.trim().to_lowercase();
        (known.iter())
            .filter(|host| host.to_lowercase().contains(&text))
            .take(LISTED)
            .map(String::as_str)
            .collect()
    }

    fn list_containers(&mut self, cx: &mut Context<Self>) {
        let host = self.host_for(Target { hops: Vec::new() }, cx);
        let step = Step::Container {
            host: host.clone(),
            list: None,
            pick: 0,
            scroll: ScrollHandle::new(),
        };
        self.add_step(step, cx);
        let this = cx.entity().downgrade();
        let asker = host.clone();
        host.update(cx, |h, _| {
            h.containers(move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    if let Some(Step::Container { host, list, .. }) =
                        root.add_workspace.as_mut().map(|d| &mut d.step)
                        && *host == asker
                    {
                        *list = Some(result);
                    }
                    cx.notify();
                });
            })
        });
    }

    /// The folder step on a host.
    fn open_folder(&mut self, target: Target, from: Where, cx: &mut Context<Self>) {
        let prefix = match target.hops.is_empty() {
            true => String::new(),
            false => format!("{target}:"),
        };
        let host = self.host_for(target, cx);
        let step = Step::Folder(Folder {
            from,
            host,
            prefix,
            field: Field::new(
                "",
                match from {
                    Where::Container => "/workspace",
                    _ => "~/code/app",
                },
            ),
            browser: None,
        });
        self.add_step(step, cx);
    }

    /// Browses for the folder: in the system's picker here, or in the
    /// app's own browser on an SSH host or in a container, from the folder
    /// typed if there is one.
    fn browse(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.add_workspace.as_mut().and_then(|d| d.folder()) else {
            return;
        };
        if folder.from == Where::Local {
            let picked = cx.prompt_for_paths(gpui::PathPromptOptions {
                files: false,
                directories: true,
                multiple: false,
                prompt: Some("Choose".into()),
            });
            cx.spawn(async move |this, cx| {
                let picked = picked.await;
                let _ = this.update(cx, |root, cx| {
                    let Some(dialog) = root.add_workspace.as_mut() else {
                        return;
                    };
                    match (picked, &mut dialog.step) {
                        (Ok(Ok(Some(paths))), Step::Folder(folder)) => {
                            if let Some(path) = paths.first() {
                                folder.field.set(path.to_string_lossy());
                                dialog.error = None;
                            }
                        }
                        (Ok(Err(e)), _) => {
                            dialog.error = Some(format!("The folder picker didn't open: {e}"));
                        }
                        _ => {}
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }
        let start = match folder.field.text.trim() {
            "" => Self::browse_home(folder.from).to_string(),
            typed => typed.to_string(),
        };
        folder.browser = Some(Browser::new());
        self.go_to(start, cx);
    }

    /// Where browsing starts with nothing typed: the home folder, or a
    /// container's root.
    fn browse_home(from: Where) -> &'static str {
        match from {
            Where::Container => "/",
            _ => "~",
        }
    }

    /// Puts the folder the browser shows in the field, and closes it.
    fn choose_browsed(&mut self, cx: &mut Context<Self>) {
        if let Some(folder) = self.add_workspace.as_mut().and_then(|d| d.folder())
            && let Some(path) = folder.browser.as_ref().and_then(|b| b.path.clone())
        {
            folder.field.set(path);
            folder.browser = None;
        }
        cx.notify();
    }

    fn close_browser(&mut self, cx: &mut Context<Self>) {
        if let Some(dialog) = self.add_workspace.as_mut() {
            dialog.error = None;
            if let Some(folder) = dialog.folder() {
                folder.browser = None;
            }
        }
        cx.notify();
    }

    /// Lists the folder at `path` on the folder step's host, and shows it
    /// in the browser once listed.
    fn go_to(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(dialog) = self.add_workspace.as_mut() else {
            return;
        };
        dialog.error = None;
        let Some(folder) = dialog.folder() else {
            return;
        };
        let Some(browser) = folder.browser.as_mut() else {
            return;
        };
        browser.going = Some(path.clone());
        let host = folder.host.clone();
        let this = cx.entity().downgrade();
        let asker = host.clone();
        host.update(cx, |h, _| {
            h.list_dir(path.clone(), move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    root.listed(&asker, &path, result, cx);
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    fn listed(
        &mut self,
        host: &Entity<Host>,
        asked: &str,
        result: Result<Listing, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.add_workspace.as_mut() else {
            return;
        };
        let Step::Folder(folder) = &mut dialog.step else {
            return;
        };
        let home = Self::browse_home(folder.from);
        let Some(browser) = folder.browser.as_mut() else {
            return;
        };
        if folder.host != *host || browser.going.as_deref() != Some(asked) {
            return;
        }
        browser.going = None;
        match result {
            Ok(listing) => {
                browser.path = Some(listing.path);
                browser.folders = (listing.entries.into_iter())
                    .filter(|entry| entry.kind == Kind::Dir)
                    .map(|entry| entry.name)
                    .collect();
                browser.field.set("");
                browser.repick();
            }
            // A folder typed that isn't there: start from home instead.
            Err(_) if browser.path.is_none() && asked != home => self.go_to(home.into(), cx),
            Err(e) => dialog.error = Some(e),
        }
    }

    fn go_up(&mut self, cx: &mut Context<Self>) {
        let parent = (self.add_workspace.as_mut().and_then(|d| d.browser()))
            .and_then(|browser| parent_path(browser.path.as_deref()?));
        if let Some(parent) = parent {
            self.go_to(parent, cx);
        }
    }

    /// Goes into the folder picked, or to the path typed.
    fn open_picked(&mut self, cx: &mut Context<Self>) {
        let Some(browser) = self.add_workspace.as_mut().and_then(|d| d.browser()) else {
            return;
        };
        let next = match (browser.typed_path(), browser.pick, browser.path.as_deref()) {
            (Some(typed), _, _) => Some(typed.to_string()),
            (None, Some(i), Some(path)) => browser.shown().get(i).map(|n| child_path(path, n)),
            _ => None,
        };
        if let Some(next) = next {
            self.go_to(next, cx);
        }
    }

    /// Back a step from the folder: to the host or container it's on.
    fn folder_back(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.add_workspace.as_mut().and_then(|d| d.folder()) else {
            return;
        };
        match folder.from {
            Where::Local => self.add_step(Step::Where { pick: 0 }, cx),
            Where::Remote => {
                let host = folder.host.read(cx).target.short().to_string();
                self.open_hosts(host, cx);
            }
            Where::Container => self.list_containers(cx),
        }
    }

    /// Adds the folder typed or browsed for.
    fn create(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.add_workspace.as_mut() else {
            return;
        };
        let Some(folder) = dialog.folder() else {
            return;
        };
        match folder.field.text.trim() {
            "" => dialog.error = Some("Type a folder, or browse for one.".into()),
            path => {
                let place = format!("{}{path}", folder.prefix);
                self.submit_place(place, cx);
            }
        }
        cx.notify();
    }

    /// Looks at a place, through its host's `ridged`, and adds it: a folder
    /// already open is shown instead. Then on to its first run.
    fn submit_place(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(dialog) = self.add_workspace.as_mut().filter(|d| !d.busy) else {
            return;
        };
        let (target, path) = match parse_place(&text) {
            Ok(place) => place,
            Err(e) => {
                dialog.error = Some(e);
                cx.notify();
                return;
            }
        };
        dialog.busy = true;
        dialog.error = None;
        let host = self.host_for(target, cx);
        let this = cx.entity().downgrade();
        host.clone().update(cx, |h, _| {
            h.probe(path, move |result, cx| {
                let _ = this.update(cx, |root, cx| {
                    root.probed(host, text, result, cx);
                    cx.notify();
                });
            })
        });
        cx.notify();
    }

    fn probed(
        &mut self,
        host: Entity<Host>,
        text: String,
        result: Result<Place, String>,
        cx: &mut Context<Self>,
    ) {
        let place = match result {
            Ok(place) => place,
            Err(e) => {
                if let Some(dialog) = self.add_workspace.as_mut() {
                    dialog.busy = false;
                    dialog.error = Some(e);
                }
                return;
            }
        };
        let known = self
            .workspaces
            .iter()
            .position(|ws| ws.host == host && ws.path == place.path);
        match (known, place.devcontainer, self.add_workspace.as_mut()) {
            (None, true, Some(dialog)) => {
                dialog.busy = false;
                dialog.choose = Some((host, text, place, true));
            }
            _ => self.add_probed(host, text, place, false, cx),
        }
    }

    /// Adds a place looked at, or shows it if it is open already.
    fn add_probed(
        &mut self,
        host: Entity<Host>,
        text: String,
        place: Place,
        devcontainer: bool,
        cx: &mut Context<Self>,
    ) {
        self.recent.retain(|p| p != &text);
        self.recent.insert(0, text);
        self.recent.truncate(50);
        let known = self
            .workspaces
            .iter()
            .position(|ws| ws.host == host && ws.path == place.path);
        self.overview = false;
        match known {
            Some(index) => {
                self.active = index;
                self.refocus = true;
            }
            None => {
                let flow = lookout::flow_of(&place, &host.read(cx).target);
                let mut ws = Workspace::new(host, place.path, devcontainer, cx);
                let colors = Theme::get(cx).terminal;
                let agent = self.default_agent.unwrap_or_default();
                ws.learn_flow(flow, agent, colors, cx);
                self.just_added = Some(ws.id);
                self.workspaces.push(ws);
                self.active = self.workspaces.len() - 1;
            }
        }
        // After the workspace, so the host it shares with the step stays.
        if let Some(step_host) = self.add_workspace.take().and_then(|d| d.host()) {
            self.forget_host(&step_host, cx);
        }
        // A repository's lookout is there to ask, or to start a run from.
        match self.workspace().is_some_and(|ws| ws.lookout().is_some()) {
            true => self.refocus = true,
            false if known.is_none() => self.start_new_run(cx),
            false => {}
        }
        self.save(cx);
    }

    /// Opens the folder looked at as chosen: in its devcontainer or plain.
    fn confirm_choice(&mut self, cx: &mut Context<Self>) {
        if let Some((host, text, place, devcontainer)) =
            self.add_workspace.as_mut().and_then(|d| d.choose.take())
        {
            self.add_probed(host, text, place, devcontainer, cx);
        }
        cx.notify();
    }

    /// Acts on what the first step's keys are on: a kind of place, or a
    /// recent place.
    fn where_picked(&mut self, pick: usize, cx: &mut Context<Self>) {
        match WHERES.get(pick) {
            Some(place) => self.choose_where(*place, cx),
            None => {
                if let Some(place) = self.recent.get(pick - WHERES.len()).cloned() {
                    self.submit_place(place, cx);
                }
            }
        }
    }

    /// Back a step: from the first, out of the dialog.
    fn step_back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.add_workspace.as_ref().map(|d| &d.step) {
            Some(Step::Where { .. }) => self.close_add_workspace(window, cx),
            Some(Step::Host { .. }) => self.add_step(Step::Where { pick: 1 }, cx),
            Some(Step::Container { .. }) => self.add_step(Step::Where { pick: 2 }, cx),
            Some(Step::Folder(_)) => self.folder_back(cx),
            None => {}
        }
    }

    /// Goes on from the SSH host step with the host picked or typed.
    fn host_picked(&mut self, cx: &mut Context<Self>) {
        let Some(Step::Host { field, pick, known }) = self.add_workspace.as_ref().map(|d| &d.step)
        else {
            return;
        };
        let host = match pick {
            Some(i) => Self::matching_hosts(&field.text, known)
                .get(*i)
                .map(|h| h.to_string()),
            None => Some(field.text.trim().to_string()),
        }
        .unwrap_or_default();
        if host.is_empty() || host.contains(char::is_whitespace) || host.contains([':', '/']) {
            if let Some(dialog) = self.add_workspace.as_mut() {
                dialog.error = Some("Type a host as ssh knows it: devbox, or user@devbox".into());
            }
            cx.notify();
            return;
        }
        let target = Target {
            hops: vec![Hop::Ssh(host)],
        };
        self.open_folder(target, Where::Remote, cx);
    }

    /// Goes on from the container step with the container picked.
    fn container_picked(&mut self, pick: usize, cx: &mut Context<Self>) {
        let Some(Step::Container {
            list: Some(Ok(list)),
            ..
        }) = self.add_workspace.as_ref().map(|d| &d.step)
        else {
            return;
        };
        let Some(container) = list.get(pick) else {
            return;
        };
        let target = Target {
            hops: vec![Hop::Container {
                engine: container.engine.clone(),
                name: container.name.clone(),
                user: None,
            }],
        };
        self.open_folder(target, Where::Container, cx);
    }

    /// Keys while the add-workspace dialog is open, those its field leaves
    /// and those it takes before the field: Enter and Esc, ↑ and ↓ for its
    /// lists, and in the browser → to go in and ← or ⌫ with nothing typed
    /// to go up. Whether it took `key`.
    pub(super) fn add_workspace_key(
        &mut self,
        key: &str,
        m: gpui::Modifiers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let recent = self.recent.len().min(LISTED);
        let Some(dialog) = self.add_workspace.as_mut() else {
            return false;
        };
        if let Some(choose) = dialog.choose.as_mut() {
            match key {
                "escape" => dialog.choose = None,
                "enter" => self.confirm_choice(cx),
                "up" | "down" | "tab" => choose.3 = !choose.3,
                _ => return false,
            }
            cx.notify();
            return true;
        }
        if dialog.busy {
            if key == "escape" {
                self.close_add_workspace(window, cx);
            }
            return true;
        }
        let step = |pick: &mut usize, count: usize| match key {
            "down" if count > 0 => *pick = (*pick + 1) % count,
            "up" if count > 0 => *pick = (*pick + count - 1) % count,
            _ => {}
        };
        match &mut dialog.step {
            Step::Where { pick } => match key {
                "escape" => self.step_back(window, cx),
                "enter" => {
                    let pick = *pick;
                    self.where_picked(pick, cx);
                }
                "up" | "down" => step(pick, WHERES.len() + recent),
                _ => return false,
            },
            Step::Host { field, pick, known } => match key {
                "escape" => self.step_back(window, cx),
                "enter" => self.host_picked(cx),
                "down" | "up" => {
                    let count = Self::matching_hosts(&field.text, known).len();
                    if count > 0 {
                        let mut at = pick.unwrap_or(if key == "down" { count - 1 } else { 0 });
                        step(&mut at, count);
                        *pick = Some(at);
                    }
                }
                _ => return false,
            },
            Step::Container { list, pick, .. } => match key {
                "escape" => self.step_back(window, cx),
                "enter" => {
                    let pick = *pick;
                    self.container_picked(pick, cx);
                }
                "up" | "down" => {
                    let count = list
                        .as_ref()
                        .and_then(|l| l.as_ref().ok())
                        .map_or(0, Vec::len);
                    step(pick, count);
                }
                _ => return false,
            },
            Step::Folder(Folder {
                browser: Some(browser),
                ..
            }) => {
                let empty = browser.field.text.is_empty();
                match key {
                    "escape" if !empty => {
                        browser.field.set("");
                        browser.repick();
                    }
                    "escape" => self.close_browser(cx),
                    "enter" if m.control => self.choose_browsed(cx),
                    "enter" if empty && browser.pick.is_none() => self.choose_browsed(cx),
                    "enter" => self.open_picked(cx),
                    // → goes in where it would move the cursor to no end.
                    "right" if empty || browser.pick.is_some() => self.open_picked(cx),
                    "backspace" | "left" if empty => self.go_up(cx),
                    "down" | "up" => {
                        let count = browser.shown().len();
                        if count > 0 {
                            let mut at =
                                (browser.pick).unwrap_or(if key == "down" { count - 1 } else { 0 });
                            step(&mut at, count);
                            browser.pick = Some(at);
                            browser.scroll.scroll_to_item(at + browser.up_row());
                        }
                    }
                    _ => return false,
                }
            }
            Step::Folder(_) => match key {
                "escape" => self.step_back(window, cx),
                "enter" => self.create(cx),
                _ => return false,
            },
        }
        cx.notify();
        true
    }

    /// The dialog's fields, at each frame: the one in use is made if it
    /// isn't and has the keys, or the dialog has them where it has no
    /// field in use.
    pub(super) fn show_add_workspace_fields(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialog) = self.add_workspace.as_mut() else {
            return;
        };
        let field = match &mut dialog.step {
            _ if dialog.choose.is_some() => None,
            Step::Host { field, .. } => Some(field),
            Step::Folder(Folder {
                browser: Some(browser),
                ..
            }) => Some(&mut browser.field),
            Step::Folder(folder) => Some(&mut folder.field),
            Step::Where { .. } | Step::Container { .. } => None,
        };
        match field {
            Some(field) => field.show(window, cx, Self::add_workspace_typed),
            None if !self.focus.is_focused(window) => window.focus(&self.focus, cx),
            None => {}
        }
    }

    /// Something typed in one of the dialog's fields: the list under it
    /// narrows, and what was wrong is forgotten.
    fn add_workspace_typed(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.add_workspace.as_mut() else {
            return;
        };
        dialog.error = None;
        match &mut dialog.step {
            Step::Host { field, pick, .. } => {
                field.pull(cx);
                *pick = None;
            }
            Step::Folder(folder) => {
                folder.field.pull(cx);
                if let Some(browser) = folder.browser.as_mut() {
                    browser.field.pull(cx);
                    browser.repick();
                }
            }
            Step::Where { .. } | Step::Container { .. } => {}
        }
        cx.notify();
    }
}

/// A row of a list in the dialog, lit when the keys are on it.
fn row(t: &Theme, id: SharedString, on: bool) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .px(px(10.))
        .py(px(5.))
        .rounded(px(4.))
        .cursor_pointer()
        .text_color(if on { t.bright } else { t.text })
        .when(on, |d| d.bg(t.hover))
        .hover(|s| s.bg(t.hover))
}

fn note(t: &Theme, text: impl Into<SharedString>) -> Div {
    div().text_color(t.muted).child(text.into())
}

fn small(t: &Theme, text: impl Into<SharedString>) -> Div {
    div()
        .text_color(t.faint)
        .text_size(px(12.))
        .child(text.into())
}

fn section(t: &Theme, title: &'static str) -> Div {
    div()
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(t.muted)
        .child(title)
}

/// The dialog's last line: what the keys do, then its buttons.
fn footer(t: &Theme, hint: &'static str) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .child(small(t, hint))
        .child(div().flex_1())
}

impl Root {
    /// The add-workspace dialog, at its step.
    pub(super) fn add_workspace_dialog(
        &self,
        t: &Theme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let dialog = self.add_workspace.as_ref()?;
        if let Some((_, _, place, devcontainer)) = &dialog.choose {
            return Some(self.devcontainer_choice(t, &place.path, *devcontainer, cx));
        }
        let card = dialog_card(t, 560.).child(dialog_title(t, "Add a workspace"));
        let card = match &dialog.step {
            Step::Where { pick } => self.where_step(t, card, *pick, cx),
            Step::Host { field, pick, known } => self.host_step(t, card, field, *pick, known, cx),
            Step::Container {
                list, pick, scroll, ..
            } => self.container_step(t, card, list.as_ref(), *pick, scroll, cx),
            Step::Folder(folder) => self.folder_step(t, card, folder, cx),
        };
        let browser = match &dialog.step {
            Step::Folder(folder) => {
                (folder.browser.as_ref()).map(|b| self.browser_card(t, folder, b, cx))
            }
            _ => None,
        };
        Some(match browser {
            Some(browser) => div()
                .absolute()
                .inset_0()
                .child(overlay(card))
                .child(overlay(browser))
                .into_any_element(),
            None => overlay(card),
        })
    }

    /// What is wrong, or that the place is being looked at.
    fn add_status(&self, t: &Theme, trouble: Option<String>) -> Option<Div> {
        let dialog = self.add_workspace.as_ref()?;
        let (text, color) = match (&dialog.error, dialog.busy, trouble) {
            (Some(e), _, _) => (e.clone(), t.error),
            (None, true, Some(trouble)) => (trouble, t.muted),
            (None, true, None) => ("Looking…".into(), t.muted),
            _ => return None,
        };
        Some(div().text_color(color).text_size(px(12.)).child(text))
    }

    fn back_button(&self, t: &Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        button(t, "add-back", "Back", false)
            .on_click(cx.listener(|this, _, window, cx| this.step_back(window, cx)))
    }

    fn where_step(&self, t: &Theme, card: Div, pick: usize, cx: &mut Context<Self>) -> Div {
        let options = [
            ("where-local", "Local", "A folder on this machine."),
            (
                "where-remote",
                "Remote",
                "A folder on an SSH host, reached with ssh as you have it set up.",
            ),
            (
                "where-container",
                "Container",
                "A folder in a docker or podman container running here.",
            ),
        ];
        let mut card = card;
        for (i, (id, title, text)) in options.into_iter().enumerate() {
            card = card.child(
                option_card(t, id, pick == i, false, title, text)
                    .on_click(cx.listener(move |this, _, _, cx| this.choose_where(WHERES[i], cx))),
            );
        }
        let mut recent = div().flex().flex_col();
        for (i, place) in self.recent.iter().take(LISTED).enumerate() {
            let at = WHERES.len() + i;
            recent = recent.child(
                row(t, SharedString::from(format!("recent-{i}")), pick == at)
                    .on_click(cx.listener(move |this, _, _, cx| this.where_picked(at, cx)))
                    .child(place.clone()),
            );
        }
        card.children(self.add_status(t, None))
            .when(!self.recent.is_empty(), |d| {
                d.child(section(t, "Recent")).child(recent)
            })
            .child(
                footer(t, "Enter picks · ↑↓ moves")
                    .when(!self.workspaces.is_empty(), |d| {
                        d.child(button(t, "add-cancel", "Cancel", false).on_click(
                            cx.listener(|this, _, window, cx| this.close_add_workspace(window, cx)),
                        ))
                    })
                    .child(
                        button(t, "add-next", "Next ›", true).on_click(
                            cx.listener(move |this, _, _, cx| this.where_picked(pick, cx)),
                        ),
                    ),
            )
    }

    fn host_step(
        &self,
        t: &Theme,
        card: Div,
        field: &Field,
        pick: Option<usize>,
        known: &[String],
        cx: &mut Context<Self>,
    ) -> Div {
        let mut list = div().flex().flex_col();
        let hosts = Self::matching_hosts(&field.text, known);
        for (i, host) in hosts.iter().enumerate() {
            list = list.child(
                row(t, SharedString::from(format!("host-{i}")), pick == Some(i))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(Step::Host { pick, .. }) =
                            this.add_workspace.as_mut().map(|d| &mut d.step)
                        {
                            *pick = Some(i);
                        }
                        this.host_picked(cx);
                    }))
                    .child(host.to_string()),
            );
        }
        card.child(note(
            t,
            "Which SSH host? As ssh knows it, from ~/.ssh/config or otherwise.",
        ))
        .child(field.view(34., t))
        .children(self.add_status(t, None))
        .when(!hosts.is_empty(), |d| {
            d.child(section(t, "Known")).child(list)
        })
        .child(
            footer(t, "Enter goes on · ↑↓ picks · Esc goes back")
                .child(self.back_button(t, cx))
                .child(
                    button(t, "add-next", "Next ›", true)
                        .on_click(cx.listener(|this, _, _, cx| this.host_picked(cx))),
                ),
        )
    }

    fn container_step(
        &self,
        t: &Theme,
        card: Div,
        list: Option<&Result<Vec<RunningContainer>, String>>,
        pick: usize,
        scroll: &ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = match list {
            None => small(t, "Looking for containers…").into_any_element(),
            Some(Err(e)) => div()
                .text_color(t.error)
                .text_size(px(12.))
                .child(e.clone())
                .into_any_element(),
            Some(Ok(list)) if list.is_empty() => {
                small(t, "No containers are running here.").into_any_element()
            }
            Some(Ok(list)) => {
                let mut rows = div()
                    .id("containers")
                    .max_h(px(300.))
                    .track_scroll(scroll)
                    .overflow_y_scroll()
                    .flex()
                    .flex_col();
                for (i, container) in list.iter().enumerate() {
                    rows = rows.child(
                        row(t, SharedString::from(format!("container-{i}")), pick == i)
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.container_picked(i, cx)),
                            )
                            .child(container.name.clone())
                            .child(
                                div()
                                    .flex_1()
                                    .text_color(t.muted)
                                    .text_size(px(12.))
                                    .child(container.image.clone()),
                            )
                            .child(small(t, container.engine.clone())),
                    );
                }
                div()
                    .relative()
                    .child(rows)
                    .child(Scrollbar::vertical(scroll).id("containers-scrollbar"))
                    .into_any_element()
            }
        };
        card.child(note(t, "Which container? Those running on this machine."))
            .child(body)
            .children(self.add_status(t, None))
            .child(
                footer(t, "Enter goes on · ↑↓ picks · Esc goes back")
                    .child(self.back_button(t, cx))
                    .child(button(t, "add-next", "Next ›", true).on_click(
                        cx.listener(move |this, _, _, cx| this.container_picked(pick, cx)),
                    )),
            )
    }

    fn folder_step(&self, t: &Theme, card: Div, folder: &Folder, cx: &mut Context<Self>) -> Div {
        let host = folder.host.read(cx);
        let question = match folder.from {
            Where::Local => "Which folder on this machine?".to_string(),
            _ => format!("Which folder on {}?", host.target.short()),
        };
        let trouble = host.trouble();
        card.child(note(t, question))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(folder.field.view(34., t).flex_1())
                    .child(
                        button(t, "add-browse", "Browse…", false)
                            .on_click(cx.listener(|this, _, _, cx| this.browse(cx))),
                    ),
            )
            .when(folder.browser.is_none(), |d| {
                d.children(self.add_status(t, trouble))
            })
            .child(
                footer(t, "Enter creates · Esc goes back")
                    .child(self.back_button(t, cx))
                    .child(
                        button(t, "add-create", "Create", true)
                            .on_click(cx.listener(|this, _, _, cx| this.create(cx))),
                    ),
            )
    }

    /// The browser over the folder step, for an SSH host's folders or a
    /// container's.
    fn browser_card(
        &self,
        t: &Theme,
        folder: &Folder,
        browser: &Browser,
        cx: &mut Context<Self>,
    ) -> Div {
        let host = folder.host.read(cx);
        let label = host.target.short().to_string();
        let trouble = host.trouble();
        // Where it is: the host, then each folder down to this one, to go
        // back up to.
        let mut crumbs = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(2.))
            .child(div().text_color(t.muted).mr(px(6.)).child(label));
        if let Some(path) = &browser.path {
            let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
            let mut at = String::new();
            for i in 0..=parts.len() {
                let name = match i {
                    0 => "/".to_string(),
                    _ => {
                        at.push('/');
                        at.push_str(parts[i - 1]);
                        parts[i - 1].to_string()
                    }
                };
                if i > 1 {
                    crumbs = crumbs.child(div().text_color(t.faint).child("/"));
                }
                let to = if i == 0 { "/".to_string() } else { at.clone() };
                let here = i == parts.len();
                crumbs = crumbs.child(
                    div()
                        .id(SharedString::from(format!("crumb-{i}")))
                        .px(px(3.))
                        .rounded(px(3.))
                        .cursor_pointer()
                        .text_color(if here { t.bright } else { t.text })
                        .hover(|s| s.bg(t.hover))
                        .on_click(cx.listener(move |this, _, _, cx| this.go_to(to.clone(), cx)))
                        .child(name),
                );
            }
        }
        let shown = browser.shown();
        let mut list = div()
            .id("folders")
            .size_full()
            .track_scroll(&browser.scroll)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            // A gutter for the scrollbar.
            .pr(px(14.));
        if browser.up_row() == 1 {
            list = list.child(
                row(t, "folder-up".into(), false)
                    .text_color(t.muted)
                    .on_click(cx.listener(|this, _, _, cx| this.go_up(cx)))
                    .child(".."),
            );
        }
        for (i, name) in shown.iter().enumerate() {
            let (name, label) = (name.to_string(), format!("{name}/"));
            list = list.child(
                row(
                    t,
                    SharedString::from(format!("folder-{i}")),
                    browser.pick == Some(i),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if let Some(browser) = this.add_workspace.as_mut().and_then(|d| d.browser())
                        && let Some(path) = browser.path.clone()
                    {
                        this.go_to(child_path(&path, &name), cx);
                    }
                }))
                .child(label),
            );
        }
        let empty = match (&browser.path, browser.typed_path()) {
            (None, _) => Some(trouble.clone().unwrap_or_else(|| "Listing…".into())),
            (_, Some(typed)) => Some(format!("Enter goes to {typed}")),
            _ if shown.is_empty() && browser.field.text.is_empty() => {
                Some("No folders in here.".into())
            }
            _ if shown.is_empty() => Some("No folders match.".into()),
            _ => None,
        };
        if let Some(empty) = empty {
            list = list.child(div().px(px(10.)).py(px(5.)).child(small(t, empty)));
        }
        let list = div().relative().h(px(280.)).child(list).child(
            Scrollbar::vertical(&browser.scroll)
                .id("folders-scrollbar")
                .mode(ScrollbarMode::Hover),
        );
        dialog_card(t, 520.)
            .child(dialog_title(t, "Choose a folder"))
            .child(crumbs)
            .child(browser.field.view(34., t))
            .child(list)
            .children(self.add_status(t, None))
            .child(
                footer(t, "Enter opens · ⌫ goes up · Ctrl+Enter chooses")
                    .child(
                        button(t, "browse-cancel", "Cancel", false)
                            .on_click(cx.listener(|this, _, _, cx| this.close_browser(cx))),
                    )
                    .child(
                        button(t, "browse-choose", "Choose", true)
                            .on_click(cx.listener(|this, _, _, cx| this.choose_browsed(cx))),
                    ),
            )
    }

    /// The add-workspace dialog's last step, for a folder with a
    /// devcontainer.
    fn devcontainer_choice(
        &self,
        t: &Theme,
        path: &str,
        devcontainer: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pick = |on: bool| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                if let Some(choose) = this.add_workspace.as_mut().and_then(|d| d.choose.as_mut()) {
                    choose.3 = on;
                }
                cx.notify();
            })
        };
        let card = dialog_card(t, 560.)
            .child(dialog_title(t, "Add a workspace"))
            .child(note(t, format!("{path} has a devcontainer.")))
            .child(
                option_card(
                    t,
                    "in-devcontainer",
                    devcontainer,
                    false,
                    "In its devcontainer",
                    "Each run's worktree gets a container of its own; the lookout works outside them.",
                )
                .on_click(pick(true)),
            )
            .child(
                option_card(
                    t,
                    "plain",
                    !devcontainer,
                    false,
                    "As a plain folder",
                    "Runs work on this machine, as they would in a terminal here.",
                )
                .on_click(pick(false)),
            )
            .child(
                footer(t, "Enter creates · Esc goes back · ↑↓ switches")
                    .child(
                        button(t, "choose-back", "Back", false).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(d) = this.add_workspace.as_mut() {
                                    d.choose = None;
                                }
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        button(t, "choose-add", "Create", true)
                            .on_click(cx.listener(|this, _, _, cx| this.confirm_choice(cx))),
                    ),
            );
        overlay(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_config_hosts_leave_out_patterns() {
        let config = "\
# a comment
Host devbox build-*
    HostName 10.0.0.2
host=pi
Host *
  ForwardAgent yes
Host  !bastion  gpu1 gpu2
";
        assert_eq!(ssh_config_hosts(config), ["devbox", "pi", "gpu1", "gpu2"]);
    }

    #[test]
    fn parents_end_at_the_root() {
        assert_eq!(parent_path("/home/me").as_deref(), Some("/home"));
        assert_eq!(parent_path("/home").as_deref(), Some("/"));
        assert_eq!(parent_path("/"), None);
        assert_eq!(child_path("/", "srv"), "/srv");
        assert_eq!(child_path("/srv", "api"), "/srv/api");
    }
}

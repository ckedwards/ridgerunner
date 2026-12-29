//! What the status bar says of a host's link: a short label on the bar, and
//! a sentence or two in its tooltip. Plain words: the machine by its name,
//! or "this Mac" ("this computer" off macOS) for the one the app runs on,
//! never the app's own name for it. And when the link counts as slow, and
//! when as gone. See `docs/design/layout.md`, "The status bar".

use std::time::Duration;

/// How long the link goes without an answer to its pings before the bar says
/// it isn't answering. Nothing is torn down then.
pub const SLOW: Duration = Duration::from_secs(3);

/// How long without an answer before the link is replaced all the same: a
/// last resort for a `ridged` that's stuck rather than busy. A crash or a
/// dead `ssh` ends the link's stdio at once, and ssh's keepalives
/// (`ServerAliveInterval=5`, `ServerAliveCountMax=2`) break a dead network
/// in about 10 s; 15 s leaves those room to break it first, with their own
/// error, and catches what they can't, such as a local `ridged` that hangs.
pub const GIVE_UP: Duration = Duration::from_secs(15);

/// A link that's up, by how long since its last answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Quiet {
    Answering,
    /// Not answering, for this long: said on the bar, nothing more.
    Slow(Duration),
    /// Silent too long: replace it.
    GiveUp,
}

pub fn quiet(since_answer: Duration) -> Quiet {
    if since_answer > GIVE_UP {
        Quiet::GiveUp
    } else if since_answer >= SLOW {
        Quiet::Slow(since_answer)
    } else {
        Quiet::Answering
    }
}

/// Whose link it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Who {
    /// The machine the app runs on.
    ThisMachine,
    /// An SSH host, by its name in `~/.ssh/config`.
    Host(String),
    /// A container, by its name.
    Container(String),
}

impl Who {
    /// The machine's name, as the bar and the overview give it.
    pub fn name(&self) -> String {
        self.name_on(cfg!(target_os = "macos"))
    }

    fn name_on(&self, mac: bool) -> String {
        match self {
            Who::ThisMachine if mac => "This Mac".into(),
            Who::ThisMachine => "This computer".into(),
            Who::Host(name) | Who::Container(name) => name.clone(),
        }
    }
}

/// How the link is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Health {
    Up {
        rtt: Option<Duration>,
    },
    Slow {
        quiet: Duration,
    },
    /// The first connection, not made yet.
    Connecting,
    /// The link broke, for `why`, and is being made again: `tries` have
    /// failed since.
    Reconnecting {
        why: String,
        tries: u32,
    },
    /// Never connected: the last try failed, for `why`, and it's tried again.
    Unreachable {
        why: String,
        tries: u32,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkStatus {
    pub who: Who,
    pub health: Health,
}

impl LinkStatus {
    /// Anything but up and answering.
    pub fn troubled(&self) -> bool {
        !matches!(self.health, Health::Up { .. })
    }

    /// The bar's words.
    pub fn label(&self) -> String {
        self.label_on(cfg!(target_os = "macos"))
    }

    /// The tooltip's words.
    pub fn detail(&self) -> String {
        self.detail_on(cfg!(target_os = "macos"))
    }

    /// How it is, in a word or two after the machine's name, as a row of
    /// the overview's Connections says it.
    pub fn state(&self) -> String {
        match &self.health {
            Health::Up { rtt: Some(rtt) } if self.who != Who::ThisMachine => {
                format!("{} ms", rtt.as_millis())
            }
            Health::Up { .. } => "answering".into(),
            Health::Slow { quiet } => format!("isn't answering · {} s", quiet.as_secs()),
            Health::Connecting => "connecting…".into(),
            Health::Reconnecting { .. } => "reconnecting…".into(),
            Health::Unreachable { .. } => "can't connect, trying again".into(),
        }
    }

    fn label_on(&self, mac: bool) -> String {
        let name = self.who.name_on(mac);
        let lower = match &self.who {
            Who::ThisMachine if mac => "this Mac",
            Who::ThisMachine => "this computer",
            Who::Host(name) | Who::Container(name) => name,
        };
        match &self.health {
            Health::Up { .. } => name,
            Health::Slow { quiet } => format!("{name} isn't answering · {} s", quiet.as_secs()),
            Health::Connecting => format!("Connecting to {lower}…"),
            Health::Reconnecting { .. } => format!("Reconnecting to {lower}…"),
            Health::Unreachable { .. } => format!("Can't connect to {lower}, trying again"),
        }
    }

    fn detail_on(&self, mac: bool) -> String {
        let machine = if mac { "this Mac" } else { "this computer" };
        let place = match &self.who {
            Who::ThisMachine => format!("on {machine}"),
            Who::Host(name) => format!("on {name}"),
            Who::Container(name) => format!("in the container {name}"),
        };
        let service = "Ridgerunner's background service";
        match &self.health {
            Health::Up { rtt } => match (&self.who, rtt) {
                (Who::ThisMachine, _) | (_, None) => format!("Connected to {service} {place}."),
                (_, Some(rtt)) => format!(
                    "Connected to {service} {place}, {} ms there and back.",
                    rtt.as_millis()
                ),
            },
            Health::Slow { quiet } => {
                let there = match &self.who {
                    Who::ThisMachine => "",
                    Who::Host(_) => " there",
                    Who::Container(_) => " in it",
                };
                format!(
                    "Terminals, agents and files {place} go through {service}{there}. It hasn't \
                     answered for {} s. Nothing is lost while it's busy; if it's still quiet at \
                     {} s, Ridgerunner connects again.",
                    quiet.as_secs(),
                    GIVE_UP.as_secs()
                )
            }
            Health::Connecting => {
                format!("Reaching {service} {place}, and starting it if it isn't running.")
            }
            Health::Reconnecting { why, tries } => format!(
                "The connection to {service} {place} broke: {why}. Terminals and agents keep \
                 running {place}, and come back as they were once it's back.{}",
                tried(*tries)
            ),
            Health::Unreachable { why, tries } => format!(
                "Ridgerunner couldn't reach its background service {place}: {why}. It keeps \
                 trying.{}",
                tried(*tries)
            ),
        }
    }
}

fn tried(tries: u32) -> String {
    match tries {
        0 => String::new(),
        1 => " Tried once so far.".to_string(),
        n => format!(" Tried {n} times so far."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: fn(u64) -> Duration = Duration::from_secs;
    const MS: fn(u64) -> Duration = Duration::from_millis;

    #[test]
    fn a_link_is_slow_from_3_s_and_given_up_only_past_15() {
        assert_eq!(quiet(S(0)), Quiet::Answering);
        assert_eq!(quiet(MS(2999)), Quiet::Answering);
        assert_eq!(quiet(S(3)), Quiet::Slow(S(3)));
        assert_eq!(quiet(S(10)), Quiet::Slow(S(10)));
        assert_eq!(quiet(S(15)), Quiet::Slow(S(15)));
        assert_eq!(quiet(MS(15_001)), Quiet::GiveUp);
    }

    fn status(who: Who, health: Health) -> LinkStatus {
        LinkStatus { who, health }
    }

    #[test]
    fn this_machine_is_this_mac_on_a_mac_and_this_computer_elsewhere() {
        let slow = status(Who::ThisMachine, Health::Slow { quiet: S(4) });
        assert_eq!(slow.label_on(true), "This Mac isn't answering · 4 s");
        assert_eq!(slow.label_on(false), "This computer isn't answering · 4 s");
        let up = status(Who::ThisMachine, Health::Up { rtt: None });
        assert_eq!(up.label_on(true), "This Mac");
        assert_eq!(up.label_on(false), "This computer");
    }

    #[test]
    fn a_remote_host_goes_by_its_name() {
        let host = || Who::Host("devbox".into());
        let slow = status(host(), Health::Slow { quiet: S(7) });
        assert_eq!(slow.label_on(true), "devbox isn't answering · 7 s");
        let gone = status(
            host(),
            Health::Reconnecting {
                why: "ssh: Connection reset by peer".into(),
                tries: 0,
            },
        );
        assert_eq!(gone.label_on(true), "Reconnecting to devbox…");
        assert_eq!(
            status(host(), Health::Connecting).label_on(false),
            "Connecting to devbox…"
        );
        let never = status(
            host(),
            Health::Unreachable {
                why: "ssh: Could not resolve hostname devbox".into(),
                tries: 1,
            },
        );
        assert_eq!(
            never.label_on(true),
            "Can't connect to devbox, trying again"
        );
        assert_eq!(
            status(host(), Health::Up { rtt: Some(MS(48)) }).detail_on(true),
            "Connected to Ridgerunner's background service on devbox, 48 ms there and back."
        );
    }

    #[test]
    fn the_tooltip_says_what_goes_through_it_and_when_it_reconnects() {
        let slow = status(Who::ThisMachine, Health::Slow { quiet: S(4) });
        assert_eq!(
            slow.detail_on(true),
            "Terminals, agents and files on this Mac go through Ridgerunner's background \
             service. It hasn't answered for 4 s. Nothing is lost while it's busy; if it's \
             still quiet at 15 s, Ridgerunner connects again."
        );
        let container = status(
            Who::Container("shop-dev".into()),
            Health::Slow { quiet: S(5) },
        );
        assert!(container.detail_on(false).starts_with(
            "Terminals, agents and files in the container shop-dev go through Ridgerunner's \
             background service in it."
        ));
    }

    #[test]
    fn the_app_s_own_name_for_this_machine_is_never_shown() {
        let healths = [
            Health::Up { rtt: Some(MS(1)) },
            Health::Slow { quiet: S(3) },
            Health::Connecting,
            Health::Reconnecting {
                why: "link closed".into(),
                tries: 2,
            },
            Health::Unreachable {
                why: "no such file".into(),
                tries: 1,
            },
        ];
        for health in healths {
            let s = status(Who::ThisMachine, health);
            for mac in [true, false] {
                for words in [s.label_on(mac), s.detail_on(mac)] {
                    assert!(!words.contains("local"), "{words}");
                }
            }
        }
    }

    #[test]
    fn a_connection_s_state_in_a_word_or_two() {
        let up = |who, rtt| status(who, Health::Up { rtt }).state();
        assert_eq!(up(Who::ThisMachine, Some(MS(1))), "answering");
        assert_eq!(up(Who::Host("devbox".into()), Some(MS(48))), "48 ms");
        assert_eq!(up(Who::Host("devbox".into()), None), "answering");
        let slow = status(Who::Host("devbox".into()), Health::Slow { quiet: S(6) });
        assert_eq!(slow.state(), "isn't answering · 6 s");
        assert_eq!(Who::ThisMachine.name_on(true), "This Mac");
        assert_eq!(Who::ThisMachine.name_on(false), "This computer");
    }

    #[test]
    fn reconnecting_gives_why_and_the_tries() {
        let s = status(
            Who::ThisMachine,
            Health::Reconnecting {
                why: "link closed".into(),
                tries: 3,
            },
        );
        assert_eq!(
            s.detail_on(true),
            "The connection to Ridgerunner's background service on this Mac broke: link closed. \
             Terminals and agents keep running on this Mac, and come back as they were once \
             it's back. Tried 3 times so far."
        );
    }
}

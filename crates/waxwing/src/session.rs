//! A session: what a front end drives. It opens a session's log, runs one
//! turn at a time through the engine, and sends every change as an
//! [`Event`]: the CLI prints them, `waxwing serve` writes them to its pipe.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, anyhow, bail};
use tokio_util::sync::CancellationToken;
use waxwing_wire::{Call, Decision, Effort, Event, Secret, State, Stop};

use crate::client::{ANTHROPIC_URL, Client};
use crate::engine::native::Native;
use crate::engine::{Engine, Events};
use crate::host::Host;
use crate::models::{DEFAULT_MODEL, ModelInfo};
use crate::store::{self, Header, Store};
use crate::tools::{Tools, Worktree};

/// What a session is opened with.
#[derive(Debug, Clone)]
pub struct Options {
    /// A new ID makes a session; a saved one opens it.
    pub session: String,
    /// The worktree. A saved session keeps the one it was made in.
    pub dir: PathBuf,
    /// The log's path; by default [`store::default_path`].
    pub log: Option<PathBuf>,
    pub key: Secret,
    pub model: Option<String>,
    pub effort: Option<Effort>,
    pub compact_at: Option<u64>,
    pub base_url: Option<String>,
    /// Throws the loop's machine away after every step, as tests do.
    #[doc(hidden)]
    pub rebuild_each_step: bool,
}

impl Options {
    pub fn new(session: impl Into<String>, dir: impl Into<PathBuf>, key: Secret) -> Self {
        Options {
            session: session.into(),
            dir: dir.into(),
            log: None,
            key,
            model: None,
            effort: None,
            compact_at: None,
            base_url: None,
            rebuild_each_step: false,
        }
    }
}

pub struct Session {
    store: Arc<Store>,
    engine: Arc<dyn Engine>,
    events: Events,
    inner: Mutex<Inner>,
}

struct Inner {
    state: State,
    cancel: Option<CancellationToken>,
}

impl Session {
    /// Opens a session, new or saved, and sends [`Event::Opened`].
    pub fn open(options: Options, host: Arc<dyn Host>, events: Events) -> Result<Arc<Session>> {
        if !store::valid_id(&options.session) {
            bail!(
                "\"{}\" can't be a session ID: use letters, digits, - and _",
                options.session
            );
        }
        if options.key.is_empty() {
            bail!("no key was given");
        }
        let path = match &options.log {
            Some(p) => p.clone(),
            None => store::default_path(&options.session)?,
        };
        let worktree = Worktree::new(&options.dir)
            .with_context(|| format!("the worktree {}", options.dir.display()))?;
        let store = Arc::new(Store::open(
            &path,
            Header {
                waxwing: store::VERSION,
                session: options.session.clone(),
                dir: worktree.root().to_path_buf(),
                created: store::now_ms() / 1000,
            },
        )?);
        if store.header().dir != worktree.root() {
            bail!(
                "session {} works in {}, not {}",
                options.session,
                store.header().dir.display(),
                worktree.root().display()
            );
        }
        let model_id = options
            .model
            .clone()
            .unwrap_or_else(|| DEFAULT_MODEL.into());
        let info = ModelInfo::of(&model_id);
        let effort = options.effort.unwrap_or_default();
        let compact_at = options.compact_at.unwrap_or(info.compact_at);
        let client = Client::new(
            options.base_url.as_deref().unwrap_or(ANTHROPIC_URL),
            &options.key,
            &info,
            effort,
        )?;
        let model = client.model_config();
        let tools = Arc::new(Tools { worktree, host });
        let mut native = Native::new(
            Arc::new(client),
            model,
            info,
            compact_at,
            tools,
            store.clone(),
        );
        native.rebuild_each_step = options.rebuild_each_step;
        let engine: Arc<dyn Engine> = Arc::new(native);
        let state = engine.settle(&store, &events)?;
        let _ = events.send(Event::Opened {
            session: options.session.clone(),
            dir: store.header().dir.clone(),
            model: model_id,
            effort,
            compact_at,
            entries: engine.entries(&store),
            state,
            cost: store.with_state(|s| s.cost),
        });
        Ok(Arc::new(Session {
            store,
            engine,
            events,
            inner: Mutex::new(Inner {
                state,
                cancel: None,
            }),
        }))
    }

    pub fn state(&self) -> State {
        self.inner.lock().unwrap().state
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The tool calls waiting for the user's answer.
    pub fn waiting(&self) -> Vec<Call> {
        self.engine.waiting(&self.store)
    }

    /// Starts a turn with the user's prompt and runs it to its stop. A
    /// request already in the session is acknowledged and not taken again.
    pub async fn prompt(&self, request: &str, text: &str) -> Result<Stop> {
        if self.engine.has_request(&self.store, request) {
            let _ = self.events.send(Event::Accepted {
                request: request.into(),
                duplicate: true,
            });
            return Ok(Stop::Done);
        }
        let cancel = {
            let mut inner = self.inner.lock().unwrap();
            match inner.state {
                State::Running => bail!("a turn is running"),
                State::Waiting => bail!("the turn waits for an approval: answer it or cancel"),
                State::Interrupted => {
                    // The cut-short turn is left: what it hadn't run, it won't.
                    self.engine.cancel_waiting(&self.store, &self.events)?;
                }
                State::Idle => {}
            }
            self.engine
                .prompt(&self.store, &self.events, request, text)?;
            let _ = self.events.send(Event::Accepted {
                request: request.into(),
                duplicate: false,
            });
            self.begin(&mut inner)
        };
        Ok(self.run(cancel).await)
    }

    /// Carries on a turn cut short when waxwing stopped.
    pub async fn resume(&self) -> Result<Stop> {
        let cancel = {
            let mut inner = self.inner.lock().unwrap();
            if inner.state != State::Interrupted {
                bail!("no turn was cut short");
            }
            self.begin(&mut inner)
        };
        Ok(self.run(cancel).await)
    }

    /// Answers an approval the turn waits on; once none waits, the turn goes
    /// on, and this runs it to its next stop.
    pub async fn approve(&self, call: &str, decision: &Decision) -> Result<Option<Stop>> {
        let cancel = {
            let mut inner = self.inner.lock().unwrap();
            if inner.state != State::Waiting {
                bail!("no approval waits");
            }
            self.engine
                .approve(&self.store, &self.events, call, decision)?;
            if !self.engine.waiting(&self.store).is_empty() {
                return Ok(None);
            }
            self.begin(&mut inner)
        };
        Ok(Some(self.run(cancel).await))
    }

    /// Stops the running turn where it stands, or ends one that waits on an
    /// approval or was cut short, running nothing it hadn't.
    pub fn cancel(&self) -> Result<()> {
        let mut inner = self.inner.lock().unwrap();
        match inner.state {
            State::Running => {
                if let Some(c) = &inner.cancel {
                    c.cancel();
                }
            }
            State::Waiting | State::Interrupted => {
                self.engine.cancel_waiting(&self.store, &self.events)?;
                self.set(&mut inner, State::Idle);
                let _ = self.events.send(Event::TurnEnded {
                    stop: Stop::Cancelled,
                });
            }
            State::Idle => {}
        }
        Ok(())
    }

    /// Words for the agent while its turn runs.
    pub fn steer(&self, request: &str, text: &str) -> Result<()> {
        if self.state() != State::Running {
            return Err(anyhow!("no turn is running"));
        }
        if !self.engine.has_request(&self.store, request) {
            self.engine.steer(request, text);
        }
        Ok(())
    }

    fn begin(&self, inner: &mut Inner) -> CancellationToken {
        let cancel = CancellationToken::new();
        inner.cancel = Some(cancel.clone());
        self.set(inner, State::Running);
        cancel
    }

    fn set(&self, inner: &mut Inner, state: State) {
        inner.state = state;
        let _ = self.events.send(Event::State { state });
    }

    async fn run(&self, cancel: CancellationToken) -> Stop {
        let stop = match self.engine.advance(&self.store, &self.events, cancel).await {
            Ok(stop) => stop,
            Err(e) => Stop::Error {
                message: format!("{e:#}"),
            },
        };
        let mut inner = self.inner.lock().unwrap();
        inner.cancel = None;
        let state = if stop == Stop::Waiting {
            State::Waiting
        } else {
            State::Idle
        };
        self.set(&mut inner, state);
        let _ = self.events.send(Event::TurnEnded { stop: stop.clone() });
        stop
    }
}

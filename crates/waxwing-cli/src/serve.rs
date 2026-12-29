//! `waxwing serve`: one session driven over stdin and stdout, in JSON lines
//! (`waxwing_wire`). What `ridged` runs, one for each session.
//!
//! The first line must start the session, and is the only one with the key;
//! the line is wiped from memory once read. The host is the driver: each
//! review, command, problem and view is a request on stdout that it answers
//! on stdin. When stdin closes, the running turn is cancelled and waxwing
//! exits.

use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Result, anyhow};
use async_trait::async_trait;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::sync::oneshot;
use waxwing::host::{Call, Command, Host, Ran, Review, Viewing};
use waxwing::wire::{Event, HostAnswer, HostRequest, Input, Output, wipe};
use waxwing::{Options, Session};

/// The host on the other end of the pipe.
struct PipeHost {
    out: UnboundedSender<Output>,
    next: AtomicU64,
    waiting: Mutex<HashMap<u64, oneshot::Sender<HostAnswer>>>,
}

impl PipeHost {
    /// Sends a request and waits for its answer. Dropped before the answer
    /// comes, it withdraws the request.
    async fn ask(&self, request: HostRequest) -> Option<HostAnswer> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.waiting.lock().unwrap().insert(id, tx);
        struct Withdraw<'a>(&'a PipeHost, u64, bool);
        impl Drop for Withdraw<'_> {
            fn drop(&mut self) {
                if !self.2 {
                    self.0.waiting.lock().unwrap().remove(&self.1);
                    let _ = self.0.out.send(Output::Withdraw { id: self.1 });
                }
            }
        }
        let mut guard = Withdraw(self, id, false);
        let _ = self.out.send(Output::Request { id, request });
        let answer = rx.await.ok();
        guard.2 = true;
        answer
    }

    fn answer(&self, id: u64, answer: HostAnswer) -> Result<()> {
        let tx = self
            .waiting
            .lock()
            .unwrap()
            .remove(&id)
            .ok_or_else(|| anyhow!("no request {id} waits for an answer"))?;
        let _ = tx.send(answer);
        Ok(())
    }
}

#[async_trait]
impl Host for PipeHost {
    async fn review(&self, call: &Call) -> Review {
        match self.ask(HostRequest::Review { call: call.clone() }).await {
            Some(HostAnswer::Review { review }) => review,
            Some(HostAnswer::Failed { message }) => Review::Deny { reason: message },
            _ => Review::Deny {
                reason: "The host didn't review this call.".into(),
            },
        }
    }

    async fn run(&self, command: Command) -> Result<Ran, String> {
        match self
            .ask(HostRequest::Run {
                call: command.call,
                command: command.command,
                dir: command.dir,
            })
            .await
        {
            Some(HostAnswer::Ran { output, status }) => Ok(Ran { output, status }),
            Some(HostAnswer::Failed { message }) => Err(message),
            _ => Err("the host gave no result".into()),
        }
    }

    async fn problems(&self, path: &Path) -> Option<String> {
        match self
            .ask(HostRequest::Problems {
                path: path.to_path_buf(),
            })
            .await
        {
            Some(HostAnswer::Problems { text }) => text,
            _ => None,
        }
    }

    async fn viewing(&self) -> Option<Viewing> {
        match self.ask(HostRequest::Viewing).await {
            Some(HostAnswer::Viewing { viewing }) => viewing,
            _ => None,
        }
    }
}

pub async fn serve() -> Result<()> {
    let (out, mut out_rx) = unbounded_channel::<Output>();
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(o) = out_rx.recv().await {
            let mut line = serde_json::to_string(&o).unwrap_or_default();
            line.push('\n');
            if stdout.write_all(line.as_bytes()).await.is_err() || stdout.flush().await.is_err() {
                break;
            }
        }
    });
    let say = |out: &UnboundedSender<Output>, message: String| {
        let _ = out.send(Output::Event {
            event: Event::Error { message },
        });
    };

    let mut lines = BufReader::new(tokio::io::stdin());
    let mut line = String::new();
    lines.read_line(&mut line).await?;
    let start = serde_json::from_str::<Input>(&line);
    wipe(&mut line);
    let start = match start {
        Ok(Input::Start(start)) => start,
        Ok(_) => return fail(&out, writer, "the first message must be start".into()).await,
        Err(e) => return fail(&out, writer, format!("the first line doesn't read: {e}")).await,
    };

    let host = Arc::new(PipeHost {
        out: out.clone(),
        next: AtomicU64::new(1),
        waiting: Mutex::new(HashMap::new()),
    });
    let (events, mut events_rx) = unbounded_channel::<Event>();
    let forward = {
        let out = out.clone();
        tokio::spawn(async move {
            while let Some(event) = events_rx.recv().await {
                let _ = out.send(Output::Event { event });
            }
        })
    };
    let start = *start;
    let mut options = Options::new(start.session.clone(), start.dir.clone(), start.key.clone());
    options.log = start.log.clone();
    options.model = start.model.clone();
    options.effort = start.effort;
    options.compact_at = start.compact_at;
    options.base_url = start.base_url.clone();
    drop(start);
    let session = match Session::open(options, host.clone(), events) {
        Ok(s) => s,
        Err(e) => {
            drop(forward);
            return fail(&out, writer, format!("{e:#}")).await;
        }
    };

    let mut turns: Vec<tokio::task::JoinHandle<()>> = Vec::new();
    loop {
        line.clear();
        if lines.read_line(&mut line).await? == 0 {
            break;
        }
        if line.trim().is_empty() {
            continue;
        }
        let input = match serde_json::from_str::<Input>(&line) {
            Ok(i) => i,
            Err(e) => {
                say(&out, format!("a line doesn't read: {e}"));
                continue;
            }
        };
        turns.retain(|t| !t.is_finished());
        let s = session.clone();
        let o = out.clone();
        let spawn = |f: std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send>>| {
            tokio::spawn(async move {
                if let Err(e) = f.await {
                    say(&o, format!("{e:#}"));
                }
            })
        };
        match input {
            Input::Start(_) => say(&out, "the session is started already".into()),
            Input::Prompt { request, text } => turns.push(spawn(Box::pin(async move {
                s.prompt(&request, &text).await.map(|_| ())
            }))),
            Input::Resume => {
                turns.push(spawn(Box::pin(async move { s.resume().await.map(|_| ()) })))
            }
            Input::Approve { call, decision } => turns.push(spawn(Box::pin(async move {
                s.approve(&call, &decision).await.map(|_| ())
            }))),
            Input::Cancel => {
                if let Err(e) = session.cancel() {
                    say(&out, format!("{e:#}"));
                }
            }
            Input::Steer { request, text } => {
                if let Err(e) = session.steer(&request, &text) {
                    say(&out, format!("{e:#}"));
                }
            }
            Input::Answer { id, answer } => {
                if let Err(e) = host.answer(id, answer) {
                    say(&out, format!("{e:#}"));
                }
            }
        }
    }

    // The driver is gone: stop what's running, and leave.
    let _ = session.cancel();
    for t in turns {
        let _ = tokio::time::timeout(Duration::from_secs(5), t).await;
    }
    drop(session);
    drop(host);
    let _ = forward.await;
    drop(out);
    let _ = writer.await;
    Ok(())
}

async fn fail(
    out: &UnboundedSender<Output>,
    writer: tokio::task::JoinHandle<()>,
    message: String,
) -> Result<()> {
    let _ = out.send(Output::Event {
        event: Event::Error {
            message: message.clone(),
        },
    });
    drop(out.clone());
    // The writer ends when every sender is gone; give it a moment to write.
    let _ = tokio::time::timeout(Duration::from_millis(500), writer).await;
    Err(anyhow!(message))
}

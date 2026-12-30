//! What the CLI prints: the reply as it streams, a line for each tool call
//! and its result, and a line on how the turn ended. With `--json`, each
//! event as `waxwing serve` writes it.

use std::io::{BufRead, IsTerminal, Write};
use std::time::Instant;

use tokio::sync::mpsc::UnboundedReceiver;
use waxwing::wire::{Block, Delta, Event, Output, State, Stop};

pub struct Printer {
    json: bool,
    color: bool,
}

impl Printer {
    pub fn new(json: bool) -> Self {
        Printer {
            json,
            color: std::io::stderr().is_terminal(),
        }
    }

    pub async fn run(self, mut rx: UnboundedReceiver<Event>) {
        let mut turn = Turn::default();
        while let Some(event) = rx.recv().await {
            if self.json {
                let line = serde_json::to_string(&Output::Event { event }).unwrap_or_default();
                println!("{line}");
                continue;
            }
            self.text(&mut turn, event);
        }
    }

    fn dim(&self, text: &str) -> String {
        if self.color {
            format!("\x1b[2m{text}\x1b[0m")
        } else {
            text.to_string()
        }
    }

    fn text(&self, turn: &mut Turn, event: Event) {
        let mut out = std::io::stdout().lock();
        match event {
            // From here to the turn's stop: a new prompt, a resumed turn,
            // or one going on after an approval.
            Event::State {
                state: State::Running,
            } => {
                *turn = Turn {
                    started: Some(Instant::now()),
                    ..Turn::default()
                };
            }
            Event::Delta { delta, .. } => match delta {
                Delta::Text { text } => {
                    let _ = write!(out, "{text}");
                    turn.mid_line = !text.ends_with('\n');
                }
                Delta::Thinking { text } => {
                    turn.newline(&mut out);
                    let _ = writeln!(out, "{}", self.dim(text.trim()));
                }
                Delta::ToolCall { name, summary, .. } => {
                    turn.newline(&mut out);
                    turn.calls += 1;
                    let _ = writeln!(out, "{}", self.dim(&format!("→ {name} {summary}")));
                }
            },
            Event::Entry { entry } => {
                for b in &entry.blocks {
                    if let Block::ToolResult {
                        error: true, text, ..
                    } = b
                    {
                        turn.newline(&mut out);
                        let first = text.lines().next().unwrap_or_default();
                        let _ = writeln!(out, "{}", self.dim(&format!("  ✗ {first}")));
                    }
                }
            }
            Event::Notice { text } => {
                turn.newline(&mut out);
                let _ = writeln!(out, "{}", self.dim(&format!("[{text}]")));
            }
            Event::Usage { usage, .. } => {
                turn.requests += 1;
                turn.cost += usage.cost.unwrap_or(0.0);
                turn.context = usage.context;
            }
            Event::TurnEnded { stop } => {
                turn.newline(&mut out);
                let how = match &stop {
                    Stop::Done => "done".to_string(),
                    Stop::Cancelled => "cancelled".to_string(),
                    Stop::Waiting => "waiting for your answer".to_string(),
                    Stop::Limit => "stopped at the turn's limit of steps".to_string(),
                    Stop::Error { message } => format!("failed: {message}"),
                };
                let took = turn
                    .started
                    .map(|s| format!(" in {:.1} s", s.elapsed().as_secs_f64()))
                    .unwrap_or_default();
                eprintln!(
                    "{}",
                    self.dim(&format!(
                        "— {how}{took}: {} requests, {} tool calls, context {} tokens, ${:.4}",
                        turn.requests, turn.calls, turn.context, turn.cost
                    ))
                );
            }
            Event::Error { message } => {
                turn.newline(&mut out);
                eprintln!("waxwing: {message}");
            }
            Event::Accepted { .. }
            | Event::Opened { .. }
            | Event::State { .. }
            | Event::Hide { .. } => {}
        }
        let _ = out.flush();
    }
}

#[derive(Default)]
struct Turn {
    started: Option<Instant>,
    mid_line: bool,
    calls: usize,
    requests: usize,
    cost: f64,
    context: u64,
}

impl Turn {
    fn newline(&mut self, out: &mut impl Write) {
        if self.mid_line {
            let _ = writeln!(out);
            self.mid_line = false;
        }
    }
}

/// Asks a yes or no question on the terminal.
pub fn ask(question: &str) -> std::io::Result<bool> {
    eprint!("{question} [y/N] ");
    let mut answer = String::new();
    std::io::stdin().lock().read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "y" | "Y" | "yes"))
}

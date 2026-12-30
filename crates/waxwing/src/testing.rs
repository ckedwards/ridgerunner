//! A fake model provider for tests, which need no key: a small HTTP server
//! that answers each request to `/v1/messages` with the next scripted reply,
//! streamed as Anthropic's API streams one, and keeps each request's body.
//!
//! It goes through the real client layer, the library's Anthropic provider
//! and its stream decoder, so a test sees what a session on the real API
//! would, short of the model.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A part of a scripted reply.
#[derive(Debug, Clone)]
pub enum Part {
    Text(String),
    Thinking(String),
    Tool {
        id: String,
        name: String,
        input: Value,
    },
}

/// A scripted reply.
#[derive(Debug, Clone)]
pub struct Reply {
    pub parts: Vec<Part>,
    /// The prompt's tokens, as the provider reports them.
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read: u64,
    /// Waits this long before the reply's first byte.
    pub delay: Duration,
    /// Answers with this HTTP status and body instead.
    pub fail: Option<(u16, String)>,
}

impl Reply {
    pub fn new() -> Self {
        Reply {
            parts: Vec::new(),
            input_tokens: 1000,
            output_tokens: 50,
            cache_read: 0,
            delay: Duration::ZERO,
            fail: None,
        }
    }

    pub fn text(text: &str) -> Self {
        Reply::new().and_text(text)
    }

    pub fn tool(id: &str, name: &str, input: Value) -> Self {
        Reply::new().and_tool(id, name, input)
    }

    pub fn failure(status: u16, body: &str) -> Self {
        Reply {
            fail: Some((status, body.to_string())),
            ..Reply::new()
        }
    }

    pub fn and_text(mut self, text: &str) -> Self {
        self.parts.push(Part::Text(text.into()));
        self
    }

    pub fn and_thinking(mut self, text: &str) -> Self {
        self.parts.push(Part::Thinking(text.into()));
        self
    }

    pub fn and_tool(mut self, id: &str, name: &str, input: Value) -> Self {
        self.parts.push(Part::Tool {
            id: id.into(),
            name: name.into(),
            input,
        });
        self
    }

    pub fn tokens(mut self, input: u64, output: u64) -> Self {
        self.input_tokens = input;
        self.output_tokens = output;
        self
    }

    pub fn after(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }

    /// The SSE body of the reply.
    fn body(&self, n: usize) -> String {
        let mut out = String::new();
        let mut event = |v: Value| {
            out.push_str(&format!(
                "event: {}\ndata: {v}\n\n",
                v["type"].as_str().unwrap_or("")
            ))
        };
        event(json!({"type": "message_start", "message": {
            "id": format!("msg_fake_{n}"), "type": "message", "role": "assistant",
            "content": [], "model": "fake", "stop_reason": null,
            "usage": {"input_tokens": self.input_tokens - self.cache_read, "output_tokens": 1,
                "cache_read_input_tokens": self.cache_read, "cache_creation_input_tokens": 0}
        }}));
        let mut stop = "end_turn";
        for (i, part) in self.parts.iter().enumerate() {
            match part {
                Part::Text(text) => {
                    event(
                        json!({"type": "content_block_start", "index": i, "content_block": {"type": "text", "text": ""}}),
                    );
                    // In small pieces, as the API streams text.
                    let chars: Vec<char> = text.chars().collect();
                    for piece in chars.chunks(8) {
                        let piece: String = piece.iter().collect();
                        event(
                            json!({"type": "content_block_delta", "index": i, "delta": {"type": "text_delta", "text": piece}}),
                        );
                    }
                }
                Part::Thinking(text) => {
                    event(
                        json!({"type": "content_block_start", "index": i, "content_block": {"type": "thinking", "thinking": ""}}),
                    );
                    event(
                        json!({"type": "content_block_delta", "index": i, "delta": {"type": "thinking_delta", "thinking": text}}),
                    );
                    event(
                        json!({"type": "content_block_delta", "index": i, "delta": {"type": "signature_delta", "signature": "fake-signature"}}),
                    );
                }
                Part::Tool { id, name, input } => {
                    stop = "tool_use";
                    event(
                        json!({"type": "content_block_start", "index": i, "content_block": {"type": "tool_use", "id": id, "name": name, "input": {}}}),
                    );
                    let json = input.to_string();
                    let (a, b) = json.split_at(json.len() / 2);
                    for piece in [a, b] {
                        event(
                            json!({"type": "content_block_delta", "index": i, "delta": {"type": "input_json_delta", "partial_json": piece}}),
                        );
                    }
                }
            }
            event(json!({"type": "content_block_stop", "index": i}));
        }
        event(
            json!({"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": null},
            "usage": {"output_tokens": self.output_tokens}}),
        );
        event(json!({"type": "message_stop"}));
        out
    }
}

impl Default for Reply {
    fn default() -> Self {
        Reply::new()
    }
}

#[derive(Default)]
struct Script {
    replies: VecDeque<Reply>,
    requests: Vec<Value>,
    served: usize,
}

/// The fake provider, listening on a port of its own until it's dropped.
pub struct FakeProvider {
    url: String,
    script: Arc<Mutex<Script>>,
    task: tokio::task::JoinHandle<()>,
}

impl FakeProvider {
    pub async fn start(replies: impl IntoIterator<Item = Reply>) -> FakeProvider {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let url = format!("http://{}", listener.local_addr().unwrap());
        let script = Arc::new(Mutex::new(Script {
            replies: replies.into_iter().collect(),
            ..Script::default()
        }));
        let s = script.clone();
        let task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let s = s.clone();
                tokio::spawn(async move {
                    let _ = serve(stream, s).await;
                });
            }
        });
        FakeProvider { url, script, task }
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    /// Adds replies after those not yet served.
    pub fn push(&self, reply: Reply) {
        self.script.lock().unwrap().replies.push_back(reply);
    }

    /// The bodies of the requests served so far.
    pub fn requests(&self) -> Vec<Value> {
        self.script.lock().unwrap().requests.clone()
    }

    /// How many replies are still to be served.
    pub fn left(&self) -> usize {
        self.script.lock().unwrap().replies.len()
    }
}

impl Drop for FakeProvider {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(mut stream: TcpStream, script: Arc<Mutex<Script>>) -> std::io::Result<()> {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let (head_end, length) = loop {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&chunk[..n]);
        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..at]).to_lowercase();
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(0);
            break (at + 4, length);
        }
    };
    while buf.len() < head_end + length {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let body: Value = serde_json::from_slice(&buf[head_end..]).unwrap_or(Value::Null);
    let (reply, n) = {
        let mut s = script.lock().unwrap();
        s.requests.push(body);
        s.served += 1;
        (s.replies.pop_front(), s.served)
    };
    let reply = reply.unwrap_or_else(|| Reply::failure(500, "the fake provider has no reply left"));
    tokio::time::sleep(reply.delay).await;
    let response = match &reply.fail {
        Some((status, body)) => format!(
            "HTTP/1.1 {status} Fake\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        ),
        None => {
            let body = reply.body(n);
            format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            )
        }
    };
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}

//! The tool step: runs a reply's tool calls ordered by their effect, in the
//! place the library gives a tool step.
//!
//! The rule, from the spikes: a write waits for everything before it,
//! everything waits for an earlier write, and a read waits for an earlier
//! command. Reads and writes conflict only on the same files. Commands run
//! beside each other and beside earlier reads. Answers go back in the
//! model's order, in one message.
//!
//! A call that changes something (an edit, a command) is marked started in
//! the store, synced, before it runs. A session opened again finds a call
//! marked started with no answer, and answers it as interrupted, without
//! running it again: rebuilding the loop doesn't make a command safe to run
//! twice.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::Result;
use async_trait::async_trait;
use futures::FutureExt;
use futures::future::{BoxFuture, Shared, join_all};
use oi_kit_agent::operation::{
    Emitter, Operation, OperationResult, applied, messages_since_kickoff, not_applicable,
};
use oi_kit_agent::tool_call_state::pending_tool_requests;
use oi_kit_provider_types::conversation::Conversation;
use oi_kit_provider_types::conversation::message::Message;
use rmcp::model::{CallToolResult, ContentBlock, Tool};
use serde_json::{Value, json};

use crate::store::{Record, Store};
use crate::tools::{self, Tools};

/// The key under a tool call's metadata that marks it started.
pub const STARTED: &str = "waxwing";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Effect {
    Read,
    Write,
    /// A command: it may read or change anything.
    Exec,
    /// Touches no files, such as the todo list.
    None,
}

pub fn effect_of(name: &str) -> Effect {
    match name {
        tools::READ | tools::SEARCH => Effect::Read,
        tools::EDIT => Effect::Write,
        tools::TODO => Effect::None,
        _ => Effect::Exec,
    }
}

/// The files a call names, under the worktree's root.
pub fn paths_of(name: &str, input: &Value, root: &Path) -> Vec<PathBuf> {
    tools::describe(name, input)
        .1
        .into_iter()
        .map(|n| root.join(n))
        .collect()
}

/// Whether `later` waits for `earlier`, which the model wrote before it.
pub fn waits(later: (Effect, &[PathBuf]), earlier: (Effect, &[PathBuf])) -> bool {
    use Effect::*;
    match (later.0, earlier.0) {
        (None, _) | (_, None) => false,
        (Exec, Exec) | (Exec, Read) | (Read, Read) => false,
        (Exec, Write) | (Write, Exec) | (Read, Exec) => true,
        _ => {
            later.1.is_empty()
                || earlier.1.is_empty()
                || later.1.iter().any(|a| {
                    earlier
                        .1
                        .iter()
                        .any(|b| a.starts_with(b) || b.starts_with(a))
                })
        }
    }
}

/// Whether a tool call is marked started.
pub fn is_started(meta: Option<&Value>) -> bool {
    meta.and_then(|m| m.get(STARTED))
        .and_then(|w| w.get("started"))
        .and_then(Value::as_bool)
        == Some(true)
}

pub struct OrderedTools {
    tools: Arc<Tools>,
    store: Arc<Store>,
    /// Answers finished before a cancel, for `finalize_cancellation`.
    finished: Mutex<Option<Message>>,
}

impl OrderedTools {
    pub fn new(tools: Arc<Tools>, store: Arc<Store>) -> Self {
        OrderedTools {
            tools,
            store,
            finished: Mutex::new(None),
        }
    }
}

type Done = Shared<BoxFuture<'static, ()>>;
type Results = Arc<Mutex<Vec<Option<CallToolResult>>>>;

#[async_trait]
impl<S, E> Operation<S, E> for OrderedTools
where
    S: Send + Sync + 'static,
    E: From<Message> + Send + 'static,
{
    fn name(&self) -> &'static str {
        "tools"
    }

    async fn inference_tools(&self, _session: &S) -> Result<Vec<Tool>> {
        tools::definitions()
            .into_iter()
            .map(|d| {
                let schema: rmcp::model::JsonObject =
                    serde_json::from_value(d["inputSchema"].clone())?;
                Ok(Tool::new(
                    d["name"].as_str().unwrap_or_default().to_string(),
                    d["description"].as_str().unwrap_or_default().to_string(),
                    Arc::new(schema),
                ))
            })
            .collect()
    }

    async fn finalize_cancellation(
        &self,
        _session: &S,
        _conversation: &Conversation,
        emit: &Emitter,
    ) -> Vec<E> {
        match self.finished.lock().unwrap().take() {
            Some(m) => vec![E::from(emit.message(m))],
            None => Vec::new(),
        }
    }

    async fn run(
        &self,
        _session: &S,
        conversation: &Conversation,
        emit: &Emitter,
    ) -> Result<OperationResult<E>> {
        let turn = messages_since_kickoff(conversation)?;
        let known: Vec<String> = tools::definitions()
            .iter()
            .filter_map(|d| d["name"].as_str().map(String::from))
            .collect();
        let pending: Vec<_> = pending_tool_requests(turn)
            .filter(|r| {
                r.tool_call
                    .as_ref()
                    .is_ok_and(|c| known.iter().any(|k| *k == c.name))
            })
            .cloned()
            .collect();
        if pending.is_empty() {
            return not_applicable();
        }

        let root = self.tools.worktree.root().to_path_buf();
        let calls: Vec<(Effect, Vec<PathBuf>)> = pending
            .iter()
            .map(|r| match &r.tool_call {
                Ok(c) => {
                    let input = Value::Object(c.arguments.clone().unwrap_or_default());
                    (effect_of(&c.name), paths_of(&c.name, &input, &root))
                }
                Err(_) => (Effect::None, Vec::new()),
            })
            .collect();

        // One shared "done" for each call; a call starts once the earlier
        // calls it conflicts with are done.
        let results: Results = Arc::new(Mutex::new(vec![None; pending.len()]));
        let mut done: Vec<Done> = Vec::new();
        for (i, request) in pending.iter().enumerate() {
            let wait_for: Vec<Done> = (0..i)
                .filter(|&j| waits((calls[i].0, &calls[i].1), (calls[j].0, &calls[j].1)))
                .map(|j| done[j].clone())
                .collect();
            let tools = self.tools.clone();
            let store = self.store.clone();
            let results = results.clone();
            let request = request.clone();
            let fut = async move {
                join_all(wait_for).await;
                let result = match &request.tool_call {
                    Err(e) => {
                        CallToolResult::error(vec![ContentBlock::text(e.message.to_string())])
                    }
                    Ok(c) => {
                        let mark = if tools::changes(&c.name) {
                            store.write(vec![Record::ToolMeta {
                                call: request.id.clone(),
                                patch: json!({STARTED: {"started": true}}),
                            }])
                        } else {
                            Ok(Vec::new())
                        };
                        match mark {
                            Err(e) => CallToolResult::error(vec![ContentBlock::text(format!(
                                "Not run: the session's log couldn't be written: {e}"
                            ))]),
                            Ok(_) => {
                                let input = Value::Object(c.arguments.clone().unwrap_or_default());
                                let a = tools.call(&request.id, &c.name, &input).await;
                                if a.error {
                                    CallToolResult::error(vec![ContentBlock::text(a.text)])
                                } else {
                                    CallToolResult::success(vec![ContentBlock::text(a.text)])
                                }
                            }
                        }
                    }
                };
                results.lock().unwrap()[i] = Some(result);
            }
            .boxed()
            .shared();
            done.push(fut);
        }

        let record = |results: &Results| {
            let mut m = Message::user().with_generated_id_if_missing();
            for (r, request) in results.lock().unwrap().iter().zip(&pending) {
                if let Some(r) = r {
                    m.add_tool_response_with_metadata(
                        request.id.clone(),
                        Ok(r.clone()),
                        request.metadata.as_ref(),
                    );
                }
            }
            m
        };
        // Keeps what finished if this future is dropped, so a cancel in the
        // middle of a reply still answers those calls with what they did.
        struct Save<'a, F: Fn(&Results) -> Message> {
            results: Results,
            into: &'a Mutex<Option<Message>>,
            record: F,
            armed: bool,
        }
        impl<F: Fn(&Results) -> Message> Drop for Save<'_, F> {
            fn drop(&mut self) {
                if self.armed {
                    let m = (self.record)(&self.results);
                    if !m.content.is_empty() {
                        *self.into.lock().unwrap() = Some(m);
                    }
                }
            }
        }
        let mut save = Save {
            results: results.clone(),
            into: &self.finished,
            record,
            armed: true,
        };
        join_all(done).await;
        save.armed = false;
        let message = (save.record)(&results);
        applied([E::from(emit.message(message))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, input: Value) -> (Effect, Vec<PathBuf>) {
        (effect_of(name), paths_of(name, &input, Path::new("/w")))
    }

    #[test]
    fn the_rule() {
        let edit = call("edit", json!({"edits": [{"path": "a.py"}]}));
        let shell = call("shell", json!({"command": "x"}));
        let read_a = call("read", json!({"paths": ["a.py:1-5"]}));
        let read_b = call("read", json!({"paths": ["b.py"]}));
        let todo = call("todo_write", json!({}));
        let w = |l: &(Effect, Vec<PathBuf>), e: &(Effect, Vec<PathBuf>)| {
            waits((l.0, &l.1), (e.0, &e.1))
        };
        assert!(w(&shell, &edit), "a command waits for the edit before it");
        assert!(w(&read_a, &edit), "a read waits for an edit to its file");
        assert!(!w(&read_b, &edit), "a read of another file doesn't");
        assert!(w(&read_b, &shell), "a read waits for a command before it");
        assert!(!w(&read_a, &read_b), "reads run together");
        assert!(!w(&todo, &shell), "the todo list waits for nothing");
    }
}

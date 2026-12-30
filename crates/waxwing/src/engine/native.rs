//! The native engine: the loop assembled from goose's state-machine steps
//! (`oi-kit-agent`), with Waxwing's store, tools, approval and prompt.
//!
//! The machine runs one step at a time: it loads the session from the store,
//! the first step that applies takes the step, and its effects are written to
//! the store, synced, before the next step starts. So a machine can be thrown
//! away after any step and a fresh one carries on from the store, which the
//! tests do after every step.
//!
//! "The first step that applies takes the step" means the order of
//! [`steps`] carries meaning, and a wrong order raises no error: a test pins
//! it.

use std::sync::Arc;

use anyhow::{Result, anyhow};
use async_trait::async_trait;
use oi_kit_agent::compaction::{CompactionEffect, CompactionMode, CompactionOperation};
use oi_kit_agent::events::AgentEvent;
use oi_kit_agent::exit_on_error::ExitOnErrorOperation;
use oi_kit_agent::inference::{InferenceEffect, InferenceRunner};
use oi_kit_agent::machine::{EffectHandler, MachineSession, SessionLoader, StateMachine, Step};
use oi_kit_agent::max_turns::MaxTurnsOperation;
use oi_kit_agent::operation::{
    ConversationEffect, Emitter, MachineEffect, Operation, RunStatus, ends_turn,
    messages_since_kickoff, trailing_error,
};
use oi_kit_agent::steer::{SteerOperation, SteerQueue};
use oi_kit_agent::tool_approval::{
    ApprovalDecision, ToolApproval, ToolApprovalOperation, confirmation_response_message,
};
use oi_kit_agent::tool_call_state::pending_tool_requests;
use oi_kit_agent::unhandled_tool_calls::UnhandledToolCallsOperation;
use oi_kit_context_management::{ProviderModel, TokenEstimator};
use oi_kit_provider_types::base::Provider;
use oi_kit_provider_types::conversation::Conversation;
use oi_kit_provider_types::conversation::message::{
    ActionRequiredData, Message, MessageContent, MessageErrorKind, SystemNotificationType,
    ToolRequest,
};
use oi_kit_provider_types::conversation::token_usage::ProviderUsage;
use oi_kit_provider_types::model::ModelConfig;
use oi_kit_provider_types::permission::Permission;
use rmcp::model::{CallToolResult, ContentBlock};
use serde_json::Value;
use tokio_util::sync::CancellationToken;
use waxwing_wire::{Call, Decision, Entry, Event, Review, State, Stop, Usage};

use super::order::{OrderedTools, is_started};
use super::transcript;
use super::{Engine, Events};
use crate::host::Host;
use crate::models::ModelInfo;
use crate::prompt;
use crate::store::{Record, Store, diff};
use crate::tools::{self, Tools};

/// The operation name under which a prompt keeps its request ID.
const NOTE: &str = "waxwing";
const REQUEST: &str = "request";

/// The most model requests a turn makes without the user.
pub const MAX_TURNS: u32 = 100;

pub const INTERRUPTED: &str = "Interrupted: waxwing stopped while this was running, so it may have run, in part or whole. Check before running it again.";
pub const CANCELLED_BEFORE: &str = "Cancelled by the user before it ran.";
pub const DECLINED: &str = "The user declined to run this tool.";

/// The steps' names, in their order. [`steps`] builds them in this order,
/// and a test holds it to this list.
pub const ORDER: [&str; 9] = [
    // The system prompt.
    "prompt",
    // Ahead of everything that reacts to a reply, so an in-band summary is
    // taken before the tool steps see it.
    "compaction",
    // Every call of a reply is reviewed before any runs; a call the user
    // must allow stops the turn here.
    "tool_approval",
    // Our tools, ordered by effect.
    "tools",
    // A call no step ran is answered as unknown.
    "unhandled_tool_calls",
    // Queued words, between two requests.
    "steer",
    // An error at the end of the conversation ends the turn.
    "exit_on_error",
    "max_turns",
    // Last: a request to the model, when nothing else applies.
    "llm",
];

/// The machine's effects: the library's conversation effects, the usage it
/// records, and compaction's swap, which the store writes message by message.
pub enum Eff {
    Conv(ConversationEffect),
    Usage(Box<ProviderUsage>),
    Compact(Conversation),
}

impl From<Message> for Eff {
    fn from(m: Message) -> Self {
        Eff::Conv(ConversationEffect::AppendMessage(m))
    }
}

impl From<ConversationEffect> for Eff {
    fn from(c: ConversationEffect) -> Self {
        Eff::Conv(c)
    }
}

impl InferenceEffect for Eff {
    fn record_usage(usage: ProviderUsage) -> Self {
        Eff::Usage(Box::new(usage))
    }
}

impl CompactionEffect for Eff {
    fn compact(conversation: Conversation) -> Self {
        Eff::Compact(conversation)
    }
}

impl MachineEffect for Eff {
    fn ensure_message_ids(&mut self) {
        match self {
            Eff::Conv(c) => c.ensure_message_ids(),
            Eff::Compact(c) => {
                let mut e = ConversationEffect::ReplaceConversation(std::mem::replace(
                    c,
                    Conversation::empty(),
                ));
                e.ensure_message_ids();
                if let ConversationEffect::ReplaceConversation(done) = e {
                    *c = done;
                }
            }
            Eff::Usage(_) => {}
        }
    }
}

/// What the machine loads for each step.
#[derive(Clone)]
pub struct Sess {
    id: String,
    conversation: Conversation,
    context: Option<i64>,
}

impl MachineSession for Sess {
    fn id(&self) -> &str {
        &self.id
    }
    fn conversation(&self) -> Option<&Conversation> {
        Some(&self.conversation)
    }
    fn reported_context_tokens(&self) -> Option<i64> {
        self.context
    }
}

/// A rough count for compaction: four characters a token. The library uses
/// it only for what the provider hasn't reported yet (the latest tool
/// results); the trigger itself is the context the provider reported.
struct Rough;

#[async_trait]
impl TokenEstimator for Rough {
    async fn count_chat_tokens(&self, system: &str, messages: &[Message]) -> usize {
        let text: usize = messages
            .iter()
            .map(|m| serde_json::to_string(&m.content).map_or(0, |t| t.len()))
            .sum();
        (system.len() + text) / 4
    }
    async fn count_text_tokens(&self, text: &str) -> usize {
        text.len() / 4
    }
}

/// The approval step's policy: the host reviews every call.
struct HostApproval {
    host: Arc<dyn Host>,
}

/// A tool call as the host sees it.
pub fn call_of(r: &ToolRequest) -> Option<Call> {
    let c = r.tool_call.as_ref().ok()?;
    let input = Value::Object(c.arguments.clone().unwrap_or_default());
    let (summary, files) = tools::describe(&c.name, &input);
    Some(Call {
        id: r.id.clone(),
        name: c.name.to_string(),
        changes: tools::changes(&c.name),
        input,
        summary,
        files,
    })
}

#[async_trait]
impl ToolApproval<Sess> for HostApproval {
    async fn check(
        &self,
        _s: &Sess,
        _c: &Conversation,
        requests: &[&ToolRequest],
    ) -> Result<Vec<ApprovalDecision>> {
        let mut decisions = Vec::with_capacity(requests.len());
        for r in requests {
            let Some(call) = call_of(r) else {
                decisions.push(ApprovalDecision::Allow);
                continue;
            };
            decisions.push(match self.host.review(&call).await {
                Review::Allow => ApprovalDecision::Allow,
                Review::Deny { reason } => ApprovalDecision::Deny { reason },
                Review::Ask { prompt } => ApprovalDecision::Ask { prompt },
            });
        }
        Ok(decisions)
    }
}

/// The system prompt, as the one prompt part.
struct Prompt;

#[async_trait]
impl Operation<Sess, Eff> for Prompt {
    fn name(&self) -> &'static str {
        "prompt"
    }
    async fn prompt_parts(&self, _s: &Sess, _c: &Conversation) -> Result<Vec<(String, String)>> {
        Ok(vec![("system".into(), prompt::SYSTEM.into())])
    }
}

/// What the native engine is made of.
pub struct Native {
    session: String,
    provider: Arc<dyn Provider>,
    model: ModelConfig,
    info: ModelInfo,
    compact_at: u64,
    tools: Arc<Tools>,
    store: Arc<Store>,
    steer: SteerQueue,
    /// Throws the machine away after every step, as the tests do.
    pub rebuild_each_step: bool,
}

impl Native {
    pub fn new(
        provider: Arc<dyn Provider>,
        model: ModelConfig,
        info: ModelInfo,
        compact_at: u64,
        tools: Arc<Tools>,
        store: Arc<Store>,
    ) -> Self {
        Native {
            session: store.header().session.clone(),
            provider,
            model,
            info,
            compact_at,
            tools,
            store,
            steer: SteerQueue::default(),
            rebuild_each_step: false,
        }
    }

    /// The steps, in [`ORDER`].
    pub fn steps(&self) -> Vec<Step<'static, Sess, Eff>> {
        // The library compacts when the context passes `threshold` of
        // `limit`; the setting is the point itself.
        let compaction = CompactionOperation::new(
            Arc::new(ProviderModel::new(
                self.provider.clone(),
                self.model.clone(),
            )),
            Arc::new(Rough),
            (self.compact_at as usize).saturating_mul(2).max(2),
            0.5,
        )
        .with_mode(CompactionMode::InBand);
        vec![
            Step::Operation(Arc::new(Prompt)),
            Step::Operation(Arc::new(compaction)),
            Step::Operation(Arc::new(ToolApprovalOperation::new(Arc::new(
                HostApproval {
                    host: self.tools.host.clone(),
                },
            )))),
            Step::Operation(Arc::new(OrderedTools::new(
                self.tools.clone(),
                self.store.clone(),
            ))),
            Step::Operation(Arc::new(UnhandledToolCallsOperation::new())),
            Step::Operation(Arc::new(SteerOperation::new(self.steer.clone()))),
            Step::Operation(Arc::new(ExitOnErrorOperation)),
            Step::Operation(Arc::new(MaxTurnsOperation::new(MAX_TURNS))),
            Step::Inference(Arc::new(InferenceRunner::new(
                self.provider.clone(),
                self.model.clone(),
            ))),
        ]
    }

    fn machine(&self, cancel: CancellationToken) -> StateMachine<'static, Sess, Eff> {
        StateMachine::new(self.steps(), cancel)
    }
}

/// The store, as the machine loads and saves sessions.
struct Adapter<'a> {
    store: &'a Store,
    events: &'a Events,
    info: &'a ModelInfo,
}

#[async_trait]
impl SessionLoader<Sess> for Adapter<'_> {
    async fn load(&self, id: &str) -> Result<Sess> {
        self.store.with_state(|s| {
            Ok(Sess {
                id: id.to_string(),
                conversation: s.conversation.clone(),
                context: s.context,
            })
        })
    }
}

#[async_trait]
impl EffectHandler<Sess, Eff> for Adapter<'_> {
    async fn apply_effects(&self, _s: &Sess, effects: &mut [Eff], _emit: &Emitter) -> Result<()> {
        let mut records = Vec::new();
        let mut shown_or_hidden = Vec::new();
        let mut used = Vec::new();
        for e in effects.iter() {
            match e {
                Eff::Conv(ConversationEffect::AppendMessage(m)) => records.push(Record::Append {
                    message: Box::new(m.clone()),
                }),
                Eff::Conv(ConversationEffect::ReplaceConversation(c)) | Eff::Compact(c) => {
                    // Told against the conversation as it stands, so what
                    // came before it in this batch is written first.
                    write(self.store, self.events, std::mem::take(&mut records), &[])?;
                    let told = self.store.with_state(|s| diff(&s.conversation, c));
                    shown_or_hidden.extend(told.iter().filter_map(|r| match r {
                        Record::Visibility { id, .. } => Some(id.clone()),
                        _ => None,
                    }));
                    if told.iter().any(|r| matches!(r, Record::Replace { .. })) {
                        shown_or_hidden.extend(
                            self.store
                                .with_state(|s| transcript::entries(&s.conversation))
                                .into_iter()
                                .map(|e| e.id),
                        );
                    }
                    records.extend(told);
                }
                Eff::Conv(ConversationEffect::PatchToolRequestMeta {
                    tool_call_id,
                    patch,
                }) => records.push(Record::ToolMeta {
                    call: tool_call_id.clone(),
                    patch: patch.clone(),
                }),
                Eff::Conv(ConversationEffect::SetMessageOperationNote {
                    message_id,
                    operation,
                    key,
                    value,
                }) => records.push(Record::Note {
                    id: message_id.clone(),
                    operation: operation.clone(),
                    key: key.clone(),
                    value: value.clone(),
                }),
                Eff::Conv(ConversationEffect::SetMessageVisibility {
                    message_id,
                    user_visible,
                    agent_visible,
                }) => {
                    shown_or_hidden.push(message_id.clone());
                    records.push(Record::Visibility {
                        id: message_id.clone(),
                        user: *user_visible,
                        agent: *agent_visible,
                    })
                }
                Eff::Usage(u) => {
                    let x = &u.usage;
                    let n = |v: Option<i64>| v.unwrap_or(0).max(0) as u64;
                    let (input, output) = (n(x.input_tokens), n(x.output_tokens));
                    let (read, written) =
                        (n(x.cache_read_input_tokens), n(x.cache_write_input_tokens));
                    if let Some(tokens) = x.input_tokens {
                        records.push(Record::Context { tokens });
                    }
                    let usage = Usage {
                        input,
                        output,
                        cache_read: read,
                        cache_write: written,
                        context: input + output,
                        cost: self.info.cost(input, output, read, written),
                    };
                    records.push(Record::Usage { usage });
                    used.push(usage);
                }
            }
        }
        write(self.store, self.events, records, &shown_or_hidden)?;
        // Once written, so the session's cost has them.
        let total = self.store.with_state(|s| s.cost);
        for usage in used {
            let _ = self.events.send(Event::Usage {
                usage,
                session_cost: total,
            });
        }
        Ok(())
    }
}

/// Writes records and tells the front end what changed: each changed
/// message the user sees, again, and each that `hidden` names and the user
/// no longer sees, gone.
fn write(store: &Store, events: &Events, records: Vec<Record>, hidden: &[String]) -> Result<()> {
    let changed = store.write(records)?;
    store.with_state(|s| {
        for id in changed.iter().chain(hidden) {
            let Some(m) = s.find(id) else { continue };
            if m.is_user_visible() {
                if let Some(entry) = transcript::entry(m) {
                    let _ = events.send(Event::Entry { entry });
                }
            } else if hidden.contains(id) {
                let _ = events.send(Event::Hide { id: id.clone() });
            }
        }
    });
    Ok(())
}

/// The longest a turn's end waits for the pieces of its reply to go out.
const FORWARDED: std::time::Duration = std::time::Duration::from_secs(5);

/// The library's events as front-end events: the pieces of a reply as it
/// streams, and passing notes. It ends once every sender of `rx` has gone.
fn forward(
    mut rx: tokio::sync::mpsc::UnboundedReceiver<AgentEvent>,
    events: Events,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            let AgentEvent::Message(m) = ev else { continue };
            for c in &m.content {
                if let MessageContent::SystemNotification(n) = c
                    && matches!(
                        n.notification_type,
                        SystemNotificationType::InlineMessage
                            | SystemNotificationType::ThinkingMessage
                    )
                {
                    let _ = events.send(Event::Notice {
                        text: n.msg.clone(),
                    });
                }
            }
            let Some(id) = m.id.clone() else { continue };
            for delta in transcript::deltas(&m) {
                let _ = events.send(Event::Delta {
                    entry: id.clone(),
                    delta,
                });
            }
        }
    })
}

/// The calls of the current turn whose approval waits for the user.
fn waiting_calls(conversation: &Conversation) -> Vec<String> {
    let Ok(turn) = messages_since_kickoff(conversation) else {
        return Vec::new();
    };
    let pending: Vec<&str> = pending_tool_requests(turn).map(|r| r.id.as_str()).collect();
    let mut asked = Vec::new();
    let mut answered = Vec::new();
    for c in turn.iter().flat_map(|m| &m.content) {
        if let MessageContent::ActionRequired(a) = c {
            match &a.data {
                ActionRequiredData::ToolConfirmation { id, .. } => asked.push(id.clone()),
                ActionRequiredData::ToolConfirmationResponse { id, .. } => {
                    answered.push(id.clone())
                }
                _ => {}
            }
        }
    }
    asked
        .into_iter()
        .filter(|id| !answered.contains(id) && pending.contains(&id.as_str()))
        .collect()
}

/// A tool-result message answering `calls` with `text`, as errors.
fn answers(calls: &[&ToolRequest], text: &str) -> Message {
    let mut m = Message::user();
    for r in calls {
        m.add_tool_response_with_metadata(
            r.id.clone(),
            Ok(CallToolResult::error(vec![ContentBlock::text(text)])),
            r.metadata.as_ref(),
        );
    }
    m.with_generated_id_if_missing()
}

/// A note in the transcript the model doesn't see, which ends a turn.
fn notice(text: &str) -> Message {
    Message::assistant()
        .with_system_notification(SystemNotificationType::InlineMessage, text)
        .user_only()
        .with_generated_id_if_missing()
}

fn error_text(m: &Message) -> String {
    m.content
        .iter()
        .find_map(|c| match c {
            MessageContent::Error(e) => Some(e.message.clone()),
            MessageContent::SystemNotification(n) => Some(n.msg.clone()),
            _ => None,
        })
        .unwrap_or_else(|| "The model's provider failed.".into())
}

fn append(store: &Store, events: &Events, messages: Vec<Message>) -> Result<()> {
    write(
        store,
        events,
        messages
            .into_iter()
            .map(|m| Record::Append {
                message: Box::new(m),
            })
            .collect(),
        &[],
    )
}

#[async_trait]
impl Engine for Native {
    fn settle(&self, store: &Store, events: &Events) -> Result<State> {
        let conversation = store.state().conversation;
        let Ok(turn) = messages_since_kickoff(&conversation) else {
            return Ok(State::Idle);
        };
        if trailing_error(&conversation).is_some() || ends_turn(turn) {
            return Ok(State::Idle);
        }
        // A command or edit that was running when waxwing stopped.
        let started: Vec<&ToolRequest> = pending_tool_requests(turn)
            .filter(|r| is_started(r.tool_meta.as_ref()))
            .collect();
        if !started.is_empty() {
            append(store, events, vec![answers(&started, INTERRUPTED)])?;
        }
        let conversation = store.state().conversation;
        Ok(if waiting_calls(&conversation).is_empty() {
            State::Interrupted
        } else {
            State::Waiting
        })
    }

    fn entries(&self, store: &Store) -> Vec<Entry> {
        store.with_state(|s| transcript::entries(&s.conversation))
    }

    fn has_request(&self, store: &Store, request: &str) -> bool {
        store.with_state(|s| {
            s.conversation.messages().iter().any(|m| {
                m.metadata
                    .operation_note(NOTE, REQUEST)
                    .and_then(Value::as_str)
                    == Some(request)
            })
        })
    }

    fn prompt(&self, store: &Store, events: &Events, request: &str, text: &str) -> Result<()> {
        let mut m = Message::user()
            .with_text(text)
            .with_generated_id_if_missing();
        m.metadata
            .set_operation_note(NOTE, REQUEST, Value::String(request.into()));
        append(store, events, vec![m])
    }

    async fn advance(
        &self,
        store: &Store,
        events: &Events,
        cancel: CancellationToken,
    ) -> Result<Stop> {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let forwarding = forward(rx, events.clone());
        let emit = Emitter::new(tx, cancel.clone());
        let adapter = Adapter {
            store,
            events,
            info: &self.info,
        };
        let mut machine = self.machine(cancel.clone());
        let result = async {
            loop {
                if self.rebuild_each_step {
                    machine = self.machine(cancel.clone());
                }
                let session = adapter.load(&self.session).await?;
                let mut step = machine.step(&session, &emit).await?;
                machine
                    .apply(&adapter, &session, &mut step.effects, &emit)
                    .await?;
                if step.status != RunStatus::Continuing {
                    break;
                }
            }
            machine.finalize(&adapter, &self.session, &emit).await?;
            anyhow::Ok(())
        }
        .await;
        // The reply's last pieces go out before what the caller says next,
        // such as that the turn ended: the forwarder runs apart, and could
        // otherwise be overtaken. A sender kept past the turn can't hold it
        // up for long.
        drop(emit);
        let _ = tokio::time::timeout(FORWARDED, forwarding).await;
        if cancel.is_cancelled() {
            append(store, events, vec![notice("Cancelled.")])?;
            return Ok(Stop::Cancelled);
        }
        result?;
        let conversation = store.state().conversation;
        if !waiting_calls(&conversation).is_empty() {
            return Ok(Stop::Waiting);
        }
        if let Some(last) = conversation.last().filter(|m| m.error_kind().is_some()) {
            return Ok(
                if last.error_kind() == Some(MessageErrorKind::ResourceExhausted) {
                    Stop::Limit
                } else {
                    Stop::Error {
                        message: error_text(last),
                    }
                },
            );
        }
        Ok(Stop::Done)
    }

    fn waiting(&self, store: &Store) -> Vec<Call> {
        store.with_state(|s| {
            let ids = waiting_calls(&s.conversation);
            let Ok(turn) = messages_since_kickoff(&s.conversation) else {
                return Vec::new();
            };
            ids.iter()
                .filter_map(|id| pending_tool_requests(turn).find(|r| r.id == *id))
                .filter_map(call_of)
                .collect()
        })
    }

    fn approve(
        &self,
        store: &Store,
        events: &Events,
        call: &str,
        decision: &Decision,
    ) -> Result<()> {
        if !self.waiting(store).iter().any(|c| c.id == call) {
            return Err(anyhow!("no approval waits for tool call {call}"));
        }
        let message = match decision {
            Decision::Allow => confirmation_response_message(call, Permission::AllowOnce),
            Decision::Deny { reason: None } => {
                confirmation_response_message(call, Permission::DenyOnce)
            }
            // A reason goes to the model as the call's answer.
            Decision::Deny {
                reason: Some(reason),
            } => {
                let conversation = store.state().conversation;
                let turn = messages_since_kickoff(&conversation)?;
                let request = pending_tool_requests(turn)
                    .find(|r| r.id == call)
                    .ok_or_else(|| anyhow!("no tool call {call}"))?;
                answers(&[request], &format!("{DECLINED} {reason}"))
            }
        };
        append(store, events, vec![message])
    }

    fn cancel_waiting(&self, store: &Store, events: &Events) -> Result<()> {
        let conversation = store.state().conversation;
        let turn = messages_since_kickoff(&conversation)?;
        let pending: Vec<&ToolRequest> = pending_tool_requests(turn).collect();
        let mut messages = Vec::new();
        if !pending.is_empty() {
            messages.push(answers(&pending, CANCELLED_BEFORE));
        }
        messages.push(notice("Cancelled."));
        append(store, events, messages)
    }

    fn steer(&self, request: &str, text: &str) {
        let mut m = Message::user()
            .with_text(text)
            .with_generated_id_if_missing();
        m.metadata
            .set_operation_note(NOTE, REQUEST, Value::String(request.into()));
        let queue = self.steer.clone();
        tokio::spawn(async move { queue.lock().await.push_back(m) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_order_of_the_steps_is_pinned() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(
            Store::open(
                &dir.path().join("s.jsonl"),
                crate::store::Header {
                    waxwing: crate::store::VERSION,
                    session: "s".into(),
                    dir: dir.path().into(),
                    created: 0,
                },
            )
            .unwrap(),
        );
        let key = waxwing_wire::Secret::new("not-a-key".into());
        let info = ModelInfo::of("claude-haiku-5-5");
        let client =
            crate::client::Client::new("http://127.0.0.1:9", &key, &info, Default::default())
                .unwrap();
        let model = client.model_config();
        struct NoHost;
        #[async_trait]
        impl Host for NoHost {
            async fn review(&self, _: &Call) -> Review {
                Review::Allow
            }
            async fn run(&self, _: crate::host::Command) -> Result<crate::host::Ran, String> {
                Err("none".into())
            }
        }
        let tools = Arc::new(Tools {
            worktree: tools::Worktree::new(dir.path()).unwrap(),
            host: Arc::new(NoHost),
        });
        let native = Native::new(Arc::new(client), model, info, 80_000, tools, store);
        let names: Vec<&str> = native
            .steps()
            .iter()
            .map(|s| match s {
                Step::Operation(o) => o.name(),
                Step::Inference(i) => i.name(),
            })
            .collect();
        assert_eq!(names, ORDER);
    }
}

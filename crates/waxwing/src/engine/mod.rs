//! The engine: what carries a conversation forward. The session drives it;
//! the native engine, on goose's loop library, is the first, and an ACP
//! agent such as Claude Code would be a second, with the session, the store's
//! events, the tools and the front ends unchanged.
//!
//! Everything that touches the library is under this module, and it touches
//! a narrow part of it: `Operation`, `StateMachine`, `InferenceRunner`,
//! `ToolApproval`, `SteerOperation`, the compaction step, the message types
//! and the Anthropic provider. A new alpha, or a fork, is a change here.

pub mod native;
pub mod order;
pub mod transcript;

use anyhow::Result;
use async_trait::async_trait;
use tokio::sync::mpsc::UnboundedSender;
use tokio_util::sync::CancellationToken;
use waxwing_wire::{Call, Decision, Entry, Event, State, Stop};

use crate::store::Store;

/// Where an engine sends its events.
pub type Events = UnboundedSender<Event>;

#[async_trait]
pub trait Engine: Send + Sync {
    /// After the session is opened: answers a command that was running when
    /// waxwing stopped as interrupted, and says where the session stands.
    fn settle(&self, store: &Store, events: &Events) -> Result<State>;

    /// The entries the user sees, in order.
    fn entries(&self, store: &Store) -> Vec<Entry>;

    /// Whether a prompt or steer with `request` is in the session.
    fn has_request(&self, store: &Store, request: &str) -> bool;

    /// Adds the user's prompt, which starts a turn.
    fn prompt(&self, store: &Store, events: &Events, request: &str, text: &str) -> Result<()>;

    /// Carries the conversation forward until it stops. Cancelling `cancel`
    /// stops it where it stands.
    async fn advance(
        &self,
        store: &Store,
        events: &Events,
        cancel: CancellationToken,
    ) -> Result<Stop>;

    /// The tool calls waiting for the user's answer.
    fn waiting(&self, store: &Store) -> Vec<Call>;

    /// Saves the user's answer to tool call `call`. The turn goes on with
    /// [`Engine::advance`].
    fn approve(
        &self,
        store: &Store,
        events: &Events,
        call: &str,
        decision: &Decision,
    ) -> Result<()>;

    /// Ends a turn that waits on an approval: nothing it asked about runs.
    fn cancel_waiting(&self, store: &Store, events: &Events) -> Result<()>;

    /// Queues words for the agent, which reach it between two requests.
    fn steer(&self, request: &str, text: &str);
}

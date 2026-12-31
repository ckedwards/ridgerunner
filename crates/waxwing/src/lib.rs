//! Waxwing, a coding agent: the loop, assembled on goose's loop library
//! (`oi-kit-agent`), with a session store, tools and a host interface of its
//! own.
//!
//! A front end opens a [`Session`] with a [`Host`] and a channel for
//! [`waxwing_wire::Event`]s, then sends it prompts. The `waxwing` binary
//! (`crates/waxwing-cli`) is the CLI and, as `waxwing serve`, what `ridged`
//! drives over pipes.
//!
//! What a later run can rely on, and build against:
//!
//! - **The events** ([`waxwing_wire::Event`]): the transcript as entries
//!   found by ID, the deltas of a reply as it streams, the state, usage per
//!   request, and how each turn ended.
//! - **The host** ([`Host`]): review a tool call (allow, deny, or ask the
//!   user, which stops the turn with the question saved), run a command,
//!   give a file's problems, say what the user is viewing.
//! - **The store** ([`store`]): an append-only log for each session, of the
//!   library's messages, with every change written before the next step.
//! - **The engine** ([`engine::Engine`]): the seam where an ACP agent such
//!   as Claude Code would go beside the native loop.
//! - **The client layer** ([`client::Client`]): where streaming a tool
//!   call's input as it's written would go.

pub mod ask;
pub mod client;
pub mod engine;
pub mod host;
pub mod models;
pub mod prompt;
pub mod session;
pub mod store;
#[doc(hidden)]
pub mod testing;
pub mod tools;

pub use host::Host;
pub use session::{Options, Session};
pub use waxwing_wire as wire;

//! The host: what only the program in front of the agent can do. The tools
//! ask it; the loop never reaches past it.
//!
//! The CLI's host does each plainly: it approves by a policy, runs commands
//! itself, and has no language server or view. Under `ridged` (`waxwing
//! serve`), each is a [`waxwing_wire::HostRequest`] on the pipes, which
//! `ridged` answers with the app.
//!
//! A later run can rely on: a review answering `Ask` stops the turn with the
//! question saved, and [`crate::Session::approve`] carries it on, so a review
//! needs no request held open; a command's future is dropped when its turn
//! is cancelled, and a host stops the command then.

use std::path::{Path, PathBuf};

use async_trait::async_trait;
pub use waxwing_wire::{Call, Review, Viewing};

/// A command's result.
#[derive(Debug, Clone, PartialEq)]
pub struct Ran {
    pub output: String,
    /// The exit status: none when a signal ended it.
    pub status: Option<i32>,
}

/// A command to run, for tool call `call`.
#[derive(Debug, Clone)]
pub struct Command {
    pub call: String,
    pub command: String,
    pub dir: PathBuf,
}

#[async_trait]
pub trait Host: Send + Sync {
    /// Whether a tool call may run. Every call of a reply comes here before
    /// any of them runs.
    async fn review(&self, call: &Call) -> Review;

    /// Runs a command with `sh -c` in a terminal the user can see. Dropping
    /// the future stops it.
    async fn run(&self, command: Command) -> Result<Ran, String>;

    /// The problems a checker sees in a file after an edit, if the host has
    /// one.
    async fn problems(&self, _path: &Path) -> Option<String> {
        None
    }

    /// What the user is looking at, if the host knows.
    async fn viewing(&self) -> Option<Viewing> {
        None
    }
}

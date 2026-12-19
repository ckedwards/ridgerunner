//! The terminal's way out to its session: whatever link is current. While
//! there is none, input is dropped rather than held, so nothing typed into a
//! dead link runs later by surprise.

use client::link::Sender;
use proto::Request;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Remote(Arc<Mutex<State>>);

struct State {
    session: String,
    sender: Option<Sender>,
    cols: u16,
    rows: u16,
}

impl Remote {
    pub fn new(session: String) -> Self {
        Self(Arc::new(Mutex::new(State {
            session,
            sender: None,
            cols: 80,
            rows: 24,
        })))
    }

    pub fn session(&self) -> String {
        self.0.lock().unwrap().session.clone()
    }

    pub fn set_sender(&self, sender: Option<Sender>) {
        self.0.lock().unwrap().sender = sender;
    }

    pub fn size(&self) -> (u16, u16) {
        let state = self.0.lock().unwrap();
        (state.cols, state.rows)
    }

    pub fn input(&self, bytes: &[u8]) {
        let state = self.0.lock().unwrap();
        if let Some(sender) = &state.sender {
            let _ = sender.send(&Request::PtyInput {
                session: state.session.clone(),
                bytes: bytes.to_vec(),
            });
        }
    }

    /// Kept for the next attach, and sent now if there is a link.
    pub fn resize(&self, cols: u16, rows: u16) {
        let mut state = self.0.lock().unwrap();
        state.cols = cols;
        state.rows = rows;
        if let Some(sender) = &state.sender {
            let _ = sender.send(&Request::PtyResize {
                session: state.session.clone(),
                cols,
                rows,
            });
        }
    }
}

//! Ladybird's passkey prompts, which the embedder draws: what is asked, in
//! words, and the keys that answer it. Ladybird keeps the passkeys (in the
//! Secret Service keyring on Linux, behind a PIN of its own); the app only
//! asks the user.

use crate::protocol::{Message, ToHost};

pub enum Prompt {
    /// Choose one of `options`, or none.
    Choice {
        request: u64,
        title: String,
        options: Vec<String>,
        selected: usize,
    },
    /// Type a PIN.
    Pin {
        request: u64,
        title: String,
        pin: String,
    },
    /// Touch a security key; the only answer is to cancel.
    SecurityKey { request: u64, title: String },
    /// Told, with nothing to answer.
    Message { title: String },
}

/// What a key or click did to the prompt.
pub enum Outcome {
    Keep,
    /// Close the prompt, sending this answer if any.
    Close(Option<Message>),
}

/// The view every message here is about.
const VIEW: u64 = 1;

impl Prompt {
    pub fn choice(request: u64, kind: u8, rp_id: &str, options: Vec<String>) -> Self {
        let title = match kind {
            0..=2 if options.is_empty() => format!("There is no passkey for {rp_id}."),
            0..=2 => format!("Sign in to {rp_id} with a passkey"),
            3 => format!("Create a passkey for {rp_id} on"),
            4 => "You couldn't be verified. Try again, or another way:".into(),
            5 => {
                "You couldn't be verified to create the passkey. Try again, or another way:".into()
            }
            6 => "The passkeys couldn't be read: the keyring may be locked.".into(),
            _ => format!("Passkeys for {rp_id}"),
        };
        Prompt::Choice {
            request,
            title,
            options,
            selected: 0,
        }
    }

    pub fn pin(request: u64, reason: u8, rp_id: &str) -> Self {
        let title = match reason {
            0 => format!("Your security key's PIN, for {rp_id}"),
            1 => "That PIN was wrong. Your security key's PIN:".into(),
            2 => "Choose a PIN for the passkeys Ladybird keeps, of at least 6 characters".into(),
            3 => format!("Your passkeys' PIN, for {rp_id}"),
            4 => "That PIN was wrong. Your passkeys' PIN:".into(),
            _ => format!("A PIN, for {rp_id}"),
        };
        Prompt::Pin {
            request,
            title,
            pin: String::new(),
        }
    }

    pub fn security_key(request: u64, kind: u8, rp_id: &str) -> Self {
        let title = match kind {
            0 => format!("Connect and touch your security key to sign in to {rp_id}"),
            _ => format!("Connect and touch your security key to create a passkey for {rp_id}"),
        };
        Prompt::SecurityKey { request, title }
    }

    pub fn message(message: u8, rp_id: &str) -> Self {
        let title = match message {
            0 => format!("That security key has no passkey for {rp_id}."),
            1 => format!("That security key already has a passkey for {rp_id}."),
            2 => "That security key's PIN is blocked.".into(),
            3 => "That security key isn't supported.".into(),
            4 => format!("That phone has no passkey for {rp_id}."),
            5 => format!("That phone already has a passkey for {rp_id}."),
            _ => "That phone isn't supported.".into(),
        };
        Prompt::Message { title }
    }

    /// A message stays when Ladybird takes the prompt away; a question goes.
    pub fn is_question(&self) -> bool {
        !matches!(self, Prompt::Message { .. })
    }

    pub fn title(&self) -> &str {
        match self {
            Prompt::Choice { title, .. }
            | Prompt::Pin { title, .. }
            | Prompt::SecurityKey { title, .. }
            | Prompt::Message { title } => title,
        }
    }

    /// The answer of choosing option `index`, or none.
    pub fn choose(&self, index: Option<usize>) -> Outcome {
        match self {
            Prompt::Choice { request, .. } => Outcome::Close(Some(
                Message::new(ToHost::PasskeyChoice, VIEW)
                    .u64(*request)
                    .i32(index.map_or(-1, |i| i as i32)),
            )),
            _ => Outcome::Keep,
        }
    }

    /// The answer of Cancel, or of OK on a message.
    pub fn cancel(&self) -> Outcome {
        match self {
            Prompt::Choice { .. } => self.choose(None),
            Prompt::Pin { request, .. } => Outcome::Close(Some(
                Message::new(ToHost::Pin, VIEW).u64(*request).u8(0).str(""),
            )),
            Prompt::SecurityKey { request, .. } => Outcome::Close(Some(
                Message::new(ToHost::SecurityKeyCancel, VIEW).u64(*request),
            )),
            Prompt::Message { .. } => Outcome::Close(None),
        }
    }

    /// The answer of Enter, or of the OK button.
    pub fn confirm(&self) -> Outcome {
        match self {
            Prompt::Choice {
                options, selected, ..
            } => self.choose((!options.is_empty()).then_some(*selected)),
            Prompt::Pin { request, pin, .. } => Outcome::Close(Some(
                Message::new(ToHost::Pin, VIEW).u64(*request).u8(1).str(pin),
            )),
            _ => self.cancel(),
        }
    }

    /// A key: GPUI's name for it, and what it types.
    pub fn key(&mut self, key: &str, typed: Option<&str>) -> Outcome {
        match key {
            "escape" => return self.cancel(),
            "enter" => return self.confirm(),
            _ => {}
        }
        match self {
            Prompt::Choice {
                options, selected, ..
            } => match key {
                "up" => *selected = selected.saturating_sub(1),
                "down" => *selected = (*selected + 1).min(options.len().saturating_sub(1)),
                _ => {}
            },
            Prompt::Pin { pin, .. } => match key {
                "backspace" => {
                    pin.pop();
                }
                _ => {
                    if let Some(text) = typed.filter(|t| t.chars().all(|c| !c.is_control())) {
                        pin.push_str(text);
                    }
                }
            },
            _ => {}
        }
        Outcome::Keep
    }
}

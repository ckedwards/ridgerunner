//! The library's messages as the transcript a front end draws: Waxwing's own
//! [`Entry`] and [`Block`], so no front end depends on the library.

use oi_kit_provider_types::conversation::Conversation;
use oi_kit_provider_types::conversation::message::{
    ActionRequiredData, Message, MessageContent, ToolRequest,
};
use rmcp::model::Role as LibRole;
use serde_json::Value;
use waxwing_wire::{Block, Delta, Entry, Role};

use crate::tools;

/// The entries the user sees, in order.
pub fn entries(conversation: &Conversation) -> Vec<Entry> {
    conversation
        .messages()
        .iter()
        .filter(|m| m.is_user_visible())
        .filter_map(entry)
        .collect()
}

/// A message as an entry, if it has an ID and anything to show.
pub fn entry(m: &Message) -> Option<Entry> {
    let id = m.id.clone()?;
    let blocks: Vec<Block> = m.content.iter().filter_map(block).collect();
    if blocks.is_empty() {
        return None;
    }
    Some(Entry {
        id,
        role: match m.role {
            LibRole::User => Role::User,
            LibRole::Assistant => Role::Agent,
        },
        at: m.created,
        blocks,
        steer: m.metadata.steer,
    })
}

fn block(c: &MessageContent) -> Option<Block> {
    Some(match c {
        MessageContent::Text(t) if !t.text.is_empty() => Block::Text {
            text: t.text.clone(),
        },
        MessageContent::Thinking(t) if !t.thinking.trim().is_empty() => Block::Thinking {
            text: t.thinking.clone(),
        },
        MessageContent::ToolRequest(r) => tool_call(r)?,
        MessageContent::ToolResponse(r) => {
            let (error, text) = match &r.tool_result {
                Ok(result) => (
                    result.is_error == Some(true),
                    result
                        .content
                        .iter()
                        .filter_map(|c| c.as_text().map(|t| t.text.as_str()))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                Err(e) => (true, e.message.to_string()),
            };
            Block::ToolResult {
                id: r.id.clone(),
                error,
                text,
            }
        }
        MessageContent::ActionRequired(a) => match &a.data {
            ActionRequiredData::ToolConfirmation {
                id,
                tool_name,
                arguments,
                prompt,
            } => Block::Approval {
                call: id.clone(),
                name: tool_name.clone(),
                input: Value::Object(arguments.clone()),
                prompt: prompt.clone(),
            },
            _ => return None,
        },
        MessageContent::SystemNotification(n) => Block::Notice {
            text: n.msg.clone(),
        },
        MessageContent::Error(e) => Block::Error {
            text: e.message.clone(),
        },
        _ => return None,
    })
}

fn tool_call(r: &ToolRequest) -> Option<Block> {
    let c = r.tool_call.as_ref().ok()?;
    let input = Value::Object(c.arguments.clone().unwrap_or_default());
    let (summary, files) = tools::describe(&c.name, &input);
    Some(Block::ToolCall {
        id: r.id.clone(),
        name: c.name.to_string(),
        input,
        summary,
        files,
    })
}

/// The pieces of a streamed reply, as deltas.
pub fn deltas(m: &Message) -> Vec<Delta> {
    if m.role != LibRole::Assistant {
        return Vec::new();
    }
    m.content
        .iter()
        .filter_map(|c| match c {
            MessageContent::Text(t) if !t.text.is_empty() => Some(Delta::Text {
                text: t.text.clone(),
            }),
            MessageContent::Thinking(t) if !t.thinking.is_empty() => Some(Delta::Thinking {
                text: t.thinking.clone(),
            }),
            MessageContent::ToolRequest(r) => match tool_call(r)? {
                Block::ToolCall {
                    id,
                    name,
                    input,
                    summary,
                    files,
                } => Some(Delta::ToolCall {
                    id,
                    name,
                    input,
                    summary,
                    files,
                }),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

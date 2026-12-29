//! GPUI's keys as Ladybird's key codes (`Web::UIEvents::KeyCode`, in its
//! LibWebCommon/UIEvents/KeyCode.h) and modifier bits. The character table is
//! zgx's (`crates/zgx-desktop/src/native_host/ladybird/keys.rs`, MIT).

use gpui::{Keystroke, Modifiers};

/// Ladybird's code for a keystroke, and the character it types (0 for none).
pub fn code(keystroke: &Keystroke) -> (u32, u32) {
    let named = match keystroke.key.as_str() {
        "backspace" => Some(0x08),
        "tab" => Some(0x09),
        "enter" => Some(0x0D),
        "escape" => Some(0x1B),
        "pageup" => Some(0x21),
        "pagedown" => Some(0x22),
        "end" => Some(0x23),
        "home" => Some(0x24),
        "left" => Some(0x25),
        "up" => Some(0x26),
        "right" => Some(0x27),
        "down" => Some(0x28),
        "delete" => Some(0x2E),
        "insert" => Some(0x7E),
        "space" => return (0x20, ' ' as u32),
        f if f.len() > 1 && f.starts_with('f') => f[1..]
            .parse::<u32>()
            .ok()
            .filter(|n| (1..=12).contains(n))
            .map(|n| 0x70 + n - 1),
        _ => None,
    };
    if let Some(code) = named {
        return (code, 0);
    }
    // What the key types, shifted or not; its name when it types nothing.
    let typed = keystroke.key_char.as_deref().unwrap_or(&keystroke.key);
    let mut chars = typed.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => (character_code(c), c as u32),
        _ => (0, 0),
    }
}

fn character_code(c: char) -> u32 {
    match c {
        'a'..='z' => 0x41 + (c as u32 - 'a' as u32),
        'A'..='Z' => 0x41 + (c as u32 - 'A' as u32),
        '0'..='9' => 0x30 + (c as u32 - '0' as u32),
        ')' => 0x60,
        '!' => 0x61,
        '@' => 0x62,
        '#' => 0x63,
        '$' => 0x64,
        '%' => 0x65,
        '^' => 0x66,
        '&' => 0x67,
        '*' => 0x68,
        '(' => 0x69,
        '+' => 0x6A,
        '-' => 0x6B,
        '/' => 0x6C,
        ',' => 0x6D,
        '.' => 0x6E,
        ':' => 0x6F,
        '"' => 0x7C,
        '\'' => 0x7D,
        ';' => 0x7F,
        '<' => 0x80,
        '=' => 0x81,
        '>' => 0x82,
        '?' => 0x83,
        '[' => 0x84,
        ']' => 0x85,
        '\\' => 0x86,
        '_' => 0x87,
        '{' => 0x88,
        '}' => 0x89,
        '|' => 0x8A,
        '~' => 0x8B,
        '`' => 0x8C,
        ' ' => 0x20,
        // A letter of another alphabet: no key of Ladybird's, its character still typed.
        _ => 0,
    }
}

/// Ladybird's modifier bits: Alt 1, Control 2, Shift 4, Super 8.
pub fn modifiers(modifiers: &Modifiers) -> u8 {
    u8::from(modifiers.alt)
        | u8::from(modifiers.control) << 1
        | u8::from(modifiers.shift) << 2
        | u8::from(modifiers.platform) << 3
}

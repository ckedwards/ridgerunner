//! What a page logged, as lines of text for the agent. Ladybird describes
//! each value as it does to Firefox's developer tools: text, numbers and
//! booleans as themselves, and anything else as an object with its type, its
//! class and a preview of what's in it, one level deep.

use serde_json::Value;

/// The most characters of a line kept: a page can log a whole document.
const LINE_KEPT: usize = 4000;

/// A line of the console: its level, then `values`, a JSON array of what was
/// logged, written as a browser's console shows them.
pub(crate) fn line(level: &str, values: &str) -> String {
    let mut line = format!("{level}:");
    match serde_json::from_str::<Value>(values) {
        Ok(Value::Array(values)) => {
            for value in &values {
                line.push(' ');
                match value {
                    // Text logged is itself; within an object, quoted.
                    Value::String(s) => line.push_str(s),
                    value => line.push_str(&described(value)),
                }
            }
        }
        _ => {
            line.push(' ');
            line.push_str(values);
        }
    }
    if let Some((end, _)) = line.char_indices().nth(LINE_KEPT) {
        line.truncate(end);
        line.push('…');
    }
    line
}

fn described(value: &Value) -> String {
    let Value::Object(object) = value else {
        return value.to_string();
    };
    let kind = value["type"].as_str().unwrap_or_default();
    match kind {
        "object" => {}
        "BigInt" => return value["text"].as_str().unwrap_or(kind).to_string(),
        // null, undefined, NaN, -0 and the infinities.
        kind => return kind.to_string(),
    }
    let class = value["class"].as_str().unwrap_or("Object");
    let preview = &value["preview"];
    match preview["kind"].as_str() {
        Some("ArrayLike") => {
            let length = preview["length"].as_u64().unwrap_or_default();
            match preview["items"].as_array() {
                Some(items) => {
                    let prefix = if class == "Array" { "" } else { class };
                    let items = items.iter().map(described).collect();
                    format!("{prefix}[{}]", listed(items, length))
                }
                None => format!("{class}({length})"),
            }
        }
        Some("MapLike") => {
            let size = preview["size"].as_u64().unwrap_or_default();
            match preview["entries"].as_array() {
                Some(entries) => {
                    let entries = (entries.iter())
                        .map(|e| format!("{} => {}", described(&e[0]), described(&e[1])))
                        .collect();
                    format!("{class} {{{}}}", listed(entries, size))
                }
                None => format!("{class}({size})"),
            }
        }
        Some("Error") => format!(
            "{}: {}",
            preview["name"].as_str().unwrap_or(class),
            preview["message"].as_str().unwrap_or_default()
        ),
        Some("DOMNode") => {
            let mut tag = format!("<{}", preview["nodeName"].as_str().unwrap_or(class));
            for (name, value) in preview["attributes"].as_object().into_iter().flatten() {
                tag.push_str(&format!(" {name}={value}"));
            }
            tag.push('>');
            tag
        }
        _ => {
            // `console.table` has them beside the preview, not in it.
            let properties = (preview["ownProperties"].as_object())
                .or_else(|| object.get("ownProperties")?.as_object());
            let prefix = match class {
                "Object" => String::new(),
                class => format!("{class} "),
            };
            match properties {
                Some(properties) => {
                    let shown: Vec<_> = (properties.iter())
                        .map(|(name, p)| format!("{name}: {}", described(&p["value"])))
                        .collect();
                    let length = (preview["ownPropertiesLength"].as_u64())
                        .unwrap_or(properties.len() as u64);
                    format!("{prefix}{{{}}}", listed(shown, length))
                }
                None if class == "Object" => "{…}".to_string(),
                None => match value["name"].as_str() {
                    Some(name) if !name.is_empty() => format!("{class} {name}"),
                    _ => class.to_string(),
                },
            }
        }
    }
}

/// `items`, with an ellipsis when there are more than Ladybird gave.
fn listed(mut items: Vec<String>, length: u64) -> String {
    if (items.len() as u64) < length {
        items.push("…".into());
    }
    items.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_read_as_a_console_shows_them() {
        // As Ladybird 2026.51.1 gives them.
        let object = r#"{"ownPropertyLength":3,"preview":{"kind":"Object","ownPropertiesLength":3,"ownProperties":{"a":{"value":{"preview":{"kind":"ArrayLike","length":2},"type":"object","objectId":2,"class":"Array"},"writable":true},"b":{"value":{"ownPropertyLength":1,"preview":{"kind":"Object","ownPropertiesLength":1},"type":"object","class":"Object"}}},"ownSymbols":[]},"type":"object","objectId":1,"class":"Object"}"#;
        let array = r#"{"preview":{"kind":"ArrayLike","length":3,"items":[1,"two",{"type":"null"}]},"type":"object","class":"Array"}"#;
        let map = r#"{"preview":{"kind":"MapLike","size":1,"entries":[[1,"x"]]},"type":"object","class":"Map"}"#;
        let node = r#"{"preview":{"kind":"DOMNode","nodeType":1,"attributes":{"id":"a"},"nodeName":"div"},"type":"object","class":"HTMLDivElement"}"#;
        let error = r#"{"preview":{"kind":"Error","name":"TypeError","message":"bad"},"type":"object","class":"Error"}"#;
        let function = r#"{"name":"go","type":"object","class":"Function"}"#;
        let table = r#"{"preview":null,"type":"object","class":"Array","ownProperties":{"0":{"value":{"type":"object","class":"Object","ownProperties":{"a":{"value":1}}}}}}"#;
        for (value, shown) in [
            (r#""plain text""#, "plain text"),
            ("7", "7"),
            ("true", "true"),
            (r#"{"type":"undefined"}"#, "undefined"),
            (r#"{"type":"BigInt","text":"12n"}"#, "12n"),
            (object, "{a: Array(2), b: {…}, …}"),
            (array, r#"[1, "two", null]"#),
            (map, r#"Map {1 => "x"}"#),
            (node, r#"<div id="a">"#),
            (error, "TypeError: bad"),
            (function, "Function go"),
            (table, "Array {0: {a: 1}}"),
        ] {
            assert_eq!(line("log", &format!("[{value}]")), format!("log: {shown}"));
        }
        assert_eq!(line("warn", r#"["a",1]"#), "warn: a 1");
        assert_eq!(line("log", "[]"), "log:");
        assert_eq!(line("log", "not json"), "log: not json");
        let long = line("log", &format!(r#"["{}"]"#, "é".repeat(LINE_KEPT)));
        assert_eq!(long.chars().count(), LINE_KEPT + 1);
        assert!(long.ends_with("é…"));
    }
}

//! Serializes a RIH semantic tree into the JSON snapshot consumed by the
//! Android accessibility shim (`crates/rih-android/java`).
//!
//! The shim exposes one virtual accessibility node per semantic node through
//! an `AccessibilityNodeProvider`, so TalkBack (and UiAutomator) can read the
//! same names, roles, values, bounds and actions that the renderer produces.
//! Node identifiers stay the semantic ids; the Java side assigns stable
//! virtual view ids per semantic id.
//!
//! This module is portable: the JSON shape and every role/action mapping are
//! unit-tested on the host.

use rih_render::{SemanticAction, SemanticNode, SemanticRole};

/// Wire name for a semantic role, consumed by `RihNodeProvider` in Java.
pub fn role_name(role: SemanticRole) -> &'static str {
    match role {
        SemanticRole::Window => "window",
        SemanticRole::Container => "container",
        SemanticRole::Button => "button",
        SemanticRole::Text => "text",
        SemanticRole::TextInput => "textinput",
        SemanticRole::Image => "image",
        SemanticRole::Canvas => "canvas",
        SemanticRole::Checkbox => "checkbox",
        SemanticRole::Switch => "switch",
        SemanticRole::Slider => "slider",
        SemanticRole::Link => "link",
        SemanticRole::ProgressBar => "progressbar",
        SemanticRole::TabList => "tablist",
        SemanticRole::Tab => "tab",
        SemanticRole::ListItem => "listitem",
    }
}

/// Wire name for a semantic action.
pub fn action_name(action: SemanticAction) -> &'static str {
    match action {
        SemanticAction::Click => "click",
        SemanticAction::Focus => "focus",
        SemanticAction::SetValue => "setvalue",
        SemanticAction::Scroll => "scroll",
    }
}

/// Encodes a Rust string as a JSON string literal (including quotes).
pub fn json_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for ch in value.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn json_optional(value: &Option<String>) -> String {
    match value {
        Some(text) => json_string(text),
        None => "null".to_string(),
    }
}

fn json_coordinate(value: f32) -> String {
    if value.is_finite() {
        format!("{value:.2}")
    } else {
        "0.00".to_string()
    }
}

/// Serializes a validated semantic tree to the snapshot JSON read by the
/// Java accessibility shim.
///
/// Shape:
/// ```json
/// {"nodes":[{"id":"root","parent":null,"role":"container","label":null,
///   "description":null,"value":null,"focused":false,
///   "x":0.00,"y":0.00,"w":1080.00,"h":1920.00,
///   "actions":["click"],"children":["title"]}]}
/// ```
pub fn snapshot_json(root: &SemanticNode) -> String {
    let mut out = String::from("{\"nodes\":[");
    let mut stack: Vec<(&SemanticNode, Option<&str>)> = vec![(root, None)];
    let mut first = true;
    while let Some((node, parent)) = stack.pop() {
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str("{\"id\":");
        out.push_str(&json_string(&node.id));
        out.push_str(",\"parent\":");
        out.push_str(&json_optional(&parent.map(str::to_owned)));
        out.push_str(",\"role\":");
        out.push_str(&json_string(role_name(node.role)));
        out.push_str(",\"label\":");
        out.push_str(&json_optional(&node.label));
        out.push_str(",\"description\":");
        out.push_str(&json_optional(&node.description));
        out.push_str(",\"value\":");
        out.push_str(&json_optional(&node.value));
        out.push_str(",\"focused\":");
        out.push_str(if node.focused { "true" } else { "false" });
        out.push_str(",\"x\":");
        out.push_str(&json_coordinate(node.bounds.origin.x));
        out.push_str(",\"y\":");
        out.push_str(&json_coordinate(node.bounds.origin.y));
        out.push_str(",\"w\":");
        out.push_str(&json_coordinate(node.bounds.size.width));
        out.push_str(",\"h\":");
        out.push_str(&json_coordinate(node.bounds.size.height));
        out.push_str(",\"actions\":[");
        for (index, action) in node.actions.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&json_string(action_name(*action)));
        }
        out.push_str("],\"children\":[");
        for (index, child) in node.children.iter().enumerate() {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&json_string(&child.id));
        }
        out.push_str("]}");
        // Reverse-push so children are emitted in tree order (pre-order).
        for child in node.children.iter().rev() {
            stack.push((child, Some(node.id.as_str())));
        }
    }
    out.push_str("]}");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::Rect;
    use rih_render::{SemanticAction, SemanticNode, SemanticRole};

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
        Rect::new(x, y, width, height)
    }

    #[test]
    fn role_and_action_names_cover_every_variant() {
        let roles = [
            (SemanticRole::Window, "window"),
            (SemanticRole::Container, "container"),
            (SemanticRole::Button, "button"),
            (SemanticRole::Text, "text"),
            (SemanticRole::TextInput, "textinput"),
            (SemanticRole::Image, "image"),
            (SemanticRole::Canvas, "canvas"),
            (SemanticRole::Checkbox, "checkbox"),
            (SemanticRole::Switch, "switch"),
            (SemanticRole::Slider, "slider"),
            (SemanticRole::Link, "link"),
            (SemanticRole::ProgressBar, "progressbar"),
            (SemanticRole::TabList, "tablist"),
            (SemanticRole::Tab, "tab"),
            (SemanticRole::ListItem, "listitem"),
        ];
        for (role, expected) in roles {
            assert_eq!(role_name(role), expected);
        }
        assert_eq!(action_name(SemanticAction::Click), "click");
        assert_eq!(action_name(SemanticAction::Focus), "focus");
        assert_eq!(action_name(SemanticAction::SetValue), "setvalue");
        assert_eq!(action_name(SemanticAction::Scroll), "scroll");
    }

    #[test]
    fn json_string_escapes_quotes_backslashes_controls_and_keeps_unicode() {
        assert_eq!(json_string("plain"), "\"plain\"");
        assert_eq!(json_string("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(json_string("line\nbreak\t!"), "\"line\\nbreak\\t!\"");
        assert_eq!(json_string("\u{1}"), "\"\\u0001\"");
        assert_eq!(
            json_string("Caf\u{e9} \u{4f60}\u{597d}"),
            "\"Caf\u{e9} \u{4f60}\u{597d}\""
        );
    }

    #[test]
    fn snapshot_emits_preorder_nodes_with_parent_and_child_links() {
        let mut button =
            SemanticNode::new("tap", SemanticRole::Button, rect(10.0, 60.0, 220.5, 48.0));
        button.label = Some("Tap me".to_string());
        button.description = Some("Counts taps".to_string());
        button.actions = vec![SemanticAction::Click, SemanticAction::Focus];
        button.focused = true;

        let mut counter = SemanticNode::new(
            "counter-text",
            SemanticRole::Text,
            rect(10.0, 20.0, 100.0, 24.0),
        );
        counter.label = Some("Taps: \"3\"\nnext".to_string());

        let mut field =
            SemanticNode::new("name", SemanticRole::TextInput, rect(0.0, 0.0, 300.0, 40.0));
        field.label = Some("Name".to_string());
        field.value = Some("Ada".to_string());
        field.actions = vec![SemanticAction::Focus, SemanticAction::SetValue];

        let mut root = SemanticNode::new(
            "root",
            SemanticRole::Container,
            rect(0.0, 0.0, 360.0, 640.0),
        );
        root.children = vec![counter, button, field];

        let json = snapshot_json(&root);
        assert!(json.starts_with("{\"nodes\":["));
        assert!(json.ends_with("]}"));
        // Parent root first, then children in tree order.
        let root_at = json.find("\"id\":\"root\"").unwrap();
        let counter_at = json.find("\"id\":\"counter-text\"").unwrap();
        let tap_at = json.find("\"id\":\"tap\"").unwrap();
        let field_at = json.find("\"id\":\"name\"").unwrap();
        assert!(root_at < counter_at && counter_at < tap_at && tap_at < field_at);
        assert!(json.contains("\"id\":\"root\",\"parent\":null,\"role\":\"container\""));
        assert!(json.contains("\"id\":\"counter-text\",\"parent\":\"root\",\"role\":\"text\""));
        assert!(json.contains("\"children\":[\"counter-text\",\"tap\",\"name\"]"));
        assert!(json.contains("\"label\":\"Taps: \\\"3\\\"\\nnext\""));
        assert!(json.contains("\"focused\":true"));
        assert!(json.contains("\"actions\":[\"click\",\"focus\"]"));
        assert!(json.contains("\"actions\":[\"focus\",\"setvalue\"]"));
        assert!(json.contains("\"x\":10.00,\"y\":60.00,\"w\":220.50,\"h\":48.00"));
        assert!(json.contains("\"label\":\"Tap me\",\"description\":\"Counts taps\""));
    }

    #[test]
    fn snapshot_of_a_leaf_has_empty_children() {
        let mut leaf = SemanticNode::new("title", SemanticRole::Text, rect(0.0, 0.0, 10.0, 10.0));
        leaf.label = Some("Hello".to_string());
        let json = snapshot_json(&leaf);
        assert_eq!(
            json,
            "{\"nodes\":[{\"id\":\"title\",\"parent\":null,\"role\":\"text\",\"label\":\"Hello\",\"description\":null,\"value\":null,\"focused\":false,\"x\":0.00,\"y\":0.00,\"w\":10.00,\"h\":10.00,\"actions\":[],\"children\":[]}]}"
        );
    }
}

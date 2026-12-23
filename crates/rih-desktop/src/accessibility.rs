//! Maps RIH's semantic UI tree onto an AccessKit tree for platform screen readers.
//!
//! The mapping is pure: given a [`SemanticNode`] root and the window title it
//! produces a full [`TreeUpdate`] plus a reverse map from AccessKit node IDs to
//! widget IDs, which the desktop runner uses to route assistive-technology
//! actions back into [`UiApp`](rih_widgets::UiApp).

use std::collections::HashMap;

use accesskit::{Action, Node, NodeId, Rect as AccessRect, Role, TreeId, TreeInfo, TreeUpdate};
use rih_render::{SemanticAction, SemanticNode, SemanticRole};

/// Widget ID of the synthetic window node that wraps the semantic root.
const WINDOW_NODE: &str = "__rih_window__";

/// Stable AccessKit ID for a widget ID (FNV-1a 64-bit hash).
pub fn node_id(widget_id: &str) -> NodeId {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in widget_id.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    NodeId::from(hash)
}

/// The AccessKit side of one semantic tree snapshot.
pub struct MappedTree {
    pub update: TreeUpdate,
    /// AccessKit node ID to widget ID, for routing actions.
    pub widget_ids: HashMap<NodeId, String>,
}

/// Converts a semantic tree into a full AccessKit tree update.
pub fn map_tree(root: &SemanticNode, window_title: &str) -> MappedTree {
    let window_id = node_id(WINDOW_NODE);
    let mut nodes = Vec::new();
    let mut widget_ids = HashMap::new();
    let mut focus = window_id;

    let mut window = Node::new(Role::Window);
    window.set_label(window_title.to_string());
    window.push_child(node_id(&root.id));
    nodes.push((window_id, window));

    // Iterative preorder walk: the semantic tree can be arbitrarily deep.
    let mut pending = vec![root];
    while let Some(semantic) = pending.pop() {
        let id = node_id(&semantic.id);
        let mut node = Node::new(map_role(semantic.role));
        if let Some(label) = &semantic.label {
            node.set_label(label.clone());
        }
        if let Some(description) = &semantic.description {
            node.set_description(description.clone());
        }
        if let Some(value) = &semantic.value {
            node.set_value(value.clone());
        }
        if semantic.role == SemanticRole::ProgressBar {
            if let Some(percent) = semantic
                .value
                .as_deref()
                .and_then(|value| value.trim_end_matches('%').trim().parse::<f64>().ok())
            {
                node.set_numeric_value(percent);
                node.set_min_numeric_value(0.0);
                node.set_max_numeric_value(100.0);
            }
        }
        node.set_bounds(AccessRect::from_origin_size(
            accesskit::Point::new(
                f64::from(semantic.bounds.origin.x),
                f64::from(semantic.bounds.origin.y),
            ),
            accesskit::Size::new(
                f64::from(semantic.bounds.size.width),
                f64::from(semantic.bounds.size.height),
            ),
        ));
        for action in &semantic.actions {
            if let Some(action) = map_action(*action) {
                node.add_action(action);
            }
        }
        for child in &semantic.children {
            node.push_child(node_id(&child.id));
        }
        if semantic.focused {
            focus = id;
        }
        widget_ids.insert(id, semantic.id.clone());
        nodes.push((id, node));
        pending.extend(semantic.children.iter());
    }

    MappedTree {
        update: TreeUpdate {
            nodes,
            tree: Some(TreeInfo {
                root: window_id,
                toolkit_name: Some("RIH".to_string()),
                toolkit_version: Some(env!("CARGO_PKG_VERSION").to_string()),
            }),
            tree_id: TreeId::ROOT,
            focus,
        },
        widget_ids,
    }
}

fn map_role(role: SemanticRole) -> Role {
    match role {
        SemanticRole::Window => Role::Window,
        SemanticRole::Container => Role::GenericContainer,
        SemanticRole::Button => Role::Button,
        SemanticRole::Text => Role::Label,
        SemanticRole::TextInput => Role::TextInput,
        SemanticRole::Image => Role::Image,
        SemanticRole::Canvas => Role::Canvas,
        SemanticRole::Checkbox => Role::CheckBox,
        SemanticRole::Switch => Role::Switch,
        SemanticRole::Slider => Role::Slider,
        SemanticRole::Link => Role::Link,
        SemanticRole::ProgressBar => Role::ProgressIndicator,
        SemanticRole::TabList => Role::TabList,
        SemanticRole::Tab => Role::Tab,
        SemanticRole::ListItem => Role::ListItem,
    }
}

fn map_action(action: SemanticAction) -> Option<Action> {
    match action {
        SemanticAction::Click => Some(Action::Click),
        SemanticAction::Focus => Some(Action::Focus),
        SemanticAction::SetValue => Some(Action::SetValue),
        SemanticAction::Scroll => Some(Action::ScrollDown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::Rect;

    fn sample_tree() -> SemanticNode {
        let mut root = SemanticNode::new(
            "root",
            SemanticRole::Container,
            Rect::new(0.0, 0.0, 300.0, 200.0),
        );
        root.label = Some("Main".to_string());
        let mut button = SemanticNode::new(
            "play",
            SemanticRole::Button,
            Rect::new(10.0, 20.0, 80.0, 30.0),
        );
        button.label = Some("Play".to_string());
        button.description = Some("Starts playback".to_string());
        button.focused = true;
        button.actions.push(SemanticAction::Click);
        button.actions.push(SemanticAction::Focus);
        let mut field = SemanticNode::new(
            "query",
            SemanticRole::TextInput,
            Rect::new(10.0, 60.0, 200.0, 30.0),
        );
        field.label = Some("Search".to_string());
        field.value = Some("lofi".to_string());
        field.actions.push(SemanticAction::SetValue);
        root.children.push(button);
        root.children.push(field);
        root
    }

    fn node<'a>(mapped: &'a MappedTree, id: &str) -> &'a Node {
        let id = node_id(id);
        &mapped
            .update
            .nodes
            .iter()
            .find(|(candidate, _)| *candidate == id)
            .expect("node is present")
            .1
    }

    #[test]
    fn ids_are_stable_and_distinct() {
        assert_eq!(node_id("play"), node_id("play"));
        assert_ne!(node_id("play"), node_id("pause"));
    }

    #[test]
    fn maps_roles_names_values_and_bounds() {
        let mapped = map_tree(&sample_tree(), "RIH Music");
        assert_eq!(
            mapped.update.tree.as_ref().unwrap().root,
            node_id(WINDOW_NODE)
        );
        assert_eq!(node(&mapped, "__rih_window__").role(), Role::Window);

        let root = node(&mapped, "root");
        assert_eq!(root.role(), Role::GenericContainer);
        assert_eq!(root.label(), Some("Main"));

        let button = node(&mapped, "play");
        assert_eq!(button.role(), Role::Button);
        assert_eq!(button.label(), Some("Play"));
        assert_eq!(button.description(), Some("Starts playback"));
        assert!(button.supports_action(Action::Click));
        assert!(button.supports_action(Action::Focus));
        let bounds = button.bounds().expect("bounds are set");
        assert_eq!(
            (bounds.x0, bounds.y0, bounds.x1, bounds.y1),
            (10.0, 20.0, 90.0, 50.0)
        );

        let field = node(&mapped, "query");
        assert_eq!(field.role(), Role::TextInput);
        assert_eq!(field.value(), Some("lofi"));
        assert!(field.supports_action(Action::SetValue));
    }

    #[test]
    fn maps_interactive_roles_to_accesskit() {
        for (semantic, expected) in [
            (SemanticRole::Checkbox, Role::CheckBox),
            (SemanticRole::Switch, Role::Switch),
            (SemanticRole::Slider, Role::Slider),
            (SemanticRole::Link, Role::Link),
            (SemanticRole::TabList, Role::TabList),
            (SemanticRole::Tab, Role::Tab),
            (SemanticRole::ListItem, Role::ListItem),
        ] {
            let mapped = map_tree(&SemanticNode::new("x", semantic, Rect::ZERO), "RIH");
            let node = mapped
                .update
                .nodes
                .iter()
                .find(|(id, _)| *id == node_id("x"))
                .map(|(_, node)| node)
                .expect("node is present");
            assert_eq!(node.role(), expected, "role for {semantic:?}");
        }
    }

    #[test]
    fn progress_bars_expose_a_numeric_value() {
        let mut progress = SemanticNode::new("progress", SemanticRole::ProgressBar, Rect::ZERO);
        progress.value = Some("42%".to_string());
        let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
        root.children.push(progress);

        let mapped = map_tree(&root, "RIH");
        let node = mapped
            .update
            .nodes
            .iter()
            .find(|(id, _)| *id == node_id("progress"))
            .map(|(_, node)| node)
            .expect("progress node is present");
        assert_eq!(node.role(), Role::ProgressIndicator);
        assert_eq!(node.numeric_value(), Some(42.0));
        assert_eq!(node.max_numeric_value(), Some(100.0));
    }

    #[test]
    fn focus_follows_the_focused_semantic_node_and_falls_back_to_the_window() {
        let mapped = map_tree(&sample_tree(), "RIH Music");
        assert_eq!(mapped.update.focus, node_id("play"));

        let unfocused = SemanticNode::new("only", SemanticRole::Container, Rect::ZERO);
        let mapped = map_tree(&unfocused, "RIH Music");
        assert_eq!(mapped.update.focus, node_id(WINDOW_NODE));
    }

    #[test]
    fn children_are_linked_in_order_and_widget_ids_round_trip() {
        let mapped = map_tree(&sample_tree(), "RIH Music");
        let root = node(&mapped, "root");
        assert_eq!(root.children(), &[node_id("play"), node_id("query")]);
        assert_eq!(
            mapped.widget_ids.get(&node_id("play")).map(String::as_str),
            Some("play")
        );
    }

    #[test]
    fn deep_tree_mapping_is_iterative() {
        // Draining a deep nested tree iteratively keeps the test itself off the call stack.
        fn drop_iteratively(mut root: SemanticNode) {
            let mut pending = std::mem::take(&mut root.children);
            while let Some(mut node) = pending.pop() {
                pending.append(&mut node.children);
            }
        }

        let mut root = SemanticNode::new("node-0", SemanticRole::Container, Rect::ZERO);
        let mut cursor = &mut root;
        for index in 1..50_000 {
            let mut child =
                SemanticNode::new(format!("node-{index}"), SemanticRole::Container, Rect::ZERO);
            child.actions.push(SemanticAction::Focus);
            cursor.children.push(child);
            cursor = &mut cursor.children[0];
        }
        let mapped = map_tree(&root, "deep");
        assert_eq!(mapped.update.nodes.len(), 50_001);
        drop_iteratively(root);
    }
}

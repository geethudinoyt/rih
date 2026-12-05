//! AI-Native Semantic UI Protocol — emitted alongside the DisplayList so
//! accessibility tools and AI agents can inspect and operate any RIH screen.

use std::collections::HashSet;

use rih_core::Rect;

/// Semantic role of a UI element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticRole {
    Window,
    Container,
    Button,
    Text,
    TextInput,
    Image,
    Canvas,
}

/// Action an AI agent or assistive technology can invoke on a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SemanticAction {
    Click,
    Focus,
    SetValue,
    Scroll,
}

/// Validation errors found when checking a semantic tree before exposing it to assistive tools.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SemanticValidationError {
    EmptyId,
    DuplicateId(String),
    InvalidBounds(String),
    ChildrenNotAllowed(String),
    MissingAccessibleName(String),
    MissingAccessibleAction { id: String, action: SemanticAction },
    MultipleFocusedNodes { first: String, second: String },
}

impl std::fmt::Display for SemanticValidationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyId => formatter.write_str("semantic node IDs must not be empty"),
            Self::DuplicateId(id) => write!(formatter, "duplicate semantic node ID: {id}"),
            Self::InvalidBounds(id) => write!(formatter, "invalid bounds for semantic node: {id}"),
            Self::ChildrenNotAllowed(id) => {
                write!(
                    formatter,
                    "semantic leaf node must not contain children: {id}"
                )
            }
            Self::MissingAccessibleName(id) => {
                write!(formatter, "semantic control has no accessible name: {id}")
            }
            Self::MissingAccessibleAction { id, action } => {
                write!(
                    formatter,
                    "semantic control {id} does not support {action:?}"
                )
            }
            Self::MultipleFocusedNodes { first, second } => write!(
                formatter,
                "semantic tree has multiple focused nodes: {first}, {second}"
            ),
        }
    }
}

impl std::error::Error for SemanticValidationError {}

/// A single node in the AI-readable semantic tree.
#[derive(Debug, Clone, PartialEq)]
pub struct SemanticNode {
    pub id: String,
    pub role: SemanticRole,
    pub label: Option<String>,
    pub value: Option<String>,
    pub bounds: Rect,
    pub actions: Vec<SemanticAction>,
    pub focused: bool,
    pub children: Vec<SemanticNode>,
}

impl SemanticNode {
    pub fn new(id: impl Into<String>, role: SemanticRole, bounds: Rect) -> Self {
        Self {
            id: id.into(),
            role,
            label: None,
            value: None,
            bounds,
            actions: Vec::new(),
            focused: false,
            children: Vec::new(),
        }
    }

    /// Validates unique IDs, finite non-negative extents, and single-focus tree state.
    pub fn validate_tree(&self) -> Result<(), SemanticValidationError> {
        let mut ids = HashSet::new();
        let mut focused_id: Option<&str> = None;
        let mut pending = vec![self];

        while let Some(node) = pending.pop() {
            if node.id.trim().is_empty() {
                return Err(SemanticValidationError::EmptyId);
            }
            if !ids.insert(node.id.as_str()) {
                return Err(SemanticValidationError::DuplicateId(node.id.clone()));
            }
            let bounds = node.bounds;
            if !bounds.origin.x.is_finite()
                || !bounds.origin.y.is_finite()
                || !bounds.size.width.is_finite()
                || !bounds.size.height.is_finite()
                || bounds.size.width < 0.0
                || bounds.size.height < 0.0
            {
                return Err(SemanticValidationError::InvalidBounds(node.id.clone()));
            }
            if node.focused {
                if let Some(first) = focused_id {
                    return Err(SemanticValidationError::MultipleFocusedNodes {
                        first: first.to_owned(),
                        second: node.id.clone(),
                    });
                }
                focused_id = Some(node.id.as_str());
            }
            pending.extend(node.children.iter().rev());
        }
        Ok(())
    }

    /// Validates accessible names for controls/images and required actions for buttons/text inputs.
    ///
    /// This check is intentionally separate from [`Self::validate_tree`]: unnamed nodes may still
    /// be useful to renderers or internal tools, but must not be exposed as accessible controls.
    pub fn validate_accessible_tree(&self) -> Result<(), SemanticValidationError> {
        self.validate_tree()?;
        let mut pending = vec![self];
        while let Some(node) = pending.pop() {
            if matches!(
                node.role,
                SemanticRole::Text | SemanticRole::TextInput | SemanticRole::Image
            ) && !node.children.is_empty()
            {
                return Err(SemanticValidationError::ChildrenNotAllowed(node.id.clone()));
            }
            let needs_name = matches!(
                node.role,
                SemanticRole::Window
                    | SemanticRole::Button
                    | SemanticRole::TextInput
                    | SemanticRole::Image
            );
            if needs_name
                && !node
                    .label
                    .as_deref()
                    .is_some_and(|label| !label.trim().is_empty())
            {
                return Err(SemanticValidationError::MissingAccessibleName(
                    node.id.clone(),
                ));
            }
            let required_actions: &[SemanticAction] = match node.role {
                SemanticRole::Button => &[SemanticAction::Click, SemanticAction::Focus],
                SemanticRole::TextInput => &[SemanticAction::Focus, SemanticAction::SetValue],
                _ => &[],
            };
            for action in required_actions {
                if !node.actions.contains(action) {
                    return Err(SemanticValidationError::MissingAccessibleAction {
                        id: node.id.clone(),
                        action: *action,
                    });
                }
            }
            if node.focused && !node.actions.contains(&SemanticAction::Focus) {
                return Err(SemanticValidationError::MissingAccessibleAction {
                    id: node.id.clone(),
                    action: SemanticAction::Focus,
                });
            }
            pending.extend(node.children.iter().rev());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_a_well_formed_tree_with_one_focused_control() {
        let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
        let mut button = SemanticNode::new(
            "save",
            SemanticRole::Button,
            Rect::new(-4.0, 8.0, 80.0, 24.0),
        );
        button.focused = true;
        button.label = Some("Save".to_string());
        button.actions.push(SemanticAction::Click);
        root.children.push(button);

        assert_eq!(root.validate_tree(), Ok(()));
    }

    #[test]
    fn rejects_empty_and_duplicate_node_ids() {
        let empty = SemanticNode::new("  ", SemanticRole::Container, Rect::ZERO);
        assert_eq!(empty.validate_tree(), Err(SemanticValidationError::EmptyId));

        let mut root = SemanticNode::new("same", SemanticRole::Container, Rect::ZERO);
        root.children
            .push(SemanticNode::new("same", SemanticRole::Text, Rect::ZERO));
        assert_eq!(
            root.validate_tree(),
            Err(SemanticValidationError::DuplicateId("same".to_string()))
        );
    }

    #[test]
    fn rejects_non_finite_or_negative_semantic_extents() {
        let non_finite = SemanticNode::new(
            "bad-origin",
            SemanticRole::Text,
            Rect::new(f32::NAN, 0.0, 10.0, 10.0),
        );
        assert_eq!(
            non_finite.validate_tree(),
            Err(SemanticValidationError::InvalidBounds(
                "bad-origin".to_string()
            ))
        );

        let negative = SemanticNode::new(
            "bad-size",
            SemanticRole::Text,
            Rect::new(0.0, 0.0, -1.0, 10.0),
        );
        assert_eq!(
            negative.validate_tree(),
            Err(SemanticValidationError::InvalidBounds(
                "bad-size".to_string()
            ))
        );
    }

    #[test]
    fn rejects_multiple_focused_nodes() {
        let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
        let mut first = SemanticNode::new("first", SemanticRole::Button, Rect::ZERO);
        let mut second = SemanticNode::new("second", SemanticRole::TextInput, Rect::ZERO);
        first.focused = true;
        second.focused = true;
        root.children.extend([first, second]);

        assert_eq!(
            root.validate_tree(),
            Err(SemanticValidationError::MultipleFocusedNodes {
                first: "first".to_string(),
                second: "second".to_string(),
            })
        );
    }

    #[test]
    fn validates_large_flat_trees_iteratively() {
        let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
        root.children = (0..12_000)
            .map(|index| SemanticNode::new(format!("item-{index}"), SemanticRole::Text, Rect::ZERO))
            .collect();

        assert_eq!(root.validate_tree(), Ok(()));
    }

    #[test]
    fn accessible_tree_requires_names_for_controls_and_images() {
        let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
        for (id, role, label) in [
            ("main", SemanticRole::Window, "Main window"),
            ("submit", SemanticRole::Button, "Submit"),
            ("query", SemanticRole::TextInput, "Search query"),
            ("logo", SemanticRole::Image, "Company logo"),
        ] {
            let mut node = SemanticNode::new(id, role, Rect::new(0.0, 0.0, 10.0, 10.0));
            node.label = Some(label.to_owned());
            match role {
                SemanticRole::Button => {
                    node.actions
                        .extend([SemanticAction::Click, SemanticAction::Focus]);
                }
                SemanticRole::TextInput => {
                    node.actions
                        .extend([SemanticAction::Focus, SemanticAction::SetValue]);
                }
                _ => {}
            }
            root.children.push(node);
        }
        assert_eq!(root.validate_accessible_tree(), Ok(()));
    }

    #[test]
    fn accessible_tree_rejects_children_on_atomic_text_input_and_image_roles() {
        for (id, role) in [
            ("text", SemanticRole::Text),
            ("input", SemanticRole::TextInput),
            ("image", SemanticRole::Image),
        ] {
            let mut node = SemanticNode::new(id, role, Rect::ZERO);
            node.label = Some("Accessible name".to_owned());
            if role == SemanticRole::TextInput {
                node.actions
                    .extend([SemanticAction::Focus, SemanticAction::SetValue]);
            }
            node.children.push(SemanticNode::new(
                format!("{id}-child"),
                SemanticRole::Text,
                Rect::ZERO,
            ));
            assert_eq!(
                node.validate_accessible_tree(),
                Err(SemanticValidationError::ChildrenNotAllowed(id.to_owned()))
            );
        }
    }

    #[test]
    fn accessible_tree_rejects_missing_or_blank_names() {
        for label in [None, Some(""), Some("   ")] {
            let mut field = SemanticNode::new("query", SemanticRole::TextInput, Rect::ZERO);
            field.label = label.map(str::to_owned);
            assert_eq!(
                field.validate_accessible_tree(),
                Err(SemanticValidationError::MissingAccessibleName(
                    "query".to_owned()
                ))
            );
        }
    }

    #[test]
    fn accessible_tree_rejects_controls_without_operable_actions() {
        let mut button = SemanticNode::new("save", SemanticRole::Button, Rect::ZERO);
        button.label = Some("Save".to_owned());
        button.actions.push(SemanticAction::Focus);
        assert_eq!(
            button.validate_accessible_tree(),
            Err(SemanticValidationError::MissingAccessibleAction {
                id: "save".to_owned(),
                action: SemanticAction::Click,
            })
        );

        let mut focused_group = SemanticNode::new("group", SemanticRole::Container, Rect::ZERO);
        focused_group.focused = true;
        assert_eq!(
            focused_group.validate_accessible_tree(),
            Err(SemanticValidationError::MissingAccessibleAction {
                id: "group".to_owned(),
                action: SemanticAction::Focus,
            })
        );
    }

    #[test]
    fn negative_origins_are_valid_for_offscreen_semantic_nodes() {
        let node = SemanticNode::new(
            "offscreen",
            SemanticRole::Canvas,
            Rect::new(-100.0, -50.0, 20.0, 30.0),
        );
        assert_eq!(node.validate_tree(), Ok(()));
    }
}

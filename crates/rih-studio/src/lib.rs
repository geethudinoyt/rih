//! RIH Studio — Visual Form Designer schema & editor foundation.
//!
//! The design tree is an in-memory editable model, not yet a persisted schema or a visual editor.

use std::collections::HashSet;
use std::fmt;

/// A node in the visual designer's editable component tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignNode {
    pub id: String,
    pub kind: String,
    pub children: Vec<DesignNode>,
}

impl Drop for DesignNode {
    fn drop(&mut self) {
        // Nested Vec ownership would otherwise recursively drop deeply nested trees.
        let mut pending = std::mem::take(&mut self.children);
        while let Some(mut node) = pending.pop() {
            pending.append(&mut node.children);
        }
    }
}

impl DesignNode {
    pub fn new(id: impl Into<String>, kind: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: kind.into(),
            children: Vec::new(),
        }
    }

    /// Adds a child and returns it for further construction.
    pub fn push_child(&mut self, child: DesignNode) -> &mut DesignNode {
        self.children.push(child);
        self.children.last_mut().expect("just pushed a child")
    }

    /// Finds a node by exact ID without recursion, even for deeply nested documents.
    pub fn find(&self, id: &str) -> Option<&DesignNode> {
        let mut pending = vec![self];
        while let Some(node) = pending.pop() {
            if node.id == id {
                return Some(node);
            }
            pending.extend(node.children.iter().rev());
        }
        None
    }

    /// Validates IDs and component kinds across the complete tree using an iterative walk.
    pub fn validate(&self) -> Result<(), DesignValidationError> {
        let mut seen = HashSet::new();
        let mut pending = vec![self];
        while let Some(node) = pending.pop() {
            if node.id.trim().is_empty() {
                return Err(DesignValidationError::EmptyId);
            }
            if node.kind.trim().is_empty() {
                return Err(DesignValidationError::EmptyKind {
                    id: node.id.clone(),
                });
            }
            if !seen.insert(node.id.as_str()) {
                return Err(DesignValidationError::DuplicateId {
                    id: node.id.clone(),
                });
            }
            pending.extend(node.children.iter().rev());
        }
        Ok(())
    }
}

/// Invalid data found while validating a visual design tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesignValidationError {
    EmptyId,
    EmptyKind { id: String },
    DuplicateId { id: String },
}

impl fmt::Display for DesignValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyId => formatter.write_str("design node ID must not be empty"),
            Self::EmptyKind { id } => {
                write!(formatter, "design node {id:?} must have a component kind")
            }
            Self::DuplicateId { id } => write!(formatter, "duplicate design node ID {id:?}"),
        }
    }
}

impl std::error::Error for DesignValidationError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_ids_kinds_and_uniqueness() {
        let mut root = DesignNode::new("root", "Column");
        root.children.push(DesignNode::new("child", "Button"));
        assert_eq!(root.validate(), Ok(()));
        assert_eq!(
            root.find("child").map(|node| node.kind.as_str()),
            Some("Button")
        );
        assert_eq!(root.find("missing"), None);

        root.children.push(DesignNode::new("child", "Text"));
        assert_eq!(
            root.validate(),
            Err(DesignValidationError::DuplicateId {
                id: "child".to_owned()
            })
        );
    }

    #[test]
    fn reports_empty_node_fields() {
        assert_eq!(
            DesignNode::new("  ", "Button").validate(),
            Err(DesignValidationError::EmptyId)
        );
        assert_eq!(
            DesignNode::new("submit", "  ").validate(),
            Err(DesignValidationError::EmptyKind {
                id: "submit".to_owned()
            })
        );
    }

    #[test]
    fn deeply_nested_tree_validation_and_lookup_are_iterative() {
        let mut root = DesignNode::new("node-0", "Container");
        let mut cursor = &mut root;
        for index in 1..12_000 {
            cursor = cursor.push_child(DesignNode::new(format!("node-{index}"), "Container"));
        }
        assert_eq!(root.validate(), Ok(()));
        assert_eq!(
            root.find("node-11999").map(|node| node.id.as_str()),
            Some("node-11999")
        );
    }
}

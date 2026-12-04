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

    /// Finds a node by exact ID for editing, using an iterative traversal.
    pub fn find_mut(&mut self, id: &str) -> Option<&mut DesignNode> {
        let mut pending = vec![self];
        while let Some(node) = pending.pop() {
            if node.id == id {
                return Some(node);
            }
            pending.extend(node.children.iter_mut().rev());
        }
        None
    }

    /// Inserts a valid subtree under an existing parent, preserving ID uniqueness atomically.
    pub fn try_insert_child(
        &mut self,
        parent_id: &str,
        child: DesignNode,
    ) -> Result<(), DesignMutationError> {
        self.validate()
            .map_err(DesignMutationError::InvalidExistingTree)?;
        child
            .validate()
            .map_err(DesignMutationError::InvalidChildTree)?;
        if self.find(parent_id).is_none() {
            return Err(DesignMutationError::ParentNotFound {
                id: parent_id.to_owned(),
            });
        }

        let existing_ids: HashSet<&str> = {
            let mut ids = HashSet::new();
            let mut pending: Vec<&DesignNode> = vec![&*self];
            while let Some(node) = pending.pop() {
                ids.insert(node.id.as_str());
                pending.extend(node.children.iter());
            }
            ids
        };
        let duplicate = {
            let mut pending = vec![&child];
            let mut duplicate = None;
            while let Some(node) = pending.pop() {
                if existing_ids.contains(node.id.as_str()) {
                    duplicate = Some(node.id.clone());
                    break;
                }
                pending.extend(node.children.iter());
            }
            duplicate
        };
        if let Some(id) = duplicate {
            return Err(DesignMutationError::DuplicateId { id });
        }

        self.find_mut(parent_id)
            .expect("parent existence checked before mutation")
            .children
            .push(child);
        Ok(())
    }

    /// Removes a non-root node by ID. Returns `None` when the ID is absent or names the root.
    pub fn remove(&mut self, id: &str) -> Result<Option<DesignNode>, DesignValidationError> {
        self.validate()?;
        if self.id == id {
            return Ok(None);
        }
        let mut pending = vec![self];
        while let Some(parent) = pending.pop() {
            if let Some(index) = parent.children.iter().position(|child| child.id == id) {
                return Ok(Some(parent.children.remove(index)));
            }
            pending.extend(parent.children.iter_mut());
        }
        Ok(None)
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

/// Error encountered while applying an edit to a visual design tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesignMutationError {
    InvalidExistingTree(DesignValidationError),
    InvalidChildTree(DesignValidationError),
    ParentNotFound { id: String },
    DuplicateId { id: String },
}

impl fmt::Display for DesignMutationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidExistingTree(error) => {
                write!(formatter, "existing tree is invalid: {error}")
            }
            Self::InvalidChildTree(error) => {
                write!(formatter, "inserted subtree is invalid: {error}")
            }
            Self::ParentNotFound { id } => write!(formatter, "parent node {id:?} was not found"),
            Self::DuplicateId { id } => {
                write!(formatter, "inserted subtree duplicates node ID {id:?}")
            }
        }
    }
}

impl std::error::Error for DesignMutationError {}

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
    fn inserts_and_removes_subtrees_without_violating_id_invariants() {
        let mut root = DesignNode::new("root", "Column");
        root.children.push(DesignNode::new("panel", "Container"));
        let mut added = DesignNode::new("new-panel", "Container");
        added.children.push(DesignNode::new("save", "Button"));

        root.try_insert_child("panel", added).unwrap();
        assert_eq!(root.validate(), Ok(()));
        assert_eq!(
            root.find("save").map(|node| node.kind.as_str()),
            Some("Button")
        );

        let duplicate = root.try_insert_child("panel", DesignNode::new("save", "Text"));
        assert_eq!(
            duplicate,
            Err(DesignMutationError::DuplicateId {
                id: "save".to_owned()
            })
        );
        let missing_parent = root.try_insert_child("missing", DesignNode::new("other", "Text"));
        assert_eq!(
            missing_parent,
            Err(DesignMutationError::ParentNotFound {
                id: "missing".to_owned()
            })
        );
        assert!(root.find("other").is_none());

        let removed = root.remove("new-panel").unwrap().unwrap();
        assert_eq!(
            removed.find("save").map(|node| node.id.as_str()),
            Some("save")
        );
        assert!(root.find("new-panel").is_none());
        assert_eq!(root.validate(), Ok(()));
        assert!(root.remove("root").unwrap().is_none());
        assert!(root.remove("absent").unwrap().is_none());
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
        root.find_mut("node-11999").unwrap().kind = "Leaf".to_owned();
        assert_eq!(
            root.find("node-11999").map(|node| node.kind.as_str()),
            Some("Leaf")
        );
    }
}

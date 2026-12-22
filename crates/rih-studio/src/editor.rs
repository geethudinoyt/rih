//! Interactive design-tree editor: selection, validated mutations and undo/redo.
//!
//! Every mutation records its inverse on an undo stack (bounded by a history
//! limit), so the editor can walk backward and forward exactly. Geometry editing
//! (resize, constraints) needs a schema-v2 design node and is not part of this model.

use crate::{DesignCodecError, DesignMutationError, DesignNode, DesignValidationError};

/// Default number of undoable steps kept in history.
pub const DEFAULT_HISTORY_LIMIT: usize = 100;

/// An editable design tree with selection and bounded undo/redo history.
pub struct Editor {
    root: DesignNode,
    selected: Option<String>,
    undo_stack: Vec<Edit>,
    redo_stack: Vec<Edit>,
    history_limit: usize,
}

/// One reversible mutation. Moves are recorded as a remove followed by an insert.
#[derive(Debug)]
enum Edit {
    Insert {
        parent: String,
        index: usize,
        node: DesignNode,
    },
    Remove {
        parent: String,
        index: usize,
        node: DesignNode,
    },
    SetKind {
        id: String,
        previous: String,
        next: String,
    },
}

impl Edit {
    /// Applies the change described by this edit.
    fn apply(&mut self, root: &mut DesignNode) {
        match self {
            Self::Insert {
                parent,
                index,
                node,
            } => insert_at(root, parent, *index, node.clone()),
            Self::Remove { parent, index, .. } => {
                let removed = remove_at(root, parent, *index);
                debug_assert!(removed.is_some(), "undo history must stay consistent");
            }
            Self::SetKind { id, next, .. } => {
                if let Some(node) = root.find_mut(id) {
                    node.kind.clone_from(next);
                }
            }
        }
    }

    /// Reverts the change described by this edit.
    fn revert(&mut self, root: &mut DesignNode) {
        match self {
            Self::Insert { parent, index, .. } => {
                let removed = remove_at(root, parent, *index);
                debug_assert!(removed.is_some(), "undo history must stay consistent");
            }
            Self::Remove {
                parent,
                index,
                node,
            } => insert_at(root, parent, *index, node.clone()),
            Self::SetKind { id, previous, .. } => {
                if let Some(node) = root.find_mut(id) {
                    node.kind.clone_from(previous);
                }
            }
        }
    }
}

fn insert_at(root: &mut DesignNode, parent: &str, index: usize, node: DesignNode) {
    if let Some(parent) = root.find_mut(parent) {
        let index = index.min(parent.children.len());
        parent.children.insert(index, node);
    }
}

fn remove_at(root: &mut DesignNode, parent: &str, index: usize) -> Option<DesignNode> {
    let parent = root.find_mut(parent)?;
    (index < parent.children.len()).then(|| parent.children.remove(index))
}

impl Editor {
    /// Creates an editor over a validated design tree.
    pub fn new(root: DesignNode) -> Result<Self, DesignValidationError> {
        root.validate()?;
        Ok(Self {
            root,
            selected: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            history_limit: DEFAULT_HISTORY_LIMIT,
        })
    }

    /// Parses a persisted design document into an editor.
    pub fn from_json(json: &str) -> Result<Self, EditorError> {
        let root = DesignNode::from_json(json)?;
        Ok(Self::new(root)?)
    }

    /// Caps how many steps can be undone; older steps are dropped.
    pub fn with_history_limit(mut self, limit: usize) -> Self {
        self.history_limit = limit.max(1);
        self.trim_history();
        self
    }

    pub fn root(&self) -> &DesignNode {
        &self.root
    }

    pub fn selected(&self) -> Option<&str> {
        self.selected.as_deref()
    }

    /// Selects an existing node; returns whether the selection changed.
    pub fn select(&mut self, id: &str) -> bool {
        if self.root.find(id).is_none() || self.selected.as_deref() == Some(id) {
            return false;
        }
        self.selected = Some(id.to_string());
        true
    }

    pub fn clear_selection(&mut self) {
        self.selected = None;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    /// Adds a validated subtree under `parent` as the last child of that parent.
    pub fn insert(&mut self, parent: &str, node: DesignNode) -> Result<(), DesignMutationError> {
        self.root
            .validate()
            .map_err(DesignMutationError::InvalidExistingTree)?;
        node.validate()
            .map_err(DesignMutationError::InvalidChildTree)?;
        let Some(parent_node) = self.root.find(parent) else {
            return Err(DesignMutationError::ParentNotFound {
                id: parent.to_string(),
            });
        };
        let index = parent_node.children.len();
        if self.root.find(&node.id).is_some() {
            return Err(DesignMutationError::DuplicateId {
                id: node.id.clone(),
            });
        }
        insert_at(&mut self.root, parent, index, node.clone());
        self.record(Edit::Insert {
            parent: parent.to_string(),
            index,
            node,
        });
        Ok(())
    }

    /// Removes a node, returning it. Removing the root (or a missing ID) returns `Ok(None)`.
    pub fn remove(&mut self, id: &str) -> Result<Option<DesignNode>, DesignMutationError> {
        self.root
            .validate()
            .map_err(DesignMutationError::InvalidExistingTree)?;
        let Some((parent_id, index)) = self.index_of(id) else {
            return Ok(None);
        };
        let node =
            remove_at(&mut self.root, &parent_id, index).expect("index was found in its parent");
        self.record(Edit::Remove {
            parent: parent_id,
            index,
            node: node.clone(),
        });
        self.prune_selection();
        Ok(Some(node))
    }

    /// Moves a node under another parent, rejecting moves into its own subtree.
    pub fn move_node(&mut self, id: &str, new_parent: &str) -> Result<(), DesignMutationError> {
        self.root
            .validate()
            .map_err(DesignMutationError::InvalidExistingTree)?;
        if id == self.root.id {
            return Err(DesignMutationError::RootCannotMove { id: id.to_string() });
        }
        let Some(subtree) = self.root.find(id) else {
            return Err(DesignMutationError::NodeNotFound { id: id.to_string() });
        };
        if self.root.find(new_parent).is_none() {
            return Err(DesignMutationError::ParentNotFound {
                id: new_parent.to_string(),
            });
        }
        if subtree.find(new_parent).is_some() {
            return Err(DesignMutationError::WouldCreateCycle {
                id: id.to_string(),
                parent_id: new_parent.to_string(),
            });
        }

        let (parent_id, index) = self.index_of(id).expect("validated node has a parent");
        let node = remove_at(&mut self.root, &parent_id, index).expect("index exists");
        let target_index = self
            .root
            .find(new_parent)
            .map(|parent| parent.children.len())
            .expect("parent existence was checked");
        insert_at(&mut self.root, new_parent, target_index, node.clone());
        self.record(Edit::Remove {
            parent: parent_id,
            index,
            node: node.clone(),
        });
        self.record(Edit::Insert {
            parent: new_parent.to_string(),
            index: target_index,
            node,
        });
        Ok(())
    }

    /// Changes a node's component kind.
    pub fn set_kind(&mut self, id: &str, kind: &str) -> Result<(), DesignMutationError> {
        if kind.trim().is_empty() {
            return Err(DesignMutationError::InvalidExistingTree(
                DesignValidationError::EmptyKind { id: id.to_string() },
            ));
        }
        let Some(node) = self.root.find_mut(id) else {
            return Err(DesignMutationError::NodeNotFound { id: id.to_string() });
        };
        let previous = node.kind.clone();
        if previous == kind {
            return Ok(());
        }
        node.kind = kind.to_string();
        self.record(Edit::SetKind {
            id: id.to_string(),
            previous,
            next: kind.to_string(),
        });
        Ok(())
    }

    /// Reverts the most recent mutation; returns whether anything was undone.
    pub fn undo(&mut self) -> bool {
        let Some(mut edit) = self.undo_stack.pop() else {
            return false;
        };
        edit.revert(&mut self.root);
        self.redo_stack.push(edit);
        self.prune_selection();
        true
    }

    /// Reapplies the most recently undone mutation; returns whether anything was redone.
    pub fn redo(&mut self) -> bool {
        let Some(mut edit) = self.redo_stack.pop() else {
            return false;
        };
        edit.apply(&mut self.root);
        self.undo_stack.push(edit);
        self.prune_selection();
        true
    }

    /// Serializes the current tree in the versioned flat-JSON schema.
    pub fn to_json_pretty(&self) -> Result<String, DesignCodecError> {
        self.root.to_json_pretty()
    }

    fn record(&mut self, edit: Edit) {
        self.redo_stack.clear();
        self.undo_stack.push(edit);
        self.trim_history();
    }

    fn trim_history(&mut self) {
        while self.undo_stack.len() > self.history_limit {
            self.undo_stack.remove(0);
        }
    }

    /// Finds a node's parent ID and child index with an iterative walk.
    fn index_of(&self, id: &str) -> Option<(String, usize)> {
        let mut pending = vec![&self.root];
        while let Some(node) = pending.pop() {
            if let Some(index) = node.children.iter().position(|child| child.id == id) {
                return Some((node.id.clone(), index));
            }
            pending.extend(node.children.iter());
        }
        None
    }

    fn prune_selection(&mut self) {
        if let Some(selected) = &self.selected {
            if self.root.find(selected).is_none() {
                self.selected = None;
            }
        }
    }
}

/// Errors from loading an editor out of persisted JSON.
#[derive(Debug)]
pub enum EditorError {
    Codec(DesignCodecError),
    InvalidTree(DesignValidationError),
}

impl std::fmt::Display for EditorError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Codec(error) => write!(formatter, "{error}"),
            Self::InvalidTree(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for EditorError {}

impl From<DesignCodecError> for EditorError {
    fn from(error: DesignCodecError) -> Self {
        Self::Codec(error)
    }
}

impl From<DesignValidationError> for EditorError {
    fn from(error: DesignValidationError) -> Self {
        Self::InvalidTree(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Editor {
        let mut root = DesignNode::new("root", "Column");
        root.children.push(DesignNode::new("panel", "Container"));
        root.children.push(DesignNode::new("footer", "Container"));
        Editor::new(root).unwrap()
    }

    #[test]
    fn selection_requires_an_existing_node() {
        let mut editor = sample();
        assert!(!editor.select("missing"));
        assert!(editor.select("panel"));
        assert!(!editor.select("panel"));
        assert_eq!(editor.selected(), Some("panel"));
        editor.clear_selection();
        assert_eq!(editor.selected(), None);
    }

    #[test]
    fn insert_and_remove_validate_and_track_the_tree() {
        let mut editor = sample();
        let mut node = DesignNode::new("save", "Button");
        node.children.push(DesignNode::new("save-icon", "Text"));
        editor.insert("panel", node).unwrap();
        assert!(editor.root().find("save").is_some());

        assert!(matches!(
            editor.insert("panel", DesignNode::new("save", "Text")),
            Err(DesignMutationError::DuplicateId { .. })
        ));
        assert!(matches!(
            editor.insert("missing", DesignNode::new("other", "Text")),
            Err(DesignMutationError::ParentNotFound { .. })
        ));
        assert!(matches!(
            editor.insert("panel", DesignNode::new("bad", "  ")),
            Err(DesignMutationError::InvalidChildTree(_))
        ));

        editor.select("save");
        let removed = editor.remove("save").unwrap().unwrap();
        assert!(removed.find("save-icon").is_some());
        assert!(editor.root().find("save").is_none());
        assert_eq!(editor.selected(), None, "selection is pruned");
        assert!(editor.remove("root").unwrap().is_none());
        assert!(editor.remove("absent").unwrap().is_none());
    }

    #[test]
    fn move_reparents_and_rejects_cycles_and_root() {
        let mut editor = sample();
        editor.move_node("panel", "footer").unwrap();
        assert!(editor
            .root()
            .find("footer")
            .unwrap()
            .find("panel")
            .is_some());
        assert!(matches!(
            editor.move_node("footer", "panel"),
            Err(DesignMutationError::WouldCreateCycle { .. })
        ));
        assert!(matches!(
            editor.move_node("root", "footer"),
            Err(DesignMutationError::RootCannotMove { .. })
        ));
        assert!(matches!(
            editor.move_node("missing", "footer"),
            Err(DesignMutationError::NodeNotFound { .. })
        ));
    }

    #[test]
    fn set_kind_rejects_blank_and_unknown() {
        let mut editor = sample();
        editor.set_kind("panel", "Card").unwrap();
        assert_eq!(editor.root().find("panel").unwrap().kind, "Card");
        assert!(matches!(
            editor.set_kind("panel", "  "),
            Err(DesignMutationError::InvalidExistingTree(_))
        ));
        assert!(matches!(
            editor.set_kind("missing", "Card"),
            Err(DesignMutationError::NodeNotFound { .. })
        ));
        assert!(editor.undo());
        assert_eq!(editor.root().find("panel").unwrap().kind, "Container");
    }

    #[test]
    fn undo_and_redo_restore_exact_tree_states() {
        let mut editor = sample();
        let initial = editor.root().clone();

        editor
            .insert("panel", DesignNode::new("save", "Button"))
            .unwrap();
        editor.move_node("save", "footer").unwrap();
        editor.set_kind("save", "Link").unwrap();
        editor.remove("panel").unwrap();
        let final_state = editor.root().clone();

        // insert + move (two edits) + set_kind + remove
        let mut steps = 0;
        while editor.undo() {
            steps += 1;
            assert!(steps < 10);
        }
        assert_eq!(steps, 5);
        assert_eq!(*editor.root(), initial);

        while editor.redo() {}
        assert_eq!(*editor.root(), final_state);
        assert!(!editor.can_redo());
    }

    #[test]
    fn new_edit_clears_redo_and_history_is_bounded() {
        let mut editor = sample().with_history_limit(2);
        editor.set_kind("panel", "A").unwrap();
        editor.set_kind("panel", "B").unwrap();
        editor.set_kind("panel", "C").unwrap();
        // Only the last two steps survive the limit.
        assert!(editor.undo());
        assert!(editor.undo());
        assert!(!editor.undo());
        assert_eq!(editor.root().find("panel").unwrap().kind, "A");

        assert!(editor.redo());
        editor.set_kind("footer", "D").unwrap();
        assert!(!editor.can_redo(), "a new edit clears the redo stack");
    }

    #[test]
    fn save_and_load_round_trip_through_the_editor() {
        let mut editor = sample();
        editor
            .insert("root", DesignNode::new("title", "Text"))
            .unwrap();
        let json = editor.to_json_pretty().unwrap();
        let reloaded = Editor::from_json(&json).unwrap();
        assert_eq!(*reloaded.root(), *editor.root());
    }
}

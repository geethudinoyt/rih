//! RIH Studio — Visual Form Designer schema & editor foundation.
//!
//! The design tree has an in-memory editable model and a versioned flat-JSON persistence format;
//! an interactive visual editor and a stable cross-release schema policy are not yet implemented.

use std::collections::HashSet;
use std::fmt;

pub mod editor;
pub mod persistence;
pub use editor::{Editor, EditorError, DEFAULT_HISTORY_LIMIT};
pub use persistence::{DesignCodecError, DesignDocument, DesignNodeRecord, DESIGN_SCHEMA_VERSION};

/// A node in the visual designer's editable component tree.
///
/// Traversal, cloning, equality comparison, debug formatting, and destruction use iterative
/// walks so deeply nested documents do not depend on the Rust call stack for those operations.
pub struct DesignNode {
    pub id: String,
    pub kind: String,
    pub children: Vec<DesignNode>,
    /// Optional artboard geometry in logical pixels.
    pub bounds: Option<DesignBounds>,
    /// Optional label/content text (Text content, Button label, placeholder...).
    /// Added in schema v3; older documents decode it as `None`.
    pub text: Option<String>,
}

/// Logical-pixel geometry of a design node on the artboard.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignBounds {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

// f32 geometry cannot be reflexive under NaN, but bounds are finite UI coordinates.
impl Eq for DesignBounds {}

impl DesignBounds {
    /// Whether these bounds can round-trip through JSON: finite coordinates and
    /// a non-negative size.
    pub fn is_valid(&self) -> bool {
        [self.x, self.y, self.width, self.height]
            .iter()
            .all(|value| value.is_finite())
            && self.width >= 0.0
            && self.height >= 0.0
    }
}

impl fmt::Debug for DesignNode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Matches the derived compact output: `DesignNode { id: .., kind: .., children: [..] }`.
        // A work stack emits tokens in order, so depth never touches the call stack.
        enum Step<'a> {
            Node(&'a DesignNode),
            Text(&'static str),
        }
        let mut pending = vec![Step::Node(self)];
        while let Some(step) = pending.pop() {
            match step {
                Step::Text(text) => formatter.write_str(text)?,
                Step::Node(node) => {
                    write!(
                        formatter,
                        "DesignNode {{ id: {:?}, kind: {:?}, bounds: {:?}, text: {:?}, children: [",
                        node.id, node.kind, node.bounds, node.text
                    )?;
                    pending.push(Step::Text("] }"));
                    for (index, child) in node.children.iter().enumerate().rev() {
                        pending.push(Step::Node(child));
                        if index > 0 {
                            pending.push(Step::Text(", "));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

impl Clone for DesignNode {
    fn clone(&self) -> Self {
        let mut records = Vec::new();
        let mut parents = Vec::new();
        let mut pending = vec![(self, None::<usize>)];
        while let Some((node, parent_index)) = pending.pop() {
            let index = records.len();
            records.push((
                node.id.clone(),
                node.kind.clone(),
                node.bounds,
                node.text.clone(),
            ));
            parents.push(parent_index);
            pending.extend(node.children.iter().rev().map(|child| (child, Some(index))));
        }

        let mut assembled: Vec<Option<Self>> = records
            .into_iter()
            .map(|(id, kind, bounds, text)| {
                let mut node = Self::new(id, kind);
                node.bounds = bounds;
                node.text = text;
                Some(node)
            })
            .collect();
        for node_index in (1..assembled.len()).rev() {
            let parent_index = parents[node_index].expect("every non-root node has a parent");
            let mut child = assembled[node_index]
                .take()
                .expect("each record creates one design node");
            child.children.reverse();
            assembled[parent_index]
                .as_mut()
                .expect("parents precede their children in preorder")
                .children
                .push(child);
        }
        let mut root = assembled[0]
            .take()
            .expect("cloning a design tree always produces a root");
        root.children.reverse();
        root
    }
}

impl PartialEq for DesignNode {
    fn eq(&self, other: &Self) -> bool {
        let mut pending = vec![(self, other)];
        while let Some((left, right)) = pending.pop() {
            if left.id != right.id
                || left.kind != right.kind
                || left.children.len() != right.children.len()
                || left.bounds != right.bounds
                || left.text != right.text
            {
                return false;
            }
            pending.extend(left.children.iter().zip(&right.children));
        }
        true
    }
}

impl Eq for DesignNode {}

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
            bounds: None,
            text: None,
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

    /// Moves a node under another node, rejecting root moves and moves into its own subtree.
    pub fn move_node(&mut self, id: &str, new_parent_id: &str) -> Result<(), DesignMutationError> {
        self.validate()
            .map_err(DesignMutationError::InvalidExistingTree)?;
        if self.id == id {
            return Err(DesignMutationError::RootCannotMove { id: id.to_owned() });
        }
        let Some(subtree) = self.find(id) else {
            return Err(DesignMutationError::NodeNotFound { id: id.to_owned() });
        };
        if self.find(new_parent_id).is_none() {
            return Err(DesignMutationError::ParentNotFound {
                id: new_parent_id.to_owned(),
            });
        }
        if subtree.find(new_parent_id).is_some() {
            return Err(DesignMutationError::WouldCreateCycle {
                id: id.to_owned(),
                parent_id: new_parent_id.to_owned(),
            });
        }

        let subtree = self
            .remove(id)
            .expect("tree validated before move")
            .expect("node existence checked before move");
        self.find_mut(new_parent_id)
            .expect("parent existence and cycle checks passed")
            .children
            .push(subtree);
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

    /// Generates Rust source for a `UiApp`-compatible widget tree from this design tree.
    ///
    /// The output is deterministic and uses absolute positioning for every node that
    /// carries bounds, mirroring the studio live preview.
    ///
    /// ```
    /// use rih_studio::{DesignBounds, DesignNode};
    ///
    /// let mut root = DesignNode::new("root", "Column");
    /// root.bounds = Some(DesignBounds { x: 0.0, y: 0.0, width: 10.0, height: 5.0 });
    /// let code = root.to_rust();
    /// assert!(code.contains("build_ui"));
    /// assert!(code.contains("\"root\""));
    /// ```
    pub fn to_rust(&self) -> String {
        codegen(self)
    }

    /// Alias for [`DesignNode::to_rust`].
    pub fn codegen(&self) -> String {
        self.to_rust()
    }

    /// Alias for [`DesignNode::to_rust`].
    pub fn generate_rust(&self) -> String {
        self.to_rust()
    }

    /// Alias for [`DesignNode::to_rust`].
    pub fn to_rust_code(&self) -> String {
        self.to_rust()
    }
}

/// Generates Rust source for a widget tree from a design tree.
pub fn codegen(root: &DesignNode) -> String {
    let mut out = String::new();
    out.push_str("// Generated by rih-studio. Review before compiling.\n");
    out.push_str("pub fn build_ui() -> Container {\n");

    let root_bounds = root.bounds.unwrap_or_default();
    out.push_str(&format!(
        "    let mut root = Container::new({:?}).with_style(LayoutStyle {{\n",
        root.id
    ));
    out.push_str(&format!(
        "        width: Some({:.1}),\n",
        root_bounds.width.max(0.0)
    ));
    out.push_str(&format!(
        "        height: Some({:.1}),\n",
        root_bounds.height.max(0.0)
    ));
    out.push_str("        ..LayoutStyle::default()\n    });\n");

    // Flatten every bounded descendant into an absolutely positioned runtime widget,
    // matching the live preview's paint order. The root is already emitted above.
    let mut index = 0usize;
    for node in flatten_nodes(root) {
        if std::ptr::eq(node, root) {
            continue;
        }
        let Some(bounds) = node.bounds else {
            continue;
        };
        let variable = format!("node_{}", index);
        index += 1;
        out.push_str(&format!(
            "    let mut {variable} = Container::new({:?}).with_style(LayoutStyle {{\n",
            node.id
        ));
        out.push_str("        absolute: true,\n");
        out.push_str(&format!(
            "        width: Some({:.1}),\n",
            bounds.width.max(0.0)
        ));
        out.push_str(&format!(
            "        height: Some({:.1}),\n",
            bounds.height.max(0.0)
        ));
        out.push_str(&format!(
            "        margin: Edges {{ top: {:.1}, left: {:.1}, right: 0.0, bottom: 0.0 }},\n",
            bounds.y, bounds.x
        ));
        out.push_str("        ..LayoutStyle::default()\n    });\n");

        let widget = match node.kind.as_str() {
            "Text" => format!(
                "Text::new({:?}, {:?})",
                node.id,
                node.text.as_deref().unwrap_or(&node.id)
            ),
            "Button" => format!(
                "Button::new({:?}, {:?})",
                node.id,
                node.text.as_deref().unwrap_or(&node.id)
            ),
            "Card" => format!("Card::new({:?})", node.id),
            _ => format!("Container::new({:?})", node.id),
        };
        if matches!(node.kind.as_str(), "Text" | "Button" | "Card") {
            out.push_str(&format!(
                "    {variable} = {variable}.with_child({widget});\n"
            ));
        }
        out.push_str(&format!("    root = root.with_child({variable});\n"));
    }

    out.push_str("    root\n}\n");
    out
}

fn flatten_nodes(root: &DesignNode) -> Vec<&DesignNode> {
    let mut nodes = Vec::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        nodes.push(node);
        for child in node.children.iter().rev() {
            pending.push(child);
        }
    }
    nodes
}

/// Error encountered while applying an edit to a visual design tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DesignMutationError {
    InvalidExistingTree(DesignValidationError),
    InvalidChildTree(DesignValidationError),
    ParentNotFound { id: String },
    NodeNotFound { id: String },
    RootCannotMove { id: String },
    WouldCreateCycle { id: String, parent_id: String },
    DuplicateId { id: String },
    InvalidBounds { id: String },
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
            Self::NodeNotFound { id } => write!(formatter, "node {id:?} was not found"),
            Self::RootCannotMove { id } => write!(formatter, "root node {id:?} cannot be moved"),
            Self::WouldCreateCycle { id, parent_id } => {
                write!(
                    formatter,
                    "moving {id:?} under {parent_id:?} would create a cycle"
                )
            }
            Self::DuplicateId { id } => {
                write!(formatter, "inserted subtree duplicates node ID {id:?}")
            }
            Self::InvalidBounds { id } => write!(
                formatter,
                "bounds for node {id:?} must be finite with a non-negative size"
            ),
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
    fn moves_subtrees_and_rejects_root_or_descendant_moves_atomically() {
        let mut root = DesignNode::new("root", "Column");
        let mut panel = DesignNode::new("panel", "Container");
        panel.children.push(DesignNode::new("button", "Button"));
        root.children.push(panel);
        root.children.push(DesignNode::new("footer", "Container"));

        assert_eq!(
            root.move_node("panel", "button"),
            Err(DesignMutationError::WouldCreateCycle {
                id: "panel".to_owned(),
                parent_id: "button".to_owned()
            })
        );
        assert_eq!(
            root.move_node("root", "footer"),
            Err(DesignMutationError::RootCannotMove {
                id: "root".to_owned()
            })
        );
        assert_eq!(
            root.move_node("missing", "footer"),
            Err(DesignMutationError::NodeNotFound {
                id: "missing".to_owned()
            })
        );
        assert_eq!(
            root.find("button").map(|node| node.id.as_str()),
            Some("button")
        );

        root.move_node("button", "footer").unwrap();
        assert!(root.find("panel").unwrap().children.is_empty());
        assert_eq!(
            root.find("footer")
                .unwrap()
                .find("button")
                .map(|n| n.id.as_str()),
            Some("button")
        );
        assert_eq!(root.validate(), Ok(()));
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

        let mut cloned = root.clone();
        assert!(cloned == root);
        cloned.find_mut("node-11999").unwrap().kind = "Different".to_owned();
        assert!(cloned != root);
    }

    #[test]
    fn codegen_is_deterministic_and_contains_the_root() {
        let mut root = DesignNode::new("root", "Column");
        root.bounds = Some(DesignBounds {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 50.0,
        });
        let mut child = DesignNode::new("title", "Text");
        child.bounds = Some(DesignBounds {
            x: 4.0,
            y: 6.0,
            width: 80.0,
            height: 20.0,
        });
        root.children.push(child);

        let first = root.to_rust();
        let second = root.codegen();
        assert_eq!(first, second);
        assert!(first.contains("build_ui"));
        assert!(first.contains("\"root\""));
        assert!(first.contains("\"title\""));
        assert!(first.contains("absolute: true"));
    }

    #[test]
    fn codegen_uses_node_text_as_the_label_when_present() {
        let mut root = DesignNode::new("root", "Column");
        root.bounds = Some(DesignBounds {
            x: 0.0,
            y: 0.0,
            width: 200.0,
            height: 100.0,
        });
        let mut save = DesignNode::new("save", "Button");
        save.text = Some("Save changes".to_string());
        save.bounds = Some(DesignBounds {
            x: 8.0,
            y: 8.0,
            width: 120.0,
            height: 32.0,
        });
        root.children.push(save);

        let code = root.to_rust();
        assert!(code.contains("Button::new(\"save\", \"Save changes\")"));
    }

    #[test]
    fn debug_output_matches_the_derived_format() {
        let mut root = DesignNode::new("root", "Column");
        root.children.push(DesignNode::new("a", "Button"));
        root.children.push(DesignNode::new("b", "Text"));
        assert_eq!(
            format!("{root:?}"),
            "DesignNode { id: \"root\", kind: \"Column\", bounds: None, text: None, children: [DesignNode { id: \"a\", kind: \"Button\", bounds: None, text: None, children: [] }, DesignNode { id: \"b\", kind: \"Text\", bounds: None, text: None, children: [] }] }"
        );
    }

    #[test]
    fn hundred_thousand_depth_build_clone_eq_debug_and_drop() {
        const DEPTH: usize = 100_000;
        let mut root = DesignNode::new("node-0", "Container");
        let mut cursor = &mut root;
        for index in 1..DEPTH {
            cursor = cursor.push_child(DesignNode::new(format!("node-{index}"), "Container"));
        }

        let mut cloned = root.clone();
        assert!(cloned == root);

        // Debug formatting must also survive the depth (the derived impl would recurse).
        let rendered = format!("{root:?}");
        assert!(rendered.starts_with(
            "DesignNode { id: \"node-0\", kind: \"Container\", bounds: None, text: None, children: ["
        ));
        assert!(rendered.contains("node-99999"));

        cloned.find_mut("node-99999").unwrap().kind = "Different".to_owned();
        assert!(cloned != root);
        drop(cloned);
        drop(root);
    }
}

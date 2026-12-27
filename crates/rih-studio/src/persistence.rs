//! Versioned, stack-safe JSON persistence for Studio design trees.
//!
//! The on-disk representation is a flat preorder list with parent indices rather than recursive
//! nested JSON. This preserves child order and lets deeply nested documents be encoded and decoded
//! without relying on the Rust call stack.

use std::{collections::HashSet, error::Error, fmt};

use serde::{Deserialize, Serialize};

use crate::{DesignBounds, DesignNode, DesignValidationError};

/// Current version of the persisted Studio design-tree schema.
///
/// - v1: `id`, `kind`, `parent_index`.
/// - v2: adds optional `bounds` (artboard geometry).
/// - v3: adds optional `text` (node label/content, e.g. Button label or Text content).
pub const DESIGN_SCHEMA_VERSION: u32 = 3;

/// Flat, versioned representation of a Studio design tree.
///
/// Nodes appear in preorder. The first record is the root and has no parent; every subsequent
/// record refers to an earlier record by index. This ordering makes cycles and disconnected roots
/// detectable and preserves sibling order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignDocument {
    pub schema_version: u32,
    pub nodes: Vec<DesignNodeRecord>,
}

/// One node in the flat persisted representation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DesignNodeRecord {
    pub id: String,
    pub kind: String,
    pub parent_index: Option<u64>,
    /// Artboard geometry; absent in schema-v1 documents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds: Option<DesignBounds>,
    /// Node label/content text; absent in schema-v1 and schema-v2 documents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Errors reading, validating, or writing a persisted design document.
#[derive(Debug)]
pub enum DesignCodecError {
    Parse(serde_json::Error),
    Serialize(serde_json::Error),
    UnsupportedVersion {
        found: u32,
        supported: u32,
    },
    EmptyDocument,
    NodeCountOverflow,
    RootHasParent {
        parent_index: u64,
    },
    MissingParent {
        node_index: usize,
    },
    InvalidParentIndex {
        node_index: usize,
        parent_index: u64,
    },
    InvalidTree(DesignValidationError),
}

impl fmt::Display for DesignCodecError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Parse(error) => write!(formatter, "invalid design JSON: {error}"),
            Self::Serialize(error) => write!(formatter, "could not serialize design JSON: {error}"),
            Self::UnsupportedVersion { found, supported } => write!(
                formatter,
                "design schema version {found} is unsupported (current version: {supported})"
            ),
            Self::EmptyDocument => formatter.write_str("design document must contain a root node"),
            Self::NodeCountOverflow => {
                formatter.write_str("design document exceeds the schema index range")
            }
            Self::RootHasParent { parent_index } => {
                write!(
                    formatter,
                    "root node must not have parent index {parent_index}"
                )
            }
            Self::MissingParent { node_index } => {
                write!(
                    formatter,
                    "non-root node at index {node_index} has no parent"
                )
            }
            Self::InvalidParentIndex {
                node_index,
                parent_index,
            } => write!(
                formatter,
                "node at index {node_index} has invalid parent index {parent_index}"
            ),
            Self::InvalidTree(error) => {
                write!(formatter, "cannot persist invalid design tree: {error}")
            }
        }
    }
}

impl Error for DesignCodecError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Parse(error) | Self::Serialize(error) => Some(error),
            Self::InvalidTree(error) => Some(error),
            _ => None,
        }
    }
}

impl DesignDocument {
    /// Creates a flat document from a validated tree using preorder traversal.
    pub fn from_tree(root: &DesignNode) -> Result<Self, DesignCodecError> {
        root.validate().map_err(DesignCodecError::InvalidTree)?;
        let mut nodes = Vec::new();
        let mut pending = vec![(root, None::<u64>)];
        while let Some((node, parent_index)) = pending.pop() {
            let index =
                u64::try_from(nodes.len()).map_err(|_| DesignCodecError::NodeCountOverflow)?;
            nodes.push(DesignNodeRecord {
                id: node.id.clone(),
                kind: node.kind.clone(),
                parent_index,
                bounds: node.bounds,
                text: node.text.clone(),
            });
            pending.extend(node.children.iter().rev().map(|child| (child, Some(index))));
        }
        Ok(Self {
            schema_version: DESIGN_SCHEMA_VERSION,
            nodes,
        })
    }

    /// Validates schema version, node invariants, and preorder parent references.
    pub fn validate(&self) -> Result<(), DesignCodecError> {
        self.validate_structure(None)
    }

    fn validated_parent_indices(&self) -> Result<Vec<Option<usize>>, DesignCodecError> {
        let mut parents = Vec::with_capacity(self.nodes.len());
        self.validate_structure(Some(&mut parents))?;
        Ok(parents)
    }

    fn validate_structure(
        &self,
        mut parents: Option<&mut Vec<Option<usize>>>,
    ) -> Result<(), DesignCodecError> {
        if self.schema_version != DESIGN_SCHEMA_VERSION {
            return Err(DesignCodecError::UnsupportedVersion {
                found: self.schema_version,
                supported: DESIGN_SCHEMA_VERSION,
            });
        }
        if self.nodes.is_empty() {
            return Err(DesignCodecError::EmptyDocument);
        }

        let mut ids = HashSet::with_capacity(self.nodes.len());
        let mut ancestry = Vec::with_capacity(self.nodes.len().min(64));
        for (node_index, record) in self.nodes.iter().enumerate() {
            if record.id.trim().is_empty() {
                return Err(DesignCodecError::InvalidTree(
                    DesignValidationError::EmptyId,
                ));
            }
            if record.kind.trim().is_empty() {
                return Err(DesignCodecError::InvalidTree(
                    DesignValidationError::EmptyKind {
                        id: record.id.clone(),
                    },
                ));
            }
            if !ids.insert(record.id.as_str()) {
                return Err(DesignCodecError::InvalidTree(
                    DesignValidationError::DuplicateId {
                        id: record.id.clone(),
                    },
                ));
            }

            let parent = match (node_index, record.parent_index) {
                (0, None) => None,
                (0, Some(parent_index)) => {
                    return Err(DesignCodecError::RootHasParent { parent_index });
                }
                (_, None) => return Err(DesignCodecError::MissingParent { node_index }),
                (_, Some(parent_index)) => {
                    let parent_index_usize = usize::try_from(parent_index).map_err(|_| {
                        DesignCodecError::InvalidParentIndex {
                            node_index,
                            parent_index,
                        }
                    })?;
                    if parent_index_usize >= node_index {
                        return Err(DesignCodecError::InvalidParentIndex {
                            node_index,
                            parent_index,
                        });
                    }
                    Some(parent_index_usize)
                }
            };
            if let Some(parent_index) = parent {
                while ancestry
                    .last()
                    .is_some_and(|ancestor| *ancestor != parent_index)
                {
                    ancestry.pop();
                }
                if ancestry.last() != Some(&parent_index) {
                    return Err(DesignCodecError::InvalidParentIndex {
                        node_index,
                        parent_index: parent_index as u64,
                    });
                }
            }
            ancestry.push(node_index);
            if let Some(parents) = parents.as_deref_mut() {
                parents.push(parent);
            }
        }

        Ok(())
    }

    /// Validates this flat document and reconstructs its ordered tree iteratively.
    pub fn into_tree(self) -> Result<DesignNode, DesignCodecError> {
        let parents = self.validated_parent_indices()?;
        let mut assembled: Vec<Option<DesignNode>> = self
            .nodes
            .into_iter()
            .map(|record| {
                let mut node = DesignNode::new(record.id, record.kind);
                node.bounds = record.bounds;
                node.text = record.text;
                Some(node)
            })
            .collect();
        for node_index in (1..assembled.len()).rev() {
            let parent_index = parents[node_index].expect("all non-root parents were validated");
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
            .expect("non-empty documents contain a root node");
        root.children.reverse();
        Ok(root)
    }

    /// Encodes this flat document as compact JSON.
    pub fn to_json(&self) -> Result<String, DesignCodecError> {
        self.validate()?;
        serde_json::to_string(self).map_err(DesignCodecError::Serialize)
    }

    /// Encodes this flat document as pretty-printed JSON for review and version control.
    pub fn to_json_pretty(&self) -> Result<String, DesignCodecError> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(DesignCodecError::Serialize)
    }

    /// Parses a document of any supported schema version, migrating older ones.
    ///
    /// Migrations are additive and lose nothing:
    /// - v1 → v2: optional `bounds` default to `None`.
    /// - v2 → v3: optional `text` defaults to `None`.
    ///
    /// Documents written by a newer schema version than this build supports are
    /// rejected with [`DesignCodecError::UnsupportedVersion`]; it never guesses at
    /// fields it does not understand (`deny_unknown_fields` on the records).
    pub fn from_json(json: &str) -> Result<Self, DesignCodecError> {
        let mut document: Self = serde_json::from_str(json).map_err(DesignCodecError::Parse)?;
        document.migrate_to_current()?;
        document.validate()?;
        Ok(document)
    }

    /// Applies each schema migration step in order until the document is at
    /// [`DESIGN_SCHEMA_VERSION`]. Unknown/newer versions are rejected.
    fn migrate_to_current(&mut self) -> Result<(), DesignCodecError> {
        loop {
            match self.schema_version {
                1 | 2 => {
                    // v1 -> v2 added `bounds`; v2 -> v3 added `text`. Both are
                    // optional and deserialize to `None`, so relabeling is the
                    // whole migration and no node data is dropped.
                    self.schema_version += 1;
                }
                version if version == DESIGN_SCHEMA_VERSION => return Ok(()),
                found => {
                    return Err(DesignCodecError::UnsupportedVersion {
                        found,
                        supported: DESIGN_SCHEMA_VERSION,
                    });
                }
            }
        }
    }
}

impl DesignNode {
    /// Serializes a validated design tree into the current flat JSON schema.
    pub fn to_json(&self) -> Result<String, DesignCodecError> {
        DesignDocument::from_tree(self)?.to_json()
    }

    /// Serializes a validated design tree as pretty-printed JSON.
    pub fn to_json_pretty(&self) -> Result<String, DesignCodecError> {
        DesignDocument::from_tree(self)?.to_json_pretty()
    }

    /// Parses a versioned flat JSON document and reconstructs a validated design tree.
    pub fn from_json(json: &str) -> Result<Self, DesignCodecError> {
        DesignDocument::from_json(json)?.into_tree()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_schema_version_and_preserves_tree_order() {
        let mut root = DesignNode::new("root", "Column");
        let mut panel = DesignNode::new("panel", "Container");
        panel.children.extend([
            DesignNode::new("first", "Button"),
            DesignNode::new("second", "TextField"),
        ]);
        root.children
            .extend([panel, DesignNode::new("footer", "Text")]);

        let json = root.to_json_pretty().unwrap();
        assert!(json.contains("\"schema_version\": 3"));
        let decoded = DesignNode::from_json(&json).unwrap();
        assert_eq!(decoded, root);
        assert_eq!(decoded.children[0].children[0].id, "first");
        assert_eq!(decoded.children[0].children[1].id, "second");
    }

    #[test]
    fn rejects_unsupported_versions_and_invalid_parent_indices() {
        let unsupported = r#"{
            "schema_version": 4,
            "nodes": [{ "id": "root", "kind": "Column", "parent_index": null }]
        }"#;
        assert!(matches!(
            DesignNode::from_json(unsupported),
            Err(DesignCodecError::UnsupportedVersion {
                found: 4,
                supported: DESIGN_SCHEMA_VERSION
            })
        ));

        let forward_parent = r#"{
            "schema_version": 1,
            "nodes": [
                { "id": "root", "kind": "Column", "parent_index": null },
                { "id": "child", "kind": "Text", "parent_index": 2 }
            ]
        }"#;
        assert!(matches!(
            DesignNode::from_json(forward_parent),
            Err(DesignCodecError::InvalidParentIndex {
                node_index: 1,
                parent_index: 2
            })
        ));

        let non_preorder_parent = r#"{
            "schema_version": 1,
            "nodes": [
                { "id": "root", "kind": "Column", "parent_index": null },
                { "id": "first", "kind": "Column", "parent_index": 0 },
                { "id": "second", "kind": "Column", "parent_index": 0 },
                { "id": "nested-late", "kind": "Text", "parent_index": 1 }
            ]
        }"#;
        assert!(matches!(
            DesignNode::from_json(non_preorder_parent),
            Err(DesignCodecError::InvalidParentIndex {
                node_index: 3,
                parent_index: 1
            })
        ));
    }

    #[test]
    fn rejects_empty_documents_missing_parents_and_invalid_nodes() {
        assert!(matches!(
            DesignNode::from_json(r#"{"schema_version":1,"nodes":[]}"#),
            Err(DesignCodecError::EmptyDocument)
        ));
        let missing_parent = r#"{
            "schema_version": 1,
            "nodes": [
                { "id": "root", "kind": "Column", "parent_index": null },
                { "id": "child", "kind": "Text", "parent_index": null }
            ]
        }"#;
        assert!(matches!(
            DesignNode::from_json(missing_parent),
            Err(DesignCodecError::MissingParent { node_index: 1 })
        ));
        let duplicate = r#"{
            "schema_version": 1,
            "nodes": [
                { "id": "root", "kind": "Column", "parent_index": null },
                { "id": "root", "kind": "Text", "parent_index": 0 }
            ]
        }"#;
        assert!(matches!(
            DesignNode::from_json(duplicate),
            Err(DesignCodecError::InvalidTree(
                DesignValidationError::DuplicateId { .. }
            ))
        ));
    }

    #[test]
    fn bounds_round_trip_and_v1_documents_migrate() {
        let mut root = DesignNode::new("root", "Column");
        root.bounds = Some(DesignBounds {
            x: 4.0,
            y: 8.0,
            width: 320.0,
            height: 200.0,
        });
        let mut child = DesignNode::new("child", "Button");
        child.bounds = Some(DesignBounds {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        });
        root.children.push(child);

        let json = root.to_json().unwrap();
        assert!(json.contains("\"schema_version\":3"));
        assert!(json.contains("\"width\":320.0"));
        assert_eq!(DesignNode::from_json(&json).unwrap(), root);

        // A schema-v1 document has no geometry and migrates on load.
        let v1 = r#"{
            "schema_version": 1,
            "nodes": [
                { "id": "root", "kind": "Column", "parent_index": null },
                { "id": "child", "kind": "Text", "parent_index": 0 }
            ]
        }"#;
        let migrated = DesignNode::from_json(v1).unwrap();
        assert_eq!(migrated.id, "root");
        assert_eq!(migrated.children[0].id, "child");
        assert_eq!(migrated.bounds, None);
        assert_eq!(migrated.children[0].bounds, None);
    }

    #[test]
    fn rejects_roots_with_parents_and_invalid_tree_data() {
        let root_with_parent = r#"{
            "schema_version": 1,
            "nodes": [{ "id": "root", "kind": "Column", "parent_index": 0 }]
        }"#;
        assert!(matches!(
            DesignNode::from_json(root_with_parent),
            Err(DesignCodecError::RootHasParent { parent_index: 0 })
        ));

        let blank_kind = r#"{
            "schema_version": 1,
            "nodes": [{ "id": "root", "kind": "  ", "parent_index": null }]
        }"#;
        assert!(matches!(
            DesignNode::from_json(blank_kind),
            Err(DesignCodecError::InvalidTree(
                DesignValidationError::EmptyKind { .. }
            ))
        ));

        let mut duplicate_tree = DesignNode::new("root", "Column");
        duplicate_tree
            .children
            .push(DesignNode::new("same", "Button"));
        duplicate_tree
            .children
            .push(DesignNode::new("same", "Text"));
        assert!(matches!(
            duplicate_tree.to_json(),
            Err(DesignCodecError::InvalidTree(
                DesignValidationError::DuplicateId { .. }
            ))
        ));
    }

    #[test]
    fn rejects_unknown_schema_fields_and_malformed_json() {
        let unknown_field = r#"{
            "schema_version": 1,
            "nodes": [{ "id": "root", "kind": "Column", "parent_index": null }],
            "extra": true
        }"#;
        assert!(matches!(
            DesignNode::from_json(unknown_field),
            Err(DesignCodecError::Parse(_))
        ));
        assert!(matches!(
            DesignNode::from_json("not JSON"),
            Err(DesignCodecError::Parse(_))
        ));
    }

    #[test]
    fn validates_and_reconstructs_a_wide_flat_document() {
        let child_count = 12_000;
        let mut nodes = Vec::with_capacity(child_count + 1);
        nodes.push(DesignNodeRecord {
            id: "root".to_owned(),
            kind: "Container".to_owned(),
            parent_index: None,
            bounds: None,
            text: None,
        });
        nodes.extend((0..child_count).map(|index| DesignNodeRecord {
            id: format!("child-{index}"),
            kind: "Text".to_owned(),
            parent_index: Some(0),
            bounds: None,
            text: None,
        }));
        let document = DesignDocument {
            schema_version: DESIGN_SCHEMA_VERSION,
            nodes,
        };

        document.validate().unwrap();
        let root = document.into_tree().unwrap();
        assert_eq!(root.children.len(), child_count);
        assert_eq!(root.children.first().unwrap().id, "child-0");
        assert_eq!(root.children.last().unwrap().id, "child-11999");
    }

    #[test]
    fn five_hundred_node_document_saves_and_loads_quickly() {
        let mut root = DesignNode::new("node-0", "Container");
        for index in 1..500 {
            root.children
                .push(DesignNode::new(format!("node-{index}"), "Text"));
        }

        let start = std::time::Instant::now();
        let json = root.to_json_pretty().unwrap();
        let decoded = DesignNode::from_json(&json).unwrap();
        let elapsed = start.elapsed();

        assert_eq!(decoded, root);
        assert!(
            elapsed < std::time::Duration::from_millis(100),
            "save/load took {elapsed:?}"
        );
    }

    #[test]
    fn deeply_nested_documents_encode_and_decode_without_recursive_json() {
        let depth = 12_000;
        let mut root = DesignNode::new("node-0", "Container");
        let mut current = &mut root;
        for index in 1..depth {
            current
                .children
                .push(DesignNode::new(format!("node-{index}"), "Container"));
            current = current.children.last_mut().unwrap();
        }

        let json = root.to_json().unwrap();
        let decoded = DesignNode::from_json(&json).unwrap();
        assert!(decoded.find(&format!("node-{}", depth - 1)).is_some());
        let mut count = 0;
        let mut pending = vec![&decoded];
        while let Some(node) = pending.pop() {
            count += 1;
            pending.extend(node.children.iter());
        }
        assert_eq!(count, depth);
    }
}

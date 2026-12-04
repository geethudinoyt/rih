//! RIH Studio — Visual Form Designer schema & editor foundation.

/// A node in the visual designer's editable component tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesignNode {
    pub id: String,
    pub kind: String,
    pub children: Vec<DesignNode>,
}

impl DesignNode {
    pub fn new(id: impl Into<String>, kind: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            kind: kind.into(),
            children: Vec::new(),
        }
    }
}

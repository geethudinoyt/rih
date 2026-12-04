//! AI-Native Semantic UI Protocol — emitted alongside the DisplayList so
//! accessibility tools and AI agents can inspect and operate any RIH screen.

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
}

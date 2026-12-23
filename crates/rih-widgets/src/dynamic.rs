//! Dynamic widget: rebuilds its subtree from state when a generation counter changes.
//!
//! ```
//! use std::cell::Cell;
//! use std::rc::Rc;
//! use rih_widgets::{Dynamic, Text, Widget};
//!
//! let clicks = Rc::new(Cell::new(0u64));
//! let state = Rc::clone(&clicks);
//! let dynamic = Dynamic::new("counter", move || {
//!     let count = state.get();
//!     (
//!         count,
//!         Box::new(Text::new("label", format!("Clicks: {count}"))) as Box<dyn Widget>,
//!     )
//! });
//! // Return the new generation from wherever state changes:
//! clicks.set(1);
//! assert_eq!(dynamic.generation(), 0);
//! ```
//!
//! The builder runs once per frame; a new widget is only swapped in when the
//! returned generation differs from the current one, so child state (text,
//! selection, focus) survives unchanged frames.

use rih_core::{Event, Rect};
use rih_layout::LayoutStyle;
use rih_render::{DisplayList, SemanticNode};

use crate::Widget;

/// A widget whose single child is produced by a builder closure.
pub struct Dynamic {
    id: String,
    style: LayoutStyle,
    builder: Box<dyn Fn() -> (u64, Box<dyn Widget>)>,
    child: Option<Box<dyn Widget>>,
    generation: u64,
}

impl Dynamic {
    /// Builds the first child immediately from the builder.
    pub fn new(
        id: impl Into<String>,
        builder: impl Fn() -> (u64, Box<dyn Widget>) + 'static,
    ) -> Self {
        let (generation, child) = builder();
        Self {
            id: id.into(),
            style: LayoutStyle::default(),
            builder: Box::new(builder),
            child: Some(child),
            generation,
        }
    }

    pub fn with_style(mut self, style: LayoutStyle) -> Self {
        self.style = style;
        self
    }

    /// The generation of the currently mounted child, for inspection and tests.
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

impl Widget for Dynamic {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        self.child.as_slice()
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        self.child.as_mut_slice()
    }

    fn on_frame(&mut self) {
        let (generation, child) = (self.builder)();
        if generation != self.generation {
            self.child = Some(child);
            self.generation = generation;
        }
    }

    fn paint(&self, _bounds: Rect, _list: &mut DisplayList) {}

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, children: Vec<SemanticNode>) -> SemanticNode {
        // A transparent wrapper: the child's semantics are the interesting part.
        let mut node = SemanticNode::new(&self.id, rih_render::SemanticRole::Container, bounds);
        node.children = children;
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    use std::rc::Rc;

    use crate::{Container, Text};
    use rih_core::Size;

    #[test]
    fn rebuilds_only_when_the_generation_changes() {
        let generation = Rc::new(Cell::new(0u64));
        let builds = Rc::new(Cell::new(0u32));
        let builder_generation = Rc::clone(&generation);
        let builder_builds = Rc::clone(&builds);
        let dynamic = Dynamic::new("dynamic", move || {
            builder_builds.set(builder_builds.get() + 1);
            let current = builder_generation.get();
            (
                current,
                Box::new(Text::new("label", format!("value {current}"))) as Box<dyn Widget>,
            )
        });
        assert_eq!(builds.get(), 1, "the constructor builds once");
        let mut app = crate::UiApp::new(Container::new("root").with_child(dynamic));

        let frame = app.render_frame(Size::new(200.0, 40.0));
        assert_eq!(
            frame.semantic_root.children[0].children[0].label.as_deref(),
            Some("value 0")
        );

        // Same generation: the builder runs but the mounted child is kept.
        app.render_frame(Size::new(200.0, 40.0));
        generation.set(1);
        let frame = app.render_frame(Size::new(200.0, 40.0));
        assert_eq!(
            frame.semantic_root.children[0].children[0].label.as_deref(),
            Some("value 1")
        );
    }

    #[test]
    fn state_inside_an_unchanged_subtree_survives_frames() {
        use crate::TextField;
        let generation = Rc::new(Cell::new(0u64));
        let builder_generation = Rc::clone(&generation);
        let dynamic = Dynamic::new("dynamic", move || {
            (
                builder_generation.get(),
                Box::new(TextField::new("field", "").with_accessible_label("field"))
                    as Box<dyn Widget>,
            )
        });
        let mut app = crate::UiApp::new(Container::new("root").with_child(dynamic));
        app.render_frame(Size::new(240.0, 40.0));
        app.perform_action("field", rih_render::SemanticAction::Focus);
        app.dispatch_event(&rih_core::Event::TextInput("typed".into()));

        // Several frames with the same generation keep the typed value.
        for _ in 0..3 {
            let frame = app.render_frame(Size::new(240.0, 40.0));
            assert_eq!(
                frame.semantic_root.children[0].children[0].value.as_deref(),
                Some("typed")
            );
        }
        // A new generation replaces the subtree and resets it.
        generation.set(1);
        let frame = app.render_frame(Size::new(240.0, 40.0));
        assert_eq!(
            frame.semantic_root.children[0].children[0].value.as_deref(),
            Some("")
        );
    }
}

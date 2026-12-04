//! Standard widget library and UI runtime tree for RIH.

pub mod button;
pub mod canvas;
pub mod container;
pub mod text;

pub use button::Button;
pub use canvas::CustomCanvas;
pub use container::Container;
pub use text::Text;

use rih_core::{Event, Rect, Size};
use rih_layout::{LayoutStyle, LayoutTree, NodeId};
use rih_render::{DisplayList, SemanticNode};

/// Core trait implemented by all RIH widgets.
pub trait Widget {
    fn id(&self) -> &str;
    fn layout_style(&self) -> LayoutStyle;
    fn paint(&self, bounds: Rect, list: &mut DisplayList);
    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool;
    fn semantic(&self, bounds: Rect, children: Vec<SemanticNode>) -> SemanticNode;

    fn children(&self) -> &[Box<dyn Widget>] {
        &[]
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut []
    }
}

/// Output of a single UI frame: visual `DisplayList` + AI-native `SemanticNode` tree.
#[derive(Debug, Clone)]
pub struct FrameOutput {
    pub display_list: DisplayList,
    pub semantic_root: SemanticNode,
}

/// Manages layout, event dispatch, painting, and semantic tree generation for a root widget.
pub struct UiApp {
    root: Box<dyn Widget>,
    layout_tree: LayoutTree,
    root_node: Option<NodeId>,
    node_map: Vec<NodeId>,
}

impl UiApp {
    pub fn new(root: impl Widget + 'static) -> Self {
        Self {
            root: Box::new(root),
            layout_tree: LayoutTree::new(),
            root_node: None,
            node_map: Vec::new(),
        }
    }

    /// Recomputes layout for `viewport` and renders a complete [`FrameOutput`].
    pub fn render_frame(&mut self, viewport: Size) -> FrameOutput {
        self.layout_tree = LayoutTree::new();
        self.node_map.clear();

        let root_id = build_layout_nodes(
            self.root.as_ref(),
            &mut self.layout_tree,
            &mut self.node_map,
        );
        self.layout_tree.compute(root_id, viewport);
        self.root_node = Some(root_id);

        let mut display_list = DisplayList::new();
        let mut cursor = 0;
        let semantic_root = paint_and_build_semantics(
            self.root.as_ref(),
            &self.layout_tree,
            &self.node_map,
            &mut cursor,
            &mut display_list,
        );

        FrameOutput {
            display_list,
            semantic_root,
        }
    }

    /// Dispatches a platform [`Event`] through the laid-out widget tree (children first).
    pub fn dispatch_event(&mut self, event: &Event) -> bool {
        if self.root_node.is_none() {
            return false;
        }
        let mut cursor = 0;
        dispatch_recursive(
            self.root.as_mut(),
            event,
            &self.layout_tree,
            &self.node_map,
            &mut cursor,
        )
    }
}

fn build_layout_nodes(
    widget: &dyn Widget,
    tree: &mut LayoutTree,
    node_map: &mut Vec<NodeId>,
) -> NodeId {
    let my_index = node_map.len();
    node_map.push(NodeId(0));

    let mut child_ids = Vec::with_capacity(widget.children().len());
    for child in widget.children() {
        child_ids.push(build_layout_nodes(child.as_ref(), tree, node_map));
    }

    let id = tree.new_with_children(widget.layout_style(), child_ids);
    node_map[my_index] = id;
    id
}

fn paint_and_build_semantics(
    widget: &dyn Widget,
    tree: &LayoutTree,
    node_map: &[NodeId],
    cursor: &mut usize,
    list: &mut DisplayList,
) -> SemanticNode {
    let node_id = node_map[*cursor];
    *cursor += 1;
    let bounds = tree.layout(node_id);

    widget.paint(bounds, list);

    let mut child_semantics = Vec::with_capacity(widget.children().len());
    for child in widget.children() {
        child_semantics.push(paint_and_build_semantics(
            child.as_ref(),
            tree,
            node_map,
            cursor,
            list,
        ));
    }

    widget.semantic(bounds, child_semantics)
}

fn dispatch_recursive(
    widget: &mut dyn Widget,
    event: &Event,
    tree: &LayoutTree,
    node_map: &[NodeId],
    cursor: &mut usize,
) -> bool {
    let node_id = node_map[*cursor];
    *cursor += 1;
    let bounds = tree.layout(node_id);

    let mut handled = false;
    for child in widget.children_mut() {
        if dispatch_recursive(child.as_mut(), event, tree, node_map, cursor) {
            handled = true;
        }
    }

    if handled {
        return true;
    }

    widget.on_event(event, bounds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::{Color, Modifiers, Point, PointerButton, PointerEvent, PointerKind, Signal};
    use rih_layout::{Edges, FlexDirection};
    use rih_render::{rasterize, Framebuffer, SemanticRole};

    #[test]
    fn full_pipeline_layout_event_paint_raster_and_semantics() {
        let clicked = Signal::new(false);
        let clicked_clone = clicked.clone();

        let root = Container::new("root")
            .with_style(LayoutStyle {
                direction: FlexDirection::Column,
                padding: Edges::all(10.0),
                ..Default::default()
            })
            .with_background(Color::from_hex(0x0F172A))
            .with_child(Button::new("submit_btn", "Launch").on_click(move || {
                clicked_clone.set(true);
            }));

        let mut app = UiApp::new(root);
        let frame = app.render_frame(Size::new(200.0, 100.0));

        // Verify AI-native semantic tree
        assert_eq!(frame.semantic_root.role, SemanticRole::Container);
        assert_eq!(frame.semantic_root.children.len(), 1);
        assert_eq!(frame.semantic_root.children[0].id, "submit_btn");
        assert_eq!(frame.semantic_root.children[0].role, SemanticRole::Button);

        // Verify software rasterization produces non-empty pixels
        let mut fb = Framebuffer::new(200, 100);
        rasterize(&frame.display_list, &mut fb);
        assert_eq!(fb.pixel(195, 95), Color::from_hex(0x0F172A).to_rgba8());

        // Verify click event hit-testing triggers the reactive Signal
        let down = Event::PointerDown(PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position: Point::new(25.0, 25.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        });
        let up = Event::PointerUp(PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position: Point::new(25.0, 25.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        });

        assert!(app.dispatch_event(&down));
        assert!(app.dispatch_event(&up));
        assert!(clicked.get());
    }
}

//! Standard widget library and UI runtime tree for RIH.

pub mod button;
pub mod canvas;
pub mod container;
pub mod scrollable;
pub mod text;
pub mod text_field;

pub use button::Button;
pub use canvas::CustomCanvas;
pub use container::Container;
pub use scrollable::Scrollable;
pub use text::Text;
pub use text_field::TextField;

use rih_core::{Event, KeyEvent, Rect, Size};
use rih_layout::{LayoutStyle, LayoutTree, NodeId};
use rih_render::{DisplayList, SemanticAction, SemanticNode};

/// Platform-neutral text clipboard service. A missing value or `false` signals an unavailable
/// clipboard operation; editing remains usable without a system clipboard.
pub trait Clipboard {
    fn read_text(&mut self) -> Option<String>;
    fn write_text(&mut self, text: &str) -> bool;
}

/// Core trait implemented by all RIH widgets.
pub trait Widget {
    fn id(&self) -> &str;
    fn layout_style(&self) -> LayoutStyle;

    /// Adjusts the layout style used for a direct child without changing that child's widget.
    fn child_layout_style(&self, _index: usize, style: LayoutStyle) -> LayoutStyle {
        style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList);

    /// Emits display-list scope commands immediately before this widget's children are painted.
    fn begin_children_paint(&self, _bounds: Rect, _list: &mut DisplayList) {}

    /// Emits display-list scope commands immediately after this widget's children are painted.
    fn end_children_paint(&self, _bounds: Rect, _list: &mut DisplayList) {}

    /// Transforms an event before it is dispatched to this widget's children.
    fn event_for_children(&self, event: &Event) -> Event {
        event.clone()
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool;
    fn semantic(&self, bounds: Rect, children: Vec<SemanticNode>) -> SemanticNode;

    fn is_focusable(&self) -> bool {
        false
    }

    fn set_focused(&mut self, _focused: bool) {}

    /// Returns the logical IME candidate-window area for this widget, if it owns text input.
    fn ime_cursor_area(&self, _bounds: Rect) -> Option<Rect> {
        None
    }

    fn perform_action(&mut self, _action: SemanticAction) -> bool {
        false
    }

    fn set_value(&mut self, _value: &str) -> bool {
        false
    }

    fn supports_clipboard(&self) -> bool {
        false
    }

    fn clipboard_selection(&self) -> Option<String> {
        None
    }

    fn clipboard_delete_selection(&mut self) -> bool {
        false
    }

    fn clipboard_paste_text(&mut self, _text: &str) -> bool {
        false
    }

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
    node_subtree_sizes: Vec<usize>,
    focused_path: Option<Vec<usize>>,
    focused_id: Option<String>,
    clipboard: Option<Box<dyn Clipboard>>,
}

impl UiApp {
    pub fn new(root: impl Widget + 'static) -> Self {
        Self {
            root: Box::new(root),
            layout_tree: LayoutTree::new(),
            root_node: None,
            node_map: Vec::new(),
            node_subtree_sizes: Vec::new(),
            focused_path: None,
            focused_id: None,
            clipboard: None,
        }
    }

    /// Installs a platform clipboard provider for focused widgets that implement text selection.
    pub fn with_clipboard(mut self, clipboard: impl Clipboard + 'static) -> Self {
        self.set_clipboard(clipboard);
        self
    }

    /// Replaces the platform clipboard provider. Providers may fail gracefully when unavailable.
    pub fn set_clipboard(&mut self, clipboard: impl Clipboard + 'static) {
        self.clipboard = Some(Box::new(clipboard));
    }

    /// Installs a provider only when the application has not supplied one already.
    pub fn set_clipboard_if_absent(&mut self, clipboard: impl Clipboard + 'static) {
        if self.clipboard.is_none() {
            self.set_clipboard(clipboard);
        }
    }

    /// Recomputes layout for `viewport` and renders a complete [`FrameOutput`].
    pub fn render_frame(&mut self, viewport: Size) -> FrameOutput {
        self.layout_tree = LayoutTree::new();
        self.node_map.clear();
        self.node_subtree_sizes.clear();

        let root_id = build_layout_nodes(
            self.root.as_ref(),
            None,
            &mut self.layout_tree,
            &mut self.node_map,
            &mut self.node_subtree_sizes,
        );
        self.layout_tree.compute(root_id, viewport);
        self.root_node = Some(root_id);

        let focus_targets =
            collect_focus_targets(self.root.as_ref(), &self.layout_tree, &self.node_map);
        if self.focused_path.as_ref().is_some_and(|focused| {
            widget_id_at_path(self.root.as_ref(), focused) != self.focused_id.as_deref()
                || !focus_targets.iter().any(|(path, _)| path == focused)
        }) {
            self.set_focus_path(None);
        }

        let mut display_list = DisplayList::new();
        let mut cursor = 0;
        let semantic_root = paint_and_build_semantics(
            self.root.as_ref(),
            &self.layout_tree,
            &self.node_map,
            &mut cursor,
            &mut display_list,
        );
        #[cfg(debug_assertions)]
        if let Err(error) = semantic_root.validate_tree() {
            panic!("invalid semantic tree emitted by widgets: {error}");
        }

        FrameOutput {
            display_list,
            semantic_root,
        }
    }

    /// Returns the focused widget's logical IME candidate-window area, if any.
    pub fn ime_cursor_area(&self) -> Option<Rect> {
        self.root_node?;
        let mut cursor = 0;
        find_ime_cursor_area(
            self.root.as_ref(),
            &self.layout_tree,
            &self.node_map,
            &mut cursor,
        )
    }

    fn dispatch_clipboard_shortcut(&mut self, key: &KeyEvent) -> bool {
        if !key.pressed
            || key.repeat
            || key.modifiers.alt
            || !(key.modifiers.ctrl || key.modifiers.meta)
        {
            return false;
        }
        let command = match key.key.to_ascii_lowercase().as_str() {
            "c" => 'c',
            "x" => 'x',
            "v" => 'v',
            _ => return false,
        };
        let Some(path) = self.focused_path.clone() else {
            return false;
        };
        let Some(clipboard) = self.clipboard.as_mut() else {
            return false;
        };
        let Some(widget) = widget_at_path_mut(self.root.as_mut(), &path) else {
            return false;
        };
        if !widget.supports_clipboard() {
            return false;
        }
        match command {
            'c' => {
                if let Some(text) = widget.clipboard_selection() {
                    clipboard.write_text(&text);
                }
            }
            'x' => {
                if let Some(text) = widget.clipboard_selection() {
                    if clipboard.write_text(&text) {
                        widget.clipboard_delete_selection();
                    }
                }
            }
            'v' => {
                if let Some(text) = clipboard.read_text() {
                    widget.clipboard_paste_text(&text);
                }
            }
            _ => unreachable!(),
        }
        true
    }

    /// Dispatches a platform [`Event`] through the laid-out widget tree. Pointer events are
    /// offered to children in reverse paint order; pointer moves broadcast for hover updates.
    pub fn dispatch_event(&mut self, event: &Event) -> bool {
        if self.root_node.is_none() {
            return false;
        }

        if let Event::Key(key) = event {
            if self.dispatch_clipboard_shortcut(key) {
                return true;
            }
            if key.key == "Tab" && !key.modifiers.ctrl && !key.modifiers.alt && !key.modifiers.meta
            {
                if key.pressed && !key.repeat {
                    self.advance_focus(key.modifiers.shift);
                }
                return true;
            }
        }

        if let Event::PointerDown(pointer) = event {
            if pointer.button == Some(rih_core::PointerButton::Primary) {
                let target =
                    collect_focus_targets(self.root.as_ref(), &self.layout_tree, &self.node_map)
                        .into_iter()
                        .rev()
                        .find(|(_, bounds)| bounds.contains(pointer.position))
                        .map(|(path, _)| path);
                self.set_focus_path(target);
            }
        }

        dispatch_recursive(
            self.root.as_mut(),
            event,
            &self.layout_tree,
            &self.node_map,
            &self.node_subtree_sizes,
            0,
        )
    }

    /// Sets a widget value exposed by an editable control. IDs should be unique in a tree.
    pub fn set_value(&mut self, widget_id: &str, value: &str) -> bool {
        let Some(path) = find_widget_path(self.root.as_ref(), widget_id) else {
            return false;
        };
        set_widget_value_at(self.root.as_mut(), &path, value)
    }

    /// Invokes a widget action exposed by its semantic node. IDs should be unique in a tree.
    /// `Focus` is handled by the runtime; other actions are delegated to the target widget.
    pub fn perform_action(&mut self, widget_id: &str, action: SemanticAction) -> bool {
        if self.root_node.is_none() {
            return false;
        }
        let Some(path) = find_widget_path(self.root.as_ref(), widget_id) else {
            return false;
        };
        if action == SemanticAction::Focus {
            if !widget_is_focusable_at(self.root.as_ref(), &path) {
                return false;
            }
            self.set_focus_path(Some(path));
            true
        } else {
            perform_widget_action_at(self.root.as_mut(), &path, action)
        }
    }

    fn advance_focus(&mut self, reverse: bool) {
        let targets = collect_focus_targets(self.root.as_ref(), &self.layout_tree, &self.node_map);
        if targets.is_empty() {
            self.set_focus_path(None);
            return;
        }

        let current = self
            .focused_path
            .as_ref()
            .and_then(|focused| targets.iter().position(|(path, _)| path == focused));
        let next = match (current, reverse) {
            (Some(index), false) => (index + 1) % targets.len(),
            (Some(index), true) => (index + targets.len() - 1) % targets.len(),
            (None, false) => 0,
            (None, true) => targets.len() - 1,
        };
        self.set_focus_path(Some(targets[next].0.clone()));
    }

    fn set_focus_path(&mut self, target: Option<Vec<usize>>) {
        let target_id = target
            .as_deref()
            .and_then(|path| widget_id_at_path(self.root.as_ref(), path))
            .map(str::to_owned);
        apply_focus_path(self.root.as_mut(), &mut Vec::new(), target.as_deref());
        self.focused_path = target;
        self.focused_id = target_id;
    }
}

fn find_widget_path(root: &dyn Widget, target_id: &str) -> Option<Vec<usize>> {
    fn find(widget: &dyn Widget, target_id: &str, path: &mut Vec<usize>) -> Option<Vec<usize>> {
        if widget.id() == target_id {
            return Some(path.clone());
        }
        for (index, child) in widget.children().iter().enumerate() {
            path.push(index);
            if let Some(found) = find(child.as_ref(), target_id, path) {
                return Some(found);
            }
            path.pop();
        }
        None
    }
    find(root, target_id, &mut Vec::new())
}

fn widget_id_at_path<'a>(root: &'a dyn Widget, path: &[usize]) -> Option<&'a str> {
    let Some((&index, remainder)) = path.split_first() else {
        return Some(root.id());
    };
    root.children()
        .get(index)
        .and_then(|child| widget_id_at_path(child.as_ref(), remainder))
}

fn widget_is_focusable_at(root: &dyn Widget, path: &[usize]) -> bool {
    let Some((&index, remainder)) = path.split_first() else {
        return root.is_focusable();
    };
    root.children()
        .get(index)
        .is_some_and(|child| widget_is_focusable_at(child.as_ref(), remainder))
}

fn set_widget_value_at(root: &mut dyn Widget, path: &[usize], value: &str) -> bool {
    let Some((&index, remainder)) = path.split_first() else {
        return root.set_value(value);
    };
    root.children_mut()
        .get_mut(index)
        .is_some_and(|child| set_widget_value_at(child.as_mut(), remainder, value))
}

fn perform_widget_action_at(root: &mut dyn Widget, path: &[usize], action: SemanticAction) -> bool {
    let Some((&index, remainder)) = path.split_first() else {
        return root.perform_action(action);
    };
    root.children_mut()
        .get_mut(index)
        .is_some_and(|child| perform_widget_action_at(child.as_mut(), remainder, action))
}

fn collect_focus_targets(
    root: &dyn Widget,
    tree: &LayoutTree,
    node_map: &[NodeId],
) -> Vec<(Vec<usize>, Rect)> {
    let mut targets = Vec::new();
    let mut cursor = 0;
    collect_focus_targets_recursive(
        root,
        tree,
        node_map,
        &mut cursor,
        &mut Vec::new(),
        &mut targets,
    );
    targets
}

fn collect_focus_targets_recursive(
    widget: &dyn Widget,
    tree: &LayoutTree,
    node_map: &[NodeId],
    cursor: &mut usize,
    path: &mut Vec<usize>,
    targets: &mut Vec<(Vec<usize>, Rect)>,
) {
    let node_index = *cursor;
    *cursor += 1;
    if widget.is_focusable() {
        targets.push((path.clone(), tree.layout(node_map[node_index])));
    }
    for (index, child) in widget.children().iter().enumerate() {
        path.push(index);
        collect_focus_targets_recursive(child.as_ref(), tree, node_map, cursor, path, targets);
        path.pop();
    }
}

fn apply_focus_path(widget: &mut dyn Widget, path: &mut Vec<usize>, target: Option<&[usize]>) {
    widget.set_focused(target == Some(path.as_slice()));
    for (index, child) in widget.children_mut().iter_mut().enumerate() {
        path.push(index);
        apply_focus_path(child.as_mut(), path, target);
        path.pop();
    }
}

fn build_layout_nodes(
    widget: &dyn Widget,
    style_override: Option<LayoutStyle>,
    tree: &mut LayoutTree,
    node_map: &mut Vec<NodeId>,
    subtree_sizes: &mut Vec<usize>,
) -> NodeId {
    let my_index = node_map.len();
    node_map.push(NodeId(0));
    subtree_sizes.push(0);

    let mut child_ids = Vec::with_capacity(widget.children().len());
    for (index, child) in widget.children().iter().enumerate() {
        child_ids.push(build_layout_nodes(
            child.as_ref(),
            Some(widget.child_layout_style(index, child.layout_style())),
            tree,
            node_map,
            subtree_sizes,
        ));
    }

    let style = style_override.unwrap_or_else(|| widget.layout_style());
    let id = tree.new_with_children(style, child_ids);
    node_map[my_index] = id;
    subtree_sizes[my_index] = node_map.len() - my_index;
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
    widget.begin_children_paint(bounds, list);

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

    widget.end_children_paint(bounds, list);
    widget.semantic(bounds, child_semantics)
}

fn widget_at_path_mut<'a>(
    widget: &'a mut dyn Widget,
    path: &[usize],
) -> Option<&'a mut dyn Widget> {
    let Some((&index, remaining)) = path.split_first() else {
        return Some(widget);
    };
    let child = widget.children_mut().get_mut(index)?;
    widget_at_path_mut(child.as_mut(), remaining)
}

fn find_ime_cursor_area(
    widget: &dyn Widget,
    tree: &LayoutTree,
    node_map: &[NodeId],
    cursor: &mut usize,
) -> Option<Rect> {
    let node_index = *cursor;
    *cursor += 1;
    let bounds = tree.layout(node_map[node_index]);
    if let Some(area) = widget.ime_cursor_area(bounds) {
        return Some(area);
    }
    for child in widget.children() {
        if let Some(area) = find_ime_cursor_area(child.as_ref(), tree, node_map, cursor) {
            return Some(area);
        }
    }
    None
}

fn dispatch_recursive(
    widget: &mut dyn Widget,
    event: &Event,
    tree: &LayoutTree,
    node_map: &[NodeId],
    subtree_sizes: &[usize],
    node_index: usize,
) -> bool {
    let bounds = tree.layout(node_map[node_index]);
    let mut next = node_index + 1;
    let child_starts = widget
        .children()
        .iter()
        .map(|_| {
            let start = next;
            next += subtree_sizes[start];
            start
        })
        .collect::<Vec<_>>();

    let broadcast = matches!(
        event,
        Event::PointerMove(_)
            | Event::PointerLeave { .. }
            | Event::FocusChanged(_)
            | Event::Resized(_)
    );
    let mut handled = false;
    let child_event = widget.event_for_children(event);
    for index in (0..child_starts.len()).rev() {
        if dispatch_recursive(
            widget.children_mut()[index].as_mut(),
            &child_event,
            tree,
            node_map,
            subtree_sizes,
            child_starts[index],
        ) {
            handled = true;
            if !broadcast {
                return true;
            }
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
    use rih_core::{
        Color, KeyEvent, Modifiers, Point, PointerButton, PointerEvent, PointerKind, Signal,
    };
    use rih_layout::{Edges, FlexDirection};
    use rih_render::{rasterize, DrawCommand, Framebuffer, SemanticAction, SemanticRole};
    use std::cell::RefCell;
    use std::rc::Rc;

    struct MemoryClipboard {
        text: Rc<RefCell<String>>,
        writable: bool,
    }

    impl Clipboard for MemoryClipboard {
        fn read_text(&mut self) -> Option<String> {
            Some(self.text.borrow().clone())
        }

        fn write_text(&mut self, text: &str) -> bool {
            if !self.writable {
                return false;
            }
            *self.text.borrow_mut() = text.to_owned();
            true
        }
    }

    fn shortcut(key: &str, modifiers: Modifiers) -> Event {
        Event::Key(KeyEvent {
            key: key.into(),
            pressed: true,
            repeat: false,
            modifiers,
        })
    }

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
        frame.semantic_root.validate_tree().unwrap();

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

    #[test]
    fn custom_canvas_can_supply_an_optional_accessible_label() {
        let root = Container::new("root")
            .with_child(
                CustomCanvas::new("revenue-chart", LayoutStyle::default(), |_, _| {})
                    .with_accessible_label("Quarterly revenue chart")
                    .with_accessible_description("Revenue grew steadily across all four quarters."),
            )
            .with_child(CustomCanvas::new(
                "decoration",
                LayoutStyle::default(),
                |_, _| {},
            ));
        let mut app = UiApp::new(root);
        let frame = app.render_frame(Size::new(320.0, 200.0));

        let semantics = &frame.semantic_root.children;
        assert_eq!(semantics[0].role, SemanticRole::Canvas);
        assert_eq!(
            semantics[0].label.as_deref(),
            Some("Quarterly revenue chart")
        );
        assert_eq!(
            semantics[0].description.as_deref(),
            Some("Revenue grew steadily across all four quarters.")
        );
        assert_eq!(semantics[1].role, SemanticRole::Canvas);
        assert_eq!(semantics[1].label, None);
    }

    #[test]
    fn container_can_name_and_describe_an_accessible_group() {
        let root = Container::new("root").with_child(
            Container::new("toolbar")
                .with_accessible_label("Document actions")
                .with_accessible_description("Actions for saving and sharing this document.")
                .with_child(Text::new("toolbar-title", "Actions")),
        );
        let mut app = UiApp::new(root);
        let frame = app.render_frame(Size::new(320.0, 100.0));

        let group = &frame.semantic_root.children[0];
        assert_eq!(group.role, SemanticRole::Container);
        assert_eq!(group.label.as_deref(), Some("Document actions"));
        assert_eq!(
            group.description.as_deref(),
            Some("Actions for saving and sharing this document.")
        );
        assert_eq!(group.children.len(), 1);
    }

    #[test]
    fn semantic_focus_and_click_actions_are_operable() {
        let activated = Signal::new(false);
        let activated_clone = activated.clone();
        let root = Container::new("root").with_child(
            Button::new("action_button", "Run")
                .on_click(move || {
                    activated_clone.set(true);
                })
                .with_accessible_description("Runs the selected action."),
        );
        let mut app = UiApp::new(root);
        let initial = app.render_frame(Size::new(160.0, 60.0));
        assert_eq!(
            initial.semantic_root.children[0].description.as_deref(),
            Some("Runs the selected action.")
        );

        assert!(app.perform_action("action_button", SemanticAction::Focus));
        let focused = app.render_frame(Size::new(160.0, 60.0));
        assert!(focused.semantic_root.children[0].focused);
        assert!(app.perform_action("action_button", SemanticAction::Click));
        assert!(activated.get());
        assert!(!app.perform_action("missing", SemanticAction::Click));
        assert!(!app.perform_action("root", SemanticAction::Focus));
    }

    #[test]
    fn text_field_edits_ime_input_and_supports_semantic_value_updates() {
        let root = Container::new("root")
            .with_child(TextField::new("search", "").with_placeholder("Search"));
        let mut app = UiApp::new(root);
        assert!(app.set_value("search", "temporary"));
        assert!(app.set_value("search", ""));
        let initial = app.render_frame(Size::new(300.0, 60.0));
        assert_eq!(
            initial.semantic_root.children[0].role,
            SemanticRole::TextInput
        );
        assert!(app.ime_cursor_area().is_none());
        assert!(app.perform_action("search", SemanticAction::Focus));
        let initial_caret = app
            .ime_cursor_area()
            .expect("focused TextField exposes an IME caret");
        assert_eq!(initial_caret.size.width, 1.0);
        assert!(app.dispatch_event(&Event::ImePreedit("नम".into())));
        let composing = app.render_frame(Size::new(300.0, 60.0));
        assert_eq!(
            composing.semantic_root.children[0].value.as_deref(),
            Some("")
        );
        assert!(composing
            .display_list
            .commands()
            .iter()
            .any(|command| matches!(
                command,
                DrawCommand::DrawText { text, .. } if text == "नम"
            )));
        assert!(app.dispatch_event(&Event::TextInput("हैलो 🌏".into())));
        let edited = app.render_frame(Size::new(300.0, 60.0));
        let edited_caret = app
            .ime_cursor_area()
            .expect("focused TextField keeps its IME caret");
        assert!(edited_caret.origin.x > initial_caret.origin.x);
        assert_eq!(
            edited.semantic_root.children[0].value.as_deref(),
            Some("हैलो 🌏")
        );
        assert!(edited.semantic_root.children[0].focused);

        assert!(app.set_value("search", "replacement"));
        let updated = app.render_frame(Size::new(300.0, 60.0));
        assert_eq!(
            updated.semantic_root.children[0].value.as_deref(),
            Some("replacement")
        );
        assert!(!app.set_value("missing", "value"));
    }

    #[test]
    fn clipboard_shortcuts_copy_cut_paste_and_obey_failed_writes() {
        let text = Rc::new(RefCell::new(String::new()));
        let clipboard = MemoryClipboard {
            text: Rc::clone(&text),
            writable: true,
        };
        let root = Container::new("root").with_child(TextField::new("edit", "a🌏"));
        let mut app = UiApp::new(root).with_clipboard(clipboard);
        app.render_frame(Size::new(240.0, 60.0));
        assert!(app.perform_action("edit", SemanticAction::Focus));
        let command = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        assert!(app.dispatch_event(&shortcut("a", command)));
        assert!(app.dispatch_event(&shortcut("c", command)));
        assert_eq!(&*text.borrow(), "a🌏");
        assert!(app.dispatch_event(&shortcut("x", command)));
        assert_eq!(
            app.render_frame(Size::new(240.0, 60.0))
                .semantic_root
                .children[0]
                .value
                .as_deref(),
            Some("")
        );

        *text.borrow_mut() = "pasted\nline".into();
        assert!(app.dispatch_event(&shortcut("v", command)));
        assert_eq!(
            app.render_frame(Size::new(240.0, 60.0))
                .semantic_root
                .children[0]
                .value
                .as_deref(),
            Some("pastedline")
        );
        assert!(app.dispatch_event(&shortcut("z", command)));
        assert_eq!(
            app.render_frame(Size::new(240.0, 60.0))
                .semantic_root
                .children[0]
                .value
                .as_deref(),
            Some("")
        );
        assert!(app.dispatch_event(&shortcut("y", command)));
        assert_eq!(
            app.render_frame(Size::new(240.0, 60.0))
                .semantic_root
                .children[0]
                .value
                .as_deref(),
            Some("pastedline")
        );

        let failing_text = Rc::new(RefCell::new(String::new()));
        let root = Container::new("root").with_child(TextField::new("edit", "keep"));
        let mut app = UiApp::new(root).with_clipboard(MemoryClipboard {
            text: failing_text,
            writable: false,
        });
        app.render_frame(Size::new(240.0, 60.0));
        app.perform_action("edit", SemanticAction::Focus);
        app.dispatch_event(&shortcut("a", command));
        assert!(app.dispatch_event(&shortcut("x", command)));
        assert_eq!(
            app.render_frame(Size::new(240.0, 60.0))
                .semantic_root
                .children[0]
                .value
                .as_deref(),
            Some("keep")
        );
    }

    #[test]
    fn text_field_mouse_drag_selects_text_for_replacement() {
        let root = Container::new("root").with_child(TextField::new("editor", "abcd"));
        let mut app = UiApp::new(root);
        app.render_frame(Size::new(300.0, 60.0));
        let pointer = |x, button| PointerEvent {
            id: 42,
            kind: PointerKind::Mouse,
            position: Point::new(x, 15.0),
            button,
            modifiers: Modifiers::default(),
        };

        assert!(app.dispatch_event(&Event::PointerDown(pointer(
            16.0,
            Some(PointerButton::Primary),
        ))));
        assert!(app.dispatch_event(&Event::PointerMove(pointer(28.0, None))));
        assert!(app.dispatch_event(&Event::PointerUp(pointer(
            28.0,
            Some(PointerButton::Primary),
        ))));
        assert!(app.dispatch_event(&Event::TextInput("X".into())));
        let edited = app.render_frame(Size::new(300.0, 60.0));
        assert_eq!(
            edited.semantic_root.children[0].value.as_deref(),
            Some("aXd")
        );
    }

    #[test]
    fn overlapping_pointer_events_only_reach_the_topmost_child() {
        let first_clicked = Signal::new(false);
        let second_clicked = Signal::new(false);
        let first_signal = first_clicked.clone();
        let second_signal = second_clicked.clone();
        let first = Button::new("first", "First").on_click(move || first_signal.set(true));
        let mut second = Button::new("second", "Second").on_click(move || second_signal.set(true));
        second.style.margin.left = -120.0;
        let root = Container::new("root").with_child(first).with_child(second);
        let mut app = UiApp::new(root);
        app.render_frame(Size::new(200.0, 60.0));

        for event in [
            Event::PointerDown(PointerEvent {
                id: 4,
                kind: PointerKind::Mouse,
                position: Point::new(10.0, 10.0),
                button: Some(PointerButton::Primary),
                modifiers: Modifiers::default(),
            }),
            Event::PointerUp(PointerEvent {
                id: 4,
                kind: PointerKind::Mouse,
                position: Point::new(10.0, 10.0),
                button: Some(PointerButton::Primary),
                modifiers: Modifiers::default(),
            }),
        ] {
            assert!(app.dispatch_event(&event));
        }

        assert!(!first_clicked.get());
        assert!(second_clicked.get());
    }

    #[test]
    fn window_focus_loss_clears_pressed_button_state() {
        let clicked = Signal::new(false);
        let clicked_clone = clicked.clone();
        let root = Container::new("root").with_child(
            Button::new("button", "Release on focus loss").on_click(move || {
                clicked_clone.set(true);
            }),
        );
        let mut app = UiApp::new(root);
        app.render_frame(Size::new(180.0, 60.0));
        let pointer = PointerEvent {
            id: 10,
            kind: PointerKind::Mouse,
            position: Point::new(8.0, 8.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        };

        assert!(app.dispatch_event(&Event::PointerDown(pointer)));
        assert!(!app.dispatch_event(&Event::FocusChanged(false)));
        assert!(!app.dispatch_event(&Event::PointerUp(pointer)));
        assert!(!clicked.get());
    }

    #[test]
    fn unrelated_button_release_does_not_finish_primary_press() {
        let clicked = Signal::new(false);
        let clicked_clone = clicked.clone();
        let root = Container::new("root").with_child(
            Button::new("button", "Primary only").on_click(move || {
                clicked_clone.set(true);
            }),
        );
        let mut app = UiApp::new(root);
        app.render_frame(Size::new(160.0, 60.0));
        let primary_down = PointerEvent {
            id: 2,
            kind: PointerKind::Mouse,
            position: Point::new(8.0, 8.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        };
        let secondary_up = PointerEvent {
            button: Some(PointerButton::Secondary),
            ..primary_down
        };
        let primary_up = PointerEvent {
            button: Some(PointerButton::Primary),
            ..primary_down
        };

        assert!(app.dispatch_event(&Event::PointerDown(primary_down)));
        assert!(!app.dispatch_event(&Event::PointerUp(secondary_up)));
        assert!(!clicked.get());
        assert!(app.dispatch_event(&Event::PointerUp(primary_up)));
        assert!(clicked.get());
    }

    #[test]
    fn canceled_pointer_press_does_not_activate_button() {
        let clicked = Signal::new(false);
        let clicked_clone = clicked.clone();
        let root = Container::new("root").with_child(
            Button::new("button", "Cancel me").on_click(move || clicked_clone.set(true)),
        );
        let mut app = UiApp::new(root);
        app.render_frame(Size::new(160.0, 60.0));
        let pointer = PointerEvent {
            id: 9,
            kind: PointerKind::Touch,
            position: Point::new(8.0, 8.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        };

        assert!(app.dispatch_event(&Event::PointerDown(pointer)));
        assert!(app.dispatch_event(&Event::PointerCancel(pointer)));
        assert!(!app.dispatch_event(&Event::PointerUp(pointer)));
        assert!(!clicked.get());
    }

    #[test]
    fn tab_focus_and_keyboard_activation_work_through_the_ui_tree() {
        let activated = Signal::new(false);
        let activated_clone = activated.clone();
        let root = Container::new("root")
            .with_child(Button::new("first", "First").on_click(move || {
                activated_clone.set(true);
            }))
            .with_child(Button::new("second", "Second"));
        let mut app = UiApp::new(root);

        let initial = app.render_frame(Size::new(300.0, 60.0));
        assert!(!initial.semantic_root.children[0].focused);
        assert!(!initial.semantic_root.children[1].focused);

        let tab = Event::Key(KeyEvent {
            key: "Tab".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(app.dispatch_event(&tab));
        let focused = app.render_frame(Size::new(300.0, 60.0));
        assert!(focused.semantic_root.children[0].focused);
        assert!(!focused.semantic_root.children[1].focused);
        assert!(focused
            .display_list
            .commands()
            .iter()
            .any(|command| matches!(
                command,
                DrawCommand::FillRect {
                    border: Some(_),
                    ..
                }
            )));
        assert!(focused.semantic_root.children[0]
            .actions
            .contains(&SemanticAction::Focus));

        for pressed in [true, false] {
            let enter = Event::Key(KeyEvent {
                key: "Enter".into(),
                pressed,
                repeat: false,
                modifiers: Modifiers::default(),
            });
            assert!(app.dispatch_event(&enter));
        }
        assert!(activated.get());

        let shift_tab = Event::Key(KeyEvent {
            key: "Tab".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        });
        assert!(app.dispatch_event(&shift_tab));
        let wrapped = app.render_frame(Size::new(300.0, 60.0));
        assert!(wrapped.semantic_root.children[1].focused);
    }

    #[test]
    fn rebuilding_after_focus_replacement_does_not_transfer_focus_by_slot() {
        let root = Container::new("root").with_child(Button::new("before", "Before"));
        let mut app = UiApp::new(root);
        app.render_frame(Size::new(200.0, 60.0));
        let tab = Event::Key(KeyEvent {
            key: "Tab".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(app.dispatch_event(&tab));
        assert!(
            app.render_frame(Size::new(200.0, 60.0))
                .semantic_root
                .children[0]
                .focused
        );

        app.root.children_mut()[0] = Box::new(Button::new("after", "After"));
        let rebuilt = app.render_frame(Size::new(200.0, 60.0));

        assert!(!rebuilt.semantic_root.children[0].focused);
    }
}

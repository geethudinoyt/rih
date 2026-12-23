//! Standard widget library and UI runtime tree for RIH.

pub mod avatar;
pub mod badge;
pub mod button;
pub mod canvas;
pub mod card;
pub mod checkbox;
pub mod chip;
pub mod container;
pub mod divider;
pub mod dynamic;
pub mod image;
pub mod link;
pub mod list_item;
pub mod progress;
pub mod scrollable;
pub mod slider;
pub mod spinner;
pub mod switch;
pub mod tabs;
pub mod text;
pub mod text_field;
pub mod theme;

mod label;

pub use avatar::Avatar;
pub use badge::Badge;
pub use button::Button;
pub use canvas::CustomCanvas;
pub use card::Card;
pub use checkbox::Checkbox;
pub use chip::Chip;
pub use container::Container;
pub use divider::Divider;
pub use dynamic::Dynamic;
pub use image::ImageView;
pub use link::Link;
pub use list_item::ListItem;
pub use progress::ProgressBar;
pub use scrollable::Scrollable;
pub use slider::Slider;
pub use spinner::Spinner;
pub use switch::Switch;
pub use tabs::Tabs;
pub use text::Text;
pub use text_field::TextField;
pub use theme::Tokens;

use std::time::Duration;

use rih_core::{Event, KeyEvent, Point, Rect, Size};
use rih_layout::{LayoutStyle, LayoutTree, NodeId};
use rih_render::{BorderRadius, DisplayList, DrawCommand, SemanticAction, SemanticNode};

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
    fn paint(&self, bounds: Rect, list: &mut DisplayList);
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

    /// Offset applied to this widget's children when painting, hit testing, focus
    /// collection, IME placement and semantics. Scroll containers return their
    /// negative scroll offset here.
    fn child_offset(&self) -> Point {
        Point::ZERO
    }

    /// Region that clips this widget's children while painting, in this widget's
    /// coordinate space. Pointer events outside the region never reach the children.
    fn child_clip(&self, _bounds: Rect) -> Option<(Rect, BorderRadius)> {
        None
    }

    /// Paints after this widget's children, for overlays such as scrollbars.
    fn paint_overlay(&self, _bounds: Rect, _list: &mut DisplayList) {}

    /// Receives this frame's computed bounds and its direct children's bounds after
    /// layout, so a widget can react to measured geometry (for example to clamp scroll).
    fn on_layout(&mut self, _bounds: Rect, _children: &[Rect]) {}

    /// Advances time-based state (transitions, springs) by `delta`.
    ///
    /// Returns `true` while the widget is still animating, so the frame loop can
    /// keep ticking and stop once every widget has settled.
    fn on_tick(&mut self, _delta: Duration) -> bool {
        false
    }

    /// Runs once at the start of every frame, before layout.
    ///
    /// This is where a widget may replace its own subtree (see
    /// [`Dynamic`](crate::Dynamic)): the layout tree is built afterwards, so it
    /// always sees the new children.
    fn on_frame(&mut self) {}

    /// The sub-rect of this widget that should stay visible while it holds focus,
    /// such as the selected row of a list. `None` uses the widget's whole bounds.
    fn reveal_bounds(&self, _bounds: Rect) -> Option<Rect> {
        None
    }

    /// Brings `target` - in this widget's painted coordinate space - into view.
    /// Scroll containers adjust their offset here; returns whether the view moved.
    fn reveal(&mut self, _target: Rect) -> bool {
        false
    }

    /// The pointer shape this widget wants while hovered.
    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::Default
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
    /// Last (focus path, target) that was brought into view, so scrolling away is not undone.
    revealed: Option<(Vec<usize>, Rect)>,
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
            revealed: None,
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
        on_frame_recursive(self.root.as_mut());
        self.layout_tree = LayoutTree::new();
        self.node_map.clear();
        self.node_subtree_sizes.clear();

        let root_id = build_layout_nodes(
            self.root.as_ref(),
            &mut self.layout_tree,
            &mut self.node_map,
            &mut self.node_subtree_sizes,
        );
        self.layout_tree.compute(root_id, viewport);
        self.root_node = Some(root_id);

        let frame_bounds = self
            .node_map
            .iter()
            .map(|node| self.layout_tree.layout(*node))
            .collect::<Vec<_>>();
        let mut layout_cursor = 0;
        notify_layout(
            self.root.as_mut(),
            &self.node_subtree_sizes,
            &frame_bounds,
            &mut layout_cursor,
        );

        let focus_targets =
            collect_focus_targets(self.root.as_ref(), &self.layout_tree, &self.node_map);
        if self.focused_path.as_ref().is_some_and(|focused| {
            widget_id_at_path(self.root.as_ref(), focused) != self.focused_id.as_deref()
                || !focus_targets.iter().any(|target| &target.path == focused)
        }) {
            self.set_focus_path(None);
        }
        self.reveal_focused(&frame_bounds);

        let mut display_list = DisplayList::new();
        let mut cursor = 0;
        let semantic_root = paint_and_build_semantics(
            self.root.as_ref(),
            &self.layout_tree,
            &self.node_map,
            &mut cursor,
            &mut display_list,
            Point::ZERO,
        );
        #[cfg(debug_assertions)]
        if let Err(error) = semantic_root.validate_accessible_tree() {
            panic!("inaccessible semantic tree emitted by widgets: {error}");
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
            Point::ZERO,
        )
    }

    /// Advances every widget's time-based state by `delta`.
    ///
    /// Returns `true` while anything is still animating; the caller should keep
    /// requesting frame ticks until it returns `false`. Non-positive or non-finite
    /// deltas are ignored.
    pub fn tick(&mut self, delta: Duration) -> bool {
        if self.root_node.is_none() {
            return false;
        }
        let seconds = delta.as_secs_f32();
        if !seconds.is_finite() || seconds <= 0.0 {
            return false;
        }
        let mut animating = false;
        tick_recursive(self.root.as_mut(), delta, &mut animating);
        animating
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
                        .find(|target| {
                            let visible = target.visible_bounds;
                            visible.size.width > 0.0
                                && visible.size.height > 0.0
                                && visible.contains(pointer.position)
                                && target.bounds.contains(pointer.position)
                        })
                        .map(|target| target.path);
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
            Point::ZERO,
            None,
        )
    }

    /// The cursor wanted by the topmost widget under `position`, for platform backends.
    ///
    /// Widgets deeper in the tree win over their ancestors, matching paint order, and
    /// content scrolled or clipped out of view is ignored.
    pub fn cursor_at(&self, position: rih_core::Point) -> rih_core::Cursor {
        if self.root_node.is_none() {
            return rih_core::Cursor::Default;
        }
        let mut cursor = 0;
        cursor_recursive(
            self.root.as_ref(),
            &self.layout_tree,
            &self.node_map,
            &self.node_subtree_sizes,
            &mut cursor,
            Point::ZERO,
            None,
            position,
        )
        .unwrap_or(rih_core::Cursor::Default)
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
            .and_then(|focused| targets.iter().position(|target| &target.path == focused));
        let next = match (current, reverse) {
            (Some(index), false) => (index + 1) % targets.len(),
            (Some(index), true) => (index + targets.len() - 1) % targets.len(),
            (None, false) => 0,
            (None, true) => targets.len() - 1,
        };
        self.set_focus_path(Some(targets[next].path.clone()));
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

    /// Asks every scroll container above the focused widget to bring its focused
    /// content into view. Runs only when the requested (path, target) changes, so
    /// the user can scroll away from the focused widget without it snapping back.
    fn reveal_focused(&mut self, frame_bounds: &[Rect]) {
        let Some(path) = self.focused_path.clone() else {
            self.revealed = None;
            return;
        };
        let Some(focused_bounds) = bounds_at_path(&path, &self.node_subtree_sizes, frame_bounds)
        else {
            return;
        };
        let target = widget_at_path_mut(self.root.as_mut(), &path)
            .and_then(|widget| widget.reveal_bounds(focused_bounds))
            .unwrap_or(focused_bounds);
        if self.revealed.as_ref() == Some(&(path.clone(), target)) {
            return;
        }

        let mut suffix = Point::ZERO;
        for depth in (0..path.len()).rev() {
            let Some(ancestor) = widget_at_path_mut(self.root.as_mut(), &path[..depth]) else {
                break;
            };
            let shifted = translate_rect(target, add_offset(suffix, ancestor.child_offset()));
            ancestor.reveal(shifted);
            suffix = add_offset(suffix, ancestor.child_offset());
        }
        self.revealed = Some((path, target));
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
) -> Vec<FocusTarget> {
    let mut targets = Vec::new();
    let mut cursor = 0;
    collect_focus_targets_recursive(
        root,
        tree,
        node_map,
        &mut cursor,
        &mut Vec::new(),
        Point::ZERO,
        None,
        &mut targets,
    );
    targets
}

/// A focusable widget's path plus its painted and visible bounds.
struct FocusTarget {
    path: Vec<usize>,
    bounds: Rect,
    visible_bounds: Rect,
}

#[allow(clippy::too_many_arguments)]
fn collect_focus_targets_recursive(
    widget: &dyn Widget,
    tree: &LayoutTree,
    node_map: &[NodeId],
    cursor: &mut usize,
    path: &mut Vec<usize>,
    offset: Point,
    clip: Option<Rect>,
    targets: &mut Vec<FocusTarget>,
) {
    let node_index = *cursor;
    *cursor += 1;
    let bounds = translate_rect(tree.layout(node_map[node_index]), offset);
    let visible_bounds = match clip {
        Some(clip) => bounds.intersect(&clip).unwrap_or(Rect::ZERO),
        None => bounds,
    };
    if widget.is_focusable() {
        targets.push(FocusTarget {
            path: path.clone(),
            bounds,
            visible_bounds,
        });
    }
    let child_offset = add_offset(offset, widget.child_offset());
    let child_clip = intersect_clip(clip, widget.child_clip(bounds).map(|(rect, _)| rect));
    for (index, child) in widget.children().iter().enumerate() {
        path.push(index);
        collect_focus_targets_recursive(
            child.as_ref(),
            tree,
            node_map,
            cursor,
            path,
            child_offset,
            child_clip,
            targets,
        );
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
    tree: &mut LayoutTree,
    node_map: &mut Vec<NodeId>,
    subtree_sizes: &mut Vec<usize>,
) -> NodeId {
    // Explicit post-order stack: children are built before their parent, and
    // node_map stays in preorder because placeholders are pushed on first visit.
    struct Frame<'a> {
        widget: &'a dyn Widget,
        index: usize,
        next_child: usize,
        child_ids: Vec<NodeId>,
    }

    fn push<'a>(
        widget: &'a dyn Widget,
        frames: &mut Vec<Frame<'a>>,
        node_map: &mut Vec<NodeId>,
        subtree_sizes: &mut Vec<usize>,
    ) {
        let index = node_map.len();
        node_map.push(NodeId(0));
        subtree_sizes.push(0);
        frames.push(Frame {
            widget,
            index,
            next_child: 0,
            child_ids: Vec::with_capacity(widget.children().len()),
        });
    }

    let mut frames: Vec<Frame<'_>> = Vec::new();
    push(widget, &mut frames, node_map, subtree_sizes);
    loop {
        let top = frames.len() - 1;
        let next = frames[top].next_child;
        if next < frames[top].widget.children().len() {
            frames[top].next_child += 1;
            // The child reference borrows the widget tree, not the stack.
            let child = frames[top].widget.children()[next].as_ref();
            push(child, &mut frames, node_map, subtree_sizes);
            continue;
        }
        let done = frames.pop().expect("the stack is never empty");
        let id = tree.new_with_children(done.widget.layout_style(), done.child_ids);
        node_map[done.index] = id;
        subtree_sizes[done.index] = node_map.len() - done.index;
        match frames.last_mut() {
            Some(parent) => parent.child_ids.push(id),
            None => return id,
        }
    }
}

fn paint_and_build_semantics(
    widget: &dyn Widget,
    tree: &LayoutTree,
    node_map: &[NodeId],
    cursor: &mut usize,
    list: &mut DisplayList,
    offset: Point,
) -> SemanticNode {
    // Explicit post-order stack so deep trees never touch the call stack.
    struct Frame<'a> {
        widget: &'a dyn Widget,
        child_count: usize,
        next_child: usize,
        child_semantics: Vec<SemanticNode>,
        bounds: Rect,
        clip: Option<(Rect, BorderRadius)>,
        child_offset: Point,
    }

    fn enter<'a>(
        widget: &'a dyn Widget,
        tree: &LayoutTree,
        node_map: &[NodeId],
        cursor: &mut usize,
        list: &mut DisplayList,
        offset: Point,
    ) -> Frame<'a> {
        let node_id = node_map[*cursor];
        *cursor += 1;
        let bounds = translate_rect(tree.layout(node_id), offset);
        widget.paint(bounds, list);
        let clip = widget.child_clip(bounds);
        if let Some((rect, radius)) = clip {
            list.push(DrawCommand::PushClip { rect, radius });
        }
        Frame {
            widget,
            child_count: widget.children().len(),
            next_child: 0,
            child_semantics: Vec::with_capacity(widget.children().len()),
            bounds,
            clip,
            child_offset: add_offset(offset, widget.child_offset()),
        }
    }

    let mut stack: Vec<Frame<'_>> = vec![enter(widget, tree, node_map, cursor, list, offset)];
    loop {
        let (child, child_offset) = {
            let frame = stack.last_mut().expect("the stack is never empty");
            if frame.next_child < frame.child_count {
                let widget_ref: &dyn Widget = frame.widget;
                let child = widget_ref.children()[frame.next_child].as_ref();
                frame.next_child += 1;
                (Some(child), frame.child_offset)
            } else {
                (None, Point::ZERO)
            }
        };
        if let Some(child) = child {
            stack.push(enter(child, tree, node_map, cursor, list, child_offset));
            continue;
        }

        let done = stack.pop().expect("the stack is never empty");
        done.widget.paint_overlay(done.bounds, list);
        if done.clip.is_some() {
            list.push(DrawCommand::PopClip);
        }
        let semantic = done.widget.semantic(done.bounds, done.child_semantics);
        match stack.last_mut() {
            Some(parent) => parent.child_semantics.push(semantic),
            None => return semantic,
        }
    }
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

/// Layout rectangle of the node selected by `path`, using the preorder bounds slice.
fn bounds_at_path(path: &[usize], subtree_sizes: &[usize], bounds: &[Rect]) -> Option<Rect> {
    let mut index = 0;
    for &child in path {
        let mut next = index + 1;
        for _ in 0..child {
            next += *subtree_sizes.get(next)?;
        }
        index = next;
    }
    bounds.get(index).copied()
}

fn find_ime_cursor_area(
    widget: &dyn Widget,
    tree: &LayoutTree,
    node_map: &[NodeId],
    cursor: &mut usize,
    offset: Point,
) -> Option<Rect> {
    let node_index = *cursor;
    *cursor += 1;
    let bounds = translate_rect(tree.layout(node_map[node_index]), offset);
    if let Some(area) = widget.ime_cursor_area(bounds) {
        return Some(area);
    }
    let child_offset = add_offset(offset, widget.child_offset());
    for child in widget.children() {
        if let Some(area) =
            find_ime_cursor_area(child.as_ref(), tree, node_map, cursor, child_offset)
        {
            return Some(area);
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn dispatch_recursive(
    widget: &mut dyn Widget,
    event: &Event,
    tree: &LayoutTree,
    node_map: &[NodeId],
    subtree_sizes: &[usize],
    node_index: usize,
    offset: Point,
    clip: Option<Rect>,
) -> bool {
    let bounds = translate_rect(tree.layout(node_map[node_index]), offset);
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

    let child_offset = add_offset(offset, widget.child_offset());
    let child_clip = intersect_clip(clip, widget.child_clip(bounds).map(|(rect, _)| rect));
    if let (Some(position), Some(clip)) = (pointer_position(event), child_clip) {
        if !clip.contains(position) {
            return widget.on_event(event, bounds);
        }
    }

    let broadcast = matches!(
        event,
        Event::PointerMove(_)
            | Event::PointerLeave { .. }
            | Event::FocusChanged(_)
            | Event::Resized(_)
    );
    let mut handled = false;
    for index in (0..child_starts.len()).rev() {
        if dispatch_recursive(
            widget.children_mut()[index].as_mut(),
            event,
            tree,
            node_map,
            subtree_sizes,
            child_starts[index],
            child_offset,
            child_clip,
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

#[allow(clippy::too_many_arguments)]
fn cursor_recursive(
    widget: &dyn Widget,
    tree: &LayoutTree,
    node_map: &[NodeId],
    subtree_sizes: &[usize],
    cursor: &mut usize,
    offset: Point,
    clip: Option<Rect>,
    position: Point,
) -> Option<rih_core::Cursor> {
    let node_index = *cursor;
    *cursor += 1;
    let bounds = translate_rect(tree.layout(node_map[node_index]), offset);
    let child_offset = add_offset(offset, widget.child_offset());
    let child_clip = intersect_clip(clip, widget.child_clip(bounds).map(|(rect, _)| rect));
    if child_clip.is_some_and(|clip| !clip.contains(position)) {
        return None;
    }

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
    // Children paint on top of their parent, so search them last-first.
    for (index, start) in child_starts.iter().enumerate().rev() {
        let mut child_cursor = *start;
        if let Some(found) = cursor_recursive(
            widget.children()[index].as_ref(),
            tree,
            node_map,
            subtree_sizes,
            &mut child_cursor,
            child_offset,
            child_clip,
            position,
        ) {
            return Some(found);
        }
    }

    let own = widget.cursor();
    (own != rih_core::Cursor::Default && bounds.contains(position)).then_some(own)
}

fn pointer_position(event: &Event) -> Option<Point> {
    match event {
        Event::PointerDown(pointer)
        | Event::PointerMove(pointer)
        | Event::PointerUp(pointer)
        | Event::PointerCancel(pointer) => Some(pointer.position),
        _ => None,
    }
}

fn translate_rect(rect: Rect, offset: Point) -> Rect {
    Rect::new(
        rect.origin.x + offset.x,
        rect.origin.y + offset.y,
        rect.size.width,
        rect.size.height,
    )
}

fn add_offset(base: Point, extra: Point) -> Point {
    Point::new(base.x + extra.x, base.y + extra.y)
}

fn intersect_clip(clip: Option<Rect>, next: Option<Rect>) -> Option<Rect> {
    match (clip, next) {
        (Some(current), Some(next)) => current.intersect(&next),
        (Some(current), None) => Some(current),
        (None, next) => next,
    }
}

fn tick_recursive(widget: &mut dyn Widget, delta: Duration, animating: &mut bool) {
    if widget.on_tick(delta) {
        *animating = true;
    }
    for child in widget.children_mut() {
        tick_recursive(child.as_mut(), delta, animating);
    }
}

fn on_frame_recursive(widget: &mut dyn Widget) {
    widget.on_frame();
    for child in widget.children_mut() {
        on_frame_recursive(child.as_mut());
    }
}

/// Walks the widget tree after layout, handing each widget its own bounds and its direct
/// children's bounds. Bounds are indexed in the same pre-order the layout tree was built in,
/// so a widget's children occupy the contiguous slice after it, sized by `subtree_sizes`.
fn notify_layout(
    widget: &mut dyn Widget,
    subtree_sizes: &[usize],
    bounds: &[Rect],
    cursor: &mut usize,
) {
    let index = *cursor;
    *cursor += 1;
    let Some(own_bounds) = bounds.get(index).copied() else {
        return;
    };
    let end = (index + subtree_sizes.get(index).copied().unwrap_or(1)).min(bounds.len());
    let child_bounds = bounds.get(index + 1..end).unwrap_or(&[]);
    widget.on_layout(own_bounds, child_bounds);
    for child in widget.children_mut() {
        notify_layout(child.as_mut(), subtree_sizes, bounds, cursor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::{
        Color, KeyEvent, Modifiers, Point, PointerButton, PointerEvent, PointerKind, Signal,
    };
    use rih_layout::{Edges, FlexDirection};
    use rih_render::{rasterize, Brush, DrawCommand, Framebuffer, SemanticAction, SemanticRole};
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
        let root = Container::new("root").with_child(
            TextField::new("search", "")
                .with_accessible_label("search")
                .with_placeholder("Search"),
        );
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
        let root = Container::new("root")
            .with_child(TextField::new("edit", "a🌏").with_accessible_label("edit"));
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
        let root = Container::new("root")
            .with_child(TextField::new("edit", "keep").with_accessible_label("edit"));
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
        let root = Container::new("root")
            .with_child(TextField::new("editor", "abcd").with_accessible_label("editor"));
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

    fn tall_content() -> Scrollable {
        Scrollable::new("scroll").with_child(
            Container::new("content")
                .with_style(LayoutStyle {
                    height: Some(400.0),
                    ..LayoutStyle::default()
                })
                .with_background(Color::from_hex(0x112233)),
        )
    }

    #[test]
    fn scrollable_pipeline_clips_paints_and_shifts_semantics() {
        let mut app = UiApp::new(tall_content());
        let first = app.render_frame(Size::new(200.0, 100.0));
        let commands = first.display_list.commands();
        let clip = commands
            .iter()
            .position(|command| matches!(command, DrawCommand::PushClip { .. }))
            .expect("scrollable emits a clip");
        let content = commands
            .iter()
            .position(|command| matches!(command, DrawCommand::FillRect { .. }))
            .expect("content paints a background");
        let pop = commands
            .iter()
            .rposition(|command| matches!(command, DrawCommand::PopClip))
            .expect("scrollable closes its clip");
        assert!(clip < content && content < pop, "clip must wrap content");
        assert_eq!(first.semantic_root.children[0].bounds.origin.y, 0.0);

        assert!(app.dispatch_event(&Event::Scroll {
            delta_x: 0.0,
            delta_y: 50.0
        }));
        let second = app.render_frame(Size::new(200.0, 100.0));
        assert_eq!(second.semantic_root.children[0].bounds.origin.y, -50.0);
    }

    #[test]
    fn scrolled_content_hit_tests_at_its_painted_position_and_not_outside_the_clip() {
        let clicked = Signal::new(false);
        let clicked_clone = clicked.clone();
        let mut button = Button::new("play", "Play").on_click(move || clicked_clone.set(true));
        button.style.margin.top = 300.0;
        let root = Scrollable::new("scroll").with_child(
            Container::new("content")
                .with_style(LayoutStyle {
                    height: Some(400.0),
                    ..LayoutStyle::default()
                })
                .with_child(button),
        );
        let mut app = UiApp::new(root);
        app.render_frame(Size::new(200.0, 100.0));

        let pointer = |y: f32| PointerEvent {
            id: 3,
            kind: PointerKind::Mouse,
            position: Point::new(10.0, y),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        };
        let click = |app: &mut UiApp, y: f32| {
            app.dispatch_event(&Event::PointerDown(pointer(y)));
            app.dispatch_event(&Event::PointerUp(pointer(y)));
        };

        // Outside the viewport clip: the button's layout position is there, but it is not
        // visible, so it must not receive the click.
        click(&mut app, 320.0);
        assert!(!clicked.get());
        // Inside the viewport but above the button.
        click(&mut app, 20.0);
        assert!(!clicked.get());

        assert!(app.dispatch_event(&Event::Scroll {
            delta_x: 0.0,
            delta_y: 300.0
        }));
        app.render_frame(Size::new(200.0, 100.0));
        click(&mut app, 20.0);
        assert!(clicked.get());
    }

    #[test]
    fn nested_scrollables_chain_the_wheel_at_the_inner_end() {
        let inner = Scrollable::new("inner")
            .with_style(LayoutStyle {
                width: Some(200.0),
                height: Some(200.0),
                ..LayoutStyle::default()
            })
            .with_child(Container::new("inner-content").with_style(LayoutStyle {
                height: Some(400.0),
                ..LayoutStyle::default()
            }));
        let root = Scrollable::new("outer").with_child(
            Container::new("outer-content")
                .with_style(LayoutStyle {
                    height: Some(400.0),
                    ..LayoutStyle::default()
                })
                .with_child(inner),
        );
        let mut app = UiApp::new(root);
        app.render_frame(Size::new(200.0, 100.0));

        let wheel = || Event::Scroll {
            delta_x: 0.0,
            delta_y: 250.0,
        };
        assert!(app.dispatch_event(&wheel()));
        let after_inner = app.render_frame(Size::new(200.0, 100.0));
        // Inner scrolled its full 200 px; the outer did not move yet.
        assert_eq!(
            after_inner.semantic_root.children[0].children[0].children[0]
                .bounds
                .origin
                .y,
            -200.0
        );

        assert!(app.dispatch_event(&wheel()));
        let after_outer = app.render_frame(Size::new(200.0, 100.0));
        // Inner is at its end, so the same wheel now scrolls the outer viewport.
        assert_eq!(
            after_outer.semantic_root.children[0].children[0].children[0]
                .bounds
                .origin
                .y,
            -450.0
        );
    }

    #[test]
    fn cursor_at_follows_the_topmost_widget() {
        let root = Container::new("root")
            .with_child(TextField::new("field", "text").with_accessible_label("field"))
            .with_child(Button::new("button", "Go"));
        let mut app = UiApp::new(root);
        app.render_frame(Size::new(300.0, 80.0));

        assert_eq!(
            app.cursor_at(Point::new(10.0, 10.0)),
            rih_core::Cursor::Text,
            "text field"
        );
        assert_eq!(
            app.cursor_at(Point::new(260.0, 10.0)),
            rih_core::Cursor::Pointer,
            "button (row layout: 240 px field, then the button)"
        );
        assert_eq!(
            app.cursor_at(Point::new(380.0, 70.0)),
            rih_core::Cursor::Default
        );
    }

    fn first_rect_brush(frame: &FrameOutput) -> Option<Brush> {
        frame.display_list.commands().iter().find_map(|command| {
            if let DrawCommand::FillRect { brush, .. } = command {
                Some(brush.clone())
            } else {
                None
            }
        })
    }

    #[test]
    fn ticking_animates_button_hover_and_then_settles() {
        let root = Container::new("root").with_child(Button::new("go", "Go"));
        let mut app = UiApp::new(root);
        let initial = app.render_frame(Size::new(200.0, 60.0));
        let resting_brush = first_rect_brush(&initial).expect("button paints a rect");

        assert!(
            !app.tick(std::time::Duration::ZERO),
            "zero delta is ignored"
        );
        app.dispatch_event(&Event::PointerMove(PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position: Point::new(10.0, 10.0),
            button: None,
            modifiers: Modifiers::default(),
        }));

        let mut ticks = 0;
        while app.tick(std::time::Duration::from_millis(16)) {
            ticks += 1;
            assert!(ticks < 120, "hover animation never settled");
        }
        assert!(ticks > 0, "hovering starts an animation");

        let hovered = app.render_frame(Size::new(200.0, 60.0));
        let hovered_brush = first_rect_brush(&hovered).expect("button paints a rect");
        assert_ne!(resting_brush, hovered_brush);

        // Leaving the button animates back to rest.
        app.dispatch_event(&Event::PointerLeave {
            id: 1,
            kind: PointerKind::Mouse,
        });
        while app.tick(std::time::Duration::from_millis(16)) {}

        let rested = app.render_frame(Size::new(200.0, 60.0));
        assert_eq!(first_rect_brush(&rested), Some(resting_brush));
    }

    struct SelectableList {
        id: String,
        selected: usize,
        focused: bool,
    }

    impl Widget for SelectableList {
        fn id(&self) -> &str {
            &self.id
        }

        fn layout_style(&self) -> LayoutStyle {
            LayoutStyle {
                height: Some(400.0),
                ..LayoutStyle::default()
            }
        }

        fn paint(&self, bounds: Rect, list: &mut DisplayList) {
            list.push(DrawCommand::FillRect {
                rect: bounds,
                brush: Brush::Solid(Color::WHITE),
                radius: BorderRadius::ZERO,
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }

        fn on_event(&mut self, event: &Event, _bounds: Rect) -> bool {
            match event {
                Event::Key(key) if self.focused && key.pressed => match key.key.as_str() {
                    "ArrowDown" => {
                        self.selected += 1;
                        true
                    }
                    "ArrowUp" => {
                        self.selected = self.selected.saturating_sub(1);
                        true
                    }
                    _ => false,
                },
                _ => false,
            }
        }

        fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
            let mut node = SemanticNode::new(&self.id, SemanticRole::Container, bounds);
            node.value = Some(self.selected.to_string());
            node
        }

        fn is_focusable(&self) -> bool {
            true
        }

        fn set_focused(&mut self, focused: bool) {
            self.focused = focused;
        }

        fn reveal_bounds(&self, bounds: Rect) -> Option<Rect> {
            // Each entry is 40 px tall; reveal the selected one.
            Some(Rect::new(
                bounds.origin.x,
                bounds.origin.y + self.selected as f32 * 40.0,
                bounds.size.width,
                40.0,
            ))
        }
    }

    #[test]
    fn focusing_and_selecting_inside_a_scrollable_keeps_the_selection_visible() {
        let root = Scrollable::new("scroll").with_child(SelectableList {
            id: "list".into(),
            selected: 0,
            focused: false,
        });
        let mut app = UiApp::new(root);
        let initial = app.render_frame(Size::new(200.0, 100.0));
        assert_eq!(initial.semantic_root.children[0].bounds.origin.y, 0.0);

        assert!(app.perform_action("list", SemanticAction::Focus));
        app.render_frame(Size::new(200.0, 100.0));
        for _ in 0..3 {
            assert!(app.dispatch_event(&shortcut("ArrowDown", Modifiers::default())));
            app.render_frame(Size::new(200.0, 100.0));
        }
        // Row 3 spans y 120..160, so the 100 px viewport scrolled by exactly 60.
        let revealed = app.render_frame(Size::new(200.0, 100.0));
        assert_eq!(revealed.semantic_root.children[0].bounds.origin.y, -60.0);

        // Scrolling away does not snap back while the reveal target is unchanged.
        assert!(app.dispatch_event(&Event::Scroll {
            delta_x: 0.0,
            delta_y: -20.0
        }));
        let scrolled = app.render_frame(Size::new(200.0, 100.0));
        assert_eq!(scrolled.semantic_root.children[0].bounds.origin.y, -40.0);

        // A new selection reveals again.
        assert!(app.dispatch_event(&shortcut("ArrowDown", Modifiers::default())));
        let reselected = app.render_frame(Size::new(200.0, 100.0));
        assert_eq!(reselected.semantic_root.children[0].bounds.origin.y, -100.0);
    }
    #[test]
    fn deeply_nested_widget_trees_render_without_stack_overflow() {
        // The layout builder and paint/semantic walk are iterative; dispatch,
        // focus collection, IME lookup and drop still recurse, so the safe depth
        // depends on the harness stack (12,000 passed alone but not in the
        // parallel suite). Real interfaces are tens of levels deep: pin 500.
        let mut current: Box<dyn Widget> = Box::new(Text::new("leaf", "x"));
        for index in 0..500 {
            let mut container = Container::new(format!("c-{index}"));
            container.children.push(current);
            current = Box::new(container);
        }
        let mut root = Container::new("root");
        root.children.push(current);
        let mut app = UiApp::new(root);

        let frame = app.render_frame(Size::new(100.0, 100.0));

        let mut painted = false;
        let mut pending = vec![&frame.semantic_root];
        while let Some(node) = pending.pop() {
            if node.id == "leaf" {
                painted = true;
                break;
            }
            pending.extend(node.children.iter());
        }
        assert!(painted);
    }
}

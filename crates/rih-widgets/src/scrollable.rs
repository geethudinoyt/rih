//! Scrollable viewport - clips and offsets oversized content, with wheel, keyboard and
//! scrollbar-drag scrolling.

use rih_core::{Color, Event, Point, PointerButton, Rect};
use rih_layout::{AlignItems, FlexDirection, LayoutStyle};
use rih_render::{
    BorderRadius, DisplayList, DrawCommand, SemanticAction, SemanticNode, SemanticRole,
};

use crate::Widget;

const KEYBOARD_STEP: f32 = 48.0;
const MIN_THUMB_LENGTH: f32 = 24.0;

/// A scroll viewport on both axes.
///
/// Children are laid out normally and may exceed the viewport; the widget shifts them
/// up and left by the scroll offsets while painting, hit-testing, collecting focus
/// targets, placing the IME window and emitting semantics, and clips them to its bounds.
///
/// Wheel deltas follow the [`Event::Scroll`] convention: positive `delta_y` scrolls
/// toward the end of the content, positive `delta_x` toward the right.
pub struct Scrollable {
    pub id: String,
    pub style: LayoutStyle,
    pub children: Vec<Box<dyn Widget>>,
    /// Width reserved on the right for the scrollbar; zero hides the bar and reserves nothing.
    pub scrollbar_width: f32,
    /// Corner radius of the child clip region.
    pub radius: BorderRadius,
    pub track_color: Color,
    pub thumb_color: Color,
    offset: f32,
    offset_x: f32,
    viewport: Rect,
    content_height: f32,
    content_width: f32,
    focused: bool,
    /// Grab distance between the pointer and the thumb top while dragging.
    drag_grab: Option<f32>,
    /// Grab distance along the horizontal scrollbar while dragging.
    drag_grab_x: Option<f32>,
    accessible_label: Option<String>,
}

impl Scrollable {
    /// Creates a scroll view that grows to fill available main-axis space and stretches
    /// children across the cross axis.
    ///
    /// ```
    /// use rih_widgets::{Scrollable, Text};
    ///
    /// // Content larger than the viewport scrolls with the wheel, keys and scrollbar.
    /// let list = Scrollable::new("feed").with_child(Text::new("row", "Hello"));
    /// ```
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            style: LayoutStyle {
                direction: FlexDirection::Column,
                align_items: AlignItems::Stretch,
                flex_grow: 1.0,
                ..LayoutStyle::default()
            },
            children: Vec::new(),
            scrollbar_width: 8.0,
            radius: BorderRadius::ZERO,
            track_color: Color::rgba(1.0, 1.0, 1.0, 0.05),
            thumb_color: Color::rgba(1.0, 1.0, 1.0, 0.25),
            offset: 0.0,
            offset_x: 0.0,
            viewport: Rect::ZERO,
            content_height: 0.0,
            content_width: 0.0,
            focused: false,
            drag_grab: None,
            drag_grab_x: None,
            accessible_label: None,
        }
    }

    pub fn with_style(mut self, style: LayoutStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_child(mut self, child: impl Widget + 'static) -> Self {
        self.children.push(Box::new(child));
        self
    }

    /// Sets the reserved scrollbar width; negative values hide the bar.
    pub fn with_scrollbar_width(mut self, width: f32) -> Self {
        self.scrollbar_width = if width.is_finite() {
            width.max(0.0)
        } else {
            0.0
        };
        self
    }

    pub fn with_radius(mut self, radius: BorderRadius) -> Self {
        self.radius = radius;
        self
    }

    pub fn with_scrollbar_colors(mut self, track: Color, thumb: Color) -> Self {
        self.track_color = track;
        self.thumb_color = thumb;
        self
    }

    /// Names the scroll region for assistive technology.
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Current scroll offset in logical pixels, from the top of the content.
    pub fn offset(&self) -> f32 {
        self.offset
    }

    /// Largest valid offset for the last laid-out frame.
    pub fn max_offset(&self) -> f32 {
        (self.content_height - self.viewport.size.height).max(0.0)
    }

    /// Jumps to `offset`, clamped to the valid range. Returns whether it moved.
    pub fn scroll_to(&mut self, offset: f32) -> bool {
        if !offset.is_finite() {
            return false;
        }
        let target = offset.clamp(0.0, self.max_offset());
        let moved = target != self.offset;
        self.offset = target;
        moved
    }

    /// Moves the viewport by `delta` pixels (positive scrolls toward the end).
    /// Returns whether it moved.
    pub fn scroll_by(&mut self, delta: f32) -> bool {
        self.scroll_to(self.offset + delta)
    }

    /// Horizontal scroll offset in logical pixels, from the left of the content.
    pub fn offset_x(&self) -> f32 {
        self.offset_x
    }

    /// Largest valid horizontal offset for the last laid-out frame.
    pub fn max_offset_x(&self) -> f32 {
        (self.content_width - self.viewport.size.width).max(0.0)
    }

    /// Jumps to horizontal `offset`, clamped to the valid range. Returns whether it moved.
    pub fn scroll_to_x(&mut self, offset: f32) -> bool {
        if !offset.is_finite() {
            return false;
        }
        let target = offset.clamp(0.0, self.max_offset_x());
        let moved = target != self.offset_x;
        self.offset_x = target;
        moved
    }

    /// Moves the viewport horizontally by `delta` pixels. Returns whether it moved.
    pub fn scroll_by_x(&mut self, delta: f32) -> bool {
        self.scroll_to_x(self.offset_x + delta)
    }

    fn scrollable(&self) -> bool {
        self.max_offset() > 0.0
    }

    /// Track and thumb rectangles, when the bar is visible.
    fn thumb_geometry(&self) -> Option<(Rect, Rect)> {
        if self.scrollbar_width <= 0.0 || !self.scrollable() || self.viewport.size.height <= 0.0 {
            return None;
        }
        let track = Rect::new(
            self.viewport.max_x() - self.scrollbar_width,
            self.viewport.min_y(),
            self.scrollbar_width,
            self.viewport.size.height,
        );
        let ratio = self.viewport.size.height / self.content_height;
        let thumb_height = (self.viewport.size.height * ratio)
            .max(MIN_THUMB_LENGTH)
            .min(track.size.height);
        let travel = track.size.height - thumb_height;
        let progress = if self.max_offset() > 0.0 {
            self.offset / self.max_offset()
        } else {
            0.0
        };
        let thumb = Rect::new(
            track.min_x(),
            track.min_y() + travel * progress,
            track.size.width,
            thumb_height,
        );
        Some((track, thumb))
    }

    /// Horizontal track and thumb rectangles, when the bar is visible.
    fn thumb_geometry_x(&self) -> Option<(Rect, Rect)> {
        if self.scrollbar_width <= 0.0
            || self.max_offset_x() <= 0.0
            || self.viewport.size.width <= 0.0
        {
            return None;
        }
        let track = Rect::new(
            self.viewport.min_x(),
            self.viewport.max_y() - self.scrollbar_width,
            self.viewport.size.width,
            self.scrollbar_width,
        );
        let ratio = self.viewport.size.width / self.content_width;
        let thumb_width = (self.viewport.size.width * ratio)
            .max(MIN_THUMB_LENGTH)
            .min(track.size.width);
        let travel = track.size.width - thumb_width;
        let progress = if self.max_offset_x() > 0.0 {
            self.offset_x / self.max_offset_x()
        } else {
            0.0
        };
        let thumb = Rect::new(
            track.min_x() + travel * progress,
            track.min_y(),
            thumb_width,
            track.size.height,
        );
        Some((track, thumb))
    }

    fn drag_to(&mut self, pointer_y: f32) {
        let Some(grab) = self.drag_grab else {
            return;
        };
        let Some((track, thumb)) = self.thumb_geometry() else {
            return;
        };
        let travel = track.size.height - thumb.size.height;
        if travel <= 0.0 {
            return;
        }
        let thumb_top = (pointer_y - grab).clamp(track.min_y(), track.min_y() + travel);
        let progress = (thumb_top - track.min_y()) / travel;
        self.scroll_to(progress * self.max_offset());
    }

    fn drag_to_x(&mut self, pointer_x: f32) {
        let Some(grab) = self.drag_grab_x else {
            return;
        };
        let Some((track, thumb)) = self.thumb_geometry_x() else {
            return;
        };
        let travel = track.size.width - thumb.size.width;
        if travel <= 0.0 {
            return;
        }
        let thumb_left = (pointer_x - grab).clamp(track.min_x(), track.min_x() + travel);
        let progress = (thumb_left - track.min_x()) / travel;
        self.scroll_to_x(progress * self.max_offset_x());
    }

    /// Paints one scrollbar (track and thumb).
    fn paint_bar(
        &self,
        list: &mut DisplayList,
        track: Rect,
        thumb: Rect,
        dragging: bool,
        vertical: bool,
    ) {
        let radius = BorderRadius::all(if vertical {
            track.size.width * 0.5
        } else {
            track.size.height * 0.5
        });
        list.push(DrawCommand::FillRect {
            rect: track,
            brush: self.track_color.into(),
            radius,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        let thumb_color = if dragging || self.focused {
            rih_core::Color {
                a: (self.thumb_color.a * 1.6).min(1.0),
                ..self.thumb_color
            }
        } else {
            self.thumb_color
        };
        list.push(DrawCommand::FillRect {
            rect: thumb,
            brush: thumb_color.into(),
            radius,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
    }

    fn handle_key(&mut self, key: &rih_core::KeyEvent) -> bool {
        if !self.focused || !key.pressed {
            return false;
        }
        let page = self.viewport.size.height.max(KEYBOARD_STEP);
        match key.key.as_str() {
            "ArrowDown" => self.scroll_by(KEYBOARD_STEP),
            "ArrowUp" => self.scroll_by(-KEYBOARD_STEP),
            "ArrowRight" => self.scroll_by_x(KEYBOARD_STEP),
            "ArrowLeft" => self.scroll_by_x(-KEYBOARD_STEP),
            "PageDown" => self.scroll_by(page),
            "PageUp" => self.scroll_by(-page),
            "Home" => self.scroll_to(0.0),
            "End" => self.scroll_to(self.max_offset()),
            _ => false,
        }
    }
}

impl Widget for Scrollable {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        let mut style = self.style;
        if self.scrollbar_width > 0.0 {
            // Keep content out from under the scrollbar so the strip stays clickable.
            style.padding.right += self.scrollbar_width;
        }
        style
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn paint(&self, _bounds: Rect, _list: &mut DisplayList) {}

    fn on_layout(&mut self, bounds: Rect, children: &[Rect]) {
        self.viewport = bounds;
        let content_bottom = children
            .iter()
            .map(|child| child.max_y())
            .fold(bounds.min_y(), f32::max);
        let content_right = children
            .iter()
            .map(|child| child.max_x())
            .fold(bounds.min_x(), f32::max);
        self.content_height = (content_bottom - bounds.min_y())
            .max(0.0)
            .max(bounds.size.height);
        self.content_width = (content_right - bounds.min_x())
            .max(0.0)
            .max(bounds.size.width);
        self.offset = self.offset.clamp(0.0, self.max_offset());
        self.offset_x = self.offset_x.clamp(0.0, self.max_offset_x());
    }

    fn child_offset(&self) -> Point {
        Point::new(-self.offset_x, -self.offset)
    }

    fn child_clip(&self, bounds: Rect) -> Option<(Rect, BorderRadius)> {
        Some((bounds, self.radius))
    }

    fn reveal(&mut self, target: Rect) -> bool {
        let viewport = self.viewport;
        let mut moved = false;
        if target.max_y() > viewport.max_y() {
            moved |= self.scroll_by(target.max_y() - viewport.max_y());
        } else if target.min_y() < viewport.min_y() {
            moved |= self.scroll_by(target.min_y() - viewport.min_y());
        }
        if target.max_x() > viewport.max_x() {
            moved |= self.scroll_by_x(target.max_x() - viewport.max_x());
        } else if target.min_x() < viewport.min_x() {
            moved |= self.scroll_by_x(target.min_x() - viewport.min_x());
        }
        moved
    }

    fn paint_overlay(&self, _bounds: Rect, list: &mut DisplayList) {
        if let Some((track, thumb)) = self.thumb_geometry() {
            self.paint_bar(list, track, thumb, self.drag_grab.is_some(), true);
        }
        if let Some((track, thumb)) = self.thumb_geometry_x() {
            self.paint_bar(list, track, thumb, self.drag_grab_x.is_some(), false);
        }
    }

    fn on_event(&mut self, event: &Event, _bounds: Rect) -> bool {
        match event {
            Event::Scroll { delta_x, delta_y } => {
                // Only consume the wheel on an axis this viewport can actually move,
                // so an outer scrollable takes over at the edges.
                let can_move_y = if *delta_y > 0.0 {
                    self.offset < self.max_offset()
                } else if *delta_y < 0.0 {
                    self.offset > 0.0
                } else {
                    false
                };
                let moved_y = can_move_y && self.scroll_by(*delta_y);
                let can_move_x = if *delta_x > 0.0 {
                    self.offset_x < self.max_offset_x()
                } else if *delta_x < 0.0 {
                    self.offset_x > 0.0
                } else {
                    false
                };
                let moved_x = can_move_x && self.scroll_by_x(*delta_x);
                moved_x || moved_y
            }
            Event::Key(key) => self.handle_key(key),
            Event::PointerDown(pointer) if pointer.button == Some(PointerButton::Primary) => {
                if let Some((track, thumb)) = self.thumb_geometry() {
                    if track.contains(pointer.position) {
                        self.drag_grab = Some(if thumb.contains(pointer.position) {
                            pointer.position.y - thumb.min_y()
                        } else {
                            thumb.size.height * 0.5
                        });
                        self.drag_to(pointer.position.y);
                        return true;
                    }
                }
                if let Some((track, thumb)) = self.thumb_geometry_x() {
                    if track.contains(pointer.position) {
                        self.drag_grab_x = Some(if thumb.contains(pointer.position) {
                            pointer.position.x - thumb.min_x()
                        } else {
                            thumb.size.width * 0.5
                        });
                        self.drag_to_x(pointer.position.x);
                        return true;
                    }
                }
                false
            }
            Event::PointerMove(pointer) if self.drag_grab.is_some() => {
                self.drag_to(pointer.position.y);
                true
            }
            Event::PointerMove(pointer) if self.drag_grab_x.is_some() => {
                self.drag_to_x(pointer.position.x);
                true
            }
            Event::PointerUp(_) | Event::PointerCancel(_)
                if self.drag_grab.is_some() || self.drag_grab_x.is_some() =>
            {
                self.drag_grab = None;
                self.drag_grab_x = None;
                true
            }
            Event::FocusChanged(false) => {
                self.drag_grab = None;
                self.drag_grab_x = None;
                false
            }
            _ => false,
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn set_focused(&mut self, focused: bool) {
        if !focused {
            self.drag_grab = None;
            self.drag_grab_x = None;
        }
        self.focused = focused;
    }

    fn perform_action(&mut self, action: SemanticAction) -> bool {
        if action != SemanticAction::Scroll || !self.scrollable() {
            return false;
        }
        if self.offset >= self.max_offset() {
            self.scroll_to(0.0)
        } else {
            self.scroll_by(self.viewport.size.height.max(KEYBOARD_STEP))
        }
    }

    fn semantic(&self, bounds: Rect, children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Container, bounds);
        node.label.clone_from(&self.accessible_label);
        node.focused = self.focused;
        node.actions.push(SemanticAction::Focus);
        if self.scrollable() {
            node.actions.push(SemanticAction::Scroll);
        }
        node.children = children;
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::{KeyEvent, Modifiers, PointerKind};

    const VIEWPORT: Rect = Rect {
        origin: Point { x: 0.0, y: 0.0 },
        size: rih_core::Size {
            width: 200.0,
            height: 100.0,
        },
    };

    fn wheel(delta_y: f32) -> Event {
        Event::Scroll {
            delta_x: 0.0,
            delta_y,
        }
    }

    fn pointer(x: f32, y: f32) -> rih_core::PointerEvent {
        rih_core::PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position: Point::new(x, y),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        }
    }

    fn key(name: &str) -> Event {
        Event::Key(KeyEvent {
            key: name.into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        })
    }

    #[test]
    fn measures_overflow_from_child_layout_and_clamps_the_offset() {
        let mut scrollable = Scrollable::new("scroll");
        scrollable.on_layout(VIEWPORT, &[Rect::new(0.0, 0.0, 200.0, 400.0)]);
        assert_eq!(scrollable.max_offset(), 300.0);

        assert!(scrollable.scroll_by(120.0));
        assert_eq!(scrollable.offset(), 120.0);
        assert!(scrollable.scroll_to(10_000.0));
        assert_eq!(scrollable.offset(), 300.0);
        assert!(!scrollable.scroll_to(f32::NAN));
        assert!(!scrollable.scroll_by(10.0));
    }

    #[test]
    fn wheel_moves_the_viewport_and_stops_consuming_at_the_edges() {
        let mut scrollable = Scrollable::new("scroll");
        scrollable.on_layout(VIEWPORT, &[Rect::new(0.0, 0.0, 200.0, 400.0)]);

        assert!(!scrollable.on_event(&wheel(-10.0), VIEWPORT));
        assert!(scrollable.on_event(&wheel(30.0), VIEWPORT));
        assert_eq!(scrollable.offset(), 30.0);

        assert!(scrollable.scroll_to(300.0));
        assert!(!scrollable.on_event(&wheel(10.0), VIEWPORT));
        assert!(scrollable.on_event(&wheel(-10.0), VIEWPORT));
        assert_eq!(scrollable.offset(), 290.0);
    }

    #[test]
    fn content_that_fits_never_scrolls() {
        let mut scrollable = Scrollable::new("scroll");
        scrollable.on_layout(VIEWPORT, &[Rect::new(0.0, 0.0, 200.0, 40.0)]);
        assert_eq!(scrollable.max_offset(), 0.0);
        assert!(!scrollable.on_event(&wheel(10.0), VIEWPORT));
        assert!(!scrollable.scroll_by(10.0));
    }

    #[test]
    fn keyboard_scrolls_only_while_focused() {
        let mut scrollable = Scrollable::new("scroll");
        scrollable.on_layout(VIEWPORT, &[Rect::new(0.0, 0.0, 200.0, 400.0)]);

        assert!(!scrollable.on_event(&key("End"), VIEWPORT));
        scrollable.set_focused(true);
        assert!(scrollable.on_event(&key("End"), VIEWPORT));
        assert_eq!(scrollable.offset(), 300.0);
        assert!(scrollable.on_event(&key("PageUp"), VIEWPORT));
        assert_eq!(scrollable.offset(), 200.0);
        assert!(scrollable.on_event(&key("Home"), VIEWPORT));
        assert_eq!(scrollable.offset(), 0.0);
        assert!(scrollable.on_event(&key("ArrowDown"), VIEWPORT));
        assert_eq!(scrollable.offset(), KEYBOARD_STEP);
    }

    #[test]
    fn scrollbar_drag_maps_the_thumb_to_the_offset() {
        let mut scrollable = Scrollable::new("scroll");
        scrollable.on_layout(VIEWPORT, &[Rect::new(0.0, 0.0, 200.0, 400.0)]);

        // Track: x 192..200. Thumb 25 px tall, travel 75 px.
        assert!(scrollable.on_event(&Event::PointerDown(pointer(196.0, 10.0)), VIEWPORT));
        assert_eq!(scrollable.offset(), 0.0);
        assert!(scrollable.on_event(&Event::PointerMove(pointer(196.0, 85.0)), VIEWPORT));
        assert_eq!(scrollable.offset(), 300.0);
        assert!(scrollable.on_event(&Event::PointerUp(pointer(196.0, 85.0)), VIEWPORT));
        // After release, moves no longer drag.
        assert!(!scrollable.on_event(&Event::PointerMove(pointer(196.0, 10.0)), VIEWPORT));
        assert_eq!(scrollable.offset(), 300.0);
    }

    #[test]
    fn scrollbar_click_on_track_jumps_toward_the_pointer() {
        let mut scrollable = Scrollable::new("scroll");
        scrollable.on_layout(VIEWPORT, &[Rect::new(0.0, 0.0, 200.0, 400.0)]);

        assert!(scrollable.on_event(&Event::PointerDown(pointer(196.0, 90.0)), VIEWPORT));
        assert!(scrollable.offset() > 200.0, "{}", scrollable.offset());
    }

    #[test]
    fn semantic_scroll_action_exists_only_when_content_overflows() {
        let mut scrollable = Scrollable::new("scroll");
        scrollable.on_layout(VIEWPORT, &[]);
        let flat = scrollable.semantic(VIEWPORT, Vec::new());
        assert!(!flat.actions.contains(&SemanticAction::Scroll));
        assert!(flat.actions.contains(&SemanticAction::Focus));
        assert!(!scrollable.perform_action(SemanticAction::Scroll));

        scrollable.on_layout(VIEWPORT, &[Rect::new(0.0, 0.0, 200.0, 400.0)]);
        let overflowing = scrollable.semantic(VIEWPORT, Vec::new());
        assert!(overflowing.actions.contains(&SemanticAction::Scroll));
        assert!(scrollable.perform_action(SemanticAction::Scroll));
        assert_eq!(scrollable.offset(), 100.0);
        scrollable.scroll_to(300.0);
        assert!(scrollable.perform_action(SemanticAction::Scroll));
        assert_eq!(scrollable.offset(), 0.0);
    }

    #[test]
    fn child_offset_and_clip_report_the_viewport_state() {
        let mut scrollable = Scrollable::new("scroll").with_radius(BorderRadius::all(6.0));
        scrollable.on_layout(VIEWPORT, &[Rect::new(0.0, 0.0, 200.0, 400.0)]);
        scrollable.scroll_to(42.0);

        assert_eq!(scrollable.child_offset(), Point::new(0.0, -42.0));
        assert_eq!(
            scrollable.child_clip(VIEWPORT),
            Some((VIEWPORT, BorderRadius::all(6.0)))
        );
    }
    #[test]
    fn horizontal_offsets_follow_wheel_keys_and_layout() {
        let mut scrollable = Scrollable::new("scroll");
        scrollable.on_layout(VIEWPORT, &[Rect::new(0.0, 0.0, 500.0, 100.0)]);
        assert_eq!(scrollable.max_offset_x(), 300.0);
        assert_eq!(scrollable.max_offset(), 0.0);

        assert!(scrollable.on_event(
            &Event::Scroll {
                delta_x: 40.0,
                delta_y: 0.0,
            },
            VIEWPORT
        ));
        assert_eq!(scrollable.offset_x(), 40.0);
        assert_eq!(scrollable.child_offset(), Point::new(-40.0, 0.0));

        scrollable.set_focused(true);
        assert!(scrollable.on_event(&key("ArrowRight"), VIEWPORT));
        assert_eq!(scrollable.offset_x(), 40.0 + KEYBOARD_STEP);
        assert!(scrollable.on_event(&key("ArrowLeft"), VIEWPORT));

        assert!(scrollable.scroll_to_x(10_000.0));
        assert_eq!(scrollable.offset_x(), 300.0);
        assert!(!scrollable.scroll_to_x(f32::NAN));
        // At the end the wheel chains to an outer scrollable.
        assert!(!scrollable.on_event(
            &Event::Scroll {
                delta_x: 10.0,
                delta_y: 0.0,
            },
            VIEWPORT
        ));
    }

    #[test]
    fn horizontal_thumb_drags_the_offset() {
        let mut scrollable = Scrollable::new("scroll");
        scrollable.on_layout(VIEWPORT, &[Rect::new(0.0, 0.0, 500.0, 100.0)]);

        // Track: bottom strip 200 px wide. Thumb 80 px (200 / 500 ratio).
        assert!(scrollable.on_event(&Event::PointerDown(pointer(10.0, 96.0)), VIEWPORT));
        assert!(scrollable.on_event(&Event::PointerMove(pointer(130.0, 96.0)), VIEWPORT));
        assert!(scrollable.offset_x() > 0.0);
        assert!(scrollable.on_event(&Event::PointerUp(pointer(130.0, 96.0)), VIEWPORT));
        let settled = scrollable.offset_x();
        assert!(!scrollable.on_event(&Event::PointerMove(pointer(10.0, 96.0)), VIEWPORT));
        assert_eq!(scrollable.offset_x(), settled);
    }

    #[test]
    fn horizontal_and_vertical_axes_are_independent() {
        let mut scrollable = Scrollable::new("scroll");
        scrollable.on_layout(VIEWPORT, &[Rect::new(0.0, 0.0, 500.0, 400.0)]);
        assert_eq!(scrollable.max_offset(), 300.0);
        assert_eq!(scrollable.max_offset_x(), 300.0);

        assert!(scrollable.on_event(
            &Event::Scroll {
                delta_x: 25.0,
                delta_y: 50.0,
            },
            VIEWPORT
        ));
        assert_eq!(scrollable.offset_x(), 25.0);
        assert_eq!(scrollable.offset(), 50.0);
        assert_eq!(scrollable.child_offset(), Point::new(-25.0, -50.0));
    }
}

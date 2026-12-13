//! Clipped, keyboard- and wheel-scrollable single-child container.

use std::cell::Cell;
use std::ops::Range;

use rih_core::{Color, Event, Rect};
use rih_layout::LayoutStyle;
use rih_render::{
    BorderRadius, Brush, DisplayList, DrawCommand, SemanticNode, SemanticRole, Transform2D,
};

use crate::Widget;

const WHEEL_PIXELS_PER_LINE: f32 = 40.0;
const KEY_SCROLL_PIXELS: f32 = 40.0;

/// A viewport that clips and scrolls one child over a caller-specified content height.
pub struct Scrollable {
    id: String,
    children: Vec<Box<dyn Widget>>,
    style: LayoutStyle,
    content_height: f32,
    offset: Cell<f32>,
    viewport_height: Cell<f32>,
    focused: Cell<bool>,
}

impl Scrollable {
    /// Creates a scroll viewport containing `child` with the given content height.
    pub fn new(
        id: impl Into<String>,
        child: impl Widget + 'static,
        content_height: f32,
    ) -> Self {
        let style = LayoutStyle {
            height: Some(240.0),
            ..LayoutStyle::default()
        };
        Self {
            id: id.into(),
            children: vec![Box::new(child)],
            style,
            content_height: finite_nonnegative(content_height),
            offset: Cell::new(0.0),
            viewport_height: Cell::new(style.height.unwrap_or(0.0)),
            focused: Cell::new(false),
        }
    }

    /// Sets the viewport's flexbox layout properties.
    pub fn with_style(mut self, style: LayoutStyle) -> Self {
        self.style = style;
        self.viewport_height
            .set(finite_nonnegative(style.height.unwrap_or(0.0)));
        self.clamp_offset();
        self
    }

    /// Replaces the scrollable content height and clamps the current offset.
    pub fn with_content_height(mut self, content_height: f32) -> Self {
        self.content_height = finite_nonnegative(content_height);
        self.clamp_offset();
        self
    }

    /// Returns the current vertical scroll offset in logical pixels.
    pub fn offset(&self) -> f32 {
        self.offset.get()
    }

    /// Sets the vertical scroll offset, clamped to the content's valid range.
    pub fn scroll_to(&self, offset: f32) {
        let offset = if offset.is_finite() { offset } else { 0.0 };
        self.offset.set(offset.clamp(0.0, self.max_offset()));
    }

    /// Returns the content-coordinate interval currently visible in the viewport.
    pub fn visible_range(&self) -> Range<f32> {
        let start = self.offset.get().clamp(0.0, self.max_offset());
        let end = (start + self.viewport_height.get()).min(self.content_height);
        start..end.max(start)
    }

    fn max_offset(&self) -> f32 {
        (self.content_height - self.viewport_height.get()).max(0.0)
    }

    fn clamp_offset(&self) {
        self.offset
            .set(self.offset.get().clamp(0.0, self.max_offset()));
    }

    fn update_viewport(&self, bounds: Rect) {
        self.viewport_height
            .set(finite_nonnegative(bounds.size.height));
        self.clamp_offset();
    }

    fn paint_scrollbar(&self, bounds: Rect, list: &mut DisplayList) {
        let viewport = bounds.size.height;
        if self.content_height <= viewport || viewport <= 8.0 || bounds.size.width <= 0.0 {
            return;
        }
        let track_height = viewport - 8.0;
        let thumb_height = (track_height * viewport / self.content_height)
            .max(20.0)
            .min(track_height);
        let travel = track_height - thumb_height;
        let thumb_top = bounds.origin.y
            + 4.0
            + travel * (self.offset.get() / self.max_offset()).clamp(0.0, 1.0);
        let track = Rect::new(
            bounds.origin.x + bounds.size.width - 9.0,
            bounds.origin.y + 4.0,
            5.0,
            track_height,
        );
        let thumb = Rect::new(track.origin.x, thumb_top, track.size.width, thumb_height);
        for (rect, color) in [
            (track, Color::rgba(0.55, 0.59, 0.65, 0.20)),
            (thumb, Color::rgba(0.76, 0.80, 0.87, 0.72)),
        ] {
            list.push(DrawCommand::FillRect {
                rect,
                brush: Brush::Solid(color),
                radius: BorderRadius::all(2.5),
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }
    }

    fn scroll_by(&self, delta: f32) -> bool {
        if !delta.is_finite() {
            return false;
        }
        let old = self.offset.get();
        self.scroll_to(old + delta);
        (self.offset.get() - old).abs() > f32::EPSILON
    }
}

impl Widget for Scrollable {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn children(&self) -> &[Box<dyn Widget>] {
        &self.children
    }

    fn children_mut(&mut self) -> &mut [Box<dyn Widget>] {
        &mut self.children
    }

    fn child_layout_style(&self, index: usize, mut style: LayoutStyle) -> LayoutStyle {
        if index == 0 {
            style.height = Some(self.content_height);
            style.flex_shrink = 0.0;
        }
        style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        self.update_viewport(bounds);
        self.paint_scrollbar(bounds, list);
    }

    fn begin_children_paint(&self, bounds: Rect, list: &mut DisplayList) {
        self.update_viewport(bounds);
        list.push(DrawCommand::PushClip {
            rect: bounds,
            radius: rih_render::BorderRadius::ZERO,
        });
        list.push(DrawCommand::PushLayer {
            opacity: 1.0,
            transform: Transform2D::translate(0.0, -self.offset.get()),
        });
    }

    fn end_children_paint(&self, _bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::PopLayer);
        list.push(DrawCommand::PopClip);
    }

    fn event_for_children(&self, event: &Event) -> Event {
        let offset = self.offset.get();
        match event {
            Event::PointerDown(pointer) => {
                let mut pointer = *pointer;
                pointer.position.y += offset;
                Event::PointerDown(pointer)
            }
            Event::PointerMove(pointer) => {
                let mut pointer = *pointer;
                pointer.position.y += offset;
                Event::PointerMove(pointer)
            }
            Event::PointerUp(pointer) => {
                let mut pointer = *pointer;
                pointer.position.y += offset;
                Event::PointerUp(pointer)
            }
            Event::PointerCancel(pointer) => {
                let mut pointer = *pointer;
                pointer.position.y += offset;
                Event::PointerCancel(pointer)
            }
            _ => event.clone(),
        }
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        self.update_viewport(bounds);
        match event {
            Event::Scroll { delta_y, .. } => self.scroll_by(-delta_y * WHEEL_PIXELS_PER_LINE),
            Event::Key(key) if self.focused.get() && key.pressed => {
                let page = self.viewport_height.get().max(KEY_SCROLL_PIXELS);
                match key.key.as_str() {
                    "ArrowUp" => self.scroll_by(-KEY_SCROLL_PIXELS),
                    "ArrowDown" => self.scroll_by(KEY_SCROLL_PIXELS),
                    "PageUp" => self.scroll_by(-page),
                    "PageDown" => self.scroll_by(page),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn set_focused(&mut self, focused: bool) {
        self.focused.set(focused);
    }

    fn semantic(&self, bounds: Rect, children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Container, bounds);
        node.children = children;
        node
    }
}

fn finite_nonnegative(value: f32) -> f32 {
    if value.is_finite() {
        value.max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::Color;
    use crate::UiApp;

    struct PaintChild;

    impl Widget for PaintChild {
        fn id(&self) -> &str {
            "content"
        }

        fn layout_style(&self) -> LayoutStyle {
            LayoutStyle {
                width: Some(100.0),
                height: Some(500.0),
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

        fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
            false
        }

        fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
            SemanticNode::new("content", SemanticRole::Container, bounds)
        }
    }

    #[test]
    fn scrolling_clamps_to_both_ends_and_reports_visible_content() {
        let mut scrollable = Scrollable::new("scroll", PaintChild, 500.0).with_style(
            LayoutStyle {
                width: Some(100.0),
                height: Some(100.0),
                ..LayoutStyle::default()
            },
        );
        let bounds = Rect::new(0.0, 0.0, 100.0, 100.0);

        assert_eq!(scrollable.visible_range(), 0.0..100.0);
        assert!(scrollable.on_event(
            &Event::Scroll {
                delta_x: 0.0,
                delta_y: -100.0,
            },
            bounds,
        ));
        assert_eq!(scrollable.visible_range(), 400.0..500.0);
        scrollable.scroll_to(f32::INFINITY);
        assert_eq!(scrollable.offset(), 0.0);
        scrollable.scroll_to(900.0);
        assert_eq!(scrollable.offset(), 400.0);
        scrollable.set_focused(true);
        scrollable.on_event(
            &Event::Key(rih_core::KeyEvent {
                key: "PageUp".to_string(),
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            }),
            bounds,
        );
        assert_eq!(scrollable.offset(), 300.0);
    }

    #[test]
    fn scrollbar_is_proportional_and_hidden_when_content_fits() {
        let hidden = Scrollable::new("hidden", PaintChild, 100.0).with_style(LayoutStyle {
            width: Some(100.0),
            height: Some(100.0),
            ..LayoutStyle::default()
        });
        let bounds = Rect::new(0.0, 0.0, 100.0, 100.0);
        let mut list = DisplayList::new();
        hidden.paint_scrollbar(bounds, &mut list);
        assert!(list.commands().is_empty());

        let scrollable = Scrollable::new("scroll", PaintChild, 500.0).with_style(LayoutStyle {
            width: Some(100.0),
            height: Some(100.0),
            ..LayoutStyle::default()
        });
        scrollable.scroll_to(400.0);
        scrollable.paint_scrollbar(bounds, &mut list);
        let commands = list.commands();
        let (track, thumb) = match (&commands[0], &commands[1]) {
            (
                DrawCommand::FillRect { rect: track, .. },
                DrawCommand::FillRect { rect: thumb, .. },
            ) => (track, thumb),
            _ => panic!("scrollbar should emit rounded track and thumb rectangles"),
        };
        assert_eq!(track.size.height, 92.0);
        assert!((thumb.size.height - 20.0).abs() < f32::EPSILON);
        assert!((thumb.origin.y + thumb.size.height - 96.0).abs() < f32::EPSILON);
    }

    #[test]
    fn child_paint_is_wrapped_in_clip_and_scroll_transform_scopes() {
        let root = Scrollable::new("scroll", PaintChild, 500.0).with_style(LayoutStyle {
            width: Some(100.0),
            height: Some(100.0),
            ..LayoutStyle::default()
        });
        let mut app = UiApp::new(root);
        let output = app.render_frame(rih_core::Size::new(100.0, 100.0));
        let commands = output.display_list.commands();

        assert!(matches!(commands.first(), Some(DrawCommand::PushClip { .. })));
        assert!(matches!(commands.get(1), Some(DrawCommand::PushLayer { .. })));
        assert!(matches!(commands.get(2), Some(DrawCommand::FillRect { .. })));
        assert!(matches!(commands.get(3), Some(DrawCommand::PopLayer)));
        assert!(matches!(commands.get(4), Some(DrawCommand::PopClip)));
    }
}

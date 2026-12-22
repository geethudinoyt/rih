//! Slider primitive: a draggable value track with a knob.

use rih_core::{Event, PointerButton, Rect};
use rih_layout::LayoutStyle;
use rih_render::{
    BorderRadius, Brush, DisplayList, DrawCommand, SemanticAction, SemanticNode, SemanticRole,
};

use crate::theme::Tokens;
use crate::Widget;

const KNOB: f32 = 16.0;
const TRACK: f32 = 6.0;

/// A focusable continuous-value control.
pub struct Slider {
    pub id: String,
    pub value: f32,
    pub min: f32,
    pub max: f32,
    /// Keyboard increment for arrow keys.
    pub step: f32,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    pub focused: bool,
    drag: Option<u64>,
    on_change: Option<Box<dyn FnMut(f32)>>,
}

impl Slider {
    pub fn new(id: impl Into<String>, value: f32) -> Self {
        Self {
            id: id.into(),
            value,
            min: 0.0,
            max: 1.0,
            step: 0.05,
            style: LayoutStyle {
                height: Some(28.0),
                ..LayoutStyle::default()
            },
            tokens: Tokens::dark(),
            focused: false,
            drag: None,
            on_change: None,
        }
    }

    pub fn with_range(mut self, min: f32, max: f32) -> Self {
        if min.is_finite() && max.is_finite() && max > min {
            self.min = min;
            self.max = max;
            self.value = self.value.clamp(min, max);
        }
        self
    }

    pub fn with_step(mut self, step: f32) -> Self {
        if step.is_finite() && step > 0.0 {
            self.step = step;
        }
        self
    }

    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.tokens = tokens;
        self
    }

    pub fn on_change(mut self, handler: impl FnMut(f32) + 'static) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }

    /// Fraction of the way from `min` to `max`.
    fn fraction(&self) -> f32 {
        let span = self.max - self.min;
        if span <= 0.0 {
            0.0
        } else {
            ((self.value - self.min) / span).clamp(0.0, 1.0)
        }
    }

    fn update_value(&mut self, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        let clamped = value.clamp(self.min, self.max);
        if (clamped - self.value).abs() <= f32::EPSILON {
            return false;
        }
        self.value = clamped;
        if let Some(handler) = &mut self.on_change {
            handler(self.value);
        }
        true
    }

    fn set_from_x(&mut self, bounds: Rect, x: f32) -> bool {
        let width = bounds.size.width.max(1.0);
        let fraction = ((x - bounds.origin.x) / width).clamp(0.0, 1.0);
        self.update_value(self.min + fraction * (self.max - self.min))
    }
}

impl Widget for Slider {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let center_y = bounds.origin.y + bounds.size.height * 0.5;
        let track = Rect::new(
            bounds.origin.x + KNOB * 0.5,
            center_y - TRACK * 0.5,
            (bounds.size.width - KNOB).max(1.0),
            TRACK,
        );
        list.push(DrawCommand::FillRect {
            rect: track,
            brush: Brush::Solid(self.tokens.surface_raised),
            radius: BorderRadius::all(TRACK * 0.5),
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        let fraction = self.fraction();
        if fraction > 0.0 {
            list.push(DrawCommand::FillRect {
                rect: Rect::new(
                    track.origin.x,
                    track.origin.y,
                    track.size.width * fraction,
                    TRACK,
                ),
                brush: Brush::Solid(self.tokens.accent),
                radius: BorderRadius::all(TRACK * 0.5),
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }
        list.push(DrawCommand::FillRect {
            rect: Rect::new(
                track.origin.x + track.size.width * fraction - KNOB * 0.5,
                center_y - KNOB * 0.5,
                KNOB,
                KNOB,
            ),
            brush: Brush::Solid(self.tokens.text),
            radius: BorderRadius::all(KNOB * 0.5),
            border: self.focused.then_some(rih_render::Border {
                width: 2.0,
                color: self.tokens.accent,
            }),
            shadows: Vec::new(),
            backdrop: None,
        });
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        match event {
            Event::PointerDown(pointer)
                if pointer.button == Some(PointerButton::Primary)
                    && bounds.contains(pointer.position) =>
            {
                self.drag = Some(pointer.id);
                self.set_from_x(bounds, pointer.position.x);
                true
            }
            Event::PointerMove(pointer) if self.drag == Some(pointer.id) => {
                self.set_from_x(bounds, pointer.position.x);
                true
            }
            Event::PointerUp(pointer) if self.drag == Some(pointer.id) => {
                self.drag = None;
                true
            }
            Event::PointerCancel(pointer) if self.drag == Some(pointer.id) => {
                self.drag = None;
                true
            }
            Event::Key(key) if self.focused && key.pressed => match key.key.as_str() {
                "ArrowLeft" | "ArrowDown" => self.update_value(self.value - self.step),
                "ArrowRight" | "ArrowUp" => self.update_value(self.value + self.step),
                "Home" => self.update_value(self.min),
                "End" => self.update_value(self.max),
                _ => false,
            },
            _ => false,
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        if !focused {
            self.drag = None;
        }
    }

    fn set_value(&mut self, value: &str) -> bool {
        match value.trim().parse::<f32>() {
            Ok(parsed) => self.update_value(parsed),
            Err(_) => false,
        }
    }

    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::ResizeHorizontal
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Container, bounds);
        node.label = Some(self.id.clone());
        node.value = Some(format!("{:.2}", self.value));
        node.focused = self.focused;
        node.actions.push(SemanticAction::Focus);
        node.actions.push(SemanticAction::SetValue);
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::{Modifiers, Point, PointerEvent, PointerKind};

    fn bounds() -> Rect {
        Rect::new(0.0, 0.0, 100.0, 28.0)
    }

    fn pointer(x: f32) -> PointerEvent {
        PointerEvent {
            id: 5,
            kind: PointerKind::Mouse,
            position: Point::new(x, 14.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        }
    }

    #[test]
    fn click_and_drag_map_pointer_x_onto_the_range() {
        let mut slider = Slider::new("volume", 0.0).with_range(0.0, 200.0);
        assert!(slider.on_event(&Event::PointerDown(pointer(25.0)), bounds()));
        assert!((slider.value - 50.0).abs() < 0.01, "{}", slider.value);
        assert!(slider.on_event(&Event::PointerMove(pointer(75.0)), bounds()));
        assert!((slider.value - 150.0).abs() < 0.01, "{}", slider.value);
        assert!(slider.on_event(&Event::PointerUp(pointer(75.0)), bounds()));
        // Moves after release are ignored.
        assert!(!slider.on_event(&Event::PointerMove(pointer(10.0)), bounds()));
    }

    #[test]
    fn values_clamp_and_keyboard_steps_only_when_focused() {
        let mut slider = Slider::new("volume", 0.5).with_step(0.25);
        let right = Event::Key(rih_core::KeyEvent {
            key: "ArrowRight".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(!slider.on_event(&right, bounds()));
        slider.set_focused(true);
        assert!(slider.on_event(&right, bounds()));
        assert!((slider.value - 0.75).abs() < 1e-6);
        assert!(slider.on_event(&right, bounds()));
        assert_eq!(slider.value, 1.0);
        assert!(!slider.on_event(&right, bounds()), "already at the maximum");
    }

    #[test]
    fn change_callback_fires_once_per_value_and_semantics_expose_it() {
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen_clone = seen.clone();
        let mut slider =
            Slider::new("volume", 0.5).on_change(move |value| seen_clone.borrow_mut().push(value));
        assert!(slider.set_value("0.25"));
        assert!(!slider.set_value("0.25"));
        assert!(!slider.set_value("not a number"));
        assert_eq!(*seen.borrow(), vec![0.25]);

        let node = slider.semantic(bounds(), Vec::new());
        assert_eq!(node.value.as_deref(), Some("0.25"));
        assert!(node.actions.contains(&SemanticAction::SetValue));
    }

    #[test]
    fn paint_fills_proportionally_to_the_value() {
        let fill_width = |value: f32| {
            let mut list = DisplayList::new();
            Slider::new("volume", value).paint(bounds(), &mut list);
            let rects: Vec<_> = list
                .commands()
                .iter()
                .filter_map(|command| match command {
                    DrawCommand::FillRect { rect, .. } => Some(*rect),
                    _ => None,
                })
                .collect();
            rects[1].size.width
        };
        assert!(fill_width(0.75) > fill_width(0.25));
    }
}

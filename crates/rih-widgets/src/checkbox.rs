//! Checkbox primitive: a rounded box with a check mark and a text label.

use rih_core::{Event, Point, PointerButton, Rect};
use rih_layout::{AlignItems, LayoutStyle};
use rih_render::{
    Border, BorderRadius, Brush, DisplayList, DrawCommand, PathBuilder, SemanticAction,
    SemanticNode, SemanticRole,
};

use crate::label::{label_width, push_label};
use crate::theme::Tokens;
use crate::Widget;

const BOX: f32 = 18.0;
const GAP: f32 = 8.0;
const LABEL_SIZE: f32 = 14.0;

/// A focusable on/off control with a label.
pub struct Checkbox {
    pub id: String,
    pub label: String,
    pub checked: bool,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    pub focused: bool,
    on_change: Option<Box<dyn FnMut(bool)>>,
}

impl Checkbox {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            checked: false,
            style: LayoutStyle {
                height: Some(24.0),
                align_items: AlignItems::Center,
                ..LayoutStyle::default()
            },
            tokens: Tokens::dark(),
            focused: false,
            on_change: None,
        }
    }

    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.tokens = tokens;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn on_change(mut self, handler: impl FnMut(bool) + 'static) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }

    fn toggle(&mut self) {
        self.checked = !self.checked;
        if let Some(handler) = &mut self.on_change {
            handler(self.checked);
        }
    }
}

impl Widget for Checkbox {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        let mut style = self.style;
        if style.width.is_none() {
            style.width = Some(BOX + GAP + label_width(&self.label, LABEL_SIZE));
        }
        style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let box_y = bounds.origin.y + (bounds.size.height - BOX) * 0.5;
        let box_rect = Rect::new(bounds.origin.x, box_y, BOX, BOX);
        list.push(DrawCommand::FillRect {
            rect: box_rect,
            brush: Brush::Solid(if self.checked {
                self.tokens.accent
            } else {
                self.tokens.surface
            }),
            radius: BorderRadius::all(5.0),
            border: Some(Border {
                width: if self.focused { 2.0 } else { 1.0 },
                color: if self.focused || self.checked {
                    self.tokens.accent
                } else {
                    self.tokens.border
                },
            }),
            shadows: Vec::new(),
            backdrop: None,
        });
        if self.checked {
            let cx = box_rect.origin.x + BOX * 0.5;
            let cy = box_rect.origin.y + BOX * 0.5;
            let mut path = PathBuilder::new();
            path.move_to(cx - 4.0, cy)
                .line_to(cx - 1.0, cy + 3.0)
                .line_to(cx + 4.5, cy - 3.0);
            list.push(DrawCommand::StrokePath {
                path: path.build(),
                color: self.tokens.on_accent,
                width: 2.0,
            });
        }
        push_label(
            list,
            Point::new(box_rect.max_x() + GAP, box_y + 1.0),
            &self.label,
            LABEL_SIZE,
            self.tokens.text,
        );
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        match event {
            Event::PointerDown(pointer)
                if pointer.button == Some(PointerButton::Primary)
                    && bounds.contains(pointer.position) =>
            {
                self.toggle();
                true
            }
            Event::Key(key)
                if self.focused
                    && key.pressed
                    && matches!(key.key.as_str(), "Enter" | "Space" | " ") =>
            {
                if !key.repeat {
                    self.toggle();
                }
                true
            }
            _ => false,
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    fn perform_action(&mut self, action: SemanticAction) -> bool {
        if action == SemanticAction::Click {
            self.toggle();
            true
        } else {
            false
        }
    }

    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::Pointer
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Checkbox, bounds);
        node.label = Some(self.label.clone());
        node.value = Some(if self.checked { "checked" } else { "unchecked" }.to_string());
        node.focused = self.focused;
        node.actions.push(SemanticAction::Click);
        node.actions.push(SemanticAction::Focus);
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::{KeyEvent, Modifiers};

    fn checkbox() -> Checkbox {
        Checkbox::new("agree", "I agree")
    }

    #[test]
    fn pointer_and_keyboard_toggle_and_report_changes() {
        let changed = std::rc::Rc::new(std::cell::Cell::new(false));
        let changed_clone = changed.clone();
        let mut checkbox = checkbox().on_change(move |value| changed_clone.set(value));

        let click = Event::PointerDown(rih_core::PointerEvent {
            id: 1,
            kind: rih_core::PointerKind::Mouse,
            position: Point::new(4.0, 4.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        });
        assert!(checkbox.on_event(&click, Rect::new(0.0, 0.0, 120.0, 24.0)));
        assert!(checkbox.checked);
        assert!(changed.get());

        checkbox.set_focused(true);
        let space = Event::Key(KeyEvent {
            key: "Space".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(checkbox.on_event(&space, Rect::new(0.0, 0.0, 120.0, 24.0)));
        assert!(!checkbox.checked);
        assert!(!changed.get());
    }

    #[test]
    fn clicks_outside_the_bounds_and_keys_without_focus_do_nothing() {
        let mut checkbox = checkbox();
        let outside = Event::PointerDown(rih_core::PointerEvent {
            id: 1,
            kind: rih_core::PointerKind::Mouse,
            position: Point::new(200.0, 4.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        });
        assert!(!checkbox.on_event(&outside, Rect::new(0.0, 0.0, 120.0, 24.0)));
        let enter = Event::Key(KeyEvent {
            key: "Enter".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(!checkbox.on_event(&enter, Rect::new(0.0, 0.0, 120.0, 24.0)));
        assert!(!checkbox.checked);
    }

    #[test]
    fn paint_draws_the_check_mark_only_when_checked_and_semantics_carry_the_value() {
        let mut list = DisplayList::new();
        checkbox().paint(Rect::new(0.0, 0.0, 120.0, 24.0), &mut list);
        assert!(!list
            .commands()
            .iter()
            .any(|command| matches!(command, DrawCommand::StrokePath { .. })));

        let checked = checkbox().checked(true);
        let mut list = DisplayList::new();
        checked.paint(Rect::new(0.0, 0.0, 120.0, 24.0), &mut list);
        assert!(list
            .commands()
            .iter()
            .any(|command| matches!(command, DrawCommand::StrokePath { .. })));

        let node = checked.semantic(Rect::ZERO, Vec::new());
        assert_eq!(node.value.as_deref(), Some("checked"));
        assert_eq!(node.label.as_deref(), Some("I agree"));
        assert!(node.actions.contains(&SemanticAction::Click));
        assert_eq!(node.role, SemanticRole::Checkbox);
        assert!(checked.layout_style().width.unwrap() > BOX + GAP);
    }
}

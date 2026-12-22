//! Chip primitive: a small toggleable tag.

use rih_core::{Event, Point, PointerButton, Rect};
use rih_layout::{AlignItems, LayoutStyle};
use rih_render::{
    Border, BorderRadius, Brush, DisplayList, DrawCommand, SemanticAction, SemanticNode,
    SemanticRole,
};

use crate::label::{label_width, push_label};
use crate::theme::Tokens;
use crate::Widget;

const FONT: f32 = 12.0;
const PAD_X: f32 = 10.0;

/// A focusable filter chip that toggles its selected state.
pub struct Chip {
    pub id: String,
    pub label: String,
    pub selected: bool,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    pub focused: bool,
    on_click: Option<Box<dyn FnMut(bool)>>,
}

impl Chip {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            selected: false,
            style: LayoutStyle {
                height: Some(26.0),
                align_items: AlignItems::Center,
                ..LayoutStyle::default()
            },
            tokens: Tokens::dark(),
            focused: false,
            on_click: None,
        }
    }

    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.tokens = tokens;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Called with the new selected state whenever the chip toggles.
    pub fn on_click(mut self, handler: impl FnMut(bool) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    fn toggle(&mut self) {
        self.selected = !self.selected;
        if let Some(handler) = &mut self.on_click {
            handler(self.selected);
        }
    }
}

impl Widget for Chip {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        let mut style = self.style;
        if style.width.is_none() {
            style.width = Some(label_width(&self.label, FONT) + PAD_X * 2.0);
        }
        style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::FillRect {
            rect: bounds,
            brush: Brush::Solid(if self.selected {
                self.tokens.accent
            } else {
                self.tokens.surface
            }),
            radius: BorderRadius::all(bounds.size.height * 0.5),
            border: Some(Border {
                width: if self.focused { 2.0 } else { 1.0 },
                color: if self.focused || self.selected {
                    self.tokens.accent
                } else {
                    self.tokens.border
                },
            }),
            shadows: Vec::new(),
            backdrop: None,
        });
        let text_y = bounds.origin.y + (bounds.size.height - FONT * 1.4).max(0.0) * 0.5;
        push_label(
            list,
            Point::new(bounds.origin.x + PAD_X, text_y),
            &self.label,
            FONT,
            if self.selected {
                self.tokens.on_accent
            } else {
                self.tokens.text
            },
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
        let mut node = SemanticNode::new(&self.id, SemanticRole::Container, bounds);
        node.label = Some(self.label.clone());
        node.value = Some(
            if self.selected {
                "selected"
            } else {
                "unselected"
            }
            .to_string(),
        );
        node.focused = self.focused;
        node.actions.push(SemanticAction::Click);
        node.actions.push(SemanticAction::Focus);
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::{Modifiers, PointerKind};

    #[test]
    fn click_toggles_and_reports_the_new_state() {
        let states = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let states_clone = states.clone();
        let mut chip = Chip::new("filter", "Lofi")
            .selected(true)
            .on_click(move |selected| states_clone.borrow_mut().push(selected));
        let click = Event::PointerDown(rih_core::PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position: Point::new(4.0, 4.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        });
        assert!(chip.on_event(&click, Rect::new(0.0, 0.0, 80.0, 26.0)));
        assert!(!chip.selected);
        assert_eq!(*states.borrow(), vec![false]);
        assert_eq!(
            chip.semantic(Rect::ZERO, Vec::new()).value.as_deref(),
            Some("unselected")
        );
    }

    #[test]
    fn paints_filled_when_selected() {
        let mut list = DisplayList::new();
        Chip::new("filter", "Lofi")
            .selected(true)
            .paint(Rect::new(0.0, 0.0, 80.0, 26.0), &mut list);
        match list.commands().first() {
            Some(DrawCommand::FillRect { brush, .. }) => {
                assert_eq!(*brush, Brush::Solid(Tokens::dark().accent))
            }
            other => panic!("expected a pill, got {other:?}"),
        }
    }
}

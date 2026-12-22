//! Link primitive: accented, underlined, activatable text.

use rih_core::{Event, Point, PointerButton, Rect};
use rih_layout::LayoutStyle;
use rih_render::{Brush, DisplayList, DrawCommand, SemanticAction, SemanticNode, SemanticRole};

use crate::label::{label_width, push_label};
use crate::theme::Tokens;
use crate::Widget;

const FONT: f32 = 14.0;

/// A focusable text link; activation calls its handler.
pub struct Link {
    pub id: String,
    pub label: String,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    pub focused: bool,
    on_click: Option<Box<dyn FnMut()>>,
}

impl Link {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            style: LayoutStyle {
                height: Some(20.0),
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

    pub fn on_click(mut self, handler: impl FnMut() + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    fn activate(&mut self) {
        if let Some(handler) = &mut self.on_click {
            handler();
        }
    }
}

impl Widget for Link {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        let mut style = self.style;
        if style.width.is_none() {
            style.width = Some(label_width(&self.label, FONT).max(1.0));
        }
        style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        push_label(
            list,
            Point::new(bounds.origin.x, bounds.origin.y),
            &self.label,
            FONT,
            self.tokens.accent,
        );
        let underline_width = label_width(&self.label, FONT).min(bounds.size.width);
        list.push(DrawCommand::FillRect {
            rect: Rect::new(
                bounds.origin.x,
                bounds.origin.y + FONT * 1.35,
                underline_width,
                1.0,
            ),
            brush: Brush::Solid(if self.focused {
                self.tokens.accent
            } else {
                rih_core::Color {
                    a: 0.5,
                    ..self.tokens.accent
                }
            }),
            radius: rih_render::BorderRadius::ZERO,
            border: None,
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
                self.activate();
                true
            }
            Event::Key(key)
                if self.focused
                    && key.pressed
                    && matches!(key.key.as_str(), "Enter" | "Space" | " ") =>
            {
                if !key.repeat {
                    self.activate();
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
            self.activate();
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
    fn click_and_keyboard_activate_once_per_press() {
        let hits = std::rc::Rc::new(std::cell::Cell::new(0));
        let hits_clone = hits.clone();
        let mut link = Link::new("docs", "Read the docs")
            .on_click(move || hits_clone.set(hits_clone.get() + 1));
        let click = Event::PointerDown(rih_core::PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position: Point::new(4.0, 4.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        });
        assert!(link.on_event(&click, Rect::new(0.0, 0.0, 120.0, 20.0)));
        assert_eq!(hits.get(), 1);

        link.set_focused(true);
        let repeat = Event::Key(rih_core::KeyEvent {
            key: "Enter".into(),
            pressed: true,
            repeat: true,
            modifiers: Modifiers::default(),
        });
        assert!(link.on_event(&repeat, Rect::new(0.0, 0.0, 120.0, 20.0)));
        assert_eq!(hits.get(), 1, "key repeat must not re-activate");
    }

    #[test]
    fn paints_the_label_and_an_underline() {
        let mut list = DisplayList::new();
        Link::new("docs", "Docs").paint(Rect::new(0.0, 0.0, 60.0, 20.0), &mut list);
        assert_eq!(list.commands().len(), 2);
        assert!(
            matches!(list.commands()[1], DrawCommand::FillRect { rect, .. } if rect.size.height == 1.0)
        );
        assert!(Link::new("docs", "Docs").layout_style().width.unwrap() > 1.0);
    }
}

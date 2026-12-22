//! Switch primitive: a pill track with a sliding knob.

use rih_core::{Event, PointerButton, Rect};
use rih_layout::LayoutStyle;
use rih_render::{
    Border, BorderRadius, Brush, DisplayList, DrawCommand, SemanticAction, SemanticNode,
    SemanticRole,
};

use crate::theme::Tokens;
use crate::Widget;

const TRACK_W: f32 = 40.0;
const TRACK_H: f32 = 22.0;
const KNOB: f32 = 16.0;
const PAD: f32 = 3.0;

/// A focusable on/off control drawn as a toggle switch.
pub struct Switch {
    pub id: String,
    pub checked: bool,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    pub focused: bool,
    on_change: Option<Box<dyn FnMut(bool)>>,
}

impl Switch {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            checked: false,
            style: LayoutStyle {
                width: Some(TRACK_W),
                height: Some(TRACK_H),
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

impl Widget for Switch {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let track = Rect::new(
            bounds.origin.x,
            bounds.origin.y,
            TRACK_W.min(bounds.size.width).max(TRACK_H),
            TRACK_H.min(bounds.size.height),
        );
        list.push(DrawCommand::FillRect {
            rect: track,
            brush: Brush::Solid(if self.checked {
                self.tokens.accent
            } else {
                self.tokens.surface_raised
            }),
            radius: BorderRadius::all(track.size.height * 0.5),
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
        let knob_x = if self.checked {
            track.max_x() - PAD - KNOB
        } else {
            track.min_x() + PAD
        };
        list.push(DrawCommand::FillRect {
            rect: Rect::new(
                knob_x,
                track.origin.y + (track.size.height - KNOB) * 0.5,
                KNOB,
                KNOB,
            ),
            brush: Brush::Solid(if self.checked {
                self.tokens.on_accent
            } else {
                self.tokens.text_muted
            }),
            radius: BorderRadius::all(KNOB * 0.5),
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
        let mut node = SemanticNode::new(&self.id, SemanticRole::Switch, bounds);
        node.label = Some(self.id.clone());
        node.value = Some(if self.checked { "on" } else { "off" }.to_string());
        node.focused = self.focused;
        node.actions.push(SemanticAction::Click);
        node.actions.push(SemanticAction::Focus);
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::{Modifiers, Point, PointerEvent, PointerKind};

    fn bounds() -> Rect {
        Rect::new(0.0, 0.0, TRACK_W, TRACK_H)
    }

    fn click() -> Event {
        Event::PointerDown(PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position: Point::new(4.0, 4.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        })
    }

    #[test]
    fn knob_moves_with_the_state() {
        let knob_x = |checked: bool| {
            let mut list = DisplayList::new();
            Switch::new("toggle")
                .checked(checked)
                .paint(bounds(), &mut list);
            let rects: Vec<_> = list
                .commands()
                .iter()
                .filter_map(|command| match command {
                    DrawCommand::FillRect { rect, .. } => Some(*rect),
                    _ => None,
                })
                .collect();
            rects[1].origin.x
        };
        assert!(knob_x(true) > knob_x(false));
    }

    #[test]
    fn click_and_keyboard_toggle_through_the_public_api() {
        let changed = std::rc::Rc::new(std::cell::Cell::new(false));
        let changed_clone = changed.clone();
        let mut switch = Switch::new("toggle").on_change(move |value| changed_clone.set(value));
        assert!(switch.on_event(&click(), bounds()));
        assert!(switch.checked);
        assert!(changed.get());

        switch.set_focused(true);
        let enter = Event::Key(rih_core::KeyEvent {
            key: "Enter".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(switch.on_event(&enter, bounds()));
        assert!(!switch.checked);
    }

    #[test]
    fn semantics_expose_state_and_actions() {
        let switch = Switch::new("wifi").checked(true);
        let node = switch.semantic(bounds(), Vec::new());
        assert_eq!(node.role, SemanticRole::Switch);
        assert_eq!(node.label.as_deref(), Some("wifi"));
        assert_eq!(node.value.as_deref(), Some("on"));
        assert!(node.actions.contains(&SemanticAction::Click));
        assert!(node.actions.contains(&SemanticAction::Focus));
    }
}

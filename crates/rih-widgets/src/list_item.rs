//! List item primitive: a selectable two-line row.

use rih_core::{Event, Point, PointerButton, Rect};
use rih_layout::{AlignItems, LayoutStyle};
use rih_render::{Brush, DisplayList, DrawCommand, SemanticAction, SemanticNode, SemanticRole};

use crate::label::{label_width, push_label};
use crate::theme::Tokens;
use crate::Widget;

/// A focusable row with a title, an optional subtitle and optional trailing text.
pub struct ListItem {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub trailing: Option<String>,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    pub focused: bool,
    pub hovered: bool,
    on_click: Option<Box<dyn FnMut()>>,
}

impl ListItem {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitle: None,
            trailing: None,
            style: LayoutStyle {
                height: Some(52.0),
                align_items: AlignItems::Center,
                ..LayoutStyle::default()
            },
            tokens: Tokens::dark(),
            focused: false,
            hovered: false,
            on_click: None,
        }
    }

    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitle = Some(subtitle.into());
        self
    }

    pub fn with_trailing(mut self, trailing: impl Into<String>) -> Self {
        self.trailing = Some(trailing.into());
        self
    }

    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.tokens = tokens;
        self
    }

    pub fn with_style(mut self, style: LayoutStyle) -> Self {
        self.style = style;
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

    fn highlighted(&self) -> bool {
        self.hovered || self.focused
    }
}

impl Widget for ListItem {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        let mut style = self.style;
        if style.width.is_none() {
            // Text is painted, not a child, so intrinsic sizing must measure it here.
            let title = label_width(&self.title, self.tokens.text_body);
            let subtitle = self
                .subtitle
                .as_deref()
                .map(|text| label_width(text, self.tokens.text_caption))
                .unwrap_or(0.0);
            let trailing = self
                .trailing
                .as_deref()
                .map(|text| label_width(text, self.tokens.text_caption) + self.tokens.space_m)
                .unwrap_or(0.0);
            style.width =
                Some((title.max(subtitle).max(trailing) + self.tokens.space_m * 2.0).max(1.0));
        }
        style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        if self.highlighted() {
            list.push(DrawCommand::FillRect {
                rect: bounds,
                brush: Brush::Solid(self.tokens.surface_raised),
                radius: self.tokens.radius_s,
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
        }
        let text_x = bounds.origin.x + self.tokens.space_m;
        let title_y = if self.subtitle.is_some() {
            bounds.origin.y + bounds.size.height * 0.5 - 16.0
        } else {
            bounds.origin.y + bounds.size.height * 0.5 - 8.0
        };
        push_label(
            list,
            Point::new(text_x, title_y),
            &self.title,
            self.tokens.text_body,
            self.tokens.text,
        );
        if let Some(subtitle) = &self.subtitle {
            push_label(
                list,
                Point::new(text_x, title_y + 17.0),
                subtitle,
                self.tokens.text_caption,
                self.tokens.text_muted,
            );
        }
        if let Some(trailing) = &self.trailing {
            let width = label_width(trailing, self.tokens.text_caption);
            push_label(
                list,
                Point::new(bounds.max_x() - width - self.tokens.space_m, title_y),
                trailing,
                self.tokens.text_caption,
                self.tokens.text_muted,
            );
        }
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        match event {
            Event::PointerMove(pointer) => {
                self.hovered = bounds.contains(pointer.position);
                false
            }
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
        node.label = Some(self.title.clone());
        node.description.clone_from(&self.subtitle);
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

    fn bounds() -> Rect {
        Rect::new(0.0, 0.0, 240.0, 52.0)
    }

    #[test]
    fn click_and_enter_activate_and_semantics_name_the_row() {
        let hits = std::rc::Rc::new(std::cell::Cell::new(0));
        let hits_clone = hits.clone();
        let mut item = ListItem::new("track", "Midnight Drive")
            .with_subtitle("Neon Harbor")
            .on_click(move || hits_clone.set(hits_clone.get() + 1));

        let click = Event::PointerDown(rih_core::PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position: Point::new(20.0, 20.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        });
        assert!(item.on_event(&click, bounds()));
        assert_eq!(hits.get(), 1);

        item.set_focused(true);
        let enter = Event::Key(rih_core::KeyEvent {
            key: "Enter".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(item.on_event(&enter, bounds()));
        assert_eq!(hits.get(), 2);

        let node = item.semantic(bounds(), Vec::new());
        assert_eq!(node.label.as_deref(), Some("Midnight Drive"));
        assert_eq!(node.description.as_deref(), Some("Neon Harbor"));
        assert!(node.actions.contains(&SemanticAction::Click));
    }

    #[test]
    fn hover_highlights_and_paints_all_text_lines() {
        let mut item = ListItem::new("track", "Title")
            .with_subtitle("Subtitle")
            .with_trailing("3:41");
        let mut list = DisplayList::new();
        item.paint(bounds(), &mut list);
        // No highlight, title + subtitle + trailing labels.
        assert_eq!(list.commands().len(), 3);

        let hover = Event::PointerMove(rih_core::PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position: Point::new(4.0, 4.0),
            button: None,
            modifiers: Modifiers::default(),
        });
        assert!(!item.on_event(&hover, bounds()));
        assert!(item.hovered);
        let mut list = DisplayList::new();
        item.paint(bounds(), &mut list);
        assert_eq!(list.commands().len(), 4);
    }
}

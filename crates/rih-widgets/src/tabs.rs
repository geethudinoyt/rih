//! Tabs primitive: a focusable row of selectable sections.

use rih_core::{Event, Point, PointerButton, Rect};
use rih_layout::LayoutStyle;
use rih_render::{Brush, DisplayList, DrawCommand, SemanticAction, SemanticNode, SemanticRole};

use crate::label::{label_width, push_label};
use crate::theme::Tokens;
use crate::Widget;

/// A row of tab labels with one selection and an accent underline.
pub struct Tabs {
    pub id: String,
    pub labels: Vec<String>,
    pub selected: usize,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    pub focused: bool,
    on_change: Option<Box<dyn FnMut(usize)>>,
}

impl Tabs {
    pub fn new(id: impl Into<String>, labels: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            id: id.into(),
            labels: labels.into_iter().map(Into::into).collect(),
            selected: 0,
            style: LayoutStyle {
                height: Some(36.0),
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

    pub fn selected(mut self, index: usize) -> Self {
        if index < self.labels.len() {
            self.selected = index;
        }
        self
    }

    pub fn on_change(mut self, handler: impl FnMut(usize) + 'static) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }

    fn select(&mut self, index: usize) -> bool {
        if index >= self.labels.len() || index == self.selected {
            return false;
        }
        self.selected = index;
        if let Some(handler) = &mut self.on_change {
            handler(index);
        }
        true
    }

    fn tab_width(&self, bounds: Rect) -> f32 {
        bounds.size.width / self.labels.len().max(1) as f32
    }
}

impl Widget for Tabs {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        if self.labels.is_empty() {
            return;
        }
        let tab_width = self.tab_width(bounds);
        for (index, label) in self.labels.iter().enumerate() {
            let selected = index == self.selected;
            let width = label_width(label, self.tokens.text_body);
            let x = bounds.origin.x + tab_width * index as f32 + (tab_width - width) * 0.5;
            push_label(
                list,
                Point::new(x, bounds.origin.y + bounds.size.height * 0.5 - 9.0),
                label,
                self.tokens.text_body,
                if selected {
                    self.tokens.text
                } else {
                    self.tokens.text_muted
                },
            );
            if selected {
                list.push(DrawCommand::FillRect {
                    rect: Rect::new(
                        bounds.origin.x + tab_width * index as f32 + 8.0,
                        bounds.max_y() - 2.0,
                        (tab_width - 16.0).max(1.0),
                        2.0,
                    ),
                    brush: Brush::Solid(self.tokens.accent),
                    radius: rih_render::BorderRadius::all(1.0),
                    border: None,
                    shadows: Vec::new(),
                    backdrop: None,
                });
            }
        }
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        match event {
            Event::PointerDown(pointer)
                if pointer.button == Some(PointerButton::Primary)
                    && bounds.contains(pointer.position) =>
            {
                let tab_width = self.tab_width(bounds).max(1.0);
                let index = ((pointer.position.x - bounds.origin.x) / tab_width).floor() as usize;
                self.select(index)
            }
            Event::Key(key) if self.focused && key.pressed => match key.key.as_str() {
                "ArrowLeft" => self.select(self.selected.saturating_sub(1)),
                "ArrowRight" => {
                    self.select((self.selected + 1).min(self.labels.len().saturating_sub(1)))
                }
                "Home" => self.select(0),
                "End" => self.select(self.labels.len().saturating_sub(1)),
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
    }

    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::Pointer
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::TabList, bounds);
        node.label = Some("Tabs".to_string());
        node.value = self.labels.get(self.selected).cloned();
        node.focused = self.focused;
        node.actions.push(SemanticAction::Click);
        node.actions.push(SemanticAction::Focus);
        node.children = self
            .labels
            .iter()
            .enumerate()
            .map(|(index, label)| {
                let mut tab = SemanticNode::new(
                    format!("{}-tab-{index}", self.id),
                    SemanticRole::Tab,
                    bounds,
                );
                tab.label = Some(label.clone());
                tab.value = Some(
                    if index == self.selected {
                        "selected"
                    } else {
                        "unselected"
                    }
                    .to_string(),
                );
                tab.actions.push(SemanticAction::Click);
                tab.actions.push(SemanticAction::Focus);
                tab
            })
            .collect();
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::{KeyEvent, Modifiers, PointerKind};

    fn bounds() -> Rect {
        Rect::new(0.0, 0.0, 300.0, 36.0)
    }

    fn click_at(x: f32) -> Event {
        Event::PointerDown(rih_core::PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position: Point::new(x, 10.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        })
    }

    #[test]
    fn clicking_a_tab_selects_it_and_reports_the_change() {
        let changed = std::rc::Rc::new(std::cell::Cell::new(usize::MAX));
        let changed_clone = changed.clone();
        let mut tabs = Tabs::new("tabs", ["Search", "Queue", "Settings"])
            .on_change(move |index| changed_clone.set(index));

        assert!(tabs.on_event(&click_at(150.0), bounds()));
        assert_eq!(tabs.selected, 1);
        assert_eq!(changed.get(), 1);
        // Same tab again is not a change.
        assert!(!tabs.on_event(&click_at(150.0), bounds()));
        // Out of bounds is ignored.
        assert!(!tabs.on_event(&click_at(1000.0), bounds()));
    }

    #[test]
    fn arrow_keys_move_the_selection_only_when_focused() {
        let mut tabs = Tabs::new("tabs", ["A", "B", "C"]);
        let right = Event::Key(KeyEvent {
            key: "ArrowRight".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(!tabs.on_event(&right, bounds()));
        tabs.set_focused(true);
        assert!(tabs.on_event(&right, bounds()));
        assert_eq!(tabs.selected, 1);
        assert!(tabs.on_event(&right, bounds()));
        assert!(!tabs.on_event(&right, bounds()), "clamped at the last tab");
        let end = Event::Key(KeyEvent {
            key: "End".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(!tabs.on_event(&end, bounds()), "already at the end");
        let home = Event::Key(KeyEvent {
            key: "Home".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(tabs.on_event(&home, bounds()));
        assert_eq!(tabs.selected, 0);
    }

    #[test]
    fn paints_one_label_per_tab_and_an_underline_for_the_selected() {
        let mut list = DisplayList::new();
        Tabs::new("tabs", ["A", "B", "C"]).paint(bounds(), &mut list);
        assert_eq!(list.commands().len(), 4, "3 labels + 1 underline");

        let node = Tabs::new("tabs", ["A", "B", "C"])
            .selected(2)
            .semantic(bounds(), Vec::new());
        assert_eq!(node.role, SemanticRole::TabList);
        assert_eq!(node.children.len(), 3);
        assert_eq!(node.children[2].role, SemanticRole::Tab);
        assert_eq!(node.children[2].value.as_deref(), Some("selected"));
        assert_eq!(node.children[0].value.as_deref(), Some("unselected"));

        let node = Tabs::new("tabs", ["A", "B", "C"])
            .selected(2)
            .semantic(bounds(), Vec::new());
        assert_eq!(node.value.as_deref(), Some("C"));
    }
}

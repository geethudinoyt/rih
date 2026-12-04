//! Single-line editable text input with keyboard editing, IME commit, and semantics.

use rih_core::{Color, Event, KeyEvent, Point, PointerButton, Rect};
use rih_layout::LayoutStyle;
use rih_render::{
    Border, BorderRadius, Brush, DisplayList, DrawCommand, PathBuilder, SemanticAction,
    SemanticNode, SemanticRole,
};
use unicode_segmentation::UnicodeSegmentation;

use crate::Widget;

type ChangeHandler = Box<dyn FnMut(&str)>;

const LEFT_INSET: f32 = 10.0;
const TEXT_ADVANCE: f32 = 6.0;
const FONT_SIZE: f32 = 14.0;

/// A single-line text editor. Cursor and selection positions are UTF-8 byte offsets that are
/// always kept on extended grapheme-cluster boundaries. Text shaping can be added by a backend in a later step;
/// this initial widget uses RIH's deterministic bitmap text path for predictable editing.
pub struct TextField {
    pub id: String,
    pub value: String,
    pub placeholder: String,
    pub style: LayoutStyle,
    pub background: Color,
    pub text_color: Color,
    pub placeholder_color: Color,
    pub cursor_color: Color,
    pub focused: bool,
    cursor: usize,
    selection_anchor: Option<usize>,
    preedit: Option<String>,
    drag_pointer: Option<u64>,
    horizontal_scroll: usize,
    on_change: Option<ChangeHandler>,
}

impl TextField {
    pub fn new(id: impl Into<String>, value: impl Into<String>) -> Self {
        let value = value.into();
        let value = single_line_value(&value);
        let cursor = value.len();
        Self {
            id: id.into(),
            value,
            placeholder: String::new(),
            style: LayoutStyle {
                width: Some(240.0),
                height: Some(40.0),
                ..Default::default()
            },
            background: Color::from_hex(0x111827),
            text_color: Color::from_hex(0xF9FAFB),
            placeholder_color: Color::from_hex(0x9CA3AF),
            cursor_color: Color::from_hex(0x60A5FA),
            focused: false,
            cursor,
            selection_anchor: None,
            preedit: None,
            drag_pointer: None,
            horizontal_scroll: 0,
            on_change: None,
        }
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    pub fn with_style(mut self, style: LayoutStyle) -> Self {
        self.style = style;
        self
    }

    pub fn on_change(mut self, handler: impl FnMut(&str) + 'static) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }

    /// Replaces the value and moves the cursor to the end. Returns whether it changed.
    pub fn set_value(&mut self, value: &str) -> bool {
        let value = single_line_value(value);
        if self.value == value {
            return false;
        }
        self.value = value;
        self.cursor = self.value.len();
        self.selection_anchor = None;
        self.preedit = None;
        self.drag_pointer = None;
        self.ensure_cursor_visible(self.configured_visible_chars());
        self.notify_change();
        true
    }

    fn notify_change(&mut self) {
        if let Some(handler) = &mut self.on_change {
            handler(&self.value);
        }
    }

    fn configured_visible_chars(&self) -> usize {
        let width = self.style.width.unwrap_or(240.0);
        ((width - LEFT_INSET * 2.0).max(TEXT_ADVANCE) / TEXT_ADVANCE).floor() as usize
    }

    fn selection(&self) -> Option<(usize, usize)> {
        let anchor = self.selection_anchor?;
        (anchor != self.cursor).then_some((anchor.min(self.cursor), anchor.max(self.cursor)))
    }

    fn composition_range(&self) -> (usize, usize) {
        self.selection().unwrap_or((self.cursor, self.cursor))
    }

    fn display_value(&self) -> String {
        let Some(preedit) = &self.preedit else {
            return self.value.clone();
        };
        let (start, end) = self.composition_range();
        format!("{}{}{}", &self.value[..start], preedit, &self.value[end..])
    }

    fn visual_cursor_graphemes(&self) -> usize {
        if let Some(preedit) = &self.preedit {
            let (start, _) = self.composition_range();
            self.value[..start].graphemes(true).count() + preedit.graphemes(true).count()
        } else {
            self.value[..self.cursor].graphemes(true).count()
        }
    }

    fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            return false;
        };
        self.value.replace_range(start..end, "");
        self.cursor = start;
        self.selection_anchor = None;
        self.notify_change();
        true
    }

    fn replace_selection(&mut self, inserted: &str) -> bool {
        let (start, end) = self.selection().unwrap_or((self.cursor, self.cursor));
        let inserted = single_line_value(inserted);
        if start == end && inserted.is_empty() {
            return false;
        }
        self.value.replace_range(start..end, &inserted);
        self.cursor = start + inserted.len();
        self.selection_anchor = None;
        self.notify_change();
        true
    }

    fn move_cursor(&mut self, next: usize, extend_selection: bool) {
        if extend_selection {
            self.selection_anchor.get_or_insert(self.cursor);
        } else {
            self.selection_anchor = None;
        }
        self.cursor = next;
    }

    fn ensure_cursor_visible(&mut self, visible_chars: usize) {
        let visible_chars = visible_chars.max(1);
        let cursor_chars = self.visual_cursor_graphemes();
        if cursor_chars < self.horizontal_scroll {
            self.horizontal_scroll = cursor_chars;
        } else if cursor_chars >= self.horizontal_scroll.saturating_add(visible_chars) {
            self.horizontal_scroll = cursor_chars + 1 - visible_chars;
        }
    }

    fn handle_key(&mut self, key: &KeyEvent, visible_chars: usize) -> bool {
        let name = key.key.as_str();
        if self.preedit.is_some() {
            if name == "Escape" && key.pressed {
                self.preedit = None;
                self.ensure_cursor_visible(visible_chars);
            }
            return true;
        }
        if key.modifiers.ctrl || key.modifiers.meta {
            if name.eq_ignore_ascii_case("a") && key.pressed && !key.repeat {
                self.selection_anchor = Some(0);
                self.cursor = self.value.len();
                return true;
            }
            return false;
        }
        if !matches!(
            name,
            "Backspace" | "Delete" | "ArrowLeft" | "ArrowRight" | "Home" | "End"
        ) {
            return false;
        }
        if !key.pressed {
            return true;
        }
        if key.repeat && matches!(name, "Home" | "End") {
            return true;
        }

        let _changed = match name {
            "Backspace" => {
                if self.selection().is_some() {
                    self.delete_selection()
                } else if self.cursor > 0 {
                    let previous = previous_grapheme_boundary(&self.value, self.cursor);
                    self.value.replace_range(previous..self.cursor, "");
                    self.cursor = previous;
                    self.notify_change();
                    true
                } else {
                    false
                }
            }
            "Delete" => {
                if self.selection().is_some() {
                    self.delete_selection()
                } else if self.cursor < self.value.len() {
                    let next = next_grapheme_boundary(&self.value, self.cursor);
                    self.value.replace_range(self.cursor..next, "");
                    self.notify_change();
                    true
                } else {
                    false
                }
            }
            "ArrowLeft" | "ArrowRight" => {
                let next = if !key.modifiers.shift {
                    if let Some((start, end)) = self.selection() {
                        if name == "ArrowLeft" {
                            start
                        } else {
                            end
                        }
                    } else if name == "ArrowLeft" {
                        previous_grapheme_boundary(&self.value, self.cursor)
                    } else {
                        next_grapheme_boundary(&self.value, self.cursor)
                    }
                } else if name == "ArrowLeft" {
                    previous_grapheme_boundary(&self.value, self.cursor)
                } else {
                    next_grapheme_boundary(&self.value, self.cursor)
                };
                self.move_cursor(next, key.modifiers.shift);
                false
            }
            "Home" => {
                self.move_cursor(0, key.modifiers.shift);
                false
            }
            "End" => {
                self.move_cursor(self.value.len(), key.modifiers.shift);
                false
            }
            _ => false,
        };
        self.ensure_cursor_visible(visible_chars);
        true
    }

    fn handle_text_input(&mut self, text: &str, visible_chars: usize) -> bool {
        let filtered = single_line_value(text);
        if filtered.is_empty() {
            return false;
        }
        self.replace_selection(&filtered);
        self.ensure_cursor_visible(visible_chars);
        true
    }

    fn cursor_at(&self, bounds: Rect, position: Point) -> usize {
        let clicked_chars =
            ((position.x - bounds.origin.x - LEFT_INSET).max(0.0) / TEXT_ADVANCE).round() as usize;
        grapheme_to_byte(
            &self.value,
            self.horizontal_scroll.saturating_add(clicked_chars),
        )
    }

    fn visible_chars(bounds: Rect) -> usize {
        ((bounds.size.width - LEFT_INSET * 2.0).max(TEXT_ADVANCE) / TEXT_ADVANCE).floor() as usize
    }
}

impl Widget for TextField {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let radius = BorderRadius::all(6.0);
        list.push(DrawCommand::FillRect {
            rect: bounds,
            brush: Brush::Solid(self.background),
            radius,
            border: Some(Border {
                width: if self.focused { 2.0 } else { 1.0 },
                color: if self.focused {
                    self.cursor_color
                } else {
                    Color::from_hex(0x374151)
                },
            }),
            shadows: Vec::new(),
            backdrop: None,
        });

        let visible_chars = Self::visible_chars(bounds);
        let display_value = self.display_value();
        let display_start = grapheme_to_byte(&display_value, self.horizontal_scroll);
        let display_end = grapheme_to_byte(
            &display_value,
            self.horizontal_scroll.saturating_add(visible_chars),
        );
        let shown = if display_value.is_empty() {
            self.placeholder.as_str()
        } else {
            &display_value[display_start..display_end]
        };
        let text_color = if display_value.is_empty() {
            self.placeholder_color
        } else {
            self.text_color
        };
        let text_origin = Point::new(bounds.origin.x + LEFT_INSET, bounds.origin.y + 12.0);
        list.push(DrawCommand::PushClip {
            rect: bounds,
            radius,
        });
        list.push(DrawCommand::DrawText {
            origin: text_origin,
            text: shown.to_string(),
            color: text_color,
            font_size: FONT_SIZE,
        });

        if self.focused {
            if self.preedit.is_none() {
                if let Some((start, end)) = self.selection() {
                    let start_chars = self.value[..start]
                        .graphemes(true)
                        .count()
                        .saturating_sub(self.horizontal_scroll);
                    let selected_chars = self.value[start..end].graphemes(true).count();
                    if selected_chars > 0 {
                        list.push(DrawCommand::FillRect {
                            rect: Rect::new(
                                text_origin.x + start_chars as f32 * TEXT_ADVANCE,
                                text_origin.y,
                                selected_chars as f32 * TEXT_ADVANCE,
                                10.0,
                            ),
                            brush: Brush::Solid(Color::rgba(0.20, 0.45, 0.85, 0.45)),
                            radius: BorderRadius::ZERO,
                            border: None,
                            shadows: Vec::new(),
                            backdrop: None,
                        });
                        list.push(DrawCommand::DrawText {
                            origin: text_origin,
                            text: shown.to_string(),
                            color: text_color,
                            font_size: FONT_SIZE,
                        });
                    }
                }
            } else if let Some(preedit) = &self.preedit {
                let (start, _) = self.composition_range();
                let start_chars = self.value[..start].graphemes(true).count();
                let preedit_chars = preedit.graphemes(true).count();
                let x0 = text_origin.x
                    + start_chars.saturating_sub(self.horizontal_scroll) as f32 * TEXT_ADVANCE;
                let x1 = x0 + preedit_chars as f32 * TEXT_ADVANCE;
                let mut underline = PathBuilder::new();
                underline
                    .move_to(x0, text_origin.y + 10.5)
                    .line_to(x1, text_origin.y + 10.5);
                list.push(DrawCommand::StrokePath {
                    path: underline.build(),
                    color: self.cursor_color,
                    width: 1.0,
                });
            }
            let cursor_chars = self
                .visual_cursor_graphemes()
                .saturating_sub(self.horizontal_scroll);
            let cursor_x = text_origin.x + cursor_chars as f32 * TEXT_ADVANCE;
            let mut caret = PathBuilder::new();
            caret
                .move_to(cursor_x, text_origin.y - 1.0)
                .line_to(cursor_x, text_origin.y + 10.0);
            list.push(DrawCommand::StrokePath {
                path: caret.build(),
                color: self.cursor_color,
                width: 1.5,
            });
        }
        list.push(DrawCommand::PopClip);
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        match event {
            Event::PointerDown(pointer)
                if pointer.button == Some(PointerButton::Primary)
                    && bounds.contains(pointer.position) =>
            {
                self.preedit = None;
                let target = self.cursor_at(bounds, pointer.position);
                if pointer.modifiers.shift {
                    self.selection_anchor.get_or_insert(self.cursor);
                } else {
                    self.selection_anchor = Some(target);
                }
                self.cursor = target;
                self.drag_pointer = Some(pointer.id);
                self.ensure_cursor_visible(Self::visible_chars(bounds));
                true
            }
            Event::PointerMove(pointer) if self.drag_pointer == Some(pointer.id) => {
                self.cursor = self.cursor_at(bounds, pointer.position);
                self.ensure_cursor_visible(Self::visible_chars(bounds));
                true
            }
            Event::PointerUp(pointer)
                if pointer.button == Some(PointerButton::Primary)
                    && self.drag_pointer == Some(pointer.id) =>
            {
                self.cursor = self.cursor_at(bounds, pointer.position);
                self.drag_pointer = None;
                if self.selection().is_none() {
                    self.selection_anchor = None;
                }
                self.ensure_cursor_visible(Self::visible_chars(bounds));
                true
            }
            Event::PointerCancel(pointer) if self.drag_pointer == Some(pointer.id) => {
                self.drag_pointer = None;
                if self.selection().is_none() {
                    self.selection_anchor = None;
                }
                true
            }
            Event::TextInput(text) if self.focused => {
                self.preedit = None;
                self.handle_text_input(text, Self::visible_chars(bounds))
            }
            Event::ImePreedit(text) if self.focused => {
                let preedit = single_line_value(text);
                self.preedit = (!preedit.is_empty()).then_some(preedit);
                self.ensure_cursor_visible(Self::visible_chars(bounds));
                true
            }
            Event::Key(key) if self.focused => self.handle_key(key, Self::visible_chars(bounds)),
            Event::FocusChanged(false) => {
                self.selection_anchor = None;
                self.preedit = None;
                self.drag_pointer = None;
                false
            }
            _ => false,
        }
    }

    fn is_focusable(&self) -> bool {
        true
    }

    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
        if !focused {
            self.selection_anchor = None;
            self.drag_pointer = None;
        }
    }

    fn set_value(&mut self, value: &str) -> bool {
        TextField::set_value(self, value)
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::TextInput, bounds);
        node.value = Some(self.value.clone());
        node.label = (!self.placeholder.is_empty()).then(|| self.placeholder.clone());
        node.actions.push(SemanticAction::Focus);
        node.actions.push(SemanticAction::SetValue);
        node.focused = self.focused;
        node
    }
}

fn single_line_value(value: &str) -> String {
    value
        .chars()
        .filter(|character| !character.is_control())
        .collect()
}

fn previous_grapheme_boundary(value: &str, index: usize) -> usize {
    value[..index]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(offset, _)| offset)
}

fn next_grapheme_boundary(value: &str, index: usize) -> usize {
    if index >= value.len() {
        value.len()
    } else {
        index + value[index..].graphemes(true).next().map_or(0, str::len)
    }
}

fn grapheme_to_byte(value: &str, grapheme_index: usize) -> usize {
    value
        .grapheme_indices(true)
        .nth(grapheme_index)
        .map_or(value.len(), |(offset, _)| offset)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::Modifiers;

    fn key(name: &str, pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key(KeyEvent {
            key: name.to_string(),
            pressed,
            repeat: false,
            modifiers,
        })
    }

    #[test]
    fn edits_unicode_on_grapheme_boundaries_and_replaces_selection() {
        let bounds = Rect::new(0.0, 0.0, 120.0, 40.0);
        let mut field = TextField::new("field", "hé");
        field.set_focused(true);

        assert!(field.on_event(&key("Backspace", true, Modifiers::default()), bounds));
        assert_eq!(field.value, "h");
        assert!(field.on_event(&Event::TextInput("🦀".into()), bounds));
        assert_eq!(field.value, "h🦀");

        let select_all = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        assert!(field.on_event(&key("a", true, select_all), bounds));
        assert!(field.on_event(&Event::TextInput("नमस्ते".into()), bounds));
        assert_eq!(field.value, "नमस्ते");
    }

    #[test]
    fn backspace_delete_and_navigation_preserve_extended_graphemes() {
        let bounds = Rect::new(0.0, 0.0, 240.0, 40.0);
        for grapheme in ["e\u{301}", "👨‍👩‍👧‍👦"] {
            let mut field = TextField::new("field", grapheme);
            field.set_focused(true);
            assert!(field.on_event(&key("Backspace", true, Modifiers::default()), bounds));
            assert!(
                field.value.is_empty(),
                "Backspace split grapheme {grapheme:?}"
            );
        }

        let mut field = TextField::new("field", "e\u{301}x");
        field.set_focused(true);
        assert!(field.on_event(&key("ArrowLeft", true, Modifiers::default()), bounds));
        assert!(field.on_event(&key("Backspace", true, Modifiers::default()), bounds));
        assert_eq!(field.value, "x", "navigation or deletion split a grapheme");

        let mut field = TextField::new("field", "👩🏽‍🚀");
        field.set_focused(true);
        assert!(field.on_event(&key("Home", true, Modifiers::default()), bounds));
        assert!(field.on_event(&key("Delete", true, Modifiers::default()), bounds));
        assert!(field.value.is_empty(), "Delete split an emoji grapheme");
    }

    #[test]
    fn ime_preedit_replaces_selection_visually_and_commit_updates_value() {
        let bounds = Rect::new(0.0, 0.0, 240.0, 40.0);
        let mut field = TextField::new("field", "hello");
        field.set_focused(true);
        let select_all = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        field.on_event(&key("a", true, select_all), bounds);

        assert!(field.on_event(&Event::ImePreedit("नम".into()), bounds));
        assert_eq!(field.value, "hello", "preedit mutated committed text");
        assert!(field.on_event(&key("Backspace", true, Modifiers::default()), bounds));
        assert_eq!(
            field.value, "hello",
            "composition key edited committed text"
        );
        let mut display = DisplayList::new();
        field.paint(bounds, &mut display);
        assert!(display.commands().iter().any(|command| matches!(
            command,
            DrawCommand::DrawText { text, .. } if text == "नम"
        )));
        assert_eq!(
            display
                .commands()
                .iter()
                .filter(|command| matches!(command, DrawCommand::StrokePath { .. }))
                .count(),
            2,
            "preedit underline and insertion caret should both render"
        );

        assert!(field.on_event(&Event::TextInput("नमस्ते".into()), bounds));
        assert_eq!(field.value, "नमस्ते");
        assert!(field.preedit.is_none());

        field.on_event(&Event::ImePreedit("temporary".into()), bounds);
        assert!(field.on_event(&Event::ImePreedit(String::new()), bounds));
        assert!(
            field.preedit.is_none(),
            "empty preedit should cancel composition"
        );

        field.on_event(&Event::ImePreedit("escape me".into()), bounds);
        assert!(field.on_event(&key("Escape", true, Modifiers::default()), bounds));
        assert!(field.preedit.is_none(), "Escape should cancel composition");

        field.on_event(&Event::ImePreedit("focus me".into()), bounds);
        field.on_event(&Event::FocusChanged(false), bounds);
        assert!(
            field.preedit.is_none(),
            "focus loss should cancel composition"
        );
        assert_eq!(field.value, "नमस्ते");
    }

    #[test]
    fn backspace_and_delete_remove_selected_text_once() {
        let bounds = Rect::new(0.0, 0.0, 120.0, 40.0);
        let mut field = TextField::new("field", "abcd");
        field.set_focused(true);
        field.on_event(
            &key(
                "a",
                true,
                Modifiers {
                    ctrl: true,
                    ..Modifiers::default()
                },
            ),
            bounds,
        );
        field.on_event(&key("Backspace", true, Modifiers::default()), bounds);
        assert!(field.value.is_empty());
    }

    #[test]
    fn long_values_keep_the_end_cursor_visible_and_filter_line_breaks() {
        let mut field = TextField::new("field", "");
        let long = format!("{}\n", "a".repeat(80));
        assert!(field.set_value(&long));
        assert_eq!(field.value, "a".repeat(80));
        assert!(field.horizontal_scroll > 0);
        let cursor_chars = field.value[..field.cursor].graphemes(true).count();
        assert!(cursor_chars <= field.horizontal_scroll + field.configured_visible_chars());
    }

    #[test]
    fn semantic_node_exposes_value_focus_and_set_value() {
        let field = TextField::new("query", "hello").with_placeholder("Search");
        let node = field.semantic(Rect::new(0.0, 0.0, 240.0, 40.0), Vec::new());
        assert_eq!(node.role, SemanticRole::TextInput);
        assert_eq!(node.value.as_deref(), Some("hello"));
        assert_eq!(node.label.as_deref(), Some("Search"));
        assert!(node.actions.contains(&SemanticAction::Focus));
        assert!(node.actions.contains(&SemanticAction::SetValue));
    }
}

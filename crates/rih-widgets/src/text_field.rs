//! Single-line editable text input with keyboard editing, IME commit, and semantics.

use std::cell::RefCell;
use std::sync::Arc;

use rih_core::{Color, Event, KeyEvent, Point, PointerButton, Rect};
use rih_layout::LayoutStyle;
use rih_render::{
    Border, BorderRadius, Brush, DisplayList, DrawCommand, PathBuilder, SemanticAction,
    SemanticNode, SemanticRole,
};
use rih_text::{CaretAffinity, TextConstraints, TextLayout, TextShaper, TextStyle, TextWrap};
use unicode_segmentation::UnicodeSegmentation;

use crate::Widget;

type ChangeHandler = Box<dyn FnMut(&str)>;

#[derive(Clone)]
struct EditSnapshot {
    value: String,
    cursor: usize,
    cursor_affinity: CaretAffinity,
    selection_anchor: Option<usize>,
    selection_anchor_affinity: CaretAffinity,
}

const MAX_UNDO_STEPS: usize = 100;
const LEFT_INSET: f32 = 10.0;
const TOP_INSET: f32 = 8.0;

/// Cached shaped layout: source text, width bits (`u32::MAX` when unbounded), layout.
type LayoutCache = Option<(String, u32, Option<Arc<TextLayout>>)>;
const TEXT_ADVANCE: f32 = 6.0;
const FONT_SIZE: f32 = 14.0;

/// A single-line text editor. Cursor and selection positions are UTF-8 byte offsets that are
/// always kept on extended grapheme-cluster boundaries. Optional shaping supplies glyph rendering
/// and geometry; a bounded local history supports undo and redo.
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
    cursor_affinity: CaretAffinity,
    selection_anchor: Option<usize>,
    selection_anchor_affinity: CaretAffinity,
    preedit: Option<String>,
    drag_pointer: Option<u64>,
    horizontal_scroll: usize,
    /// Vertical scroll offset in pixels for multi-line fields.
    vertical_scroll: f32,
    /// Bounds from the last paint, used to scroll the caret into view on events.
    last_viewport: std::cell::Cell<Option<Rect>>,
    /// Accepts line breaks and wraps its text.
    multiline: bool,
    on_change: Option<ChangeHandler>,
    text_shaper: Option<Arc<dyn TextShaper>>,
    accessible_label: Option<String>,
    accessible_description: Option<String>,
    text_style: TextStyle,
    layout_cache: RefCell<LayoutCache>,
    undo_stack: Vec<EditSnapshot>,
    redo_stack: Vec<EditSnapshot>,
}

impl TextField {
    pub fn new(id: impl Into<String>, value: impl Into<String>) -> Self {
        Self::build(id, value, false)
    }

    /// A field that accepts line breaks, wraps its text and navigates lines.
    pub fn multiline(id: impl Into<String>, value: impl Into<String>) -> Self {
        Self::build(id, value, true)
    }

    fn build(id: impl Into<String>, value: impl Into<String>, multiline: bool) -> Self {
        let value = value.into();
        let value = if multiline {
            normalize_newlines(&value)
        } else {
            single_line_value(&value)
        };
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
            cursor_affinity: if cursor == 0 {
                CaretAffinity::Downstream
            } else {
                CaretAffinity::Upstream
            },
            selection_anchor: None,
            selection_anchor_affinity: CaretAffinity::Downstream,
            preedit: None,
            drag_pointer: None,
            horizontal_scroll: 0,
            vertical_scroll: 0.0,
            last_viewport: std::cell::Cell::new(None),
            on_change: None,
            text_shaper: None,
            accessible_label: None,
            accessible_description: None,
            text_style: TextStyle {
                font_size: FONT_SIZE,
                wrap: if multiline {
                    TextWrap::Word
                } else {
                    TextWrap::NoWrap
                },
                ..TextStyle::default()
            },
            multiline,
            layout_cache: RefCell::new(None),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }

    pub fn with_placeholder(mut self, placeholder: impl Into<String>) -> Self {
        self.placeholder = placeholder.into();
        self
    }

    /// Sets the control's semantic/accessibility label.
    ///
    /// A placeholder is a visual hint, not a substitute for an accessible name; provide this label
    /// when the field must be discoverable independently of its current value or placeholder.
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Adds help text that supplements the field's accessible name and value.
    pub fn with_accessible_description(mut self, description: impl Into<String>) -> Self {
        self.accessible_description = Some(description.into());
        self
    }

    pub fn with_style(mut self, style: LayoutStyle) -> Self {
        self.style = style;
        self
    }

    /// Styles the field from the token set (surface, text, placeholder, caret).
    pub fn with_tokens(mut self, tokens: crate::Tokens) -> Self {
        self.background = tokens.surface;
        self.text_color = tokens.text;
        self.placeholder_color = tokens.text_muted;
        self.cursor_color = tokens.accent;
        self
    }

    /// Uses a backend shaper for glyph rendering and caret/selection geometry.
    /// Invalid or unsupported layouts fall back to deterministic fixed-advance text behavior.
    pub fn with_shaper(mut self, shaper: impl TextShaper + 'static) -> Self {
        self.text_shaper = Some(Arc::new(shaper));
        self.layout_cache = RefCell::new(None);
        self
    }

    /// Shares a shaping backend between fields when its implementation supports sharing.
    pub fn with_shared_shaper(mut self, shaper: Arc<dyn TextShaper>) -> Self {
        self.text_shaper = Some(shaper);
        self.layout_cache = RefCell::new(None);
        self
    }

    /// Sets font and shaping properties used by the optional text shaper.
    pub fn with_text_style(mut self, style: TextStyle) -> Self {
        self.text_style = style;
        self.layout_cache = RefCell::new(None);
        self
    }

    pub fn on_change(mut self, handler: impl FnMut(&str) + 'static) -> Self {
        self.on_change = Some(Box::new(handler));
        self
    }

    /// Replaces the value and moves the cursor to the end. Returns whether it changed.
    pub fn set_value(&mut self, value: &str) -> bool {
        let value = self.sanitize(value);
        if self.value == value {
            return false;
        }
        self.value = value;
        self.cursor = self.value.len();
        self.cursor_affinity = if self.cursor == 0 {
            CaretAffinity::Downstream
        } else {
            CaretAffinity::Upstream
        };
        self.selection_anchor = None;
        self.selection_anchor_affinity = CaretAffinity::Downstream;
        self.preedit = None;
        self.drag_pointer = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.ensure_cursor_visible(self.configured_visible_chars());
        self.notify_change();
        true
    }

    fn notify_change(&mut self) {
        if let Some(handler) = &mut self.on_change {
            handler(&self.value);
        }
    }

    fn snapshot(&self) -> EditSnapshot {
        EditSnapshot {
            value: self.value.clone(),
            cursor: self.cursor,
            cursor_affinity: self.cursor_affinity,
            selection_anchor: self.selection_anchor,
            selection_anchor_affinity: self.selection_anchor_affinity,
        }
    }

    fn record_undo(&mut self) {
        self.undo_stack.push(self.snapshot());
        if self.undo_stack.len() > MAX_UNDO_STEPS {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
    }

    fn restore_snapshot(&mut self, snapshot: EditSnapshot) {
        self.value = snapshot.value;
        self.cursor = snapshot.cursor.min(self.value.len());
        self.cursor_affinity = snapshot.cursor_affinity;
        self.selection_anchor = snapshot
            .selection_anchor
            .filter(|&anchor| anchor <= self.value.len());
        self.selection_anchor_affinity = snapshot.selection_anchor_affinity;
        self.preedit = None;
        self.ensure_cursor_visible(self.configured_visible_chars());
        self.notify_change();
    }

    fn undo(&mut self) -> bool {
        let Some(snapshot) = self.undo_stack.pop() else {
            return false;
        };
        self.redo_stack.push(self.snapshot());
        self.restore_snapshot(snapshot);
        true
    }

    fn redo(&mut self) -> bool {
        let Some(snapshot) = self.redo_stack.pop() else {
            return false;
        };
        self.undo_stack.push(self.snapshot());
        self.restore_snapshot(snapshot);
        true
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

    fn visual_cursor_byte_index(&self) -> usize {
        self.preedit.as_ref().map_or(self.cursor, |preedit| {
            let (start, _) = self.composition_range();
            start + preedit.len()
        })
    }

    fn visual_cursor_affinity(&self) -> CaretAffinity {
        if self.preedit.is_some() {
            CaretAffinity::Upstream
        } else {
            self.cursor_affinity
        }
    }

    fn shaped_layout_for(&self, source: &str, max_width: Option<f32>) -> Option<Arc<TextLayout>> {
        let shaper = self.text_shaper.as_ref()?;
        let width_key = max_width.map(f32::to_bits).unwrap_or(u32::MAX);
        {
            let cache = self.layout_cache.borrow();
            if let Some((cached_source, cached_width, layout)) = cache.as_ref() {
                if cached_source == source && *cached_width == width_key {
                    return layout.clone();
                }
            }
        }

        let constraints = TextConstraints {
            max_width,
            ..TextConstraints::default()
        };
        let layout = self
            .text_style
            .validate()
            .ok()
            .and_then(|()| shaper.shape(source, &self.text_style, constraints).ok())
            .filter(|layout| {
                layout.validate_for(source).is_ok()
                    && (!layout.lines.is_empty() || source.is_empty())
            })
            .map(Arc::new);
        *self.layout_cache.borrow_mut() = Some((source.to_owned(), width_key, layout.clone()));
        layout
    }

    /// Byte range of the line containing `cursor`.
    fn line_bounds(value: &str, cursor: usize) -> (usize, usize) {
        let cursor = cursor.min(value.len());
        let start = value[..cursor]
            .rfind('\n')
            .map(|index| index + 1)
            .unwrap_or(0);
        let end = value[start..]
            .find('\n')
            .map(|offset| start + offset)
            .unwrap_or(value.len());
        (start, end)
    }

    /// Moves one line up or down, keeping the grapheme column. Multi-line only.
    fn move_line(&mut self, down: bool, extend_selection: bool) -> bool {
        if !self.multiline {
            return false;
        }
        let (start, end) = Self::line_bounds(&self.value, self.cursor);
        let column = self.value[start..self.cursor].graphemes(true).count();
        let (target_start, target_end) = if down {
            if end >= self.value.len() {
                return false;
            }
            let next = end + 1;
            (next, Self::line_bounds(&self.value, next).1)
        } else {
            if start == 0 {
                return false;
            }
            let previous_start = Self::line_bounds(&self.value, start - 1).0;
            (previous_start, start - 1)
        };
        let target = if column == 0 {
            target_start
        } else {
            self.value[target_start..target_end]
                .grapheme_indices(true)
                .map(|(offset, grapheme)| target_start + offset + grapheme.len())
                .nth(column - 1)
                .unwrap_or(target_end)
        };
        self.move_cursor(
            target,
            affinity_at_text_end(target, self.value.len()),
            extend_selection,
        );
        true
    }

    /// Keeps values legal for this field: one line unless multi-line.
    fn sanitize(&self, value: &str) -> String {
        if self.multiline {
            normalize_newlines(value)
        } else {
            single_line_value(value)
        }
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
        self.record_undo();
        self.value.replace_range(start..end, "");
        self.cursor = start;
        self.cursor_affinity = affinity_at_text_end(self.cursor, self.value.len());
        self.selection_anchor = None;
        self.selection_anchor_affinity = CaretAffinity::Downstream;
        self.notify_change();
        true
    }

    fn replace_selection(&mut self, inserted: &str) -> bool {
        let (start, end) = self.selection().unwrap_or((self.cursor, self.cursor));
        let inserted = self.sanitize(inserted);
        if start == end && inserted.is_empty() {
            return false;
        }
        self.record_undo();
        self.value.replace_range(start..end, &inserted);
        self.cursor = start + inserted.len();
        self.cursor_affinity = affinity_at_text_end(self.cursor, self.value.len());
        self.selection_anchor = None;
        self.selection_anchor_affinity = CaretAffinity::Downstream;
        self.notify_change();
        true
    }

    fn shaped_cursor_neighbor(&self, visual_right: bool) -> Option<(usize, CaretAffinity)> {
        let layout = self.shaped_layout_for(&self.value, None)?;
        let stops = shaped_caret_stops(&layout, &self.value);
        let current = stops
            .iter()
            .position(|(index, affinity, _)| {
                *index == self.cursor && *affinity == self.cursor_affinity
            })
            .or_else(|| stops.iter().position(|(index, _, _)| *index == self.cursor))?;
        let next = if visual_right {
            current
                .checked_add(1)
                .filter(|&index| index < stops.len())?
        } else {
            current.checked_sub(1)?
        };
        Some((stops[next].0, stops[next].1))
    }

    fn move_cursor(&mut self, next: usize, affinity: CaretAffinity, extend_selection: bool) {
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
                self.selection_anchor_affinity = self.cursor_affinity;
            }
        } else {
            self.selection_anchor = None;
        }
        self.cursor = next;
        self.cursor_affinity = affinity;
    }

    fn ensure_cursor_visible(&mut self, visible_chars: usize) {
        if self.multiline {
            // Scroll vertically by caret line; the painted viewport bounds the view.
            if let Some(bounds) = self.last_viewport.get() {
                let display_value = self.display_value();
                let cursor = self.visual_cursor_byte_index().min(display_value.len());
                let line = display_value[..cursor].matches('\n').count();
                let line_height = FONT_SIZE * 1.4;
                let top = line as f32 * line_height;
                let visible = (bounds.size.height - TOP_INSET * 2.0).max(line_height);
                if top < self.vertical_scroll {
                    self.vertical_scroll = top;
                } else if top + line_height > self.vertical_scroll + visible {
                    self.vertical_scroll = top + line_height - visible;
                }
            }
            return;
        }
        let visible_chars = visible_chars.max(1);
        let display_value = self.display_value();
        if let Some(layout) = self.shaped_layout_for(&display_value, None) {
            if let Some(caret) = layout
                .caret_position_for_with_affinity(
                    &display_value,
                    self.visual_cursor_byte_index(),
                    self.visual_cursor_affinity(),
                )
                .ok()
                .flatten()
                .or_else(|| {
                    layout
                        .caret_position_for(&display_value, self.visual_cursor_byte_index())
                        .ok()
                        .flatten()
                })
            {
                let grapheme_count = display_value.graphemes(true).count();
                let available_width = visible_chars as f32 * TEXT_ADVANCE;
                self.horizontal_scroll = self.horizontal_scroll.min(grapheme_count);
                for _ in 0..=grapheme_count {
                    let scroll_byte = grapheme_to_byte(&display_value, self.horizontal_scroll);
                    let scroll_x = layout
                        .caret_position_for(&display_value, scroll_byte)
                        .ok()
                        .flatten()
                        .map_or(self.horizontal_scroll as f32 * TEXT_ADVANCE, |point| {
                            point.x
                        });
                    let visible_cursor_x = caret.x - scroll_x;
                    if visible_cursor_x < 0.0 && self.horizontal_scroll > 0 {
                        self.horizontal_scroll -= 1;
                    } else if visible_cursor_x > available_width
                        && self.horizontal_scroll < grapheme_count
                    {
                        self.horizontal_scroll += 1;
                    } else {
                        return;
                    }
                }
                return;
            }
        }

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
                self.selection_anchor_affinity = CaretAffinity::Downstream;
                self.cursor = self.value.len();
                self.cursor_affinity = affinity_at_text_end(self.cursor, self.value.len());
                return true;
            }
            let is_undo = name.eq_ignore_ascii_case("z") && !key.modifiers.shift;
            let is_redo = name.eq_ignore_ascii_case("y")
                || (name.eq_ignore_ascii_case("z") && key.modifiers.shift);
            if is_undo || is_redo {
                if key.pressed && !key.repeat {
                    if is_undo {
                        self.undo();
                    } else {
                        self.redo();
                    }
                    self.ensure_cursor_visible(visible_chars);
                }
                return true;
            }
            return false;
        }
        if name == "Enter" {
            if !self.multiline {
                return false;
            }
            if key.pressed && !key.repeat {
                self.replace_selection("\n");
                self.ensure_cursor_visible(visible_chars);
            }
            return true;
        }
        if !matches!(
            name,
            "Backspace" | "Delete" | "ArrowLeft" | "ArrowRight" | "Home" | "End"
        ) && !(self.multiline && matches!(name, "ArrowUp" | "ArrowDown"))
        {
            // A focused field owns typing: swallow single printable characters so
            // global shortcuts (Space toggles playback) never fire mid-edit. The
            // text itself arrives as Event::TextInput.
            let mut characters = key.key.chars();
            let single_printable = match (characters.next(), characters.next()) {
                (Some(character), None) => !character.is_control(),
                _ => false,
            };
            return single_printable && !key.modifiers.alt;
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
                    self.record_undo();
                    self.value.replace_range(previous..self.cursor, "");
                    self.cursor = previous;
                    self.cursor_affinity = affinity_at_text_end(self.cursor, self.value.len());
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
                    self.record_undo();
                    self.value.replace_range(self.cursor..next, "");
                    self.cursor_affinity = affinity_at_text_end(self.cursor, self.value.len());
                    self.notify_change();
                    true
                } else {
                    false
                }
            }
            "ArrowLeft" | "ArrowRight" => {
                let visual_right = name == "ArrowRight";
                let (next, affinity) = if !key.modifiers.shift {
                    if let Some((start, end)) = self.selection() {
                        let next = if visual_right { end } else { start };
                        (next, affinity_at_text_end(next, self.value.len()))
                    } else if let Some(stop) = self.shaped_cursor_neighbor(visual_right) {
                        stop
                    } else {
                        let next = if visual_right {
                            next_grapheme_boundary(&self.value, self.cursor)
                        } else {
                            previous_grapheme_boundary(&self.value, self.cursor)
                        };
                        (next, affinity_at_text_end(next, self.value.len()))
                    }
                } else if let Some(stop) = self.shaped_cursor_neighbor(visual_right) {
                    stop
                } else {
                    let next = if visual_right {
                        next_grapheme_boundary(&self.value, self.cursor)
                    } else {
                        previous_grapheme_boundary(&self.value, self.cursor)
                    };
                    (next, affinity_at_text_end(next, self.value.len()))
                };
                self.move_cursor(next, affinity, key.modifiers.shift);
                false
            }
            "Home" => {
                let target = if self.multiline {
                    Self::line_bounds(&self.value, self.cursor).0
                } else {
                    0
                };
                self.move_cursor(target, CaretAffinity::Downstream, key.modifiers.shift);
                false
            }
            "End" => {
                let target = if self.multiline {
                    Self::line_bounds(&self.value, self.cursor).1
                } else {
                    self.value.len()
                };
                self.move_cursor(
                    target,
                    affinity_at_text_end(target, self.value.len()),
                    key.modifiers.shift,
                );
                false
            }
            "ArrowUp" | "ArrowDown" => {
                self.move_line(name == "ArrowDown", key.modifiers.shift);
                false
            }
            _ => false,
        };
        self.ensure_cursor_visible(visible_chars);
        true
    }

    fn handle_text_input(&mut self, text: &str, visible_chars: usize) -> bool {
        let filtered = self.sanitize(text);
        if filtered.is_empty() {
            return false;
        }
        self.replace_selection(&filtered);
        self.ensure_cursor_visible(visible_chars);
        true
    }

    fn cursor_at(&self, bounds: Rect, position: Point) -> (usize, CaretAffinity) {
        let wrap_width = self
            .multiline
            .then(|| (bounds.size.width - LEFT_INSET * 2.0).max(1.0));
        if let Some(layout) = self.shaped_layout_for(&self.value, wrap_width) {
            let stops = shaped_caret_stops(&layout, &self.value);
            let scroll_index = grapheme_to_byte(&self.value, self.horizontal_scroll);
            let scroll_x = layout
                .caret_position_for(&self.value, scroll_index)
                .ok()
                .flatten()
                .map_or(self.horizontal_scroll as f32 * TEXT_ADVANCE, |point| {
                    point.x
                });
            let target_x = position.x - bounds.origin.x - LEFT_INSET + scroll_x;
            let target_y = if self.multiline {
                position.y - bounds.origin.y - TOP_INSET + self.vertical_scroll
            } else {
                0.0
            };
            let mut closest = ((0, CaretAffinity::Downstream), f32::INFINITY);
            for (index, affinity, point) in stops {
                // On multiple lines, the nearest line wins before the nearest x.
                let distance = if self.multiline {
                    (point.y - target_y).abs() * 10_000.0 + (point.x - target_x).abs()
                } else {
                    (point.x - target_x).abs()
                };
                if distance < closest.1 {
                    closest = ((index, affinity), distance);
                }
            }
            if closest.1.is_finite() {
                return closest.0;
            }
        }

        let clicked_chars =
            ((position.x - bounds.origin.x - LEFT_INSET).max(0.0) / TEXT_ADVANCE).round() as usize;
        let index = if self.multiline {
            // Without a shaper, map the click row onto the explicit lines.
            let line_height = FONT_SIZE * 1.4;
            let target_y = position.y - bounds.origin.y - TOP_INSET + self.vertical_scroll;
            let line = (target_y / line_height).floor().max(0.0) as usize;
            let starts: Vec<usize> = std::iter::once(0)
                .chain(self.value.match_indices('\n').map(|(offset, _)| offset + 1))
                .collect();
            let line_start = starts.get(line).copied().unwrap_or(self.value.len());
            let line_end = starts
                .get(line + 1)
                .map(|start| start.saturating_sub(1))
                .unwrap_or(self.value.len());
            self.value[line_start..line_end]
                .grapheme_indices(true)
                .map(|(offset, _)| line_start + offset)
                .nth(clicked_chars)
                .unwrap_or(line_end)
        } else {
            grapheme_to_byte(
                &self.value,
                self.horizontal_scroll.saturating_add(clicked_chars),
            )
        };
        (index, affinity_at_text_end(index, self.value.len()))
    }

    fn visible_chars(bounds: Rect) -> usize {
        ((bounds.size.width - LEFT_INSET * 2.0).max(TEXT_ADVANCE) / TEXT_ADVANCE).floor() as usize
    }
}

fn push_text_display_command(
    list: &mut DisplayList,
    layout: Option<&TextLayout>,
    source: &str,
    shown: &str,
    origin: Point,
    color: Color,
) {
    if let Some(layout) = layout {
        list.push(DrawCommand::DrawTextLayout {
            origin,
            text: source.to_owned(),
            layout: layout.clone(),
            color,
            fallback_font_size: FONT_SIZE,
        });
    } else {
        list.push(DrawCommand::DrawText {
            origin,
            text: shown.to_owned(),
            color,
            font_size: FONT_SIZE,
        });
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
        self.last_viewport.set(Some(bounds));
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
        } else if self.multiline {
            display_value.as_str()
        } else {
            &display_value[display_start..display_end]
        };
        let text_color = if display_value.is_empty() {
            self.placeholder_color
        } else {
            self.text_color
        };
        let wrap_width = (bounds.size.width - LEFT_INSET * 2.0).max(1.0);
        let shaped_layout = if display_value.is_empty() {
            None
        } else if self.multiline {
            self.shaped_layout_for(&display_value, Some(wrap_width))
        } else {
            self.shaped_layout_for(&display_value, None)
        };
        let shaped_origin = shaped_layout.as_ref().map(|layout| {
            if self.multiline {
                // Top-aligned and scrolled vertically; the clip hides the rest.
                return Point::new(
                    bounds.origin.x + LEFT_INSET,
                    bounds.origin.y + TOP_INSET - self.vertical_scroll,
                );
            }
            let scroll_byte = grapheme_to_byte(&display_value, self.horizontal_scroll);
            let scroll_x = layout
                .caret_position_for(&display_value, scroll_byte)
                .ok()
                .flatten()
                .map_or(self.horizontal_scroll as f32 * TEXT_ADVANCE, |point| {
                    point.x
                });
            Point::new(
                bounds.origin.x + LEFT_INSET - scroll_x,
                bounds.origin.y + (bounds.size.height - layout.size.height).max(0.0) * 0.5,
            )
        });
        let text_origin = Point::new(bounds.origin.x + LEFT_INSET, bounds.origin.y + 12.0);
        list.push(DrawCommand::PushClip {
            rect: bounds,
            radius,
        });
        push_text_display_command(
            list,
            shaped_layout.as_deref(),
            &display_value,
            shown,
            shaped_origin.unwrap_or(text_origin),
            text_color,
        );

        if self.focused {
            if self.preedit.is_none() {
                if let Some((start, end)) = self.selection() {
                    let start_chars = self.value[..start]
                        .graphemes(true)
                        .count()
                        .saturating_sub(self.horizontal_scroll);
                    let selected_chars = self.value[start..end].graphemes(true).count();
                    if selected_chars > 0 {
                        let fallback_rect = Rect::new(
                            text_origin.x + start_chars as f32 * TEXT_ADVANCE,
                            text_origin.y,
                            selected_chars as f32 * TEXT_ADVANCE,
                            10.0,
                        );
                        let shaped_rects = shaped_layout.as_ref().zip(shaped_origin).and_then(
                            |(layout, origin)| {
                                layout
                                    .selection_rects_for(&display_value, start..end)
                                    .ok()
                                    .filter(|rects| !rects.is_empty())
                                    .map(|rects| {
                                        rects
                                            .into_iter()
                                            .map(|rect| {
                                                Rect::new(
                                                    origin.x + rect.origin.x,
                                                    origin.y + rect.origin.y,
                                                    rect.size.width,
                                                    rect.size.height,
                                                )
                                            })
                                            .collect::<Vec<_>>()
                                    })
                            },
                        );
                        let selection_rects = shaped_rects.unwrap_or_else(|| vec![fallback_rect]);
                        for selection_rect in selection_rects {
                            list.push(DrawCommand::FillRect {
                                rect: selection_rect,
                                brush: Brush::Solid(Color::rgba(0.20, 0.45, 0.85, 0.45)),
                                radius: BorderRadius::ZERO,
                                border: None,
                                shadows: Vec::new(),
                                backdrop: None,
                            });
                        }
                        push_text_display_command(
                            list,
                            shaped_layout.as_deref(),
                            &display_value,
                            shown,
                            shaped_origin.unwrap_or(text_origin),
                            text_color,
                        );
                    }
                }
            } else if let Some(preedit) = &self.preedit {
                let (start, _) = self.composition_range();
                let start_chars = self.value[..start].graphemes(true).count();
                let preedit_chars = preedit.graphemes(true).count();
                let fallback_x0 = text_origin.x
                    + start_chars.saturating_sub(self.horizontal_scroll) as f32 * TEXT_ADVANCE;
                let fallback_x1 = fallback_x0 + preedit_chars as f32 * TEXT_ADVANCE;
                let shaped_underline =
                    shaped_layout
                        .as_ref()
                        .zip(shaped_origin)
                        .and_then(|(layout, origin)| {
                            let start_point =
                                layout.caret_position_for(&display_value, start).ok()??;
                            let end_point = layout
                                .caret_position_for(&display_value, start + preedit.len())
                                .ok()??;
                            Some((
                                origin.x + start_point.x.min(end_point.x),
                                origin.x + start_point.x.max(end_point.x),
                                origin.y + start_point.y.max(end_point.y) + 1.0,
                            ))
                        });
                let (x0, x1, underline_y) =
                    shaped_underline.unwrap_or((fallback_x0, fallback_x1, text_origin.y + 10.5));
                let mut underline = PathBuilder::new();
                underline.move_to(x0, underline_y).line_to(x1, underline_y);
                list.push(DrawCommand::StrokePath {
                    path: underline.build(),
                    color: self.cursor_color,
                    width: 1.0,
                });
            }
            let shaped_caret =
                shaped_layout
                    .as_ref()
                    .zip(shaped_origin)
                    .and_then(|(layout, origin)| {
                        let point = layout
                            .caret_position_for_with_affinity(
                                &display_value,
                                self.visual_cursor_byte_index(),
                                self.visual_cursor_affinity(),
                            )
                            .ok()?
                            .or_else(|| {
                                layout
                                    .caret_position_for(
                                        &display_value,
                                        self.visual_cursor_byte_index(),
                                    )
                                    .ok()
                                    .flatten()
                            })?;
                        Some((
                            origin.x + point.x,
                            origin.y + point.y - layout.metrics.ascent,
                            origin.y + point.y + layout.metrics.descent,
                        ))
                    });
            let (cursor_x, cursor_top, cursor_bottom) = shaped_caret.unwrap_or_else(|| {
                let cursor_chars = self
                    .visual_cursor_graphemes()
                    .saturating_sub(self.horizontal_scroll);
                let cursor_x = text_origin.x + cursor_chars as f32 * TEXT_ADVANCE;
                (cursor_x, text_origin.y - 1.0, text_origin.y + 10.0)
            });
            let mut caret = PathBuilder::new();
            caret
                .move_to(cursor_x, cursor_top)
                .line_to(cursor_x, cursor_bottom);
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
                let (target, affinity) = self.cursor_at(bounds, pointer.position);
                if pointer.modifiers.shift {
                    if self.selection_anchor.is_none() {
                        self.selection_anchor = Some(self.cursor);
                        self.selection_anchor_affinity = self.cursor_affinity;
                    }
                } else {
                    self.selection_anchor = Some(target);
                    self.selection_anchor_affinity = affinity;
                }
                self.cursor = target;
                self.cursor_affinity = affinity;
                self.drag_pointer = Some(pointer.id);
                self.ensure_cursor_visible(Self::visible_chars(bounds));
                true
            }
            Event::PointerMove(pointer) if self.drag_pointer == Some(pointer.id) => {
                (self.cursor, self.cursor_affinity) = self.cursor_at(bounds, pointer.position);
                self.ensure_cursor_visible(Self::visible_chars(bounds));
                true
            }
            Event::PointerUp(pointer)
                if pointer.button == Some(PointerButton::Primary)
                    && self.drag_pointer == Some(pointer.id) =>
            {
                (self.cursor, self.cursor_affinity) = self.cursor_at(bounds, pointer.position);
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
            self.preedit = None;
            self.drag_pointer = None;
        }
    }

    fn ime_cursor_area(&self, bounds: Rect) -> Option<Rect> {
        if !self.focused {
            return None;
        }
        let display_value = self.display_value();
        if let Some(layout) = self.shaped_layout_for(&display_value, None) {
            if let Some(point) = layout
                .caret_position_for_with_affinity(
                    &display_value,
                    self.visual_cursor_byte_index(),
                    self.visual_cursor_affinity(),
                )
                .ok()
                .flatten()
                .or_else(|| {
                    layout
                        .caret_position_for(&display_value, self.visual_cursor_byte_index())
                        .ok()
                        .flatten()
                })
            {
                let scroll_byte = grapheme_to_byte(&display_value, self.horizontal_scroll);
                let scroll_x = layout
                    .caret_position_for(&display_value, scroll_byte)
                    .ok()
                    .flatten()
                    .map_or(self.horizontal_scroll as f32 * TEXT_ADVANCE, |point| {
                        point.x
                    });
                let origin_y =
                    bounds.origin.y + (bounds.size.height - layout.size.height).max(0.0) * 0.5;
                let height = (layout.metrics.ascent + layout.metrics.descent).max(1.0);
                return Some(Rect::new(
                    bounds.origin.x + LEFT_INSET + point.x - scroll_x,
                    origin_y + point.y - layout.metrics.ascent,
                    1.0,
                    height,
                ));
            }
        }

        let cursor_chars = self
            .visual_cursor_graphemes()
            .saturating_sub(self.horizontal_scroll);
        Some(Rect::new(
            bounds.origin.x + LEFT_INSET + cursor_chars as f32 * TEXT_ADVANCE,
            bounds.origin.y + 11.0,
            1.0,
            11.0,
        ))
    }

    fn set_value(&mut self, value: &str) -> bool {
        TextField::set_value(self, value)
    }

    fn supports_clipboard(&self) -> bool {
        true
    }

    fn clipboard_selection(&self) -> Option<String> {
        self.selection()
            .map(|(start, end)| self.value[start..end].to_owned())
    }

    fn clipboard_delete_selection(&mut self) -> bool {
        self.delete_selection()
    }

    fn clipboard_paste_text(&mut self, text: &str) -> bool {
        self.handle_text_input(text, self.configured_visible_chars())
    }

    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::Text
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::TextInput, bounds);
        node.value = Some(self.value.clone());
        node.label = self.accessible_label.clone();
        node.description.clone_from(&self.accessible_description);
        node.actions.push(SemanticAction::Focus);
        node.actions.push(SemanticAction::SetValue);
        node.focused = self.focused;
        node
    }
}

fn shaped_caret_stops(layout: &TextLayout, source: &str) -> Vec<(usize, CaretAffinity, Point)> {
    let boundaries = source
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .chain(std::iter::once(source.len()))
        .collect::<Vec<_>>();
    let mut stops = Vec::new();
    for affinity in [CaretAffinity::Downstream, CaretAffinity::Upstream] {
        let points = layout
            .caret_positions_for_with_affinity(source, &boundaries, affinity)
            .unwrap_or_default();
        for (&index, point) in boundaries.iter().zip(points) {
            let Some(point) = point else {
                continue;
            };
            if stops.iter().any(
                |(existing_index, _, existing): &(usize, CaretAffinity, Point)| {
                    *existing_index == index
                        && (existing.x - point.x).abs() <= f32::EPSILON
                        && (existing.y - point.y).abs() <= f32::EPSILON
                },
            ) {
                continue;
            }
            stops.push((index, affinity, point));
        }
    }
    stops.sort_by(
        |(left_index, left_affinity, left), (right_index, right_affinity, right)| {
            left.x
                .total_cmp(&right.x)
                .then_with(|| left.y.total_cmp(&right.y))
                .then_with(|| left_index.cmp(right_index))
                .then_with(|| left_affinity.cmp(right_affinity))
        },
    );
    stops
}

fn affinity_at_text_end(index: usize, text_len: usize) -> CaretAffinity {
    if index == 0 {
        CaretAffinity::Downstream
    } else if index == text_len {
        CaretAffinity::Upstream
    } else {
        CaretAffinity::Downstream
    }
}

/// Normalizes line endings for a multi-line value.
fn normalize_newlines(value: &str) -> String {
    value.replace("\r\n", "\n").replace('\r', "\n")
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
    use rih_core::{Modifiers, PointerEvent, PointerKind};
    use rih_text::{
        FontId, FontMetrics, GlyphId, GlyphRun, PositionedGlyph, TextDirection, TextLine,
    };

    struct MixedDirectionShaper;

    impl TextShaper for MixedDirectionShaper {
        fn shape(
            &self,
            source: &str,
            _style: &TextStyle,
            _constraints: TextConstraints,
        ) -> Result<TextLayout, rih_text::TextError> {
            let split = "a".len();
            let hebrew_end = split + "א".len();
            let mut runs = vec![
                GlyphRun {
                    font: FontId(1),
                    direction: TextDirection::LeftToRight,
                    source_range: 0..split,
                    glyphs: vec![PositionedGlyph {
                        id: GlyphId(1),
                        cluster: 0,
                        origin: Point::ZERO,
                        advance: Point::new(5.0, 0.0),
                        raster: None,
                    }],
                },
                GlyphRun {
                    font: FontId(2),
                    direction: TextDirection::RightToLeft,
                    source_range: split..hebrew_end,
                    glyphs: vec![PositionedGlyph {
                        id: GlyphId(2),
                        cluster: split,
                        origin: Point::new(if source.len() > hebrew_end { 10.0 } else { 5.0 }, 0.0),
                        advance: Point::new(5.0, 0.0),
                        raster: None,
                    }],
                },
            ];
            if source.len() > hebrew_end {
                runs.push(GlyphRun {
                    font: FontId(1),
                    direction: TextDirection::LeftToRight,
                    source_range: hebrew_end..source.len(),
                    glyphs: vec![PositionedGlyph {
                        id: GlyphId(3),
                        cluster: hebrew_end,
                        origin: Point::new(5.0, 0.0),
                        advance: Point::new(5.0, 0.0),
                        raster: None,
                    }],
                });
            }
            let width = if source.len() > hebrew_end {
                15.0
            } else {
                10.0
            };
            Ok(TextLayout {
                size: rih_core::Size::new(width, 16.0),
                metrics: FontMetrics {
                    ascent: 12.0,
                    descent: 4.0,
                    line_gap: 0.0,
                },
                lines: vec![TextLine {
                    source_range: 0..source.len(),
                    baseline: 12.0,
                    advance: width,
                    runs,
                }],
            })
        }
    }

    struct VariableAdvanceShaper;

    impl TextShaper for VariableAdvanceShaper {
        fn shape(
            &self,
            source: &str,
            _style: &TextStyle,
            _constraints: TextConstraints,
        ) -> Result<TextLayout, rih_text::TextError> {
            let mut x = 0.0;
            let glyphs = source
                .grapheme_indices(true)
                .map(|(cluster, grapheme)| {
                    let advance = match grapheme {
                        "W" => 10.0,
                        "i" => 3.0,
                        _ => 6.0,
                    };
                    let glyph = PositionedGlyph {
                        id: GlyphId(1),
                        cluster,
                        origin: Point::new(x, 0.0),
                        advance: Point::new(advance, 0.0),
                        raster: None,
                    };
                    x += advance;
                    glyph
                })
                .collect::<Vec<_>>();
            let runs = if glyphs.is_empty() {
                Vec::new()
            } else {
                vec![GlyphRun {
                    font: FontId(1),
                    direction: TextDirection::LeftToRight,
                    source_range: 0..source.len(),
                    glyphs,
                }]
            };
            Ok(TextLayout {
                size: rih_core::Size::new(x, 16.0),
                metrics: FontMetrics {
                    ascent: 12.0,
                    descent: 4.0,
                    line_gap: 0.0,
                },
                lines: vec![TextLine {
                    source_range: 0..source.len(),
                    baseline: 12.0,
                    advance: x,
                    runs,
                }],
            })
        }
    }

    fn key(name: &str, pressed: bool, modifiers: Modifiers) -> Event {
        Event::Key(KeyEvent {
            key: name.to_string(),
            pressed,
            repeat: false,
            modifiers,
        })
    }

    #[test]
    fn multiline_pointer_hit_testing_respects_lines() {
        let bounds = Rect::new(0.0, 0.0, 240.0, 80.0);
        let field = TextField::multiline("notes", "first\nsecond\nthird");
        let line_height = FONT_SIZE * 1.4;
        let y = TOP_INSET + line_height + 2.0;
        let (index, _) = field.cursor_at(bounds, Point::new(LEFT_INSET + TEXT_ADVANCE * 3.0, y));
        assert!(
            (6..12).contains(&index),
            "index {index} should fall in the second line"
        );
    }

    #[test]
    fn multiline_fields_scroll_vertically_to_the_caret() {
        let bounds = Rect::new(0.0, 0.0, 240.0, 60.0);
        let mut field = TextField::multiline("notes", "line\n".repeat(20));
        field.set_focused(true);
        let mut list = DisplayList::new();
        field.paint(bounds, &mut list); // records the viewport for later events
        assert_eq!(field.vertical_scroll, 0.0);

        // The cursor starts at the end: line 20, far below the 60 px viewport.
        field.ensure_cursor_visible(TextField::visible_chars(bounds));
        assert!(field.vertical_scroll > 0.0);

        // Moving back to the top scrolls back up.
        field.cursor = 0;
        field.ensure_cursor_visible(TextField::visible_chars(bounds));
        assert_eq!(field.vertical_scroll, 0.0);
    }

    #[test]
    fn multiline_arrow_keys_move_between_lines() {
        let bounds = Rect::new(0.0, 0.0, 240.0, 80.0);
        let mut field = TextField::multiline("notes", "abc\ndefg\nhi");
        field.set_focused(true);
        let key = |name: &str| {
            Event::Key(KeyEvent {
                key: name.into(),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::default(),
            })
        };

        // The cursor starts at the end: line "hi", column 2.
        assert!(field.on_event(&key("ArrowUp"), bounds));
        assert_eq!(field.cursor, 6, "line \"defg\", column 2");
        assert!(field.on_event(&key("ArrowUp"), bounds));
        assert_eq!(field.cursor, 2, "line \"abc\", column 2");

        // Home/End act on the current line.
        assert!(field.on_event(&key("Home"), bounds));
        assert_eq!(field.cursor, 0);
        assert!(field.on_event(&key("ArrowDown"), bounds));
        assert_eq!(field.cursor, 4, "start of the next line");
        assert!(field.on_event(&key("End"), bounds));
        assert_eq!(field.cursor, 8, "end of \"defg\"");

        // Single-line fields still ignore Up/Down.
        let mut single = TextField::new("single", "one line");
        single.set_focused(true);
        assert!(!single.on_event(&key("ArrowUp"), bounds));
        assert_eq!(single.cursor, "one line".len());
    }

    #[test]
    fn multiline_fields_accept_line_breaks() {
        let bounds = Rect::new(0.0, 0.0, 240.0, 80.0);
        let mut field = TextField::multiline("notes", "");
        field.set_focused(true);
        let enter = Event::Key(KeyEvent {
            key: "Enter".into(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        });
        assert!(field.on_event(&enter, bounds));
        assert!(field.on_event(&Event::TextInput("line two".into()), bounds));
        assert_eq!(field.value, "\nline two");

        // Pasted CRLF text is normalized, not stripped.
        assert!(field.clipboard_paste_text("a\r\nb"));
        assert!(field.value.ends_with("a\nb"), "{:?}", field.value);

        // Single-line fields still strip line breaks and ignore Enter.
        let mut single = TextField::new("single", "x");
        single.set_focused(true);
        assert!(!single.on_event(&enter, bounds));
        assert!(single.on_event(&Event::TextInput("a\nb".into()), bounds));
        assert_eq!(single.value, "xab");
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
    fn undo_redo_restore_unicode_edits_and_selection() {
        let bounds = Rect::new(0.0, 0.0, 240.0, 40.0);
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let mut field = TextField::new("field", "e\u{301}🌏");
        field.set_focused(true);

        assert!(field.on_event(&key("Backspace", true, Modifiers::default()), bounds));
        assert_eq!(field.value, "e\u{301}");
        assert!(field.on_event(&key("z", true, ctrl), bounds));
        assert_eq!(field.value, "e\u{301}🌏");
        assert_eq!(field.cursor, "e\u{301}🌏".len());

        assert!(field.on_event(&key("y", true, ctrl), bounds));
        assert_eq!(field.value, "e\u{301}");
        assert!(field.on_event(&key("z", true, ctrl), bounds));
        assert_eq!(field.value, "e\u{301}🌏");

        field.selection_anchor = Some(0);
        field.cursor = field.value.len();
        assert!(field.on_event(&Event::TextInput("नमस्ते".into()), bounds));
        assert_eq!(field.value, "नमस्ते");
        assert!(field.on_event(&key("z", true, ctrl), bounds));
        assert_eq!(field.value, "e\u{301}🌏");
        assert_eq!(field.selection(), Some((0, "e\u{301}🌏".len())));

        let shift_ctrl = Modifiers {
            ctrl: true,
            shift: true,
            ..Modifiers::default()
        };
        assert!(field.on_event(&key("z", true, shift_ctrl), bounds));
        assert_eq!(field.value, "नमस्ते");
    }

    #[test]
    fn programmatic_value_replacement_starts_a_new_undo_history() {
        let bounds = Rect::new(0.0, 0.0, 240.0, 40.0);
        let ctrl = Modifiers {
            ctrl: true,
            ..Modifiers::default()
        };
        let mut field = TextField::new("field", "before");
        field.set_focused(true);
        field.on_event(&Event::TextInput("!".into()), bounds);
        assert!(field.set_value("external"));
        field.on_event(&key("z", true, ctrl), bounds);
        assert_eq!(field.value, "external");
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
    fn mixed_direction_text_field_preserves_caret_affinity_for_pointer_and_arrows() {
        let bounds = Rect::new(0.0, 0.0, 100.0, 40.0);
        let mut field = TextField::new("field", "aא").with_shaper(MixedDirectionShaper);
        field.set_focused(true);
        assert_eq!(field.ime_cursor_area(bounds).unwrap().origin.x, 15.0);

        assert!(field.on_event(&key("ArrowRight", true, Modifiers::default()), bounds));
        assert_eq!(field.cursor, 1);
        assert_eq!(field.cursor_affinity, CaretAffinity::Downstream);
        assert_eq!(field.ime_cursor_area(bounds).unwrap().origin.x, 20.0);
        assert!(field.on_event(&key("ArrowLeft", true, Modifiers::default()), bounds));
        assert_eq!(field.cursor, "aא".len());
        assert_eq!(field.cursor_affinity, CaretAffinity::Upstream);
        assert!(field.on_event(&key("ArrowLeft", true, Modifiers::default()), bounds));
        assert_eq!(field.cursor, 1);
        assert_eq!(field.cursor_affinity, CaretAffinity::Upstream);

        let pointer = PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position: Point::new(20.0, 20.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        };
        assert!(field.on_event(&Event::PointerDown(pointer), bounds));
        assert_eq!(field.cursor, 1);
        assert_eq!(field.cursor_affinity, CaretAffinity::Downstream);
        let pointer = PointerEvent {
            id: 2,
            position: Point::new(15.0, 20.0),
            ..pointer
        };
        assert!(field.on_event(&Event::PointerDown(pointer), bounds));
        assert_eq!(field.cursor, 1);
        assert_eq!(field.cursor_affinity, CaretAffinity::Upstream);
    }

    #[test]
    fn mixed_direction_selection_paints_each_visual_segment() {
        let bounds = Rect::new(0.0, 0.0, 120.0, 40.0);
        let mut field = TextField::new("field", "aאb").with_shaper(MixedDirectionShaper);
        field.set_focused(true);
        field.selection_anchor = Some(0);
        field.cursor = "aא".len();
        field.cursor_affinity = CaretAffinity::Upstream;
        let mut list = DisplayList::new();
        field.paint(bounds, &mut list);

        let mut highlights = list
            .commands()
            .iter()
            .filter_map(|command| match command {
                DrawCommand::FillRect { rect, .. }
                    if (rect.size.width - 5.0).abs() < f32::EPSILON
                        && (rect.size.height - 16.0).abs() < f32::EPSILON =>
                {
                    Some(rect.origin.x)
                }
                _ => None,
            })
            .collect::<Vec<_>>();
        highlights.sort_by(f32::total_cmp);
        assert_eq!(highlights, vec![10.0, 20.0]);
    }

    #[test]
    fn optional_shaper_drives_text_rendering_selection_and_pointer_caret() {
        let bounds = Rect::new(0.0, 0.0, 100.0, 40.0);
        let mut field = TextField::new("field", "Wi").with_shaper(VariableAdvanceShaper);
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

        let mut display = DisplayList::new();
        field.paint(bounds, &mut display);
        assert!(display
            .commands()
            .iter()
            .any(|command| matches!(command, DrawCommand::DrawTextLayout { .. })));
        let selection = display.commands().iter().find_map(|command| match command {
            DrawCommand::FillRect { rect, .. }
                if rect.size.width > 0.0 && rect.origin.x > bounds.origin.x =>
            {
                Some(*rect)
            }
            _ => None,
        });
        assert_eq!(selection.unwrap().size.width, 13.0);

        let pointer = rih_core::PointerEvent {
            id: 5,
            kind: rih_core::PointerKind::Mouse,
            position: Point::new(20.0, 20.0),
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        };
        assert!(field.on_event(&Event::PointerDown(pointer), bounds));
        assert!(field.on_event(&Event::TextInput("x".into()), bounds));
        assert_eq!(
            field.value, "Wxi",
            "pointer hit-testing ignored shaped advances"
        );
        let ime_area = field.ime_cursor_area(bounds).unwrap();
        assert!((ime_area.origin.x - 26.0).abs() < 0.01);

        let narrow_bounds = Rect::new(0.0, 0.0, 50.0, 40.0);
        let mut long_field = TextField::new("long", "W".repeat(10))
            .with_style(LayoutStyle {
                width: Some(50.0),
                ..LayoutStyle::default()
            })
            .with_shaper(VariableAdvanceShaper);
        long_field.set_focused(true);
        long_field.on_event(&key("End", true, Modifiers::default()), narrow_bounds);
        assert_eq!(long_field.horizontal_scroll, 7);
        let mut long_display = DisplayList::new();
        long_field.paint(narrow_bounds, &mut long_display);
        assert!(long_display
            .commands()
            .iter()
            .any(|command| matches!(command, DrawCommand::DrawTextLayout { .. })));
    }

    #[test]
    fn invalid_shaping_configuration_falls_back_to_deterministic_text() {
        let field = TextField::new("field", "fallback")
            .with_shaper(VariableAdvanceShaper)
            .with_text_style(TextStyle {
                font_size: f32::NAN,
                ..TextStyle::default()
            });
        let mut display = DisplayList::new();
        field.paint(Rect::new(0.0, 0.0, 240.0, 40.0), &mut display);

        assert!(display.commands().iter().any(
            |command| matches!(command, DrawCommand::DrawText { text, .. } if text == "fallback")
        ));
        assert!(!display
            .commands()
            .iter()
            .any(|command| matches!(command, DrawCommand::DrawTextLayout { .. })));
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
    fn semantic_node_exposes_value_focus_and_explicit_accessible_label() {
        let placeholder_only = TextField::new("query", "hello").with_placeholder("Search");
        let placeholder_node =
            placeholder_only.semantic(Rect::new(0.0, 0.0, 240.0, 40.0), Vec::new());
        assert_eq!(placeholder_node.label, None);

        let field = placeholder_only
            .with_accessible_label("Search field")
            .with_accessible_description("Searches titles and document contents.");
        let node = field.semantic(Rect::new(0.0, 0.0, 240.0, 40.0), Vec::new());
        assert_eq!(node.role, SemanticRole::TextInput);
        assert_eq!(node.value.as_deref(), Some("hello"));
        assert_eq!(node.label.as_deref(), Some("Search field"));
        assert_eq!(
            node.description.as_deref(),
            Some("Searches titles and document contents.")
        );
        assert!(node.actions.contains(&SemanticAction::Focus));
        assert!(node.actions.contains(&SemanticAction::SetValue));
        node.validate_tree().unwrap();
    }
}

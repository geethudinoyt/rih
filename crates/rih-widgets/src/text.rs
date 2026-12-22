//! Text display widget.

use rih_core::{Color, Event, Point, Rect};
use rih_layout::LayoutStyle;
use rih_render::{DisplayList, DrawCommand, SemanticNode, SemanticRole};
use rih_text::TextLayout;
#[cfg(feature = "cosmic-text")]
use rih_text::{CosmicTextShaper, TextConstraints, TextShaper, TextStyle};
#[cfg(feature = "cosmic-text")]
use std::sync::OnceLock;

use crate::theme::Tokens;
use crate::Widget;

/// One-entry measurement cache: content, font-size bits, width bits, shaped layout.
type MeasureCache = Option<(String, u32, Option<u32>, TextLayout)>;

/// A simple text label widget.
#[derive(Debug, Clone)]
pub struct Text {
    pub id: String,
    pub content: String,
    pub color: Color,
    pub font_size: f32,
    /// Optional shaped layout supplied by a [`rih_text::TextShaper`].
    pub layout: Option<TextLayout>,
    pub style: LayoutStyle,
    /// Wraps onto multiple lines at the widget's width and grows its height to fit.
    /// Wrapping needs an explicit `style.width`; without one the text keeps its
    /// natural single-line width.
    pub wrap: bool,
    /// One-entry measurement cache: layout asks for the same shaped size several
    /// times per frame, and shaping is the expensive part of a label.
    measured: std::cell::RefCell<MeasureCache>,
}

impl Text {
    pub fn new(id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            content: content.into(),
            color: Color::WHITE,
            font_size: 16.0,
            layout: None,
            style: LayoutStyle {
                height: Some(24.0),
                ..Default::default()
            },
            wrap: false,
            measured: std::cell::RefCell::new(None),
        }
    }

    /// Enables multi-line wrapping at the style width.
    pub fn with_wrap(mut self) -> Self {
        self.wrap = true;
        self
    }

    pub fn with_style(mut self, style: LayoutStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }

    /// Takes its text colour from the token set.
    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.color = tokens.text;
        self
    }

    pub fn with_size(mut self, font_size: f32) -> Self {
        self.font_size = font_size;
        self
    }

    /// Attaches a shaped layout. Invalid or stale ranges are ignored at paint time and fall back
    /// to the deterministic text command.
    pub fn with_layout(mut self, layout: TextLayout) -> Self {
        self.layout = Some(layout);
        self
    }

    /// Shapes with an optional width bound, memoized for the current content,
    /// size and width so repeated layout queries cost nothing.
    fn measure(&self, max_width: Option<f32>) -> Option<TextLayout> {
        let width_key = max_width.map(f32::to_bits);
        if let Some((content, size, width, layout)) = self.measured.borrow().as_ref() {
            if content == &self.content && *size == self.font_size.to_bits() && *width == width_key
            {
                return Some(layout.clone());
            }
        }
        let shaped = self.shape(max_width)?;
        *self.measured.borrow_mut() = Some((
            self.content.clone(),
            self.font_size.to_bits(),
            width_key,
            shaped.clone(),
        ));
        Some(shaped)
    }

    /// Uncached shaping.
    fn shape(&self, max_width: Option<f32>) -> Option<TextLayout> {
        let _ = max_width;
        #[cfg(feature = "cosmic-text")]
        {
            static SYSTEM_SHAPER: OnceLock<CosmicTextShaper> = OnceLock::new();
            let shaper = SYSTEM_SHAPER.get_or_init(CosmicTextShaper::new);
            let style = TextStyle {
                font_size: self.font_size,
                ..TextStyle::default()
            };
            shaper
                .shape(
                    &self.content,
                    &style,
                    TextConstraints {
                        max_width,
                        ..TextConstraints::default()
                    },
                )
                .ok()
        }
        #[cfg(not(feature = "cosmic-text"))]
        {
            None
        }
    }

    /// Natural single-line width of the content at this size.
    fn natural_width(&self) -> f32 {
        if let Some(layout) = self.measure(None) {
            return layout.size.width;
        }
        self.content.chars().count() as f32 * 0.6 * self.font_size
    }
}

impl Widget for Text {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        let mut style = self.style;
        // A text widget with no explicit width must report its shaped width, or the
        // parent column gives it zero, the shaper wraps at zero, and one glyph is
        // painted. Measuring here is what makes a label lay out like a label.
        if style.width.is_none() {
            style.width = Some(self.natural_width().max(1.0));
        }
        if style.height.is_none() {
            style.height = Some(if self.wrap {
                self.measure(style.width)
                    .map(|layout| layout.size.height)
                    .unwrap_or(self.font_size * 1.4)
                    .max(1.0)
            } else {
                (self.font_size * 1.4).max(1.0)
            });
        }
        style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let origin = Point::new(bounds.origin.x, bounds.origin.y);
        #[cfg(feature = "cosmic-text")]
        let generated_layout = self
            .layout
            .is_none()
            .then(|| self.measure(self.wrap.then_some(bounds.size.width)));
        #[cfg(feature = "cosmic-text")]
        let layout = self
            .layout
            .as_ref()
            .or_else(|| generated_layout.as_ref().and_then(Option::as_ref));
        #[cfg(not(feature = "cosmic-text"))]
        let layout = self.layout.as_ref();
        if let Some(layout) = layout.filter(|layout| {
            layout.validate_for(&self.content).is_ok()
                && (!layout.lines.is_empty() || self.content.is_empty())
        }) {
            list.push(DrawCommand::DrawTextLayout {
                origin,
                text: self.content.clone(),
                layout: layout.clone(),
                color: self.color,
                fallback_font_size: self.font_size,
            });
        } else {
            list.push(DrawCommand::DrawText {
                origin,
                text: self.content.clone(),
                color: self.color,
                font_size: self.font_size,
            });
        }
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Text, bounds);
        node.label = Some(self.content.clone());
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::Size;
    use rih_text::{FontMetrics, TextLine};

    fn single_line_layout(source_len: usize) -> TextLayout {
        TextLayout {
            size: Size::new(6.0, 9.0),
            metrics: FontMetrics {
                ascent: 7.0,
                descent: 2.0,
                line_gap: 0.0,
            },
            lines: vec![TextLine {
                source_range: 0..source_len,
                baseline: 7.0,
                advance: 6.0,
                runs: Vec::new(),
            }],
        }
    }

    #[cfg(feature = "cosmic-text")]
    #[test]
    fn wrapped_text_grows_its_height_and_shapes_multiple_lines() {
        if CosmicTextShaper::new().system_font_count().unwrap_or(0) == 0 {
            return;
        }
        let content = "The quick brown fox jumps over the lazy dog, again and again, until the line must break.";
        let plain = Text::new("label", content);
        let wrapped = Text::new("label", content)
            .with_wrap()
            .with_style(LayoutStyle {
                width: Some(120.0),
                ..LayoutStyle::default()
            });

        let plain_style = plain.layout_style();
        let wrapped_style = wrapped.layout_style();
        assert_eq!(wrapped_style.width, Some(120.0));
        assert!(
            wrapped_style.height.unwrap() > plain_style.height.unwrap(),
            "wrapped height {:?} should exceed one line {:?}",
            wrapped_style.height,
            plain_style.height
        );

        let mut list = DisplayList::new();
        wrapped.paint(
            Rect::new(0.0, 0.0, 120.0, wrapped_style.height.unwrap()),
            &mut list,
        );
        match list.commands().first() {
            Some(DrawCommand::DrawTextLayout { layout, .. }) => {
                assert!(layout.lines.len() > 1, "{} lines", layout.lines.len())
            }
            other => panic!("expected shaped multi-line text, got {other:?}"),
        }
    }

    #[test]
    fn text_widget_emits_valid_shaped_layout_command() {
        let widget = Text::new("label", "A").with_layout(single_line_layout(1));
        let mut list = DisplayList::new();

        widget.paint(Rect::new(2.0, 3.0, 20.0, 12.0), &mut list);

        assert!(matches!(
            list.commands().first(),
            Some(DrawCommand::DrawTextLayout { .. })
        ));
    }

    #[cfg(feature = "cosmic-text")]
    #[test]
    fn text_widget_shapes_by_default_when_system_fonts_exist() {
        if CosmicTextShaper::new().system_font_count().unwrap_or(0) == 0 {
            return;
        }
        let widget = Text::new("label", "Hello");
        let mut list = DisplayList::new();

        widget.paint(Rect::new(2.0, 3.0, 120.0, 32.0), &mut list);

        assert!(matches!(
            list.commands().first(),
            Some(DrawCommand::DrawTextLayout { layout, .. })
                if layout.lines.iter().any(|line| !line.runs.is_empty())
        ));
    }

    #[test]
    fn text_widget_falls_back_when_shaped_layout_is_invalid() {
        let widget = Text::new("label", "A").with_layout(single_line_layout(2));
        let mut list = DisplayList::new();

        widget.paint(Rect::new(2.0, 3.0, 20.0, 12.0), &mut list);

        assert!(matches!(
            list.commands().first(),
            Some(DrawCommand::DrawText { .. })
        ));
    }

    #[test]
    fn text_widget_falls_back_when_nonempty_text_has_no_layout_lines() {
        let empty_layout = TextLayout::default();
        let widget = Text::new("label", "A").with_layout(empty_layout);
        let mut list = DisplayList::new();

        widget.paint(Rect::new(2.0, 3.0, 20.0, 12.0), &mut list);

        assert!(matches!(
            list.commands().first(),
            Some(DrawCommand::DrawText { .. })
        ));
    }
}

//! Interactive web-grade Button widget with hover/press states and AI semantic actions.

use rih_core::{Color, Event, Point, Rect, Spring};
use rih_layout::LayoutStyle;
use rih_render::{
    Border, BorderRadius, BoxShadow, Brush, DisplayList, DrawCommand, SemanticAction, SemanticNode,
    SemanticRole,
};

#[cfg(feature = "cosmic-text")]
use rih_text::{CosmicTextShaper, TextConstraints, TextShaper, TextStyle};
#[cfg(feature = "cosmic-text")]
use std::sync::OnceLock;

use crate::theme::Tokens;
use crate::Widget;

type ClickHandler = Box<dyn FnMut()>;

/// An interactive button widget.
pub struct Button {
    pub id: String,
    pub label: String,
    pub style: LayoutStyle,
    pub background: Brush,
    pub text_color: Color,
    pub radius: BorderRadius,
    pub border: Option<Border>,
    pub shadows: Vec<BoxShadow>,
    pub hovered: bool,
    pub pressed: bool,
    pub focused: bool,
    /// Design tokens the button styles itself from.
    pub tokens: Tokens,
    /// Animated hover amount in `[0, 1]`.
    hover: Spring,
    /// Animated press amount in `[0, 1]`.
    press: Spring,
    accessible_description: Option<String>,
    pressed_pointer: Option<u64>,
    pressed_by_keyboard: bool,
    on_click: Option<ClickHandler>,
}

impl Button {
    /// A styled button with a label; attach behavior with [`Button::on_click`].
    ///
    /// ```
    /// use rih_widgets::Button;
    ///
    /// let button = Button::new("save", "Save").on_click(|| println!("saved"));
    /// ```
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        let tokens = Tokens::dark();
        Self {
            id: id.into(),
            label: label.into(),
            style: LayoutStyle {
                width: Some(120.0),
                height: Some(40.0),
                ..Default::default()
            },
            background: Brush::Solid(tokens.accent),
            text_color: tokens.on_accent,
            radius: tokens.radius_m,
            border: None,
            shadows: vec![BoxShadow {
                offset_x: 0.0,
                offset_y: 4.0,
                blur_radius: 12.0,
                spread: 0.0,
                color: Color::rgba(0.15, 0.39, 0.92, 0.35),
            }],
            hovered: false,
            pressed: false,
            focused: false,
            tokens,
            hover: Spring::new(0.0),
            press: Spring::new(0.0),
            accessible_description: None,
            pressed_pointer: None,
            pressed_by_keyboard: false,
            on_click: None,
        }
    }

    /// Styles the button from a token set (colors, radius, type size).
    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.tokens = tokens;
        self.background = Brush::Solid(tokens.accent);
        self.text_color = tokens.on_accent;
        self.radius = tokens.radius_m;
        self
    }

    /// Current painted background after hover/press animation.
    fn animated_background(&self) -> Brush {
        match &self.background {
            Brush::Solid(color) => {
                let hovered = color.lerp(Color::WHITE, 0.10 * self.hover.value.clamp(0.0, 1.0));
                let pressed = hovered.lerp(Color::BLACK, 0.12 * self.press.value.clamp(0.0, 1.0));
                Brush::Solid(pressed)
            }
            other => other.clone(),
        }
    }

    pub fn on_click(mut self, handler: impl FnMut() + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    /// Adds explanatory text that supplements the button's visible label.
    pub fn with_accessible_description(mut self, description: impl Into<String>) -> Self {
        self.accessible_description = Some(description.into());
        self
    }
}

impl Widget for Button {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::FillRect {
            rect: bounds,
            brush: self.animated_background(),
            radius: self.radius,
            border: self.border,
            shadows: self.shadows.clone(),
            backdrop: None,
        });
        // Labels go through the same shaper as Text, so a button never falls back to
        // the 5x7 bitmap face while the rest of the UI uses real type.
        #[cfg(feature = "cosmic-text")]
        {
            static SYSTEM_SHAPER: OnceLock<CosmicTextShaper> = OnceLock::new();
            let shaper = SYSTEM_SHAPER.get_or_init(CosmicTextShaper::new);
            let style = TextStyle {
                font_size: 14.0,
                ..TextStyle::default()
            };
            if let Ok(layout) = shaper.shape(&self.label, &style, TextConstraints::default()) {
                let y = bounds.origin.y + (bounds.size.height - layout.size.height) * 0.5;
                list.push(DrawCommand::DrawTextLayout {
                    origin: Point::new(bounds.origin.x + 14.0, y.max(bounds.origin.y)),
                    text: self.label.clone(),
                    layout,
                    color: self.text_color,
                    fallback_font_size: 14.0,
                });
            }
        }
        #[cfg(not(feature = "cosmic-text"))]
        list.push(DrawCommand::DrawText {
            origin: Point::new(bounds.origin.x + 14.0, bounds.origin.y + 12.0),
            text: self.label.clone(),
            color: self.text_color,
            font_size: 14.0,
        });
        if self.focused {
            list.push(DrawCommand::FillRect {
                rect: bounds,
                brush: Brush::Solid(Color::TRANSPARENT),
                radius: self.radius,
                border: Some(Border {
                    width: 2.0,
                    color: Color::from_hex(0xBFDBFE),
                }),
                shadows: Vec::new(),
                backdrop: None,
            });
        }
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        match event {
            Event::PointerMove(pe) => {
                self.hovered = bounds.contains(pe.position);
                false
            }
            Event::PointerDown(pe)
                if pe.button == Some(rih_core::PointerButton::Primary)
                    && bounds.contains(pe.position) =>
            {
                self.pressed_pointer = Some(pe.id);
                self.pressed = true;
                true
            }
            Event::PointerUp(pe)
                if pe.button == Some(rih_core::PointerButton::Primary)
                    && self.pressed_pointer == Some(pe.id) =>
            {
                self.pressed_pointer = None;
                self.pressed = self.pressed_by_keyboard;
                if bounds.contains(pe.position) {
                    self.activate();
                }
                true
            }
            Event::PointerCancel(pe) if self.pressed_pointer == Some(pe.id) => {
                self.pressed_pointer = None;
                self.pressed = self.pressed_by_keyboard;
                true
            }
            Event::PointerLeave {
                kind: rih_core::PointerKind::Mouse,
                ..
            } => {
                self.hovered = false;
                false
            }
            Event::FocusChanged(false) => {
                self.pressed_pointer = None;
                self.pressed_by_keyboard = false;
                self.pressed = false;
                self.hovered = false;
                false
            }
            Event::Key(key) if self.focused && is_activation_key(&key.key) => {
                if key.repeat {
                    return true;
                }
                if key.pressed {
                    self.pressed_by_keyboard = true;
                    self.pressed = true;
                } else {
                    let was_pressed = self.pressed_by_keyboard;
                    self.pressed_by_keyboard = false;
                    self.pressed = self.pressed_pointer.is_some();
                    if was_pressed {
                        self.activate();
                    }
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
        if self.focused && !focused {
            self.pressed_by_keyboard = false;
            self.pressed = self.pressed_pointer.is_some();
        }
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

    fn on_tick(&mut self, delta: std::time::Duration) -> bool {
        let hover_target = if self.hovered { 1.0 } else { 0.0 };
        let press_target = if self.pressed { 1.0 } else { 0.0 };
        let seconds = delta.as_secs_f32();
        let hover_moving = self.hover.step(hover_target, seconds);
        let press_moving = self.press.step(press_target, seconds);
        hover_moving || press_moving
    }

    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::Pointer
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Button, bounds);
        node.label = Some(self.label.clone());
        node.description.clone_from(&self.accessible_description);
        node.actions.push(SemanticAction::Click);
        node.actions.push(SemanticAction::Focus);
        node.focused = self.focused;
        node
    }
}

fn is_activation_key(key: &str) -> bool {
    matches!(key, "Enter" | " " | "Space")
}

impl Button {
    fn activate(&mut self) {
        if let Some(callback) = &mut self.on_click {
            callback();
        }
    }
}

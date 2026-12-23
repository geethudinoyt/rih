//! Spinner primitive: an arc that rotates while work is in progress.
//!
//! The arc advances through [`Widget::on_tick`], so it animates only when the
//! host drives [`UiApp::tick`](crate::UiApp::tick) (for example through
//! `rih_desktop::run_with_tick`). A spinner keeps requesting ticks while it is
//! running, so hide it or stop it when the work finishes.

use std::f32::consts::TAU;

use rih_core::{Event, Rect};
use rih_layout::LayoutStyle;
use rih_render::{DisplayList, DrawCommand, PathBuilder, SemanticNode, SemanticRole};

use crate::theme::Tokens;
use crate::Widget;

const SWEEP: f32 = TAU * 0.75;

/// A rotating progress arc.
pub struct Spinner {
    pub id: String,
    pub style: LayoutStyle,
    pub tokens: Tokens,
    /// Whether the spinner keeps requesting ticks.
    pub running: bool,
    /// Rotation speed in radians per second.
    pub speed: f32,
    pub thickness: f32,
    angle: f32,
}

impl Spinner {
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            style: LayoutStyle {
                width: Some(24.0),
                height: Some(24.0),
                ..LayoutStyle::default()
            },
            tokens: Tokens::dark(),
            running: true,
            speed: 6.0,
            thickness: 3.0,
            angle: 0.0,
        }
    }

    pub fn with_tokens(mut self, tokens: Tokens) -> Self {
        self.tokens = tokens;
        self
    }

    pub fn with_size(mut self, size: f32) -> Self {
        if size.is_finite() && size > 0.0 {
            self.style.width = Some(size);
            self.style.height = Some(size);
        }
        self
    }

    /// Stops rotation (and tick requests) while keeping the last arc painted.
    pub fn stopped(mut self) -> Self {
        self.running = false;
        self
    }

    /// Current rotation in radians, for inspection and tests.
    pub fn angle(&self) -> f32 {
        self.angle
    }
}

impl Widget for Spinner {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let radius = (bounds.size.width.min(bounds.size.height) * 0.5 - self.thickness * 0.5)
            .max(self.thickness);
        let center_x = bounds.origin.x + bounds.size.width * 0.5;
        let center_y = bounds.origin.y + bounds.size.height * 0.5;
        let mut path = PathBuilder::new();
        path.arc(center_x, center_y, radius, self.angle, SWEEP);
        list.push(DrawCommand::StrokePath {
            path: path.build(),
            color: self.tokens.accent,
            width: self.thickness,
        });
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn on_tick(&mut self, delta: std::time::Duration) -> bool {
        if !self.running {
            return false;
        }
        let seconds = delta.as_secs_f32();
        if seconds.is_finite() && seconds > 0.0 {
            self.angle = (self.angle + seconds * self.speed) % TAU;
        }
        true
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::ProgressBar, bounds);
        node.label = Some("Loading".to_string());
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn ticks_rotate_the_arc_while_running() {
        let mut spinner = Spinner::new("busy");
        assert_eq!(spinner.angle(), 0.0);
        assert!(spinner.on_tick(Duration::from_millis(16)));
        assert!(spinner.angle() > 0.0);
        let angle = spinner.angle();
        assert!(spinner.on_tick(Duration::from_millis(16)));
        assert!(spinner.angle() != angle);
    }

    #[test]
    fn stopped_spinner_requests_no_more_ticks() {
        let mut spinner = Spinner::new("busy").stopped();
        assert!(!spinner.on_tick(Duration::from_millis(16)));
        assert_eq!(spinner.angle(), 0.0);
    }

    #[test]
    fn paints_one_stroked_arc() {
        let mut list = DisplayList::new();
        Spinner::new("busy").paint(Rect::new(0.0, 0.0, 24.0, 24.0), &mut list);
        assert!(matches!(
            list.commands().first(),
            Some(DrawCommand::StrokePath { width, .. }) if *width == 3.0
        ));
        assert_eq!(list.commands().len(), 1);
    }
}

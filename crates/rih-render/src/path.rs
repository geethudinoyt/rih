//! Custom 2D vector path API so developers can draw arbitrary components, icons, and charts.

use rih_core::Point;

/// Individual vector path command.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathVerb {
    MoveTo(Point),
    LineTo(Point),
    QuadTo {
        control: Point,
        to: Point,
    },
    CubicTo {
        c1: Point,
        c2: Point,
        to: Point,
    },
    /// Circular arc. Angles are in radians; a positive sweep is clockwise in screen coordinates.
    Arc {
        center: Point,
        radius: f32,
        start_angle: f32,
        sweep_angle: f32,
    },
    Close,
}

/// Immutable 2D vector path.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Path {
    verbs: Vec<PathVerb>,
}

impl Path {
    pub fn verbs(&self) -> &[PathVerb] {
        &self.verbs
    }

    pub fn is_empty(&self) -> bool {
        self.verbs.is_empty()
    }
}

/// Ergonomic builder for constructing custom vector [`Path`]s.
#[derive(Debug, Default)]
pub struct PathBuilder {
    verbs: Vec<PathVerb>,
}

impl PathBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn move_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.verbs.push(PathVerb::MoveTo(Point::new(x, y)));
        self
    }

    pub fn line_to(&mut self, x: f32, y: f32) -> &mut Self {
        self.verbs.push(PathVerb::LineTo(Point::new(x, y)));
        self
    }

    pub fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) -> &mut Self {
        self.verbs.push(PathVerb::QuadTo {
            control: Point::new(cx, cy),
            to: Point::new(x, y),
        });
        self
    }

    pub fn cubic_to(
        &mut self,
        c1x: f32,
        c1y: f32,
        c2x: f32,
        c2y: f32,
        x: f32,
        y: f32,
    ) -> &mut Self {
        self.verbs.push(PathVerb::CubicTo {
            c1: Point::new(c1x, c1y),
            c2: Point::new(c2x, c2y),
            to: Point::new(x, y),
        });
        self
    }

    /// Adds a circular arc. Angles are in radians; a positive sweep is clockwise on screen.
    /// The arc connects to the current point with a line, or starts a new contour if needed.
    pub fn arc(
        &mut self,
        cx: f32,
        cy: f32,
        radius: f32,
        start_angle: f32,
        sweep_angle: f32,
    ) -> &mut Self {
        self.verbs.push(PathVerb::Arc {
            center: Point::new(cx, cy),
            radius,
            start_angle,
            sweep_angle,
        });
        self
    }

    pub fn close(&mut self) -> &mut Self {
        self.verbs.push(PathVerb::Close);
        self
    }

    pub fn build(self) -> Path {
        Path { verbs: self.verbs }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_triangle_path() {
        let mut pb = PathBuilder::new();
        pb.move_to(0.0, 0.0)
            .line_to(10.0, 0.0)
            .line_to(5.0, 10.0)
            .close();
        let path = pb.build();
        assert_eq!(path.verbs().len(), 4);
    }

    #[test]
    fn builds_arc_path_in_radians() {
        let mut pb = PathBuilder::new();
        pb.move_to(10.0, 0.0)
            .arc(0.0, 0.0, 10.0, 0.0, core::f32::consts::FRAC_PI_2);
        assert!(matches!(pb.build().verbs()[1], PathVerb::Arc { .. }));
    }
}

//! Custom layout engine for RIH.

use rih_core::{Rect, Size};

/// Flex container direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlexDirection {
    #[default]
    Row,
    Column,
}

/// Edge insets (padding / margin).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Edges {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Edges {
    pub const fn all(value: f32) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }
}

/// Layout style properties for a node.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LayoutStyle {
    pub direction: FlexDirection,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub padding: Edges,
    pub gap: f32,
}

/// Computes a simple single-axis flex layout for children inside `bounds`.
pub fn compute_flex_layout(
    style: LayoutStyle,
    bounds: Rect,
    child_sizes: &[Size],
) -> Vec<Rect> {
    let mut results = Vec::with_capacity(child_sizes.len());
    let mut cursor_x = bounds.origin.x + style.padding.left;
    let mut cursor_y = bounds.origin.y + style.padding.top;

    for (index, size) in child_sizes.iter().enumerate() {
        if index > 0 {
            match style.direction {
                FlexDirection::Row => cursor_x += style.gap,
                FlexDirection::Column => cursor_y += style.gap,
            }
        }

        results.push(Rect::new(cursor_x, cursor_y, size.width, size.height));

        match style.direction {
            FlexDirection::Row => cursor_x += size.width,
            FlexDirection::Column => cursor_y += size.height,
        }
    }

    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_layout_positions_children_with_gap() {
        let style = LayoutStyle {
            direction: FlexDirection::Column,
            padding: Edges::all(8.0),
            gap: 4.0,
            ..Default::default()
        };
        let bounds = Rect::new(0.0, 0.0, 200.0, 200.0);
        let rects = compute_flex_layout(style, bounds, &[Size::new(100.0, 20.0), Size::new(100.0, 30.0)]);
        assert_eq!(rects.len(), 2);
        assert_eq!(rects[0], Rect::new(8.0, 8.0, 100.0, 20.0));
        assert_eq!(rects[1], Rect::new(8.0, 32.0, 100.0, 30.0));
    }
}

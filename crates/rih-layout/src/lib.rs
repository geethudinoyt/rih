//! Zero-dependency arena-based Flexbox layout engine for RIH.

use rih_core::{Rect, Size};

/// Handle to a node inside a [`LayoutTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub usize);

/// Main-axis flex container direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FlexDirection {
    #[default]
    Row,
    Column,
}

/// Distribution of children along the main axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum JustifyContent {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// Alignment of children along the cross axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlignItems {
    #[default]
    Start,
    Center,
    End,
    Stretch,
}

/// Edge insets for padding or margin.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Edges {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

impl Edges {
    pub const ZERO: Self = Self::all(0.0);

    pub const fn all(value: f32) -> Self {
        Self {
            top: value,
            right: value,
            bottom: value,
            left: value,
        }
    }

    pub const fn symmetric(horizontal: f32, vertical: f32) -> Self {
        Self {
            top: vertical,
            right: horizontal,
            bottom: vertical,
            left: horizontal,
        }
    }

    pub fn horizontal(&self) -> f32 {
        layout_add(self.left, self.right)
    }

    pub fn vertical(&self) -> f32 {
        layout_add(self.top, self.bottom)
    }
}

fn finite_or_zero(value: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        0.0
    }
}

fn finite_nonnegative(value: f32) -> f32 {
    finite_or_zero(value).max(0.0)
}

fn bounded_f32(value: f64) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(f64::from(f32::MIN), f64::from(f32::MAX)) as f32
    }
}

fn layout_add(left: f32, right: f32) -> f32 {
    bounded_f32(f64::from(left) + f64::from(right))
}

fn layout_sub(left: f32, right: f32) -> f32 {
    bounded_f32(f64::from(left) - f64::from(right))
}

fn layout_mul(left: f32, right: f32) -> f32 {
    bounded_f32(f64::from(left) * f64::from(right))
}

fn layout_div(numerator: f32, denominator: f32) -> f32 {
    bounded_f32(f64::from(numerator) / f64::from(denominator))
}

/// Layout style properties for a single node.
///
/// Non-finite explicit and maximum dimensions are treated as unspecified; non-finite or negative
/// minimum dimensions, padding, gaps, and flex growth are treated as zero. Finite negative margins
/// remain valid. These rules are applied when a style is inserted into a [`LayoutTree`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LayoutStyle {
    pub direction: FlexDirection,
    pub justify_content: JustifyContent,
    pub align_items: AlignItems,
    pub width: Option<f32>,
    pub height: Option<f32>,
    pub min_width: f32,
    pub max_width: Option<f32>,
    pub min_height: f32,
    pub max_height: Option<f32>,
    pub flex_grow: f32,
    pub padding: Edges,
    pub margin: Edges,
    pub gap: f32,
}

impl LayoutStyle {
    fn sanitized(mut self) -> Self {
        self.width = self
            .width
            .filter(|value| value.is_finite())
            .map(finite_nonnegative);
        self.height = self
            .height
            .filter(|value| value.is_finite())
            .map(finite_nonnegative);
        self.min_width = finite_nonnegative(self.min_width);
        self.min_height = finite_nonnegative(self.min_height);
        self.max_width = self
            .max_width
            .filter(|value| value.is_finite())
            .map(|value| finite_nonnegative(value).max(self.min_width));
        self.max_height = self
            .max_height
            .filter(|value| value.is_finite())
            .map(|value| finite_nonnegative(value).max(self.min_height));
        self.flex_grow = finite_nonnegative(self.flex_grow);
        self.gap = finite_nonnegative(self.gap);
        self.padding = Edges {
            top: finite_nonnegative(self.padding.top),
            right: finite_nonnegative(self.padding.right),
            bottom: finite_nonnegative(self.padding.bottom),
            left: finite_nonnegative(self.padding.left),
        };
        self.margin = Edges {
            top: finite_or_zero(self.margin.top),
            right: finite_or_zero(self.margin.right),
            bottom: finite_or_zero(self.margin.bottom),
            left: finite_or_zero(self.margin.left),
        };
        self
    }

    fn clamp_width(&self, w: f32) -> f32 {
        let w = w.max(self.min_width);
        match self.max_width {
            Some(max_w) => w.min(max_w),
            None => w,
        }
    }

    fn clamp_height(&self, h: f32) -> f32 {
        let h = h.max(self.min_height);
        match self.max_height {
            Some(max_h) => h.min(max_h),
            None => h,
        }
    }
}

#[derive(Debug, Clone)]
struct LayoutNode {
    style: LayoutStyle,
    children: Vec<NodeId>,
    computed: Rect,
}

/// Arena-backed layout tree for fast, cycle-free layout computation.
#[derive(Debug, Default)]
pub struct LayoutTree {
    nodes: Vec<LayoutNode>,
}

impl LayoutTree {
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new leaf node with `style` and returns its [`NodeId`].
    pub fn new_leaf(&mut self, style: LayoutStyle) -> NodeId {
        let id = NodeId(self.nodes.len());
        self.nodes.push(LayoutNode {
            style: style.sanitized(),
            children: Vec::new(),
            computed: Rect::ZERO,
        });
        id
    }

    /// Creates a new container node with `style` and `children`.
    pub fn new_with_children(&mut self, style: LayoutStyle, children: Vec<NodeId>) -> NodeId {
        let id = NodeId(self.nodes.len());
        self.nodes.push(LayoutNode {
            style: style.sanitized(),
            children,
            computed: Rect::ZERO,
        });
        id
    }

    /// Appends `child` to `parent`.
    pub fn add_child(&mut self, parent: NodeId, child: NodeId) {
        self.nodes[parent.0].children.push(child);
    }

    /// Returns the computed [`Rect`] for `node` after [`Self::compute`] has been called.
    pub fn layout(&self, node: NodeId) -> Rect {
        self.nodes[node.0].computed
    }

    /// Computes layout for `root` and all descendants inside `viewport`.
    pub fn compute(&mut self, root: NodeId, viewport: Size) {
        let style = self.nodes[root.0].style;
        let viewport_width = finite_nonnegative(viewport.width);
        let viewport_height = finite_nonnegative(viewport.height);
        let width = style.clamp_width(style.width.unwrap_or(viewport_width));
        let height = style.clamp_height(style.height.unwrap_or(viewport_height));
        let root_rect = Rect::new(style.margin.left, style.margin.top, width, height);
        self.layout_node(root, root_rect);
    }

    fn layout_node(&mut self, node_id: NodeId, bounds: Rect) {
        self.nodes[node_id.0].computed = bounds;

        let style = self.nodes[node_id.0].style;
        let children = self.nodes[node_id.0].children.clone();
        if children.is_empty() {
            return;
        }

        let inner_x = layout_add(bounds.origin.x, style.padding.left);
        let inner_y = layout_add(bounds.origin.y, style.padding.top);
        let inner_w = layout_sub(bounds.size.width, style.padding.horizontal()).max(0.0);
        let inner_h = layout_sub(bounds.size.height, style.padding.vertical()).max(0.0);

        let is_row = matches!(style.direction, FlexDirection::Row);
        let main_available = if is_row { inner_w } else { inner_h };
        let cross_available = if is_row { inner_h } else { inner_w };

        let count = children.len();
        let total_gap = layout_mul(style.gap, count.saturating_sub(1) as f32);

        let mut base_main_sum = 0.0_f32;
        let mut total_grow = 0.0_f64;
        let mut child_styles = Vec::with_capacity(count);

        for &child_id in &children {
            let cs = self.nodes[child_id.0].style;
            let main_margin = if is_row {
                cs.margin.horizontal()
            } else {
                cs.margin.vertical()
            };
            let base_main = if is_row {
                cs.width.unwrap_or(cs.min_width)
            } else {
                cs.height.unwrap_or(cs.min_height)
            };
            base_main_sum = layout_add(base_main_sum, layout_add(base_main, main_margin));
            total_grow += f64::from(cs.flex_grow.max(0.0));
            child_styles.push(cs);
        }

        let free_space = layout_sub(layout_sub(main_available, base_main_sum), total_gap).max(0.0);
        let remaining_after_grow = if total_grow > 0.0 { 0.0 } else { free_space };

        let (leading_offset, extra_gap) = match style.justify_content {
            JustifyContent::Start => (0.0, 0.0),
            JustifyContent::Center => (remaining_after_grow * 0.5, 0.0),
            JustifyContent::End => (remaining_after_grow, 0.0),
            JustifyContent::SpaceBetween => {
                if count > 1 {
                    (0.0, layout_div(remaining_after_grow, (count - 1) as f32))
                } else {
                    (0.0, 0.0)
                }
            }
            JustifyContent::SpaceAround => {
                let step = layout_div(remaining_after_grow, count as f32);
                (layout_mul(step, 0.5), step)
            }
            JustifyContent::SpaceEvenly => {
                let step = layout_div(remaining_after_grow, (count + 1) as f32);
                (step, step)
            }
        };

        let mut cursor_main = leading_offset;

        for (index, &child_id) in children.iter().enumerate() {
            let cs = child_styles[index];
            if index > 0 {
                cursor_main = layout_add(cursor_main, layout_add(style.gap, extra_gap));
            }

            let grow_share = if total_grow > 0.0 {
                bounded_f32(f64::from(free_space) * (f64::from(cs.flex_grow.max(0.0)) / total_grow))
            } else {
                0.0
            };

            let (child_w, child_h, child_x, child_y) = if is_row {
                let w = cs.clamp_width(layout_add(cs.width.unwrap_or(cs.min_width), grow_share));
                let cross_margin = cs.margin.vertical();
                let h = match (cs.height, style.align_items) {
                    (Some(explicit), _) => cs.clamp_height(explicit),
                    (None, AlignItems::Stretch) => {
                        cs.clamp_height(layout_sub(cross_available, cross_margin).max(0.0))
                    }
                    (None, _) => cs.clamp_height(cs.min_height),
                };
                let y_offset = match style.align_items {
                    AlignItems::Start | AlignItems::Stretch => cs.margin.top,
                    AlignItems::Center => {
                        layout_mul(layout_sub(cross_available, h), 0.5).max(cs.margin.top)
                    }
                    AlignItems::End => {
                        layout_sub(layout_sub(cross_available, h), cs.margin.bottom).max(0.0)
                    }
                };
                let x = layout_add(layout_add(inner_x, cursor_main), cs.margin.left);
                let y = layout_add(inner_y, y_offset);
                cursor_main = layout_add(cursor_main, layout_add(w, cs.margin.horizontal()));
                (w, h, x, y)
            } else {
                let h = cs.clamp_height(layout_add(cs.height.unwrap_or(cs.min_height), grow_share));
                let cross_margin = cs.margin.horizontal();
                let w = match (cs.width, style.align_items) {
                    (Some(explicit), _) => cs.clamp_width(explicit),
                    (None, AlignItems::Stretch) => {
                        cs.clamp_width(layout_sub(cross_available, cross_margin).max(0.0))
                    }
                    (None, _) => cs.clamp_width(cs.min_width),
                };
                let x_offset = match style.align_items {
                    AlignItems::Start | AlignItems::Stretch => cs.margin.left,
                    AlignItems::Center => {
                        layout_mul(layout_sub(cross_available, w), 0.5).max(cs.margin.left)
                    }
                    AlignItems::End => {
                        layout_sub(layout_sub(cross_available, w), cs.margin.right).max(0.0)
                    }
                };
                let x = layout_add(inner_x, x_offset);
                let y = layout_add(layout_add(inner_y, cursor_main), cs.margin.top);
                cursor_main = layout_add(cursor_main, layout_add(h, cs.margin.vertical()));
                (w, h, x, y)
            };

            self.layout_node(child_id, Rect::new(child_x, child_y, child_w, child_h));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_flex_grow_and_stretch() {
        let mut tree = LayoutTree::new();
        let left = tree.new_leaf(LayoutStyle {
            width: Some(100.0),
            ..Default::default()
        });
        let right = tree.new_leaf(LayoutStyle {
            flex_grow: 1.0,
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                align_items: AlignItems::Stretch,
                padding: Edges::all(10.0),
                gap: 10.0,
                ..Default::default()
            },
            vec![left, right],
        );

        tree.compute(root, Size::new(400.0, 200.0));

        assert_eq!(tree.layout(left), Rect::new(10.0, 10.0, 100.0, 180.0));
        assert_eq!(tree.layout(right), Rect::new(120.0, 10.0, 270.0, 180.0));
    }

    #[test]
    fn invalid_numeric_inputs_are_sanitized_to_finite_layout_geometry() {
        let mut tree = LayoutTree::new();
        let child = tree.new_leaf(LayoutStyle {
            width: Some(f32::NAN),
            height: Some(f32::INFINITY),
            min_width: f32::NEG_INFINITY,
            min_height: f32::NAN,
            max_width: Some(f32::INFINITY),
            max_height: Some(-f32::INFINITY),
            flex_grow: f32::NAN,
            margin: Edges {
                top: f32::INFINITY,
                right: f32::NEG_INFINITY,
                bottom: f32::NAN,
                left: f32::NEG_INFINITY,
            },
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                gap: f32::INFINITY,
                padding: Edges::all(f32::NAN),
                ..Default::default()
            },
            vec![child],
        );

        tree.compute(root, Size::new(f32::NAN, f32::INFINITY));

        for rect in [tree.layout(root), tree.layout(child)] {
            assert!(rect.origin.x.is_finite());
            assert!(rect.origin.y.is_finite());
            assert!(rect.size.width.is_finite() && rect.size.width >= 0.0);
            assert!(rect.size.height.is_finite() && rect.size.height >= 0.0);
        }
        assert_eq!(tree.layout(root), Rect::ZERO);
        assert_eq!(tree.layout(child), Rect::ZERO);
    }

    #[test]
    fn extreme_finite_values_keep_flex_geometry_finite_and_proportional() {
        let mut tree = LayoutTree::new();
        let first = tree.new_leaf(LayoutStyle {
            flex_grow: f32::MAX,
            ..Default::default()
        });
        let second = tree.new_leaf(LayoutStyle {
            flex_grow: f32::MAX,
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                ..Default::default()
            },
            vec![first, second],
        );

        tree.compute(root, Size::new(f32::MAX, 100.0));

        let first_rect = tree.layout(first);
        let second_rect = tree.layout(second);
        for rect in [tree.layout(root), first_rect, second_rect] {
            assert!(rect.origin.x.is_finite() && rect.origin.y.is_finite());
            assert!(rect.size.width.is_finite() && rect.size.height.is_finite());
        }
        let half_viewport = f64::from(f32::MAX) / 2.0;
        assert!((f64::from(first_rect.size.width) - half_viewport).abs() / half_viewport < 1e-6);
        assert!((f64::from(second_rect.size.width) - half_viewport).abs() / half_viewport < 1e-6);
    }

    #[test]
    fn min_constraints_take_precedence_over_smaller_max_constraints() {
        let mut tree = LayoutTree::new();
        let child = tree.new_leaf(LayoutStyle {
            width: Some(2.0),
            min_width: 20.0,
            max_width: Some(10.0),
            ..Default::default()
        });
        let root = tree.new_with_children(LayoutStyle::default(), vec![child]);

        tree.compute(root, Size::new(100.0, 100.0));

        assert_eq!(tree.layout(child).size.width, 20.0);
    }

    #[test]
    fn space_between_and_center_alignment() {
        let mut tree = LayoutTree::new();
        let a = tree.new_leaf(LayoutStyle {
            width: Some(50.0),
            height: Some(20.0),
            ..Default::default()
        });
        let b = tree.new_leaf(LayoutStyle {
            width: Some(50.0),
            height: Some(20.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                justify_content: JustifyContent::SpaceBetween,
                align_items: AlignItems::Center,
                ..Default::default()
            },
            vec![a, b],
        );

        tree.compute(root, Size::new(300.0, 100.0));

        assert_eq!(tree.layout(a), Rect::new(0.0, 40.0, 50.0, 20.0));
        assert_eq!(tree.layout(b), Rect::new(250.0, 40.0, 50.0, 20.0));
    }
}

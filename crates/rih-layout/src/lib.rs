//! Zero-dependency arena-based Flexbox layout engine for RIH.

use std::collections::HashSet;

use rih_core::{Rect, Size};

/// Handle to a node inside a [`LayoutTree`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NodeId(pub usize);

/// Invalid layout-tree operations returned by the fallible [`LayoutTree`] methods.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutError {
    InvalidNodeId(NodeId),
    Cycle { parent: NodeId, child: NodeId },
    MultipleParents(NodeId),
}

impl std::fmt::Display for LayoutError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidNodeId(node) => write!(formatter, "invalid layout node ID {}", node.0),
            Self::Cycle { parent, child } => write!(
                formatter,
                "adding layout edge {} -> {} would create a cycle",
                parent.0, child.0
            ),
            Self::MultipleParents(child) => {
                write!(formatter, "layout node {} already has a parent", child.0)
            }
        }
    }
}

impl std::error::Error for LayoutError {}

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
/// minimum dimensions, padding, gaps, and flex factors are treated as zero. Finite negative margins
/// remain valid. These rules are applied when a style is inserted into a [`LayoutTree`]. Shrink
/// defaults to zero; set [`LayoutStyle::flex_shrink`] explicitly to opt in to main-axis shrinking.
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
    /// Proportional reduction factor when the main axis is over-constrained. Zero disables shrink.
    pub flex_shrink: f32,
    pub padding: Edges,
    pub margin: Edges,
    pub gap: f32,
    /// Shrink-wrap: when `width`/`height` are unspecified, size to the measured
    /// content instead of zero. Explicit dimensions and `AlignItems::Stretch` on
    /// the cross axis still win.
    pub auto_size: bool,
    /// Fraction of the parent's content-box width (`0.5` = 50%). Wins over `width`.
    pub width_percent: Option<f32>,
    /// Fraction of the parent's content-box height (`0.5` = 50%). Wins over `height`.
    pub height_percent: Option<f32>,
    /// Takes the child out of the flow: it is placed at the parent's content
    /// origin plus its margins, fills the content box minus margins when no size
    /// is given, and does not affect justification, gaps or the parent's measured size.
    pub absolute: bool,
    /// Wraps children onto new lines when they overflow the main axis.
    pub wrap: bool,
    /// Overrides the parent's `align_items` for this child.
    pub align_self: Option<AlignItems>,
    /// Distributes wrapped lines across the cross axis (ignored without `wrap`).
    pub align_content: AlignContent,
}

/// Distribution of wrapped lines along the cross axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AlignContent {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
    Stretch,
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
        self.width_percent = self
            .width_percent
            .filter(|value| value.is_finite())
            .map(|value| value.max(0.0));
        self.height_percent = self
            .height_percent
            .filter(|value| value.is_finite())
            .map(|value| value.max(0.0));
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
        self.flex_shrink = finite_nonnegative(self.flex_shrink);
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
    parent: Option<NodeId>,
    children: Vec<NodeId>,
    computed: Rect,
    /// Intrinsic content size from the bottom-up measure pass.
    measured: Size,
}

fn main_axis_size(style: LayoutStyle, measured: Size, is_row: bool, available: f32) -> f32 {
    if is_row {
        if let Some(percent) = style.width_percent {
            return style.clamp_width(layout_mul(available, percent));
        }
        style.clamp_width(style.width.unwrap_or(if style.auto_size {
            measured.width
        } else {
            style.min_width
        }))
    } else {
        if let Some(percent) = style.height_percent {
            return style.clamp_height(layout_mul(available, percent));
        }
        style.clamp_height(style.height.unwrap_or(if style.auto_size {
            measured.height
        } else {
            style.min_height
        }))
    }
}

fn main_axis_margin(style: LayoutStyle, is_row: bool) -> f32 {
    if is_row {
        style.margin.horizontal()
    } else {
        style.margin.vertical()
    }
}

fn main_axis_max(style: LayoutStyle, is_row: bool) -> Option<f32> {
    if is_row {
        style.max_width
    } else {
        style.max_height
    }
}

fn main_axis_min(style: LayoutStyle, is_row: bool) -> f32 {
    if is_row {
        style.min_width
    } else {
        style.min_height
    }
}

fn shrink_main_sizes(
    styles: &[LayoutStyle],
    is_row: bool,
    mut sizes: Vec<f32>,
    overflow: f32,
) -> Vec<f32> {
    let bases = sizes.clone();
    let mut active: Vec<_> = styles
        .iter()
        .zip(&sizes)
        .map(|(style, size)| style.flex_shrink > 0.0 && *size > main_axis_min(*style, is_row))
        .collect();
    let mut remaining = overflow;

    loop {
        let total_weight: f64 = styles
            .iter()
            .zip(&bases)
            .zip(&active)
            .filter(|((_, _), is_active)| **is_active)
            .map(|((style, base), _)| f64::from(style.flex_shrink) * f64::from(*base))
            .sum();
        if remaining <= 0.0 || total_weight <= 0.0 {
            break;
        }

        let shares: Vec<f64> = styles
            .iter()
            .zip(&bases)
            .zip(&active)
            .map(|((style, base), is_active)| {
                if *is_active {
                    f64::from(remaining)
                        * (f64::from(style.flex_shrink) * f64::from(*base) / total_weight)
                } else {
                    0.0
                }
            })
            .collect();

        let mut capped_any = false;
        for (index, share) in shares.iter().enumerate() {
            if !active[index] {
                continue;
            }
            let min_size = main_axis_min(styles[index], is_row);
            let capacity = layout_sub(sizes[index], min_size).max(0.0);
            if *share >= f64::from(capacity) {
                sizes[index] = min_size;
                active[index] = false;
                remaining = layout_sub(remaining, capacity).max(0.0);
                capped_any = true;
            }
        }

        if capped_any {
            continue;
        }

        for (index, share) in shares.iter().enumerate() {
            if active[index] {
                sizes[index] = layout_sub(sizes[index], bounded_f32(*share))
                    .max(main_axis_min(styles[index], is_row));
            }
        }
        break;
    }

    sizes
}

fn allocate_main_sizes(
    styles: &[LayoutStyle],
    measured: &[Size],
    is_row: bool,
    available: f32,
    total_gap: f32,
) -> (Vec<f32>, f32) {
    let mut sizes = Vec::with_capacity(styles.len());
    let mut base_sum = 0.0;
    let mut active = Vec::with_capacity(styles.len());

    for (style, measured) in styles.iter().zip(measured) {
        let base = main_axis_size(*style, *measured, is_row, available);
        base_sum = layout_add(base_sum, layout_add(base, main_axis_margin(*style, is_row)));
        sizes.push(base);
        active.push(
            style.flex_grow > 0.0
                && main_axis_max(*style, is_row).is_none_or(|max_size| max_size > base),
        );
    }

    let free_space = layout_sub(layout_sub(available, base_sum), total_gap);
    if free_space < 0.0 {
        let overflow = layout_sub(0.0, free_space);
        return (shrink_main_sizes(styles, is_row, sizes, overflow), 0.0);
    }

    let mut remaining = free_space;
    loop {
        let total_weight: f64 = styles
            .iter()
            .zip(&active)
            .filter(|(_, is_active)| **is_active)
            .map(|(style, _)| f64::from(style.flex_grow))
            .sum();
        if remaining <= 0.0 || total_weight <= 0.0 {
            break;
        }

        let shares: Vec<f64> = styles
            .iter()
            .zip(&active)
            .map(|(style, is_active)| {
                if *is_active {
                    f64::from(remaining) * (f64::from(style.flex_grow) / total_weight)
                } else {
                    0.0
                }
            })
            .collect();

        let mut capped_any = false;
        for (index, share) in shares.iter().enumerate() {
            if !active[index] {
                continue;
            }
            if let Some(max_size) = main_axis_max(styles[index], is_row) {
                let capacity = layout_sub(max_size, sizes[index]).max(0.0);
                if *share >= f64::from(capacity) {
                    sizes[index] = max_size;
                    active[index] = false;
                    remaining = layout_sub(remaining, capacity).max(0.0);
                    capped_any = true;
                }
            }
        }

        if capped_any {
            continue;
        }

        for (index, share) in shares.iter().enumerate() {
            if active[index] {
                sizes[index] = layout_add(sizes[index], bounded_f32(*share));
            }
        }
        remaining = 0.0;
        break;
    }

    (sizes, remaining)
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
            parent: None,
            children: Vec::new(),
            computed: Rect::ZERO,
            measured: Size::ZERO,
        });
        id
    }

    /// Creates a new container node with `style` and `children`.
    ///
    /// Panics if a child ID is invalid, an edge would create a cycle, or a child already has a
    /// parent. Use [`Self::try_new_with_children`] for fallible graph construction.
    pub fn new_with_children(&mut self, style: LayoutStyle, children: Vec<NodeId>) -> NodeId {
        self.try_new_with_children(style, children)
            .expect("invalid children for layout container")
    }

    /// Fallible version of [`Self::new_with_children`].
    pub fn try_new_with_children(
        &mut self,
        style: LayoutStyle,
        children: Vec<NodeId>,
    ) -> Result<NodeId, LayoutError> {
        let id = NodeId(self.nodes.len());
        self.nodes.push(LayoutNode {
            style: style.sanitized(),
            parent: None,
            children: Vec::new(),
            computed: Rect::ZERO,
            measured: Size::ZERO,
        });
        for child in children {
            if let Err(error) = self.try_add_child(id, child) {
                let attached = self.nodes[id.0].children.clone();
                for child in attached {
                    self.nodes[child.0].parent = None;
                }
                self.nodes.pop();
                return Err(error);
            }
        }
        Ok(id)
    }

    /// Appends `child` to `parent`.
    ///
    /// Panics if either node ID is invalid, the edge creates a cycle, or `child` already has a
    /// parent. Use [`Self::try_add_child`] for fallible graph construction.
    pub fn add_child(&mut self, parent: NodeId, child: NodeId) {
        self.try_add_child(parent, child)
            .expect("invalid child edge in layout tree");
    }

    /// Adds an edge after checking IDs, cycles, and the single-parent tree invariant.
    pub fn try_add_child(&mut self, parent: NodeId, child: NodeId) -> Result<(), LayoutError> {
        self.validate_node_id(parent)?;
        self.validate_node_id(child)?;
        if self.nodes[child.0].parent.is_some() {
            return Err(LayoutError::MultipleParents(child));
        }
        if self.reaches(child, parent)? {
            return Err(LayoutError::Cycle { parent, child });
        }
        self.nodes[parent.0].children.push(child);
        self.nodes[child.0].parent = Some(parent);
        Ok(())
    }

    /// Returns the computed [`Rect`] for `node` after [`Self::compute`] has been called.
    ///
    /// Panics if `node` is not in this tree. Use [`Self::try_layout`] for a fallible lookup.
    pub fn layout(&self, node: NodeId) -> Rect {
        self.try_layout(node).expect("invalid layout node ID")
    }

    /// Returns a computed rectangle or an error if `node` is invalid.
    pub fn try_layout(&self, node: NodeId) -> Result<Rect, LayoutError> {
        self.nodes
            .get(node.0)
            .map(|node| node.computed)
            .ok_or(LayoutError::InvalidNodeId(node))
    }

    /// Computes layout for `root` and all descendants inside `viewport`.
    ///
    /// Panics if `root` or a descendant ID is invalid, or if the reachable graph contains a cycle.
    /// Use [`Self::try_compute`] when tree structure may be malformed.
    pub fn compute(&mut self, root: NodeId, viewport: Size) {
        self.try_compute(root, viewport)
            .expect("invalid or cyclic layout tree");
    }

    /// Fallible version of [`Self::compute`], validating reachable nodes and cycles before layout.
    pub fn try_compute(&mut self, root: NodeId, viewport: Size) -> Result<(), LayoutError> {
        self.validate_graph(root)?;
        self.measure(root);
        let style = self.nodes[root.0].style;
        let viewport_width = finite_nonnegative(viewport.width);
        let viewport_height = finite_nonnegative(viewport.height);
        let width = match style.width_percent {
            Some(percent) => style.clamp_width(layout_mul(viewport_width, percent)),
            None => style.clamp_width(style.width.unwrap_or(viewport_width)),
        };
        let height = match style.height_percent {
            Some(percent) => style.clamp_height(layout_mul(viewport_height, percent)),
            None => style.clamp_height(style.height.unwrap_or(viewport_height)),
        };
        let root_rect = Rect::new(style.margin.left, style.margin.top, width, height);
        self.layout_node(root, root_rect);
        Ok(())
    }

    /// Bottom-up intrinsic measurement: each node's content size, used when a style
    /// sets `auto_size`. Iterative so deep trees never touch the call stack.
    fn measure(&mut self, root: NodeId) {
        let mut pending = vec![(root, false)];
        while let Some((node, expanded)) = pending.pop() {
            if !expanded {
                pending.push((node, true));
                pending.extend(
                    self.nodes[node.0]
                        .children
                        .iter()
                        .map(|child| (*child, false)),
                );
                continue;
            }
            let style = self.nodes[node.0].style;
            let is_row = matches!(style.direction, FlexDirection::Row);
            let children = self.nodes[node.0].children.clone();
            let mut main = 0.0_f32;
            let mut cross = 0.0_f32;
            let mut flow_count = 0usize;
            for child in &children {
                let child_style = self.nodes[child.0].style;
                if child_style.absolute {
                    continue;
                }
                flow_count += 1;
                let size = self.nodes[child.0].measured;
                let child_w = if child_style.width_percent.is_some() {
                    0.0
                } else {
                    layout_add(size.width, child_style.margin.horizontal())
                };
                let child_h = if child_style.height_percent.is_some() {
                    0.0
                } else {
                    layout_add(size.height, child_style.margin.vertical())
                };
                if is_row {
                    main = layout_add(main, child_w);
                    cross = cross.max(child_h);
                } else {
                    main = layout_add(main, child_h);
                    cross = cross.max(child_w);
                }
            }
            if flow_count > 1 {
                main = layout_add(main, layout_mul(style.gap, (flow_count - 1) as f32));
            }
            let width = layout_add(
                style.padding.horizontal(),
                if is_row { main } else { cross },
            );
            let height = layout_add(style.padding.vertical(), if is_row { cross } else { main });
            let width = match style.width {
                Some(explicit) => style.clamp_width(explicit),
                None => style.clamp_width(width),
            };
            let height = match style.height {
                Some(explicit) => style.clamp_height(explicit),
                None => style.clamp_height(height),
            };
            self.nodes[node.0].measured = Size::new(width, height);
        }
    }

    fn validate_node_id(&self, node: NodeId) -> Result<(), LayoutError> {
        if node.0 < self.nodes.len() {
            Ok(())
        } else {
            Err(LayoutError::InvalidNodeId(node))
        }
    }

    fn reaches(&self, start: NodeId, target: NodeId) -> Result<bool, LayoutError> {
        let mut pending = vec![start];
        let mut visited = HashSet::new();
        while let Some(node) = pending.pop() {
            self.validate_node_id(node)?;
            if node == target {
                return Ok(true);
            }
            if !visited.insert(node) {
                continue;
            }
            pending.extend(self.nodes[node.0].children.iter().copied());
        }
        Ok(false)
    }

    fn validate_graph(&self, root: NodeId) -> Result<(), LayoutError> {
        self.validate_node_id(root)?;
        let mut states = vec![0_u8; self.nodes.len()];
        let mut pending = vec![(root, 0_usize)];
        states[root.0] = 1;

        while let Some((node, next_child)) = pending.last_mut() {
            if *next_child == self.nodes[node.0].children.len() {
                states[node.0] = 2;
                pending.pop();
                continue;
            }
            let child = self.nodes[node.0].children[*next_child];
            *next_child += 1;
            self.validate_node_id(child)?;
            match states[child.0] {
                1 => {
                    return Err(LayoutError::Cycle {
                        parent: *node,
                        child,
                    })
                }
                2 => {}
                _ => {
                    states[child.0] = 1;
                    pending.push((child, 0));
                }
            }
        }
        Ok(())
    }

    fn layout_node(&mut self, node_id: NodeId, bounds: Rect) {
        let mut pending = vec![(node_id, bounds)];
        while let Some((node_id, bounds)) = pending.pop() {
            self.nodes[node_id.0].computed = bounds;

            let style = self.nodes[node_id.0].style;
            let children = self.nodes[node_id.0].children.clone();
            if children.is_empty() {
                continue;
            }

            let inner_x = layout_add(bounds.origin.x, style.padding.left);
            let inner_y = layout_add(bounds.origin.y, style.padding.top);
            let inner_w = layout_sub(bounds.size.width, style.padding.horizontal()).max(0.0);
            let inner_h = layout_sub(bounds.size.height, style.padding.vertical()).max(0.0);

            let is_row = matches!(style.direction, FlexDirection::Row);
            let main_available = if is_row { inner_w } else { inner_h };
            let cross_available = if is_row { inner_h } else { inner_w };

            // Absolute children leave the flow entirely.
            let flow: Vec<usize> = (0..children.len())
                .filter(|index| !self.nodes[children[*index].0].style.absolute)
                .collect();
            let count = flow.len();

            let child_styles: Vec<_> = flow
                .iter()
                .map(|index| self.nodes[children[*index].0].style)
                .collect();
            let child_measured: Vec<_> = flow
                .iter()
                .map(|index| self.nodes[children[*index].0].measured)
                .collect();
            let line_sets: Vec<Vec<usize>> = if style.wrap {
                wrap_lines(
                    &child_styles,
                    &child_measured,
                    is_row,
                    main_available,
                    style.gap,
                )
            } else {
                vec![(0..count).collect()]
            };

            // Cross extent per line: its tallest item in wrap mode, else the container.
            let mut line_crosses: Vec<f32> = line_sets
                .iter()
                .map(|line| {
                    if style.wrap {
                        line.iter()
                            .map(|index| {
                                let cs = child_styles[*index];
                                let measured = child_measured[*index];
                                if is_row {
                                    layout_add(
                                        cs.clamp_height(cs.height.unwrap_or(if cs.auto_size {
                                            measured.height
                                        } else {
                                            cs.min_height
                                        })),
                                        cs.margin.vertical(),
                                    )
                                } else {
                                    layout_add(
                                        cs.clamp_width(cs.width.unwrap_or(if cs.auto_size {
                                            measured.width
                                        } else {
                                            cs.min_width
                                        })),
                                        cs.margin.horizontal(),
                                    )
                                }
                            })
                            .fold(0.0_f32, f32::max)
                    } else {
                        cross_available
                    }
                })
                .collect();

            // Distribute wrapped lines across the cross axis.
            let mut cursor_cross = 0.0_f32;
            let mut cross_line_gap = style.gap;
            if style.wrap && !line_crosses.is_empty() {
                let lines = line_crosses.len();
                let total = layout_add(
                    line_crosses.iter().sum::<f32>(),
                    layout_mul(style.gap, lines.saturating_sub(1) as f32),
                );
                let remaining = layout_sub(cross_available, total).max(0.0);
                match style.align_content {
                    AlignContent::Start => {}
                    AlignContent::Center => cursor_cross = layout_mul(remaining, 0.5),
                    AlignContent::End => cursor_cross = remaining,
                    AlignContent::SpaceBetween if lines > 1 => {
                        cross_line_gap =
                            layout_add(style.gap, layout_div(remaining, (lines - 1) as f32));
                    }
                    AlignContent::SpaceAround => {
                        let step = layout_div(remaining, lines as f32);
                        cursor_cross = layout_mul(step, 0.5);
                        cross_line_gap = layout_add(style.gap, step);
                    }
                    AlignContent::Stretch => {
                        let share = layout_div(remaining, lines as f32);
                        for cross in &mut line_crosses {
                            *cross = layout_add(*cross, share);
                        }
                    }
                    _ => {}
                }
            }

            let mut pending_children = Vec::with_capacity(children.len());

            for (line_number, line) in line_sets.iter().enumerate() {
                let line_cross = line_crosses[line_number];
                let line_styles: Vec<_> = line.iter().map(|index| child_styles[*index]).collect();
                let line_measured: Vec<_> =
                    line.iter().map(|index| child_measured[*index]).collect();
                let line_gap = layout_mul(style.gap, line.len().saturating_sub(1) as f32);
                let (main_sizes, remaining_after_grow) = allocate_main_sizes(
                    &line_styles,
                    &line_measured,
                    is_row,
                    main_available,
                    line_gap,
                );
                let (leading_offset, extra_gap) =
                    justify_offsets(style.justify_content, remaining_after_grow, line.len());

                let mut cursor_main = leading_offset;
                for (line_index, flow_index) in line.iter().copied().enumerate() {
                    let child_id = children[flow[flow_index]];
                    let cs = line_styles[line_index];
                    let align = cs.align_self.unwrap_or(style.align_items);
                    if line_index > 0 {
                        cursor_main = layout_add(cursor_main, layout_add(style.gap, extra_gap));
                    }

                    let (child_w, child_h, child_x, child_y) = if is_row {
                        let w = main_sizes[line_index];
                        let cross_margin = cs.margin.vertical();
                        let h = match (cs.height_percent, cs.height, align) {
                            (Some(percent), _, _) => {
                                cs.clamp_height(layout_mul(line_cross, percent))
                            }
                            (None, Some(explicit), _) => cs.clamp_height(explicit),
                            (None, None, AlignItems::Stretch) => {
                                cs.clamp_height(layout_sub(line_cross, cross_margin).max(0.0))
                            }
                            (None, None, _) => cs.clamp_height(if cs.auto_size {
                                line_measured[line_index].height
                            } else {
                                cs.min_height
                            }),
                        };
                        let y_offset = match align {
                            AlignItems::Start | AlignItems::Stretch => cs.margin.top,
                            AlignItems::Center => layout_mul(
                                layout_add(
                                    layout_sub(line_cross, h),
                                    layout_sub(cs.margin.top, cs.margin.bottom),
                                ),
                                0.5,
                            ),
                            AlignItems::End => {
                                layout_sub(layout_sub(line_cross, h), cs.margin.bottom)
                            }
                        };
                        let x = layout_add(layout_add(inner_x, cursor_main), cs.margin.left);
                        let y = layout_add(layout_add(inner_y, cursor_cross), y_offset);
                        cursor_main =
                            layout_add(cursor_main, layout_add(w, cs.margin.horizontal()));
                        (w, h, x, y)
                    } else {
                        let h = main_sizes[line_index];
                        let cross_margin = cs.margin.horizontal();
                        let w = match (cs.width_percent, cs.width, align) {
                            (Some(percent), _, _) => {
                                cs.clamp_width(layout_mul(line_cross, percent))
                            }
                            (None, Some(explicit), _) => cs.clamp_width(explicit),
                            (None, None, AlignItems::Stretch) => {
                                cs.clamp_width(layout_sub(line_cross, cross_margin).max(0.0))
                            }
                            (None, None, _) => cs.clamp_width(if cs.auto_size {
                                line_measured[line_index].width
                            } else {
                                cs.min_width
                            }),
                        };
                        let x_offset = match align {
                            AlignItems::Start | AlignItems::Stretch => cs.margin.left,
                            AlignItems::Center => layout_mul(
                                layout_add(
                                    layout_sub(line_cross, w),
                                    layout_sub(cs.margin.left, cs.margin.right),
                                ),
                                0.5,
                            ),
                            AlignItems::End => {
                                layout_sub(layout_sub(line_cross, w), cs.margin.right)
                            }
                        };
                        let x = layout_add(layout_add(inner_x, cursor_cross), x_offset);
                        let y = layout_add(layout_add(inner_y, cursor_main), cs.margin.top);
                        cursor_main = layout_add(cursor_main, layout_add(h, cs.margin.vertical()));
                        (w, h, x, y)
                    };

                    pending_children
                        .push((child_id, Rect::new(child_x, child_y, child_w, child_h)));
                }

                if style.wrap {
                    cursor_cross = layout_add(cursor_cross, layout_add(line_cross, cross_line_gap));
                }
            }

            for (child_index, &child_id) in children.iter().enumerate() {
                let cs = self.nodes[child_id.0].style;
                if !cs.absolute {
                    continue;
                }
                let measured = self.nodes[child_id.0].measured;
                let w = match (cs.width_percent, cs.width) {
                    (Some(percent), _) => cs.clamp_width(layout_mul(inner_w, percent)),
                    (None, Some(explicit)) => cs.clamp_width(explicit),
                    (None, None) if cs.auto_size => cs.clamp_width(measured.width),
                    (None, None) => {
                        cs.clamp_width(layout_sub(inner_w, cs.margin.horizontal()).max(0.0))
                    }
                };
                let h = match (cs.height_percent, cs.height) {
                    (Some(percent), _) => cs.clamp_height(layout_mul(inner_h, percent)),
                    (None, Some(explicit)) => cs.clamp_height(explicit),
                    (None, None) if cs.auto_size => cs.clamp_height(measured.height),
                    (None, None) => {
                        cs.clamp_height(layout_sub(inner_h, cs.margin.vertical()).max(0.0))
                    }
                };
                let _ = child_index;
                pending_children.push((
                    child_id,
                    Rect::new(
                        layout_add(inner_x, cs.margin.left),
                        layout_add(inner_y, cs.margin.top),
                        w,
                        h,
                    ),
                ));
            }

            for child in pending_children.into_iter().rev() {
                pending.push(child);
            }
        }
    }
}

/// Leading offset and extra inter-item gap for a justify mode.
fn justify_offsets(justify: JustifyContent, remaining: f32, count: usize) -> (f32, f32) {
    if count == 0 {
        return (0.0, 0.0);
    }
    match justify {
        JustifyContent::Start => (0.0, 0.0),
        JustifyContent::Center => (layout_mul(remaining, 0.5), 0.0),
        JustifyContent::End => (remaining, 0.0),
        JustifyContent::SpaceBetween => {
            if count > 1 {
                (0.0, layout_div(remaining, (count - 1) as f32))
            } else {
                (0.0, 0.0)
            }
        }
        JustifyContent::SpaceAround => {
            let step = layout_div(remaining, count as f32);
            (layout_mul(step, 0.5), step)
        }
        JustifyContent::SpaceEvenly => {
            let step = layout_div(remaining, (count + 1) as f32);
            (step, step)
        }
    }
}

/// Greedy line breaking by base main-axis size (margins and gaps included).
fn wrap_lines(
    styles: &[LayoutStyle],
    measured: &[Size],
    is_row: bool,
    available: f32,
    gap: f32,
) -> Vec<Vec<usize>> {
    let mut lines = Vec::new();
    let mut current: Vec<usize> = Vec::new();
    let mut used = 0.0_f32;
    for (index, style) in styles.iter().enumerate() {
        let base = layout_add(
            main_axis_size(*style, measured[index], is_row, available),
            main_axis_margin(*style, is_row),
        );
        let candidate = if current.is_empty() {
            base
        } else {
            layout_add(used, layout_add(gap, base))
        };
        if !current.is_empty() && candidate > available {
            lines.push(std::mem::take(&mut current));
            used = base;
        } else {
            used = candidate;
        }
        current.push(index);
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallible_tree_operations_reject_invalid_ids_and_cycles() {
        let mut tree = LayoutTree::new();
        let parent = tree.new_leaf(LayoutStyle::default());
        let child = tree.new_leaf(LayoutStyle::default());
        assert_eq!(tree.try_add_child(parent, child), Ok(()));
        assert_eq!(
            tree.try_add_child(child, parent),
            Err(LayoutError::Cycle {
                parent: child,
                child: parent
            })
        );

        let invalid = NodeId(usize::MAX);
        assert_eq!(
            tree.try_add_child(parent, invalid),
            Err(LayoutError::InvalidNodeId(invalid))
        );
        assert_eq!(
            tree.try_layout(invalid),
            Err(LayoutError::InvalidNodeId(invalid))
        );
        assert_eq!(
            tree.try_compute(invalid, Size::new(100.0, 100.0)),
            Err(LayoutError::InvalidNodeId(invalid))
        );
        assert_eq!(tree.try_compute(parent, Size::new(100.0, 100.0)), Ok(()));
    }

    #[test]
    fn fallible_container_creation_rolls_back_on_invalid_children() {
        let mut tree = LayoutTree::new();
        let first = tree.new_leaf(LayoutStyle::default());
        let invalid = NodeId(usize::MAX);
        assert_eq!(
            tree.try_new_with_children(LayoutStyle::default(), vec![first, invalid]),
            Err(LayoutError::InvalidNodeId(invalid))
        );
        assert_eq!(tree.new_leaf(LayoutStyle::default()), NodeId(1));
        assert_eq!(
            tree.try_new_with_children(LayoutStyle::default(), vec![first]),
            Ok(NodeId(2))
        );
    }

    #[test]
    fn a_layout_node_can_have_only_one_parent() {
        let mut tree = LayoutTree::new();
        let child = tree.new_leaf(LayoutStyle::default());
        let first_parent = tree.new_with_children(
            LayoutStyle {
                padding: Edges {
                    left: 4.0,
                    ..Edges::ZERO
                },
                ..Default::default()
            },
            vec![child],
        );
        let second_parent = tree.new_leaf(LayoutStyle {
            padding: Edges {
                left: 40.0,
                ..Edges::ZERO
            },
            ..Default::default()
        });

        assert_eq!(
            tree.try_add_child(second_parent, child),
            Err(LayoutError::MultipleParents(child))
        );
        assert_eq!(
            tree.try_add_child(first_parent, child),
            Err(LayoutError::MultipleParents(child))
        );
        tree.try_compute(first_parent, Size::new(100.0, 80.0))
            .unwrap();
        assert_eq!(tree.try_layout(child).unwrap().origin.x, 4.0);
    }

    #[test]
    fn deeply_nested_layout_uses_an_iterative_traversal() {
        let mut tree = LayoutTree::new();
        let root = tree.new_leaf(LayoutStyle::default());
        let mut parent = root;
        for _ in 0..12_000 {
            let child = tree.new_leaf(LayoutStyle::default());
            tree.try_add_child(parent, child).unwrap();
            parent = child;
        }

        tree.try_compute(root, Size::new(100.0, 80.0)).unwrap();

        assert_eq!(tree.try_layout(root).unwrap().size, Size::new(100.0, 80.0));
        assert_eq!(tree.try_layout(parent).unwrap(), Rect::ZERO);
    }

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
    fn flex_growth_redistributes_space_after_a_child_hits_its_maximum() {
        let mut tree = LayoutTree::new();
        let capped = tree.new_leaf(LayoutStyle {
            flex_grow: 1.0,
            max_width: Some(50.0),
            ..Default::default()
        });
        let flexible = tree.new_leaf(LayoutStyle {
            flex_grow: 1.0,
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                ..Default::default()
            },
            vec![capped, flexible],
        );

        tree.compute(root, Size::new(300.0, 100.0));

        assert_eq!(tree.layout(capped).size.width, 50.0);
        assert_eq!(tree.layout(flexible).size.width, 250.0);
    }

    #[test]
    fn column_flex_growth_respects_max_height() {
        let mut tree = LayoutTree::new();
        let capped = tree.new_leaf(LayoutStyle {
            flex_grow: 1.0,
            max_height: Some(40.0),
            ..Default::default()
        });
        let flexible = tree.new_leaf(LayoutStyle {
            flex_grow: 1.0,
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Column,
                ..Default::default()
            },
            vec![capped, flexible],
        );

        tree.compute(root, Size::new(100.0, 200.0));

        assert_eq!(tree.layout(capped).size.height, 40.0);
        assert_eq!(tree.layout(flexible).size.height, 160.0);
    }

    #[test]
    fn leftover_space_is_justified_when_all_growing_children_hit_maximum() {
        let mut tree = LayoutTree::new();
        let first = tree.new_leaf(LayoutStyle {
            flex_grow: 1.0,
            max_width: Some(50.0),
            ..Default::default()
        });
        let second = tree.new_leaf(LayoutStyle {
            flex_grow: 1.0,
            max_width: Some(50.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                justify_content: JustifyContent::SpaceBetween,
                ..Default::default()
            },
            vec![first, second],
        );

        tree.compute(root, Size::new(300.0, 100.0));

        assert_eq!(tree.layout(first).size.width, 50.0);
        assert_eq!(tree.layout(second).size.width, 50.0);
        assert_eq!(tree.layout(second).origin.x, 250.0);
    }

    #[test]
    fn flex_shrink_reduces_overflowing_children_proportionally() {
        let mut tree = LayoutTree::new();
        let first = tree.new_leaf(LayoutStyle {
            width: Some(120.0),
            flex_shrink: 1.0,
            min_width: 40.0,
            ..Default::default()
        });
        let second = tree.new_leaf(LayoutStyle {
            width: Some(120.0),
            flex_shrink: 1.0,
            min_width: 40.0,
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                ..Default::default()
            },
            vec![first, second],
        );

        tree.compute(root, Size::new(180.0, 100.0));

        assert_eq!(tree.layout(first).size.width, 90.0);
        assert_eq!(tree.layout(second).size.width, 90.0);
    }

    #[test]
    fn flex_shrink_weights_reduction_by_base_size() {
        let mut tree = LayoutTree::new();
        let smaller = tree.new_leaf(LayoutStyle {
            width: Some(100.0),
            flex_shrink: 1.0,
            ..Default::default()
        });
        let larger = tree.new_leaf(LayoutStyle {
            width: Some(200.0),
            flex_shrink: 1.0,
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                ..Default::default()
            },
            vec![smaller, larger],
        );

        tree.compute(root, Size::new(240.0, 100.0));

        assert_eq!(tree.layout(smaller).size.width, 80.0);
        assert_eq!(tree.layout(larger).size.width, 160.0);
    }

    #[test]
    fn flex_shrink_is_opt_in_and_preserves_legacy_overflow_without_it() {
        let mut tree = LayoutTree::new();
        let first = tree.new_leaf(LayoutStyle {
            width: Some(120.0),
            ..Default::default()
        });
        let second = tree.new_leaf(LayoutStyle {
            width: Some(120.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                ..Default::default()
            },
            vec![first, second],
        );

        tree.compute(root, Size::new(180.0, 100.0));

        assert_eq!(tree.layout(first).size.width, 120.0);
        assert_eq!(tree.layout(second).size.width, 120.0);
    }

    #[test]
    fn flex_shrink_redistributes_when_a_child_reaches_its_minimum() {
        let mut tree = LayoutTree::new();
        let constrained = tree.new_leaf(LayoutStyle {
            width: Some(100.0),
            min_width: 80.0,
            flex_shrink: 1.0,
            ..Default::default()
        });
        let flexible = tree.new_leaf(LayoutStyle {
            width: Some(100.0),
            flex_shrink: 1.0,
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                ..Default::default()
            },
            vec![constrained, flexible],
        );

        tree.compute(root, Size::new(150.0, 100.0));

        assert_eq!(tree.layout(constrained).size.width, 80.0);
        assert_eq!(tree.layout(flexible).size.width, 70.0);
    }

    #[test]
    fn column_flex_shrink_uses_min_height() {
        let mut tree = LayoutTree::new();
        let first = tree.new_leaf(LayoutStyle {
            height: Some(120.0),
            min_height: 50.0,
            flex_shrink: 1.0,
            ..Default::default()
        });
        let second = tree.new_leaf(LayoutStyle {
            height: Some(120.0),
            min_height: 50.0,
            flex_shrink: 1.0,
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Column,
                ..Default::default()
            },
            vec![first, second],
        );

        tree.compute(root, Size::new(100.0, 180.0));

        assert_eq!(tree.layout(first).size.height, 90.0);
        assert_eq!(tree.layout(second).size.height, 90.0);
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
            flex_shrink: f32::NAN,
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
    fn deterministic_flex_layout_properties_hold_across_modes_and_child_counts() {
        let directions = [FlexDirection::Row, FlexDirection::Column];
        let justifications = [
            JustifyContent::Start,
            JustifyContent::Center,
            JustifyContent::End,
            JustifyContent::SpaceBetween,
            JustifyContent::SpaceAround,
            JustifyContent::SpaceEvenly,
        ];
        let alignments = [
            AlignItems::Start,
            AlignItems::Center,
            AlignItems::End,
            AlignItems::Stretch,
        ];
        let epsilon = 1e-3;

        for direction in directions {
            for justify_content in justifications {
                for align_items in alignments {
                    for count in 0_usize..=5 {
                        let is_row = direction == FlexDirection::Row;
                        let mut tree = LayoutTree::new();
                        let children: Vec<_> = (0..count)
                            .map(|index| {
                                let main_size = 8.0 + index as f32 * 3.0;
                                tree.new_leaf(LayoutStyle {
                                    width: if is_row {
                                        Some(main_size)
                                    } else if align_items == AlignItems::Stretch {
                                        None
                                    } else {
                                        Some(12.0)
                                    },
                                    height: if is_row {
                                        if align_items == AlignItems::Stretch {
                                            None
                                        } else {
                                            Some(12.0)
                                        }
                                    } else {
                                        Some(main_size)
                                    },
                                    flex_grow: if index % 2 == 0 { 0.5 } else { 0.0 },
                                    ..Default::default()
                                })
                            })
                            .collect();
                        let root = tree.new_with_children(
                            LayoutStyle {
                                direction,
                                justify_content,
                                align_items,
                                padding: Edges::all(5.0),
                                gap: 3.0,
                                ..Default::default()
                            },
                            children.clone(),
                        );
                        tree.compute(root, Size::new(240.0, 160.0));

                        let root_rect = tree.layout(root);
                        let inner_x = root_rect.origin.x + 5.0;
                        let inner_y = root_rect.origin.y + 5.0;
                        let inner_right = root_rect.origin.x + root_rect.size.width - 5.0;
                        let inner_bottom = root_rect.origin.y + root_rect.size.height - 5.0;
                        let mut previous_main_end: Option<f32> = None;
                        for child in children {
                            let rect = tree.layout(child);
                            assert!(rect.origin.x.is_finite() && rect.origin.y.is_finite());
                            assert!(rect.size.width.is_finite() && rect.size.width >= 0.0);
                            assert!(rect.size.height.is_finite() && rect.size.height >= 0.0);
                            assert!(rect.origin.x >= inner_x - epsilon);
                            assert!(rect.origin.y >= inner_y - epsilon);
                            assert!(rect.origin.x + rect.size.width <= inner_right + epsilon);
                            assert!(rect.origin.y + rect.size.height <= inner_bottom + epsilon);

                            let (main_start, main_end) = if is_row {
                                (rect.origin.x, rect.origin.x + rect.size.width)
                            } else {
                                (rect.origin.y, rect.origin.y + rect.size.height)
                            };
                            if let Some(previous_end) = previous_main_end {
                                assert!(main_start + epsilon >= previous_end);
                            }
                            previous_main_end = Some(main_end);
                        }
                    }
                }
            }
        }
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
    fn all_justify_modes_place_fixed_children_deterministically() {
        let cases = [
            (JustifyContent::Start, [0.0, 20.0, 40.0]),
            (JustifyContent::Center, [30.0, 50.0, 70.0]),
            (JustifyContent::End, [60.0, 80.0, 100.0]),
            (JustifyContent::SpaceBetween, [0.0, 50.0, 100.0]),
            (JustifyContent::SpaceAround, [10.0, 50.0, 90.0]),
            (JustifyContent::SpaceEvenly, [15.0, 50.0, 85.0]),
        ];

        for (justify_content, expected_x) in cases {
            let mut tree = LayoutTree::new();
            let children: Vec<_> = (0..3)
                .map(|_| {
                    tree.new_leaf(LayoutStyle {
                        width: Some(20.0),
                        height: Some(10.0),
                        ..Default::default()
                    })
                })
                .collect();
            let root = tree.new_with_children(
                LayoutStyle {
                    direction: FlexDirection::Row,
                    justify_content,
                    ..Default::default()
                },
                children.clone(),
            );

            tree.compute(root, Size::new(120.0, 20.0));

            for (child, expected) in children.iter().zip(expected_x) {
                assert_eq!(
                    tree.layout(*child).origin.x,
                    expected,
                    "{justify_content:?}"
                );
            }
        }
    }

    #[test]
    fn all_cross_axis_alignments_respect_explicit_and_stretched_sizes() {
        for (align_items, expected_y, expected_height) in [
            (AlignItems::Start, 0.0, 20.0),
            (AlignItems::Center, 40.0, 20.0),
            (AlignItems::End, 80.0, 20.0),
            (AlignItems::Stretch, 0.0, 100.0),
        ] {
            let mut tree = LayoutTree::new();
            let child = tree.new_leaf(LayoutStyle {
                width: Some(20.0),
                height: (align_items != AlignItems::Stretch).then_some(20.0),
                ..Default::default()
            });
            let root = tree.new_with_children(
                LayoutStyle {
                    direction: FlexDirection::Row,
                    align_items,
                    ..Default::default()
                },
                vec![child],
            );

            tree.compute(root, Size::new(100.0, 100.0));

            assert_eq!(tree.layout(child).origin.y, expected_y, "{align_items:?}");
            assert_eq!(
                tree.layout(child).size.height,
                expected_height,
                "{align_items:?}"
            );
        }
    }

    #[test]
    fn cross_axis_center_accounts_for_margins_and_end_can_overflow() {
        let mut tree = LayoutTree::new();
        let centered_row_child = tree.new_leaf(LayoutStyle {
            width: Some(20.0),
            height: Some(20.0),
            margin: Edges {
                top: 10.0,
                bottom: 30.0,
                ..Edges::ZERO
            },
            ..Default::default()
        });
        let centered_row = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                ..Default::default()
            },
            vec![centered_row_child],
        );
        tree.compute(centered_row, Size::new(100.0, 100.0));
        assert_eq!(tree.layout(centered_row_child).origin.y, 30.0);

        let centered_column_child = tree.new_leaf(LayoutStyle {
            width: Some(20.0),
            height: Some(20.0),
            margin: Edges {
                left: 30.0,
                right: 10.0,
                ..Edges::ZERO
            },
            ..Default::default()
        });
        let centered_column = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                ..Default::default()
            },
            vec![centered_column_child],
        );
        tree.compute(centered_column, Size::new(100.0, 100.0));
        assert_eq!(tree.layout(centered_column_child).origin.x, 50.0);

        let end_aligned_child = tree.new_leaf(LayoutStyle {
            width: Some(20.0),
            height: Some(120.0),
            ..Default::default()
        });
        let end_aligned = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                align_items: AlignItems::End,
                ..Default::default()
            },
            vec![end_aligned_child],
        );
        tree.compute(end_aligned, Size::new(100.0, 100.0));
        assert_eq!(tree.layout(end_aligned_child).origin.y, -20.0);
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

#[cfg(test)]
mod auto_size_tests {
    use super::*;

    #[test]
    fn auto_size_shrink_wraps_children_on_both_axes() {
        let mut tree = LayoutTree::new();
        let first = tree.new_leaf(LayoutStyle {
            width: Some(40.0),
            height: Some(10.0),
            ..Default::default()
        });
        let second = tree.new_leaf(LayoutStyle {
            width: Some(80.0),
            height: Some(30.0),
            ..Default::default()
        });
        let inner = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Column,
                gap: 6.0,
                padding: Edges::all(4.0),
                auto_size: true,
                ..Default::default()
            },
            vec![first, second],
        );
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                width: Some(500.0),
                height: Some(500.0),
                ..Default::default()
            },
            vec![inner],
        );

        tree.compute(root, Size::new(500.0, 500.0));

        // Widest child 80 + 2*4 padding; height 10 + 30 + 6 gap + 2*4 padding.
        assert_eq!(tree.layout(inner).size, Size::new(88.0, 54.0));
        assert_eq!(tree.layout(first), Rect::new(4.0, 4.0, 40.0, 10.0));
        assert_eq!(tree.layout(second), Rect::new(4.0, 20.0, 80.0, 30.0));
    }

    #[test]
    fn auto_size_yields_to_explicit_sizes_and_cross_axis_stretch() {
        let mut tree = LayoutTree::new();
        let child = tree.new_leaf(LayoutStyle {
            width: Some(30.0),
            height: Some(20.0),
            ..Default::default()
        });
        let inner = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Column,
                width: Some(200.0),
                auto_size: true,
                ..Default::default()
            },
            vec![child],
        );
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                align_items: AlignItems::Stretch,
                width: Some(500.0),
                height: Some(300.0),
                ..Default::default()
            },
            vec![inner],
        );

        tree.compute(root, Size::new(500.0, 300.0));

        // The explicit width beats the measured 30, and stretch fills the height.
        assert_eq!(tree.layout(inner).size, Size::new(200.0, 300.0));
    }

    #[test]
    fn auto_size_is_off_by_default() {
        let mut tree = LayoutTree::new();
        let child = tree.new_leaf(LayoutStyle {
            width: Some(30.0),
            height: Some(20.0),
            ..Default::default()
        });
        let inner = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Column,
                ..Default::default()
            },
            vec![child],
        );
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                width: Some(500.0),
                height: Some(500.0),
                ..Default::default()
            },
            vec![inner],
        );

        tree.compute(root, Size::new(500.0, 500.0));

        assert_eq!(tree.layout(inner).size, Size::new(0.0, 0.0));
    }

    #[test]
    fn auto_size_measurement_is_iterative_for_deep_trees() {
        let mut tree = LayoutTree::new();
        let root = tree.new_leaf(LayoutStyle {
            auto_size: true,
            padding: Edges::all(1.0),
            ..Default::default()
        });
        let mut parent = root;
        for _ in 0..12_000 {
            let child = tree.new_leaf(LayoutStyle {
                auto_size: true,
                padding: Edges::all(1.0),
                ..Default::default()
            });
            tree.try_add_child(parent, child).unwrap();
            parent = child;
        }

        tree.try_compute(root, Size::new(100.0, 100.0)).unwrap();

        // Every level adds its padding to the chain's width/height.
        assert_eq!(tree.layout(parent).size, Size::new(2.0, 2.0));
        assert_eq!(tree.layout(root).size, Size::new(100.0, 100.0));
    }
}

#[cfg(test)]
mod absolute_tests {
    use super::*;

    #[test]
    fn absolute_children_leave_the_flow_and_fill_the_content_box() {
        let mut tree = LayoutTree::new();
        let first = tree.new_leaf(LayoutStyle {
            width: Some(40.0),
            height: Some(20.0),
            ..Default::default()
        });
        let overlay = tree.new_leaf(LayoutStyle {
            absolute: true,
            margin: Edges::all(5.0),
            ..Default::default()
        });
        let second = tree.new_leaf(LayoutStyle {
            width: Some(60.0),
            height: Some(20.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                gap: 10.0,
                padding: Edges::all(4.0),
                width: Some(200.0),
                height: Some(100.0),
                ..Default::default()
            },
            vec![first, overlay, second],
        );

        tree.compute(root, Size::new(200.0, 100.0));

        // Flow children ignore the overlay: the second follows the first plus the gap.
        assert_eq!(tree.layout(first), Rect::new(4.0, 4.0, 40.0, 20.0));
        assert_eq!(tree.layout(second), Rect::new(54.0, 4.0, 60.0, 20.0));
        // Overlay anchors to the content box plus margins and fills it minus margins.
        assert_eq!(tree.layout(overlay), Rect::new(9.0, 9.0, 182.0, 82.0));
    }

    #[test]
    fn absolute_child_can_shrink_wrap_with_auto_size() {
        let mut tree = LayoutTree::new();
        let overlay = tree.new_leaf(LayoutStyle {
            absolute: true,
            auto_size: true,
            padding: Edges::all(3.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                width: Some(100.0),
                height: Some(100.0),
                ..Default::default()
            },
            vec![overlay],
        );

        tree.compute(root, Size::new(100.0, 100.0));

        assert_eq!(tree.layout(overlay).size, Size::new(6.0, 6.0));
    }

    #[test]
    fn absolute_children_do_not_contribute_to_measured_size() {
        let mut tree = LayoutTree::new();
        let flow = tree.new_leaf(LayoutStyle {
            width: Some(30.0),
            height: Some(10.0),
            ..Default::default()
        });
        let overlay = tree.new_leaf(LayoutStyle {
            absolute: true,
            width: Some(500.0),
            height: Some(500.0),
            ..Default::default()
        });
        let inner = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Column,
                padding: Edges::all(2.0),
                auto_size: true,
                ..Default::default()
            },
            vec![flow, overlay],
        );
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                width: Some(800.0),
                height: Some(800.0),
                ..Default::default()
            },
            vec![inner],
        );

        tree.compute(root, Size::new(800.0, 800.0));

        assert_eq!(tree.layout(inner).size, Size::new(34.0, 14.0));
    }
}

#[cfg(test)]
mod wrap_tests {
    use super::*;

    #[test]
    fn row_wraps_children_onto_new_lines() {
        let mut tree = LayoutTree::new();
        let child = |tree: &mut LayoutTree, height: f32| {
            tree.new_leaf(LayoutStyle {
                width: Some(60.0),
                height: Some(height),
                ..Default::default()
            })
        };
        let a = child(&mut tree, 20.0);
        let b = child(&mut tree, 30.0);
        let c = child(&mut tree, 10.0);
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                gap: 10.0,
                wrap: true,
                width: Some(150.0),
                height: Some(200.0),
                ..Default::default()
            },
            vec![a, b, c],
        );

        tree.compute(root, Size::new(150.0, 200.0));

        // 60 + gap + 60 fits in 150; the third wraps below the tallest of line one.
        assert_eq!(tree.layout(a), Rect::new(0.0, 0.0, 60.0, 20.0));
        assert_eq!(tree.layout(b), Rect::new(70.0, 0.0, 60.0, 30.0));
        assert_eq!(tree.layout(c), Rect::new(0.0, 40.0, 60.0, 10.0));
    }

    #[test]
    fn wrap_keeps_justify_per_line() {
        let mut tree = LayoutTree::new();
        let a = tree.new_leaf(LayoutStyle {
            width: Some(60.0),
            ..Default::default()
        });
        let b = tree.new_leaf(LayoutStyle {
            width: Some(60.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                gap: 10.0,
                wrap: true,
                justify_content: JustifyContent::SpaceBetween,
                width: Some(150.0),
                ..Default::default()
            },
            vec![a, b],
        );

        tree.compute(root, Size::new(150.0, 100.0));

        // Remaining 20 px spread between the two items on the line.
        assert_eq!(tree.layout(a).origin.x, 0.0);
        assert_eq!(tree.layout(b).origin.x, 90.0);
    }

    #[test]
    fn column_wraps_by_height() {
        let mut tree = LayoutTree::new();
        let a = tree.new_leaf(LayoutStyle {
            width: Some(40.0),
            height: Some(30.0),
            ..Default::default()
        });
        let b = tree.new_leaf(LayoutStyle {
            width: Some(20.0),
            height: Some(30.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Column,
                wrap: true,
                height: Some(50.0),
                width: Some(200.0),
                ..Default::default()
            },
            vec![a, b],
        );

        tree.compute(root, Size::new(200.0, 50.0));

        assert_eq!(tree.layout(a), Rect::new(0.0, 0.0, 40.0, 30.0));
        // Second column line starts after the widest item of the first.
        assert_eq!(tree.layout(b), Rect::new(40.0, 0.0, 20.0, 30.0));
    }

    #[test]
    fn wrapped_lines_stretch_items_to_the_line_cross_size() {
        let mut tree = LayoutTree::new();
        let short = tree.new_leaf(LayoutStyle {
            width: Some(60.0),
            height: Some(10.0),
            ..Default::default()
        });
        let tall = tree.new_leaf(LayoutStyle {
            width: Some(60.0),
            height: Some(30.0),
            ..Default::default()
        });
        let stretched = tree.new_leaf(LayoutStyle {
            width: Some(60.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                wrap: true,
                align_items: AlignItems::Stretch,
                gap: 10.0,
                width: Some(150.0),
                height: Some(200.0),
                ..Default::default()
            },
            vec![short, tall, stretched],
        );

        tree.compute(root, Size::new(150.0, 200.0));

        // The third child wraps to line two and stretches to that line's own height.
        assert_eq!(tree.layout(tall).size.height, 30.0);
        assert_eq!(tree.layout(stretched).size.height, 0.0);
    }

    #[test]
    fn wrap_off_keeps_one_line() {
        let mut tree = LayoutTree::new();
        let children: Vec<_> = (0..3)
            .map(|_| {
                tree.new_leaf(LayoutStyle {
                    width: Some(60.0),
                    height: Some(10.0),
                    ..Default::default()
                })
            })
            .collect();
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                gap: 10.0,
                width: Some(100.0),
                ..Default::default()
            },
            children.clone(),
        );
        tree.compute(root, Size::new(100.0, 100.0));
        // Without wrap the children overflow on one line.
        assert!(tree.layout(children[2]).origin.x > 100.0);
    }
}

#[cfg(test)]
mod alignment_tests {
    use super::*;

    #[test]
    fn align_self_overrides_the_container_alignment() {
        let mut tree = LayoutTree::new();
        let centered = tree.new_leaf(LayoutStyle {
            width: Some(20.0),
            height: Some(10.0),
            align_self: Some(AlignItems::Center),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                align_items: AlignItems::Start,
                width: Some(100.0),
                height: Some(50.0),
                ..Default::default()
            },
            vec![centered],
        );

        tree.compute(root, Size::new(100.0, 50.0));

        assert_eq!(tree.layout(centered).origin.y, 20.0);
    }

    #[test]
    fn align_content_centers_wrapped_lines() {
        let mut tree = LayoutTree::new();
        let a = tree.new_leaf(LayoutStyle {
            width: Some(60.0),
            height: Some(10.0),
            ..Default::default()
        });
        let b = tree.new_leaf(LayoutStyle {
            width: Some(60.0),
            height: Some(10.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                wrap: true,
                align_content: AlignContent::Center,
                gap: 10.0,
                width: Some(100.0),
                height: Some(100.0),
                ..Default::default()
            },
            vec![a, b],
        );

        tree.compute(root, Size::new(100.0, 100.0));

        // Two 10 px lines + 10 gap = 30; 70 remaining is centered at 35.
        assert_eq!(tree.layout(a).origin.y, 35.0);
        assert_eq!(tree.layout(b).origin.y, 55.0);
    }

    #[test]
    fn align_content_stretch_grows_lines_and_stretched_items() {
        let mut tree = LayoutTree::new();
        let a = tree.new_leaf(LayoutStyle {
            width: Some(60.0),
            ..Default::default()
        });
        let b = tree.new_leaf(LayoutStyle {
            width: Some(60.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                wrap: true,
                align_content: AlignContent::Stretch,
                align_items: AlignItems::Stretch,
                width: Some(100.0),
                height: Some(100.0),
                ..Default::default()
            },
            vec![a, b],
        );

        tree.compute(root, Size::new(100.0, 100.0));

        // Two zero-height lines share all 100 px equally, and unsized items stretch.
        assert_eq!(tree.layout(a).size.height, 50.0);
        assert_eq!(tree.layout(b).origin.y, 50.0);
        assert_eq!(tree.layout(b).size.height, 50.0);
    }
}

#[cfg(test)]
mod percentage_tests {
    use super::*;

    #[test]
    fn main_and_cross_percentages_resolve_against_the_content_box() {
        let mut tree = LayoutTree::new();
        let half = tree.new_leaf(LayoutStyle {
            width_percent: Some(0.5),
            height: Some(20.0),
            ..Default::default()
        });
        let quarter = tree.new_leaf(LayoutStyle {
            height_percent: Some(0.25),
            width: Some(10.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                padding: Edges::all(10.0),
                width: Some(220.0),
                height: Some(120.0),
                ..Default::default()
            },
            vec![half, quarter],
        );

        tree.compute(root, Size::new(220.0, 120.0));

        // The content box is 200x100: 50% of 200 and 25% of 100.
        assert_eq!(tree.layout(half).size.width, 100.0);
        assert_eq!(tree.layout(quarter).size.height, 25.0);
    }

    #[test]
    fn column_main_axis_percentages_resolve_by_height() {
        let mut tree = LayoutTree::new();
        let tall = tree.new_leaf(LayoutStyle {
            height_percent: Some(0.75),
            width: Some(10.0),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Column,
                width: Some(100.0),
                height: Some(80.0),
                ..Default::default()
            },
            vec![tall],
        );

        tree.compute(root, Size::new(100.0, 80.0));

        assert_eq!(tree.layout(tall).size.height, 60.0);
    }

    #[test]
    fn percent_wins_over_explicit_and_absolute_children_use_the_content_box() {
        let mut tree = LayoutTree::new();
        let absolute = tree.new_leaf(LayoutStyle {
            absolute: true,
            width_percent: Some(0.5),
            height_percent: Some(0.5),
            ..Default::default()
        });
        let sized = tree.new_leaf(LayoutStyle {
            width: Some(10.0),
            width_percent: Some(0.25),
            ..Default::default()
        });
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                padding: Edges::all(5.0),
                width: Some(210.0),
                height: Some(110.0),
                ..Default::default()
            },
            vec![absolute, sized],
        );

        tree.compute(root, Size::new(210.0, 110.0));

        assert_eq!(tree.layout(absolute), Rect::new(5.0, 5.0, 100.0, 50.0));
        // 25% of the 200 px content width, not the explicit 10.
        assert_eq!(tree.layout(sized).size.width, 50.0);
    }

    #[test]
    fn percent_children_do_not_inflate_auto_measured_parents() {
        let mut tree = LayoutTree::new();
        let wide = tree.new_leaf(LayoutStyle {
            width_percent: Some(0.9),
            height: Some(10.0),
            ..Default::default()
        });
        let fixed = tree.new_leaf(LayoutStyle {
            width: Some(40.0),
            height: Some(10.0),
            ..Default::default()
        });
        let inner = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Column,
                auto_size: true,
                ..Default::default()
            },
            vec![wide, fixed],
        );
        let root = tree.new_with_children(
            LayoutStyle {
                direction: FlexDirection::Row,
                width: Some(500.0),
                height: Some(500.0),
                ..Default::default()
            },
            vec![inner],
        );

        tree.compute(root, Size::new(500.0, 500.0));

        assert_eq!(tree.layout(inner).size, Size::new(40.0, 20.0));
    }

    #[test]
    fn root_percentages_resolve_against_the_viewport() {
        let mut tree = LayoutTree::new();
        let root = tree.new_leaf(LayoutStyle {
            width_percent: Some(0.5),
            height_percent: Some(0.25),
            ..Default::default()
        });

        tree.compute(root, Size::new(400.0, 200.0));

        assert_eq!(tree.layout(root).size, Size::new(200.0, 50.0));
    }
}

//! Image widget - paints an immutable RGBA8 image with rounded corners.

use std::sync::Arc;

use rih_core::{Event, Rect};
use rih_layout::LayoutStyle;
use rih_render::{BorderRadius, DisplayList, DrawCommand, Image, SemanticNode, SemanticRole};

use crate::Widget;

/// Paints a shared [`Image`] stretched into the widget's bounds.
///
/// The image is reference-counted, so cloning the widget or rebuilding the tree
/// never copies the pixel buffer.
pub struct ImageView {
    pub id: String,
    pub style: LayoutStyle,
    pub image: Arc<Image>,
    pub radius: BorderRadius,
    pub opacity: f32,
    accessible_label: Option<String>,
    accessible_description: Option<String>,
}

impl ImageView {
    /// Creates an image view sized to the image's pixel dimensions by default.
    pub fn new(id: impl Into<String>, image: Arc<Image>) -> Self {
        Self {
            id: id.into(),
            style: LayoutStyle {
                width: Some(image.width() as f32),
                height: Some(image.height() as f32),
                ..LayoutStyle::default()
            },
            image,
            radius: BorderRadius::ZERO,
            opacity: 1.0,
            accessible_label: None,
            accessible_description: None,
        }
    }

    pub fn with_style(mut self, style: LayoutStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_radius(mut self, radius: BorderRadius) -> Self {
        self.radius = radius;
        self
    }

    /// Sets the blend opacity, clamped to `[0, 1]` when painted.
    pub fn with_opacity(mut self, opacity: f32) -> Self {
        self.opacity = opacity;
        self
    }

    /// Names the image for assistive technology.
    pub fn with_accessible_label(mut self, label: impl Into<String>) -> Self {
        self.accessible_label = Some(label.into());
        self
    }

    /// Adds explanatory text distinct from the image's accessible name.
    pub fn with_accessible_description(mut self, description: impl Into<String>) -> Self {
        self.accessible_description = Some(description.into());
        self
    }
}

impl Widget for ImageView {
    fn id(&self) -> &str {
        &self.id
    }

    fn layout_style(&self) -> LayoutStyle {
        self.style
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::DrawImage {
            rect: bounds,
            image: Arc::clone(&self.image),
            radius: self.radius,
            opacity: self.opacity,
        });
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new(&self.id, SemanticRole::Image, bounds);
        node.label.clone_from(&self.accessible_label);
        node.description.clone_from(&self.accessible_description);
        node
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::Color;

    #[test]
    fn paints_draw_image_with_radius_and_reports_image_semantics() {
        let image = Arc::new(Image::solid(4, 2, Color::WHITE).unwrap());
        let view = ImageView::new("art", image)
            .with_radius(BorderRadius::all(3.0))
            .with_accessible_label("Album art");
        assert_eq!(view.style.width, Some(4.0));
        assert_eq!(view.style.height, Some(2.0));

        let mut list = DisplayList::new();
        view.paint(Rect::new(0.0, 0.0, 4.0, 2.0), &mut list);
        match list.commands() {
            [DrawCommand::DrawImage {
                radius, opacity, ..
            }] => {
                assert_eq!(*radius, BorderRadius::all(3.0));
                assert_eq!(*opacity, 1.0);
            }
            other => panic!("expected one DrawImage command, got {other:?}"),
        }

        let node = view.semantic(Rect::ZERO, Vec::new());
        assert_eq!(node.role, SemanticRole::Image);
        assert_eq!(node.label.as_deref(), Some("Album art"));
    }
}

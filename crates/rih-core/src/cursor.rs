//! Mouse cursor intents requested by widgets.

/// The pointer shape a widget wants while it is hovered.
///
/// Platform backends map these onto their native cursors; the default means
/// "nothing to say", so an ancestor or the platform default applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Cursor {
    #[default]
    Default,
    /// A clickable control.
    Pointer,
    /// Editable text.
    Text,
    /// A horizontally draggable value.
    ResizeHorizontal,
    /// A pressable-and-draggable surface.
    Grab,
}

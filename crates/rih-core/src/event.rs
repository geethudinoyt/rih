//! Unified cross-platform input events for Desktop, Mobile, and Web (WASM).

use crate::geometry::{Point, Size};

/// Pointer device type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerKind {
    Mouse,
    Touch,
    Pen,
}

/// Mouse or pointer button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerButton {
    Primary,
    Secondary,
    Middle,
}

/// Active keyboard modifier keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

/// Pointer (mouse / touch / pen) event.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerEvent {
    pub id: u64,
    pub kind: PointerKind,
    pub position: Point,
    pub button: Option<PointerButton>,
    pub modifiers: Modifiers,
}

/// Keyboard event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEvent {
    pub key: String,
    pub pressed: bool,
    pub repeat: bool,
    pub modifiers: Modifiers,
}

/// Unified platform event dispatched into the RIH widget tree.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    PointerDown(PointerEvent),
    PointerMove(PointerEvent),
    PointerUp(PointerEvent),
    /// A pointer press was canceled (for example, a touch gesture was interrupted).
    PointerCancel(PointerEvent),
    /// A pointer left the application surface without a final move event.
    PointerLeave {
        id: u64,
        kind: PointerKind,
    },
    /// Wheel or trackpad scroll. Positive deltas move toward the end of the content
    /// (down or right), matching browser wheel deltas; backends with the opposite
    /// sign convention normalize here.
    Scroll {
        delta_x: f32,
        delta_y: f32,
    },
    Key(KeyEvent),
    TextInput(String),
    /// Current uncommitted input-method composition text; an empty string cancels it.
    ImePreedit(String),
    Resized(Size),
    FocusChanged(bool),
    CloseRequested,
}

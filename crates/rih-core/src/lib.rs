//! Core primitives for RIH (Rust Interface Harness):
//! geometry, colors, unified input events, and reactive signals.

pub mod color;
pub mod event;
pub mod geometry;
pub mod reactive;

pub use color::Color;
pub use event::{Event, KeyEvent, Modifiers, PointerButton, PointerEvent, PointerKind};
pub use geometry::{Point, Rect, Size};
pub use reactive::Signal;

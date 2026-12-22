//! Core primitives for RIH (Rust Interface Harness):
//! geometry, colors, unified input events, reactive signals and motion.

pub mod color;
pub mod cursor;
pub mod event;
pub mod geometry;
pub mod motion;
pub mod reactive;

pub use color::Color;
pub use cursor::Cursor;
pub use event::{Event, KeyEvent, Modifiers, PointerButton, PointerEvent, PointerKind};
pub use geometry::{Point, Rect, Size};
pub use motion::{Easing, Spring};
pub use reactive::Signal;

//! Platform-agnostic 2D display list for RIH backends (Desktop GPU, Mobile, Web/WASM).

use rih_core::{Color, Point, Rect};

/// A single 2D drawing command.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawCommand {
    FillRect {
        rect: Rect,
        color: Color,
        corner_radius: f32,
    },
    DrawText {
        origin: Point,
        text: String,
        color: Color,
        font_size: f32,
    },
}

/// Ordered list of 2D draw commands emitted during a paint pass.
#[derive(Debug, Clone, Default)]
pub struct DisplayList {
    commands: Vec<DrawCommand>,
}

impl DisplayList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, command: DrawCommand) {
        self.commands.push(command);
    }

    pub fn commands(&self) -> &[DrawCommand] {
        &self.commands
    }

    pub fn clear(&mut self) {
        self.commands.clear();
    }
}

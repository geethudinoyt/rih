//! WebAssembly (WASM) target backend for RIH.

use rih_render::DisplayList;

/// Placeholder web renderer surface targeting HTML5 Canvas / WebGPU.
#[derive(Debug, Default)]
pub struct WebSurface {
    pub frame_count: u64,
}

impl WebSurface {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn submit(&mut self, _list: &DisplayList) {
        self.frame_count += 1;
    }
}

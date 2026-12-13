use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rih_core::{Color, Rect};
use rih_render::{
    rasterize, BackdropFilter, BorderRadius, Brush, DisplayList, DrawCommand, Framebuffer,
    Rasterizer, Transform2D,
};

const BACKGROUND: Color = Color::rgb(0.063, 0.094, 0.125);

static COUNT_ALLOCATIONS: AtomicBool = AtomicBool::new(false);
static ALLOCATION_CALLS: AtomicUsize = AtomicUsize::new(0);
static ALLOCATED_BYTES: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

// SAFETY: All allocation operations are forwarded to `System` unchanged. The counters only
// observe successful allocation/reallocation requests and do not affect pointer ownership.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: `layout` is forwarded unchanged to the system allocator.
        let pointer = unsafe { System.alloc(layout) };
        record_allocation(pointer, layout.size());
        pointer
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        // SAFETY: `layout` is forwarded unchanged to the system allocator.
        let pointer = unsafe { System.alloc_zeroed(layout) };
        record_allocation(pointer, layout.size());
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: `pointer` and `layout` are forwarded unchanged to the system allocator.
        unsafe { System.dealloc(pointer, layout) };
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: the original pointer, layout, and new size are forwarded unchanged.
        let result = unsafe { System.realloc(pointer, layout, new_size) };
        record_allocation(result, new_size);
        result
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

fn record_allocation(pointer: *mut u8, bytes: usize) {
    if !pointer.is_null() && COUNT_ALLOCATIONS.load(Ordering::Relaxed) {
        ALLOCATION_CALLS.fetch_add(1, Ordering::Relaxed);
        ALLOCATED_BYTES.fetch_add(bytes, Ordering::Relaxed);
    }
}

struct RunStats {
    elapsed: Duration,
    allocation_calls: usize,
    allocated_bytes: usize,
}

fn main() {
    let frames = std::env::args()
        .nth(1)
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|frames| *frames > 0)
        .unwrap_or(60);
    let layer_scene = make_layer_scene();
    let filter_scene = make_filter_scene();

    run_one_shot("one_shot_layers", &layer_scene, frames);
    run_reused("reused_layers", &layer_scene, frames);
    run_one_shot("one_shot_filters", &filter_scene, frames);
    run_reused("reused_filters", &filter_scene, frames);
}

fn make_layer_scene() -> DisplayList {
    let mut list = DisplayList::new();
    for index in 0..4 {
        list.push(DrawCommand::PushLayer {
            opacity: 0.78,
            transform: Transform2D::translate(index as f32 * 2.0, index as f32 * 1.5),
        });
        list.push(DrawCommand::FillRect {
            rect: Rect::new(20.0, 20.0, 120.0, 80.0),
            brush: Brush::Solid(Color::from_hex(0x2563EB)),
            radius: BorderRadius::ZERO,
            border: None,
            shadows: Vec::new(),
            backdrop: None,
        });
        list.push(DrawCommand::PopLayer);
    }
    list
}

fn make_filter_scene() -> DisplayList {
    let mut list = DisplayList::new();
    list.push(DrawCommand::FillRect {
        rect: Rect::new(20.0, 20.0, 60.0, 80.0),
        brush: Brush::Solid(Color::from_hex(0xE11D48)),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    list.push(DrawCommand::FillRect {
        rect: Rect::new(80.0, 20.0, 60.0, 80.0),
        brush: Brush::Solid(Color::from_hex(0x2563EB)),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    list.push(DrawCommand::FillRect {
        rect: Rect::new(60.0, 20.0, 40.0, 80.0),
        brush: Brush::Solid(Color::TRANSPARENT),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: Some(BackdropFilter { blur_radius: 8.0 }),
    });
    list
}

fn run_one_shot(label: &str, list: &DisplayList, frames: usize) {
    let mut framebuffer = Framebuffer::new(320, 240);
    for _ in 0..5 {
        framebuffer.clear(BACKGROUND);
        rasterize(list, &mut framebuffer);
        black_box(&framebuffer.pixels);
    }

    let stats = measure(frames, || {
        framebuffer.clear(BACKGROUND);
        rasterize(list, &mut framebuffer);
        black_box(&framebuffer.pixels);
    });
    report(label, frames, stats);
}

fn run_reused(label: &str, list: &DisplayList, frames: usize) {
    let mut rasterizer = Rasterizer::new();
    let mut framebuffer = Framebuffer::new(320, 240);
    for _ in 0..5 {
        framebuffer.clear(BACKGROUND);
        rasterizer.rasterize(list, &mut framebuffer);
        black_box(&framebuffer.pixels);
    }

    let stats = measure(frames, || {
        framebuffer.clear(BACKGROUND);
        rasterizer.rasterize(list, &mut framebuffer);
        black_box(&framebuffer.pixels);
    });
    report(label, frames, stats);
}

fn measure(frames: usize, mut render: impl FnMut()) -> RunStats {
    ALLOCATION_CALLS.store(0, Ordering::Relaxed);
    ALLOCATED_BYTES.store(0, Ordering::Relaxed);
    COUNT_ALLOCATIONS.store(true, Ordering::Relaxed);
    let start = Instant::now();
    for _ in 0..frames {
        render();
    }
    let elapsed = start.elapsed();
    COUNT_ALLOCATIONS.store(false, Ordering::Relaxed);
    RunStats {
        elapsed,
        allocation_calls: ALLOCATION_CALLS.load(Ordering::Relaxed),
        allocated_bytes: ALLOCATED_BYTES.load(Ordering::Relaxed),
    }
}

fn report(label: &str, frames: usize, stats: RunStats) {
    let elapsed_ms = stats.elapsed.as_secs_f64() * 1000.0;
    println!(
        "{label}: frames={frames} total_ms={elapsed_ms:.3} \
         ms_per_frame={ms_per_frame:.3} allocations_per_frame={alloc_per_frame:.1} \
         allocated_bytes_per_frame={bytes_per_frame:.0}",
        ms_per_frame = elapsed_ms / frames as f64,
        alloc_per_frame = stats.allocation_calls as f64 / frames as f64,
        bytes_per_frame = stats.allocated_bytes as f64 / frames as f64
    );
}

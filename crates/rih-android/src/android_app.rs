//! NativeActivity host for RIH on Android: builds a widget tree, renders it
//! through the software rasterizer and presents it via `ANativeWindow` lock/post.

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use android_activity::input::{InputEvent, KeyAction, Keycode, MotionAction};
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use ndk::hardware_buffer_format::HardwareBufferFormat;
use ndk::native_window::NativeWindow;
use rih_core::{
    Color, Event, KeyEvent, Modifiers, Point, PointerButton, PointerEvent, PointerKind, Size,
};
use rih_layout::{AlignItems, Edges, FlexDirection, LayoutStyle};
use rih_render::{Brush, Framebuffer, Rasterizer};
use rih_widgets::{Button, Container, Dynamic, Text, Tokens, UiApp, Widget};

struct Model {
    taps: u64,
    revision: u64,
}

fn build_ui(model: Rc<RefCell<Model>>, inset_left: f32, inset_top: f32) -> UiApp {
    let tokens = Tokens::dark();

    let counter_model = Rc::clone(&model);
    let counter = Dynamic::new("counter", move || {
        let current = counter_model.borrow();
        let text = format!("Taps: {}", current.taps);
        let revision = current.revision;
        (
            revision,
            Box::new(
                Text::new("counter-text", text)
                    .with_size(tokens.text_title)
                    .with_color(tokens.text),
            ) as Box<dyn Widget>,
        )
    })
    .with_style(LayoutStyle {
        auto_size: true,
        ..LayoutStyle::default()
    });

    let tap_model = Rc::clone(&model);
    let tap = Button::new("tap", "Tap me")
        .with_tokens(tokens)
        .on_click(move || {
            let mut model = tap_model.borrow_mut();
            model.taps += 1;
            model.revision += 1;
        });

    let root = Container::new("root")
        .with_background(Brush::Solid(tokens.background))
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            padding: Edges {
                top: tokens.space_l + inset_top,
                left: tokens.space_l + inset_left,
                right: tokens.space_l,
                bottom: tokens.space_l,
            },
            gap: tokens.space_m,
            ..LayoutStyle::default()
        })
        .with_child(
            Text::new("title", "RIH on Android")
                .with_size(tokens.text_title)
                .with_color(tokens.text),
        )
        .with_child(counter)
        .with_child(tap)
        .with_child(
            Text::new("hint", "Touch the button. Back closes the loop.")
                .with_size(tokens.text_caption)
                .with_color(tokens.text_muted),
        );

    UiApp::new(root)
}

fn render(ui: &mut UiApp, window: &NativeWindow) -> Result<(), String> {
    let width = u32::try_from(window.width()).unwrap_or(0).max(1);
    let height = u32::try_from(window.height()).unwrap_or(0).max(1);
    log::info!("rih: render {width}x{height}");
    let frame = ui.render_frame(Size::new(width as f32, height as f32));
    let mut framebuffer = Framebuffer::try_new(width, height).map_err(|e| e.to_string())?;
    framebuffer.clear(Color::from_hex(0x0B1020));
    Rasterizer::new().rasterize(&frame.display_list, &mut framebuffer);
    present(window, &framebuffer)
}

/// Copies the RGBA framebuffer into the window's next buffer and posts it.
fn present(window: &NativeWindow, framebuffer: &Framebuffer) -> Result<(), String> {
    let mut guard = window.lock(None).map_err(|e| e.to_string())?;
    let stride = guard.stride();
    let buffer_width = guard.width().min(framebuffer.width as usize);
    let buffer_height = guard.height().min(framebuffer.height as usize);
    let format = guard.format();
    log::info!(
        "rih: present {}x{} stride {stride} format {:?}",
        guard.width(),
        guard.height(),
        format
    );
    let Some(bytes) = guard.bytes() else {
        log::warn!("rih: unsupported window format {format:?}");
        return Ok(());
    };
    match format {
        format if format.bytes_per_pixel() == Some(4) => {
            for y in 0..buffer_height {
                for x in 0..buffer_width {
                    let src = (y * framebuffer.width as usize + x) * 4;
                    let dst = (y * stride + x) * 4;
                    for channel in 0..4 {
                        bytes[dst + channel].write(framebuffer.pixels[src + channel]);
                    }
                }
            }
        }
        _ => {
            // Fallback: convert RGBA8888 to RGB565 little-endian.
            let packed = |x: usize, y: usize| -> [u8; 2] {
                let src = (y * framebuffer.width as usize + x) * 4;
                let r = u16::from(framebuffer.pixels[src] >> 3) << 11;
                let g = u16::from(framebuffer.pixels[src + 1] >> 2) << 5;
                let b = u16::from(framebuffer.pixels[src + 2] >> 3);
                (r | g | b).to_le_bytes()
            };
            for y in 0..buffer_height {
                for x in 0..buffer_width {
                    let dst = (y * stride + x) * 2;
                    let [lo, hi] = packed(x, y);
                    bytes[dst].write(lo);
                    bytes[dst + 1].write(hi);
                }
            }
        }
    }
    Ok(())
}

fn modifiers(meta: android_activity::input::MetaState) -> Modifiers {
    Modifiers {
        shift: meta.shift_on(),
        ctrl: meta.ctrl_on(),
        alt: meta.alt_on(),
        meta: meta.meta_on(),
    }
}

fn pointer_event(id: u64, position: Point, down: bool, modifiers: Modifiers) -> PointerEvent {
    PointerEvent {
        id,
        kind: PointerKind::Touch,
        position,
        button: down.then_some(PointerButton::Primary),
        modifiers,
    }
}

/// Runs the RIH Android UI loop until the activity is destroyed or Back is pressed.
pub fn run(app: AndroidApp) {
    let model = Rc::new(RefCell::new(Model {
        taps: 0,
        revision: 0,
    }));
    let mut insets = (0.0_f32, 0.0_f32);
    let mut insets_dirty = true;
    let mut ui = build_ui(Rc::clone(&model), insets.0, insets.1);
    let mut redraw = true;
    let mut exit = false;
    let mut configured = false;

    loop {
        app.poll_events(Some(Duration::from_millis(16)), |event| match event {
            PollEvent::Main(MainEvent::InitWindow { .. }) => {
                log::info!("rih: window initialized");
                configured = false;
                insets_dirty = true;
                redraw = true;
            }
            PollEvent::Main(MainEvent::ContentRectChanged { .. })
            | PollEvent::Main(MainEvent::InsetsChanged { .. }) => {
                insets_dirty = true;
                redraw = true;
            }
            PollEvent::Main(MainEvent::RedrawNeeded { .. }) => {
                redraw = true;
            }
            PollEvent::Main(MainEvent::WindowResized { .. }) => {
                redraw = true;
            }
            PollEvent::Main(MainEvent::InputAvailable) => {
                log::info!("rih: input available");
            }
            PollEvent::Main(MainEvent::Destroy) => {
                exit = true;
            }
            _ => {}
        });

        if insets_dirty {
            let rect = app.content_rect();
            log::info!("rih: content rect {rect:?}");
            let next = (rect.left.max(0) as f32, rect.top.max(0) as f32);
            if next != insets {
                insets = next;
                ui = build_ui(Rc::clone(&model), insets.0, insets.1);
            }
            insets_dirty = false;
            redraw = true;
        }

        match app.input_events_iter() {
            Ok(mut iterator) => loop {
                let read = iterator.next(|event| match event {
                    InputEvent::MotionEvent(motion) => {
                        let pointer = motion.pointer_at_index(motion.pointer_index());
                        let position = Point::new(pointer.x(), pointer.y());
                        let id = u64::try_from(pointer.pointer_id()).unwrap_or(0);
                        let mods = modifiers(motion.meta_state());
                        log::info!(
                            "rih: touch {:?} at ({}, {})",
                            motion.action(),
                            position.x,
                            position.y
                        );
                        let event = match motion.action() {
                            MotionAction::Down | MotionAction::PointerDown => {
                                Some(Event::PointerDown(pointer_event(id, position, true, mods)))
                            }
                            MotionAction::Move | MotionAction::HoverMove => {
                                Some(Event::PointerMove(pointer_event(id, position, false, mods)))
                            }
                            MotionAction::Up | MotionAction::PointerUp => {
                                Some(Event::PointerUp(pointer_event(id, position, true, mods)))
                            }
                            MotionAction::Cancel => Some(Event::PointerCancel(pointer_event(
                                id, position, false, mods,
                            ))),
                            _ => None,
                        };
                        if let Some(event) = event {
                            ui.dispatch_event(&event);
                            redraw = true;
                            InputStatus::Handled
                        } else {
                            InputStatus::Unhandled
                        }
                    }
                    InputEvent::KeyEvent(key) => {
                        let code = key.key_code();
                        let action = key.action();
                        let mods = modifiers(key.meta_state());
                        if code == Keycode::Back {
                            if action == KeyAction::Down {
                                log::info!("rih: back pressed, closing");
                                ui.dispatch_event(&Event::Key(KeyEvent {
                                    key: "Escape".to_string(),
                                    pressed: true,
                                    repeat: false,
                                    modifiers: mods,
                                }));
                                exit = true;
                            }
                            redraw = true;
                            return InputStatus::Handled;
                        }
                        InputStatus::Unhandled
                    }
                    _ => InputStatus::Unhandled,
                });
                if !read {
                    break;
                }
            },
            Err(error) => log::info!("rih: input events unavailable: {error}"),
        }

        if exit {
            log::info!("rih: exiting android_main");
            break;
        }

        if redraw {
            if let Some(window) = app.native_window() {
                if !configured {
                    let width = window.width();
                    let height = window.height();
                    if width > 0 && height > 0 {
                        match window.set_buffers_geometry(
                            width,
                            height,
                            Some(HardwareBufferFormat::R8G8B8A8_UNORM),
                        ) {
                            Ok(()) => log::info!("rih: window buffers configured RGBA_8888"),
                            Err(error) => log::warn!("rih: set_buffers_geometry failed: {error}"),
                        }
                        configured = true;
                    }
                }
                if let Err(error) = render(&mut ui, &window) {
                    log::error!("rih: render failed: {error}");
                }
            }
            redraw = false;
        }
    }
}

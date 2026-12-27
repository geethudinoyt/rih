//! NativeActivity host for RIH on Android: builds a widget tree, renders it
//! through the software rasterizer and presents it via `ANativeWindow` lock/post.
//!
//! Input paths:
//! - touch motion events become `PointerDown`/`PointerMove`/`PointerUp`/`PointerCancel`
//! - hardware key events are mapped through the device `KeyCharacterMap` to
//!   `TextInput` characters and named editing keys (`Backspace`, arrows, ...)
//! - soft-keyboard input arrives as `InputEvent::TextEvent` and is applied to the
//!   focused `TextField` (committed text + preedit for the composing region)

use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use android_activity::input::{
    ImeOptions, InputEvent, InputType, KeyAction, KeyMapChar, Keycode, MetaState, MotionAction,
    TextInputAction, TextInputState, TextSpan,
};
use android_activity::{AndroidApp, InputStatus, MainEvent, PollEvent};
use ndk::hardware_buffer_format::HardwareBufferFormat;
use ndk::native_window::NativeWindow;
use rih_core::{
    Color, Event, KeyEvent, Modifiers, Point, PointerButton, PointerEvent, PointerKind, Size,
};
use rih_layout::{AlignItems, Edges, FlexDirection, LayoutStyle};
use rih_render::{Brush, Framebuffer, Rasterizer, SemanticAction};
use rih_widgets::{Button, Container, Dynamic, Text, TextField, Tokens, UiApp, Widget};

const NAME_FIELD_ID: &str = "name";

struct Model {
    taps: u64,
    revision: u64,
    name: String,
    name_revision: u64,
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

    let name_model = Rc::clone(&model);
    // Rebuilding the UI (for example when the content-rect insets arrive after
    // the first frame) must keep the current field text instead of resetting it.
    let initial_name = model.borrow().name.clone();
    let name_field = TextField::new(NAME_FIELD_ID, initial_name)
        .with_tokens(tokens)
        .with_placeholder("Type your name")
        .with_accessible_label("Name")
        .on_change(move |value| {
            let mut model = name_model.borrow_mut();
            model.name = value.to_string();
            model.name_revision += 1;
        });

    let echo_model = Rc::clone(&model);
    let echo = Dynamic::new("echo", move || {
        let current = echo_model.borrow();
        let text = if current.name.is_empty() {
            "Hello, stranger!".to_string()
        } else {
            format!("Hello, {}!", current.name)
        };
        let revision = current.name_revision;
        (
            revision,
            Box::new(
                Text::new("echo-text", text)
                    .with_size(tokens.text_caption)
                    .with_color(tokens.text),
            ) as Box<dyn Widget>,
        )
    })
    .with_style(LayoutStyle {
        auto_size: true,
        ..LayoutStyle::default()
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
        .with_child(name_field)
        .with_child(echo)
        .with_child(
            Text::new("hint", "Tap the field to type. Back closes the loop.")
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
    if crate::bridge::publish_snapshot(&frame.semantic_root) {
        crate::bridge::notify_snapshot_changed();
    }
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

fn modifiers(meta: MetaState) -> Modifiers {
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

/// Moves the focused text field's caret to `caret_chars` characters into
/// `committed`. `UiApp::set_value` leaves the caret at the end, so for any
/// earlier position we press Home then ArrowRight that many times.
fn place_caret(ui: &mut UiApp, committed: &str, caret_chars: usize) {
    let total = committed.chars().count();
    let caret = caret_chars.min(total);
    if caret == total {
        return;
    }
    let key = |name: &str| {
        Event::Key(KeyEvent {
            key: name.to_string(),
            pressed: true,
            repeat: false,
            modifiers: Modifiers::default(),
        })
    };
    ui.dispatch_event(&key("Home"));
    for _ in 0..caret {
        ui.dispatch_event(&key("ArrowRight"));
    }
}

/// A hardware key capture used to map printable characters after the input
/// iterator has released its borrow of the app.
struct PendingKey {
    device_id: i32,
    code: Keycode,
    meta: MetaState,
    action: KeyAction,
    repeat: bool,
}

/// Runs the RIH Android UI loop until the activity is destroyed or Back is pressed.
pub fn run(app: AndroidApp) {
    let model = Rc::new(RefCell::new(Model {
        taps: 0,
        revision: 0,
        name: String::new(),
        name_revision: 0,
    }));
    let mut insets = (0.0_f32, 0.0_f32);
    let mut insets_dirty = true;
    let mut ui = build_ui(Rc::clone(&model), insets.0, insets.1);
    let mut redraw = true;
    let mut exit = false;
    let mut configured = false;
    let mut soft_input_shown = false;

    loop {
        // Apply accessibility actions queued by the Java accessibility shim.
        for request in crate::bridge::take_actions() {
            let applied = match request.action {
                SemanticAction::SetValue => {
                    let value = request.value.as_deref().unwrap_or_default();
                    ui.set_value(&request.id, value)
                }
                action => ui.perform_action(&request.id, action),
            };
            log::info!(
                "rih: a11y {:?} on {} -> {applied}",
                request.action,
                request.id
            );
            if applied {
                redraw = true;
            }
        }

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
            PollEvent::Main(MainEvent::InputAvailable) => {}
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

        let mut pending_keys: Vec<PendingKey> = Vec::new();
        match app.input_events_iter() {
            Ok(mut iterator) => loop {
                let read = iterator.next(|event| match event {
                    InputEvent::MotionEvent(motion) => {
                        let mods = modifiers(motion.meta_state());
                        let action = motion.action();
                        let phase = match action {
                            MotionAction::Down | MotionAction::PointerDown => {
                                Some(crate::TouchPhase::Down)
                            }
                            MotionAction::Move | MotionAction::HoverMove => {
                                Some(crate::TouchPhase::Move)
                            }
                            MotionAction::Up | MotionAction::PointerUp => {
                                Some(crate::TouchPhase::Up)
                            }
                            MotionAction::Cancel => Some(crate::TouchPhase::Cancel),
                            _ => None,
                        };
                        let Some(phase) = phase else {
                            return InputStatus::Unhandled;
                        };
                        let pointers: Vec<(i32, f32, f32)> = motion
                            .pointers()
                            .map(|pointer| (pointer.pointer_id(), pointer.x(), pointer.y()))
                            .collect();
                        let samples =
                            crate::motion_samples(phase, &pointers, motion.pointer_index());
                        log::info!(
                            "rih: touch {action:?} pointers={} samples={}",
                            pointers.len(),
                            samples.len()
                        );
                        if samples.is_empty() {
                            return InputStatus::Unhandled;
                        }
                        for (sample_phase, pointer_id, x, y) in samples {
                            let id = u64::try_from(pointer_id).unwrap_or(0);
                            let position = Point::new(x, y);
                            let event = match sample_phase {
                                crate::TouchPhase::Down => {
                                    Event::PointerDown(pointer_event(id, position, true, mods))
                                }
                                crate::TouchPhase::Move => {
                                    Event::PointerMove(pointer_event(id, position, false, mods))
                                }
                                crate::TouchPhase::Up => {
                                    Event::PointerUp(pointer_event(id, position, true, mods))
                                }
                                crate::TouchPhase::Cancel => {
                                    Event::PointerCancel(pointer_event(id, position, false, mods))
                                }
                            };
                            ui.dispatch_event(&event);
                        }
                        redraw = true;
                        InputStatus::Handled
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
                        pending_keys.push(PendingKey {
                            device_id: key.device_id(),
                            code,
                            meta: key.meta_state(),
                            action,
                            repeat: key.repeat_count() > 0,
                        });
                        InputStatus::Handled
                    }
                    InputEvent::TextEvent(state) => {
                        let (committed, composing, caret) = crate::split_ime_text(
                            &state.text,
                            state.compose_region.map(|span| (span.start, span.end)),
                            state.selection.start,
                        );
                        log::info!(
                            "rih: text event committed={committed:?} composing={composing:?} caret={caret}"
                        );
                        ui.set_value(NAME_FIELD_ID, &committed);
                        place_caret(&mut ui, &committed, caret);
                        ui.dispatch_event(&Event::ImePreedit(composing));
                        redraw = true;
                        InputStatus::Handled
                    }
                    InputEvent::TextAction(action) => {
                        log::info!("rih: text action {action:?}");
                        InputStatus::Handled
                    }
                    _ => InputStatus::Unhandled,
                });
                if !read {
                    break;
                }
            },
            Err(error) => log::info!("rih: input events unavailable: {error}"),
        }

        // Map hardware key presses into text/named-key events once the input
        // iterator has been dropped (the key character map needs `&app`).
        for key in pending_keys {
            let mods = modifiers(key.meta);
            let pressed = key.action != KeyAction::Up;
            if let Some(name) = crate::named_key(key.code.into()) {
                ui.dispatch_event(&Event::Key(KeyEvent {
                    key: name.to_string(),
                    pressed,
                    repeat: key.repeat,
                    modifiers: mods,
                }));
                redraw = true;
                continue;
            }
            if key.action == KeyAction::Down {
                if let Ok(map) = app.device_key_character_map(key.device_id) {
                    if let Ok(KeyMapChar::Unicode(ch)) = map.get(key.code, key.meta) {
                        if !ch.is_control() {
                            ui.dispatch_event(&Event::TextInput(ch.to_string()));
                            redraw = true;
                        }
                    }
                }
            }
        }

        // Show the soft keyboard while the text field owns focus and keep the
        // IME in sync with the field's current contents.
        let text_focused = ui.ime_cursor_area().is_some();
        if text_focused && !soft_input_shown {
            app.set_ime_editor_info(
                InputType::TYPE_CLASS_TEXT,
                TextInputAction::Done,
                ImeOptions::IME_NULL,
            );
            let current = model.borrow().name.clone();
            let caret = current.chars().count();
            app.set_text_input_state(TextInputState {
                text: current,
                selection: TextSpan {
                    start: caret,
                    end: caret,
                },
                compose_region: None,
            });
            app.show_soft_input(true);
            soft_input_shown = true;
            log::info!("rih: soft keyboard shown");
        } else if !text_focused && soft_input_shown {
            app.hide_soft_input(true);
            soft_input_shown = false;
            log::info!("rih: soft keyboard hidden");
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

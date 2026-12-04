//! Browser event conversion helpers. The pure mapping layer is host-testable; DOM adapters are wasm-only.

use rih_core::{Event, KeyEvent, Modifiers, Point, PointerButton, PointerEvent, PointerKind};

/// CSS-pixel bounds of the canvas returned by `getBoundingClientRect`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CssRect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

/// Maps a CSS-pixel client coordinate into the canvas's logical coordinate space.
///
/// Returns `None` for zero-sized canvas boxes, invalid dimensions, or non-finite coordinates.
pub fn css_to_canvas_logical(
    client: (f64, f64),
    rect: CssRect,
    logical_size: (f64, f64),
) -> Option<Point> {
    let (client_x, client_y) = client;
    let (logical_width, logical_height) = logical_size;
    if ![
        client_x,
        client_y,
        rect.left,
        rect.top,
        rect.width,
        rect.height,
        logical_width,
        logical_height,
    ]
    .into_iter()
    .all(f64::is_finite)
        || rect.width <= 0.0
        || rect.height <= 0.0
        || logical_width <= 0.0
        || logical_height <= 0.0
    {
        return None;
    }

    let x = (client_x - rect.left) * logical_width / rect.width;
    let y = (client_y - rect.top) * logical_height / rect.height;
    let x = x as f32;
    let y = y as f32;
    (x.is_finite() && y.is_finite()).then_some(Point::new(x, y))
}

/// Computes an intrinsic canvas size from its CSS box and device-pixel ratio.
///
/// Positive fractional dimensions are rounded to the nearest pixel; zero CSS dimensions remain
/// zero. Invalid scales and dimensions that exceed `u32` are rejected.
pub fn canvas_pixel_size(
    css_width: f64,
    css_height: f64,
    device_pixel_ratio: f64,
) -> Option<(u32, u32)> {
    if !css_width.is_finite()
        || !css_height.is_finite()
        || !device_pixel_ratio.is_finite()
        || css_width < 0.0
        || css_height < 0.0
        || device_pixel_ratio <= 0.0
    {
        return None;
    }
    fn dimension(css: f64, scale: f64) -> Option<u32> {
        let pixels = (css * scale).round();
        if !pixels.is_finite() || pixels > f64::from(u32::MAX) {
            None
        } else {
            Some(pixels as u32)
        }
    }
    Some((
        dimension(css_width, device_pixel_ratio)?,
        dimension(css_height, device_pixel_ratio)?,
    ))
}

/// Converts a browser pointer event and canvas geometry into a RIH event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerPhase {
    Down,
    Move,
    Up,
    Cancel,
    Leave,
}

/// Browser pointer sample after extracting browser-specific event fields.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointerSample<'a> {
    pub phase: PointerPhase,
    pub pointer_id: i32,
    pub pointer_type: &'a str,
    pub client_x: f64,
    pub client_y: f64,
    pub rect_left: f64,
    pub rect_top: f64,
    pub rect_width: f64,
    pub rect_height: f64,
    pub logical_width: f64,
    pub logical_height: f64,
    /// DOM button values: primary 0, middle 1, secondary 2; negative means no changed button.
    pub button: i16,
    pub modifiers: Modifiers,
}

/// Maps an extracted pointer sample to one core event. Invalid geometry is ignored safely.
pub fn map_pointer_sample(sample: PointerSample<'_>) -> Option<Event> {
    let id = u64::try_from(sample.pointer_id).unwrap_or(0);
    let kind = match sample.pointer_type {
        "touch" => PointerKind::Touch,
        "pen" => PointerKind::Pen,
        _ => PointerKind::Mouse,
    };
    if sample.phase == PointerPhase::Leave {
        return Some(Event::PointerLeave { id, kind });
    }
    let position = css_to_canvas_logical(
        (sample.client_x, sample.client_y),
        CssRect {
            left: sample.rect_left,
            top: sample.rect_top,
            width: sample.rect_width,
            height: sample.rect_height,
        },
        (sample.logical_width, sample.logical_height),
    )?;
    let button = match sample.button {
        0 => Some(PointerButton::Primary),
        1 => Some(PointerButton::Middle),
        2 => Some(PointerButton::Secondary),
        _ => None,
    };
    let pointer = PointerEvent {
        id,
        kind,
        position,
        button,
        modifiers: sample.modifiers,
    };
    Some(match sample.phase {
        PointerPhase::Down => Event::PointerDown(pointer),
        PointerPhase::Move => Event::PointerMove(pointer),
        PointerPhase::Up => Event::PointerUp(pointer),
        PointerPhase::Cancel => Event::PointerCancel(pointer),
        PointerPhase::Leave => unreachable!("handled above"),
    })
}

/// Maps a keyboard DOM event after extracting its key, phase, repeat, and modifier state.
pub fn map_keyboard_event(key: String, pressed: bool, repeat: bool, modifiers: Modifiers) -> Event {
    Event::Key(KeyEvent {
        key,
        pressed,
        repeat,
        modifiers,
    })
}

/// Maps a committed browser input event, suppressing provisional IME updates.
pub fn map_text_input(data: Option<String>, is_composing: bool) -> Option<Event> {
    if is_composing {
        return None;
    }
    data.map(Event::TextInput)
}

/// Maps a browser composition phase into the core preedit event.
///
/// Commit text is delivered separately by the corresponding non-composing `input` event.
pub fn map_composition_event(event_type: &str, data: Option<String>) -> Option<Event> {
    match event_type {
        "compositionstart" => Some(Event::ImePreedit(String::new())),
        "compositionupdate" => Some(Event::ImePreedit(data.unwrap_or_default())),
        "compositionend" => Some(Event::ImePreedit(String::new())),
        _ => None,
    }
}

/// Converts DOM modifier flags to the common event representation.
pub fn map_modifiers(shift: bool, ctrl: bool, alt: bool, meta: bool) -> Modifiers {
    Modifiers {
        shift,
        ctrl,
        alt,
        meta,
    }
}

/// Converts DOM wheel deltas to logical scroll units.
///
/// DOM pixel deltas are adjusted for CSS transforms; line deltas use a 16-logical-pixel line, and
/// page deltas use the corresponding logical canvas dimension. Returns `None` for unsupported
/// delta modes or invalid geometry.
pub fn map_wheel_deltas(
    delta_x: f64,
    delta_y: f64,
    delta_mode: u32,
    logical_size: (f64, f64),
    css_size: (f64, f64),
) -> Option<Event> {
    let (logical_width, logical_height) = logical_size;
    let (css_width, css_height) = css_size;
    if ![
        delta_x,
        delta_y,
        logical_width,
        logical_height,
        css_width,
        css_height,
    ]
    .into_iter()
    .all(f64::is_finite)
        || logical_width <= 0.0
        || logical_height <= 0.0
    {
        return None;
    }
    let (delta_x, delta_y) = match delta_mode {
        0 if css_width > 0.0 && css_height > 0.0 => (
            delta_x * logical_width / css_width,
            delta_y * logical_height / css_height,
        ),
        1 => (delta_x * 16.0, delta_y * 16.0),
        2 => (delta_x * logical_width, delta_y * logical_height),
        _ => return None,
    };
    let (delta_x, delta_y) = (delta_x as f32, delta_y as f32);
    (delta_x.is_finite() && delta_y.is_finite()).then_some(Event::Scroll { delta_x, delta_y })
}

/// Converts a browser pointer event to logical coordinates, independent of the DPR backing size.
/// Pass the same logical size used to lay out the RIH frame (for example, [`crate::WebSurface::logical_size`]).
#[cfg(target_arch = "wasm32")]
pub fn pointer_event_to_rih(
    event: &web_sys::PointerEvent,
    canvas: &web_sys::HtmlCanvasElement,
    logical_size: (f64, f64),
) -> Option<Event> {
    use wasm_bindgen::JsCast;

    let event_base: &web_sys::Event = event.unchecked_ref();
    let phase = match event_base.type_().as_str() {
        "pointerdown" => PointerPhase::Down,
        "pointermove" => PointerPhase::Move,
        "pointerup" => PointerPhase::Up,
        "pointercancel" => PointerPhase::Cancel,
        "pointerleave" => PointerPhase::Leave,
        _ => return None,
    };
    let mouse: &web_sys::MouseEvent = event.unchecked_ref();
    let pointer_type = event.pointer_type();
    let rect = canvas.get_bounding_client_rect();
    map_pointer_sample(PointerSample {
        phase,
        pointer_id: event.pointer_id(),
        pointer_type: &pointer_type,
        client_x: f64::from(mouse.client_x()),
        client_y: f64::from(mouse.client_y()),
        rect_left: rect.x(),
        rect_top: rect.y(),
        rect_width: rect.width(),
        rect_height: rect.height(),
        logical_width: logical_size.0,
        logical_height: logical_size.1,
        button: mouse.button(),
        modifiers: map_modifiers(
            mouse.shift_key(),
            mouse.ctrl_key(),
            mouse.alt_key(),
            mouse.meta_key(),
        ),
    })
}

/// Converts a browser keydown/keyup event to a RIH key event.
#[cfg(target_arch = "wasm32")]
pub fn keyboard_event_to_rih(event: &web_sys::KeyboardEvent) -> Option<Event> {
    use wasm_bindgen::JsCast;

    let event_base: &web_sys::Event = event.unchecked_ref();
    let pressed = match event_base.type_().as_str() {
        "keydown" => true,
        "keyup" => false,
        _ => return None,
    };
    Some(map_keyboard_event(
        event.key(),
        pressed,
        event.repeat(),
        map_modifiers(
            event.shift_key(),
            event.ctrl_key(),
            event.alt_key(),
            event.meta_key(),
        ),
    ))
}

/// Converts a browser wheel event into logical scroll deltas.
#[cfg(target_arch = "wasm32")]
pub fn wheel_event_to_rih(
    event: &web_sys::WheelEvent,
    canvas: &web_sys::HtmlCanvasElement,
    logical_size: (f64, f64),
) -> Option<Event> {
    let rect = canvas.get_bounding_client_rect();
    map_wheel_deltas(
        event.delta_x(),
        event.delta_y(),
        event.delta_mode(),
        logical_size,
        (rect.width(), rect.height()),
    )
}

/// Converts a browser `input` event into committed text, ignoring ongoing composition.
#[cfg(target_arch = "wasm32")]
pub fn text_input_event_to_rih(event: &web_sys::InputEvent) -> Option<Event> {
    map_text_input(event.data(), event.is_composing())
}

/// Converts a browser composition event into the current preedit state.
#[cfg(target_arch = "wasm32")]
pub fn composition_event_to_rih(event: &web_sys::CompositionEvent) -> Option<Event> {
    use wasm_bindgen::JsCast;

    let event_base: &web_sys::Event = event.unchecked_ref();
    map_composition_event(&event_base.type_(), event.data())
}

/// Maps a browser focus event name to the core focus state event.
pub fn map_focus_event_type(event_type: &str) -> Option<Event> {
    match event_type {
        "focus" | "focusin" => Some(Event::FocusChanged(true)),
        "blur" | "focusout" => Some(Event::FocusChanged(false)),
        _ => None,
    }
}

/// Converts a browser focus/focusin/blur/focusout event into the core focus state event.
#[cfg(target_arch = "wasm32")]
pub fn focus_event_to_rih(event: &web_sys::Event) -> Option<Event> {
    map_focus_event_type(&event.type_())
}

#[cfg(target_arch = "wasm32")]
type DomListener = (
    &'static str,
    wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
);

#[cfg(target_arch = "wasm32")]
type EventCallback = std::rc::Rc<std::cell::RefCell<Box<dyn FnMut(Event)>>>;

/// Owns a canvas's browser event handlers and removes them when dropped.
///
/// The canvas must be focusable (normally with `tabindex="0"`) to receive keyboard events. Pointer
/// capture is acquired on down and released on up/cancel; page-level focus management remains the
/// embedding application's responsibility.
#[cfg(target_arch = "wasm32")]
pub struct CanvasInputListeners {
    target: web_sys::EventTarget,
    handlers: Vec<DomListener>,
    logical_size: std::rc::Rc<std::cell::Cell<(f64, f64)>>,
}

#[cfg(target_arch = "wasm32")]
impl CanvasInputListeners {
    /// Installs pointer, wheel, keyboard, and bubbling focus listeners on a canvas.
    ///
    /// The callback receives only successfully translated RIH events. Use
    /// [`Self::set_logical_size`] after a canvas resize so pointer coordinates stay in sync.
    pub fn attach<F>(
        canvas: &web_sys::HtmlCanvasElement,
        logical_size: (f64, f64),
        on_event: F,
    ) -> Result<Self, wasm_bindgen::JsValue>
    where
        F: FnMut(Event) + 'static,
    {
        use std::{cell::RefCell, rc::Rc};
        use wasm_bindgen::{closure::Closure, JsCast};

        let target: web_sys::EventTarget = canvas.clone().unchecked_into();
        let logical_size = Rc::new(std::cell::Cell::new(logical_size));
        let on_event: EventCallback = Rc::new(RefCell::new(Box::new(on_event)));
        let event_names = [
            "pointerdown",
            "pointermove",
            "pointerup",
            "pointercancel",
            "pointerleave",
            "wheel",
            "keydown",
            "keyup",
            "focusin",
            "focusout",
        ];
        let mut handlers: Vec<DomListener> = Vec::with_capacity(event_names.len());

        for event_name in event_names {
            let callback = Rc::clone(&on_event);
            let canvas = canvas.clone();
            let logical_size = Rc::clone(&logical_size);
            let closure =
                Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
                    let pointer_id = event
                        .dyn_ref::<web_sys::PointerEvent>()
                        .map(|pointer| pointer.pointer_id());
                    if event_name == "pointerdown" {
                        if let Some(pointer_id) = pointer_id {
                            let _ = canvas.set_pointer_capture(pointer_id);
                        }
                    }
                    let translated = match event_name {
                        "pointerdown" | "pointermove" | "pointerup" | "pointercancel"
                        | "pointerleave" => {
                            event
                                .dyn_ref::<web_sys::PointerEvent>()
                                .and_then(|pointer| {
                                    pointer_event_to_rih(pointer, &canvas, logical_size.get())
                                })
                        }
                        "wheel" => event.dyn_ref::<web_sys::WheelEvent>().and_then(|wheel| {
                            wheel_event_to_rih(wheel, &canvas, logical_size.get())
                        }),
                        "keydown" | "keyup" => event
                            .dyn_ref::<web_sys::KeyboardEvent>()
                            .and_then(keyboard_event_to_rih),
                        "focusin" | "focusout" => focus_event_to_rih(&event),
                        _ => None,
                    };
                    if let Some(translated) = translated {
                        (callback.borrow_mut())(translated);
                    }
                    if matches!(event_name, "pointerup" | "pointercancel") {
                        if let Some(pointer_id) = pointer_id {
                            if canvas.has_pointer_capture(pointer_id) {
                                let _ = canvas.release_pointer_capture(pointer_id);
                            }
                        }
                    }
                });
            if let Err(error) = target
                .add_event_listener_with_callback(event_name, closure.as_ref().unchecked_ref())
            {
                for (registered_name, registered) in &handlers {
                    let _ = target.remove_event_listener_with_callback(
                        registered_name,
                        registered.as_ref().unchecked_ref(),
                    );
                }
                return Err(error);
            }
            handlers.push((event_name, closure));
        }

        Ok(Self {
            target,
            handlers,
            logical_size,
        })
    }

    /// Updates logical layout dimensions used by future pointer events.
    pub fn set_logical_size(&self, logical_size: (f64, f64)) {
        self.logical_size.set(logical_size);
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for CanvasInputListeners {
    fn drop(&mut self) {
        use wasm_bindgen::JsCast;

        for (event_name, handler) in &self.handlers {
            let _ = self
                .target
                .remove_event_listener_with_callback(event_name, handler.as_ref().unchecked_ref());
        }
    }
}

/// Owns browser text-input and IME composition listeners on a textarea.
///
/// The embedding application is responsible for focusing and synchronizing the textarea's value,
/// selection, and caret with the active RIH text widget.
#[cfg(target_arch = "wasm32")]
pub struct TextInputListeners {
    target: web_sys::EventTarget,
    handlers: Vec<DomListener>,
}

#[cfg(target_arch = "wasm32")]
impl TextInputListeners {
    /// Installs committed-input and composition listeners on the supplied textarea.
    pub fn attach<F>(
        textarea: &web_sys::HtmlTextAreaElement,
        on_event: F,
    ) -> Result<Self, wasm_bindgen::JsValue>
    where
        F: FnMut(Event) + 'static,
    {
        use std::{cell::RefCell, rc::Rc};
        use wasm_bindgen::{closure::Closure, JsCast};

        let target: web_sys::EventTarget = textarea.clone().unchecked_into();
        let on_event: EventCallback = Rc::new(RefCell::new(Box::new(on_event)));
        let event_names = [
            "input",
            "compositionstart",
            "compositionupdate",
            "compositionend",
        ];
        let mut handlers: Vec<DomListener> = Vec::with_capacity(event_names.len());

        for event_name in event_names {
            let callback = Rc::clone(&on_event);
            let closure =
                Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
                    let translated = match event_name {
                        "input" => event
                            .dyn_ref::<web_sys::InputEvent>()
                            .and_then(text_input_event_to_rih),
                        "compositionstart" | "compositionupdate" | "compositionend" => event
                            .dyn_ref::<web_sys::CompositionEvent>()
                            .and_then(composition_event_to_rih),
                        _ => None,
                    };
                    if let Some(translated) = translated {
                        (callback.borrow_mut())(translated);
                    }
                });
            if let Err(error) = target
                .add_event_listener_with_callback(event_name, closure.as_ref().unchecked_ref())
            {
                for (registered_name, registered) in &handlers {
                    let _ = target.remove_event_listener_with_callback(
                        registered_name,
                        registered.as_ref().unchecked_ref(),
                    );
                }
                return Err(error);
            }
            handlers.push((event_name, closure));
        }
        Ok(Self { target, handlers })
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for TextInputListeners {
    fn drop(&mut self) {
        use wasm_bindgen::JsCast;

        for (event_name, handler) in &self.handlers {
            let _ = self
                .target
                .remove_event_listener_with_callback(event_name, handler.as_ref().unchecked_ref());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(phase: PointerPhase) -> PointerSample<'static> {
        PointerSample {
            phase,
            pointer_id: 7,
            pointer_type: "mouse",
            client_x: 140.0,
            client_y: 95.0,
            rect_left: 100.0,
            rect_top: 50.0,
            rect_width: 200.0,
            rect_height: 100.0,
            logical_width: 200.0,
            logical_height: 100.0,
            button: 0,
            modifiers: Modifiers::default(),
        }
    }

    #[test]
    fn maps_css_coordinates_to_logical_canvas_units() {
        assert_eq!(
            css_to_canvas_logical(
                (140.0, 95.0),
                CssRect {
                    left: 100.0,
                    top: 50.0,
                    width: 200.0,
                    height: 100.0,
                },
                (200.0, 100.0),
            ),
            Some(Point::new(40.0, 45.0))
        );
        assert_eq!(
            css_to_canvas_logical(
                (90.0, 40.0),
                CssRect {
                    left: 100.0,
                    top: 50.0,
                    width: 200.0,
                    height: 100.0,
                },
                (200.0, 100.0),
            ),
            Some(Point::new(-10.0, -10.0))
        );
    }

    #[test]
    fn rejects_invalid_or_zero_canvas_geometry() {
        assert_eq!(
            css_to_canvas_logical(
                (1.0, 1.0),
                CssRect {
                    left: 0.0,
                    top: 0.0,
                    width: 0.0,
                    height: 10.0,
                },
                (10.0, 10.0),
            ),
            None
        );
        assert_eq!(
            css_to_canvas_logical(
                (f64::NAN, 1.0),
                CssRect {
                    left: 0.0,
                    top: 0.0,
                    width: 10.0,
                    height: 10.0,
                },
                (10.0, 10.0),
            ),
            None
        );
        assert_eq!(canvas_pixel_size(10.0, 10.0, f64::INFINITY), None);
    }

    #[test]
    fn computes_device_pixel_canvas_sizes_with_fractional_css_dimensions() {
        assert_eq!(canvas_pixel_size(200.0, 100.0, 1.5), Some((300, 150)));
        assert_eq!(canvas_pixel_size(10.25, 4.25, 2.0), Some((21, 9)));
        assert_eq!(canvas_pixel_size(0.0, 20.0, 2.0), Some((0, 40)));
        assert_eq!(canvas_pixel_size(-1.0, 20.0, 2.0), None);
        assert_eq!(canvas_pixel_size(f64::MAX, 20.0, 2.0), None);
    }

    #[test]
    fn maps_pointer_phases_buttons_and_device_kinds() {
        let mut input = sample(PointerPhase::Down);
        input.pointer_type = "pen";
        input.button = 2;
        input.modifiers = map_modifiers(true, true, false, true);
        assert_eq!(
            map_pointer_sample(input),
            Some(Event::PointerDown(PointerEvent {
                id: 7,
                kind: PointerKind::Pen,
                position: Point::new(40.0, 45.0),
                button: Some(PointerButton::Secondary),
                modifiers: map_modifiers(true, true, false, true),
            }))
        );
        assert!(matches!(
            map_pointer_sample(sample(PointerPhase::Up)),
            Some(Event::PointerUp(_))
        ));
        assert!(matches!(
            map_pointer_sample(sample(PointerPhase::Cancel)),
            Some(Event::PointerCancel(_))
        ));
        assert_eq!(
            map_pointer_sample(sample(PointerPhase::Leave)),
            Some(Event::PointerLeave {
                id: 7,
                kind: PointerKind::Mouse
            })
        );
    }

    #[test]
    fn normalizes_wheel_pixel_line_and_page_deltas_to_logical_units() {
        assert_eq!(
            map_wheel_deltas(20.0, -10.0, 0, (100.0, 50.0), (200.0, 100.0)),
            Some(Event::Scroll {
                delta_x: 10.0,
                delta_y: -5.0
            })
        );
        assert_eq!(
            map_wheel_deltas(1.0, -2.0, 1, (100.0, 50.0), (200.0, 100.0)),
            Some(Event::Scroll {
                delta_x: 16.0,
                delta_y: -32.0
            })
        );
        assert_eq!(
            map_wheel_deltas(0.5, 1.0, 2, (100.0, 50.0), (200.0, 100.0)),
            Some(Event::Scroll {
                delta_x: 50.0,
                delta_y: 50.0
            })
        );
        assert_eq!(
            map_wheel_deltas(1.0, 1.0, 3, (100.0, 50.0), (200.0, 100.0)),
            None
        );
        assert_eq!(
            map_wheel_deltas(1.0, 1.0, 0, (100.0, 50.0), (0.0, 100.0)),
            None
        );
    }

    #[test]
    fn maps_committed_text_and_suppresses_composition_input_duplicates() {
        assert_eq!(
            map_text_input(Some("hello".to_owned()), false),
            Some(Event::TextInput("hello".to_owned()))
        );
        assert_eq!(map_text_input(Some("仮".to_owned()), true), None);
        assert_eq!(map_text_input(None, false), None);
    }

    #[test]
    fn maps_composition_preedit_updates_and_clears_on_end() {
        assert_eq!(
            map_composition_event("compositionupdate", Some("にほん".to_owned())),
            Some(Event::ImePreedit("にほん".to_owned()))
        );
        assert_eq!(
            map_composition_event("compositionend", Some("日本".to_owned())),
            Some(Event::ImePreedit(String::new()))
        );
        assert_eq!(
            map_composition_event("compositionstart", None),
            Some(Event::ImePreedit(String::new()))
        );
        assert_eq!(map_composition_event("input", Some("x".to_owned())), None);
    }

    #[test]
    fn maps_focus_transitions_and_ignores_unrelated_events() {
        assert_eq!(
            map_focus_event_type("focusin"),
            Some(Event::FocusChanged(true))
        );
        assert_eq!(
            map_focus_event_type("blur"),
            Some(Event::FocusChanged(false))
        );
        assert_eq!(map_focus_event_type("click"), None);
    }

    #[test]
    fn maps_keyboard_key_repeat_and_modifier_state_without_rewriting_key_names() {
        let modifiers = map_modifiers(false, true, false, true);
        assert_eq!(
            map_keyboard_event("ArrowLeft".to_owned(), true, true, modifiers),
            Event::Key(KeyEvent {
                key: "ArrowLeft".to_owned(),
                pressed: true,
                repeat: true,
                modifiers,
            })
        );
    }
}

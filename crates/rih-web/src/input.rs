//! Browser event conversion helpers. Pure mapping is host-testable; DOM adapters are wasm-only.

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
///
/// ```
/// use rih_web::input::{css_to_canvas_logical, CssRect};
/// use rih_core::Point;
///
/// let rect = CssRect { left: 10.0, top: 20.0, width: 100.0, height: 50.0 };
/// let point = css_to_canvas_logical((60.0, 45.0), rect, (200.0, 100.0)).unwrap();
/// assert_eq!(point, Point::new(100.0, 50.0));
/// assert!(css_to_canvas_logical((0.0, 0.0), CssRect { left: 0.0, top: 0.0, width: 0.0, height: 10.0 }, (10.0, 10.0)).is_none());
/// ```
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
///
/// ```
/// use rih_web::input::canvas_pixel_size;
///
/// assert_eq!(canvas_pixel_size(100.0, 50.0, 2.0), Some((200, 100)));
/// assert_eq!(canvas_pixel_size(0.0, 50.0, 2.0), Some((0, 100)));
/// assert!(canvas_pixel_size(10.0, 10.0, 0.0).is_none());
/// ```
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

/// Byte-indexed text selection with explicit anchor and focus endpoints.
///
/// The browser uses UTF-16 code-unit offsets, while RIH text editing uses UTF-8 byte offsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSelection {
    pub anchor: usize,
    pub focus: usize,
}

/// Browser text-control state emitted after an `input` event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextInputSnapshot {
    /// `InputEvent.data`; `None` is normal for deletion and some replacement input types.
    pub data: Option<String>,
    /// Current full textarea value after the browser edit.
    pub value: String,
    /// Current selection/caret in UTF-8 byte offsets when the DOM offsets are valid boundaries.
    pub selection: Option<TextSelection>,
    /// Browser input type, such as `insertText` or `deleteContentBackward`.
    pub input_type: String,
    /// Whether this input event belongs to an ongoing IME composition.
    pub is_composing: bool,
}

/// Detailed textarea notifications for applications that need deletion and selection changes.
#[derive(Debug, Clone, PartialEq)]
pub enum TextAreaEvent {
    Input(TextInputSnapshot),
    Composition(Event),
    Selection(TextSelection),
}

/// Converts a UTF-8 byte offset on a character boundary into a DOM UTF-16 code-unit offset.
/// Converts a UTF-8 byte offset into a UTF-16 code-unit offset.
///
/// ```
/// use rih_web::input::utf8_byte_offset_to_utf16;
///
/// assert_eq!(utf8_byte_offset_to_utf16("aé", 1), Some(1));
/// assert_eq!(utf8_byte_offset_to_utf16("aé", 3), Some(2));
/// ```
pub fn utf8_byte_offset_to_utf16(text: &str, byte_offset: usize) -> Option<u32> {
    if byte_offset > text.len() || !text.is_char_boundary(byte_offset) {
        return None;
    }
    text[..byte_offset].encode_utf16().count().try_into().ok()
}

/// Converts a DOM UTF-16 code-unit offset into a UTF-8 byte offset.
///
/// Returns `None` for offsets inside a surrogate pair or beyond the string.
/// Converts a UTF-16 code-unit offset into a UTF-8 byte offset.
///
/// ```
/// use rih_web::input::utf16_offset_to_utf8_byte;
///
/// assert_eq!(utf16_offset_to_utf8_byte("aé", 2), Some(3));
/// assert!(utf16_offset_to_utf8_byte("aé", 5).is_none());
/// ```
pub fn utf16_offset_to_utf8_byte(text: &str, utf16_offset: u32) -> Option<usize> {
    let mut units = 0u32;
    for (byte_offset, character) in text.char_indices() {
        if units == utf16_offset {
            return Some(byte_offset);
        }
        units = units.checked_add(character.len_utf16() as u32)?;
        if units > utf16_offset {
            return None;
        }
    }
    (units == utf16_offset).then_some(text.len())
}

/// Maps a committed browser input event, suppressing provisional IME updates.
///
/// ```
/// use rih_core::Event;
/// use rih_web::input::map_text_input;
///
/// assert_eq!(map_text_input(Some("abc".to_string()), false), Some(Event::TextInput("abc".to_string())));
/// assert!(map_text_input(Some("abc".to_string()), true).is_none());
/// ```
pub fn map_text_input(data: Option<String>, is_composing: bool) -> Option<Event> {
    if is_composing {
        return None;
    }
    data.map(Event::TextInput)
}

/// Maps a browser composition phase into the core preedit event.
///
/// Commit text is delivered separately by the corresponding non-composing `input` event.
///
/// ```
/// use rih_core::Event;
/// use rih_web::input::map_composition_event;
///
/// assert_eq!(map_composition_event("compositionstart", None), Some(Event::ImePreedit(String::new())));
/// assert_eq!(map_composition_event("compositionupdate", Some("ka".to_string())), Some(Event::ImePreedit("ka".to_string())));
/// assert_eq!(map_composition_event("compositionend", Some("ka".to_string())), Some(Event::ImePreedit(String::new())));
/// assert!(map_composition_event("unknown", None).is_none());
/// ```
pub fn map_composition_event(event_type: &str, data: Option<String>) -> Option<Event> {
    match event_type {
        "compositionstart" => Some(Event::ImePreedit(String::new())),
        "compositionupdate" => Some(Event::ImePreedit(data.unwrap_or_default())),
        "compositionend" => Some(Event::ImePreedit(String::new())),
        _ => None,
    }
}

/// Converts DOM modifier flags to the common event representation.
/// Maps browser modifier-key booleans into RIH [`Modifiers`].
///
/// ```
/// use rih_web::input::map_modifiers;
///
/// let modifiers = map_modifiers(true, false, true, false);
/// assert!(modifiers.shift);
/// assert!(modifiers.alt);
/// assert!(!modifiers.ctrl);
/// ```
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
/// Pass the logical size used to lay out the RIH frame, such as
/// [`crate::WebSurface::logical_size`].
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

/// Reads the textarea's current selection and converts it to UTF-8 byte offsets.
#[cfg(target_arch = "wasm32")]
pub fn textarea_selection(
    textarea: &web_sys::HtmlTextAreaElement,
) -> Result<TextSelection, wasm_bindgen::JsValue> {
    let value = textarea.value();
    let start = textarea.selection_start()?.unwrap_or(0);
    let end = textarea.selection_end()?.unwrap_or(start);
    let start = utf16_offset_to_utf8_byte(&value, start).ok_or_else(|| {
        wasm_bindgen::JsValue::from_str("textarea selection is not on a UTF-8 boundary")
    })?;
    let end = utf16_offset_to_utf8_byte(&value, end).ok_or_else(|| {
        wasm_bindgen::JsValue::from_str("textarea selection is not on a UTF-8 boundary")
    })?;
    let direction = textarea.selection_direction()?.unwrap_or_default();
    Ok(if direction == "backward" {
        TextSelection {
            anchor: end,
            focus: start,
        }
    } else {
        TextSelection {
            anchor: start,
            focus: end,
        }
    })
}

/// Synchronizes browser text-control content, UTF-8-indexed selection, and focus state.
///
/// The textarea selection is updated only when it differs, avoiding needless caret resets. Focus
/// is moved only when required; requesting blur never steals focus from another element.
#[cfg(target_arch = "wasm32")]
pub fn sync_textarea_state(
    textarea: &web_sys::HtmlTextAreaElement,
    value: &str,
    selection: TextSelection,
    focused: bool,
) -> Result<(), wasm_bindgen::JsValue> {
    use wasm_bindgen::JsCast;

    let anchor = utf8_byte_offset_to_utf16(value, selection.anchor).ok_or_else(|| {
        wasm_bindgen::JsValue::from_str("selection anchor is not a UTF-8 boundary")
    })?;
    let focus = utf8_byte_offset_to_utf16(value, selection.focus).ok_or_else(|| {
        wasm_bindgen::JsValue::from_str("selection focus is not a UTF-8 boundary")
    })?;
    let (start, end, direction) = if anchor == focus {
        (anchor, focus, "none")
    } else if anchor < focus {
        (anchor, focus, "forward")
    } else {
        (focus, anchor, "backward")
    };

    if textarea.value() != value {
        textarea.set_value(value);
    }

    let document = textarea
        .owner_document()
        .ok_or_else(|| wasm_bindgen::JsValue::from_str("textarea has no owner document"))?;
    let textarea_node: &web_sys::Node = textarea.unchecked_ref();
    let is_active = document
        .active_element()
        .is_some_and(|active| active.is_same_node(Some(textarea_node)));
    if focused && !is_active {
        textarea.focus()?;
    }

    let current_start = textarea.selection_start()?.unwrap_or(0);
    let current_end = textarea.selection_end()?.unwrap_or(current_start);
    let current_direction = textarea.selection_direction()?.unwrap_or_default();
    if (current_start, current_end, current_direction.as_str()) != (start, end, direction) {
        textarea.set_selection_range_with_direction(start, end, direction)?;
    }

    if !focused && is_active {
        textarea.blur()?;
    }
    Ok(())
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

#[cfg(target_arch = "wasm32")]
type TextAreaCallback = std::rc::Rc<std::cell::RefCell<Box<dyn FnMut(TextAreaEvent)>>>;

/// Configures browser-default handling for canvas input.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CanvasInputOptions {
    /// Calls `prevent_default` for cancelable wheel events on the canvas. Defaults to `false` so
    /// embedding pages retain native scrolling unless they explicitly opt out.
    pub prevent_default_on_wheel: bool,
}

/// Owns a canvas's browser event handlers and removes them when dropped.
///
/// The canvas must be focusable (normally with `tabindex="0"`) to receive keyboard events. Pointer
/// capture is acquired on down and released on up/cancel; page-level focus management remains the
/// embedding application's responsibility. Wheel defaults are preserved unless configured
/// otherwise.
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
        Self::attach_with_options(
            canvas,
            logical_size,
            CanvasInputOptions::default(),
            on_event,
        )
    }

    /// Installs canvas listeners with explicit browser-default behavior.
    pub fn attach_with_options<F>(
        canvas: &web_sys::HtmlCanvasElement,
        logical_size: (f64, f64),
        options: CanvasInputOptions,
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
                    if event_name == "wheel"
                        && options.prevent_default_on_wheel
                        && event.cancelable()
                    {
                        event.prevent_default();
                    }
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
            let listener_options = web_sys::AddEventListenerOptions::new();
            listener_options.set_passive(false);
            if let Err(error) = target
                .add_event_listener_with_callback_and_add_event_listener_options(
                    event_name,
                    closure.as_ref().unchecked_ref(),
                    &listener_options,
                )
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

/// Owns resize and window-resize observers for a canvas.
///
/// The callback receives CSS width, CSS height, and current device-pixel ratio. A `ResizeObserver`
/// tracks layout changes; the window `resize` event catches common DPR changes. Call
/// [`Self::refresh`]
/// after a `matchMedia` resolution change for browsers that do not emit a window resize on DPR
/// changes. Repeated identical measurements are coalesced. Dropping this value disconnects both
/// observers.
#[cfg(target_arch = "wasm32")]
pub struct CanvasResizeObserver {
    observer: web_sys::ResizeObserver,
    window: web_sys::EventTarget,
    observer_callback:
        wasm_bindgen::closure::Closure<dyn FnMut(js_sys::Array, web_sys::ResizeObserver)>,
    window_callback: wasm_bindgen::closure::Closure<dyn FnMut(web_sys::Event)>,
    notify: std::rc::Rc<dyn Fn()>,
}

#[cfg(target_arch = "wasm32")]
impl CanvasResizeObserver {
    /// Starts observing the canvas content box and browser window dimensions.
    pub fn attach<F>(
        canvas: &web_sys::HtmlCanvasElement,
        on_resize: F,
    ) -> Result<Self, wasm_bindgen::JsValue>
    where
        F: FnMut(f64, f64, f64) + 'static,
    {
        use std::{cell::Cell, cell::RefCell, rc::Rc};
        use wasm_bindgen::{closure::Closure, JsCast};

        let window = web_sys::window()
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("window is unavailable"))?;
        let target: web_sys::EventTarget = window.clone().unchecked_into();
        let canvas = canvas.clone();
        let last = Rc::new(Cell::new(None::<(f64, f64, f64)>));
        let callback = Rc::new(RefCell::new(
            Box::new(on_resize) as Box<dyn FnMut(f64, f64, f64)>
        ));
        let notify: Rc<dyn Fn()> = {
            let canvas = canvas.clone();
            let last = Rc::clone(&last);
            let callback = Rc::clone(&callback);
            Rc::new(move || {
                let Some(window) = web_sys::window() else {
                    return;
                };
                let rect = canvas.get_bounding_client_rect();
                let metrics = (rect.width(), rect.height(), window.device_pixel_ratio());
                if !metrics.0.is_finite()
                    || !metrics.1.is_finite()
                    || !metrics.2.is_finite()
                    || metrics.0 < 0.0
                    || metrics.1 < 0.0
                    || metrics.2 <= 0.0
                    || last.get() == Some(metrics)
                {
                    return;
                }
                last.set(Some(metrics));
                (callback.borrow_mut())(metrics.0, metrics.1, metrics.2);
            })
        };

        let observer_notify = Rc::clone(&notify);
        let observer_callback =
            Closure::<dyn FnMut(js_sys::Array, web_sys::ResizeObserver)>::new(move |_, _| {
                observer_notify()
            });
        let observer = web_sys::ResizeObserver::new(observer_callback.as_ref().unchecked_ref())?;
        let element: &web_sys::Element = canvas.unchecked_ref();
        observer.observe(element);

        let window_notify = Rc::clone(&notify);
        let window_callback = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| window_notify());
        if let Err(error) = target
            .add_event_listener_with_callback("resize", window_callback.as_ref().unchecked_ref())
        {
            observer.disconnect();
            return Err(error);
        }
        notify();

        Ok(Self {
            observer,
            window: target,
            observer_callback,
            window_callback,
            notify,
        })
    }

    /// Re-reads canvas CSS dimensions and DPR, useful after a resolution media-query change.
    pub fn refresh(&self) {
        (self.notify)();
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for CanvasResizeObserver {
    fn drop(&mut self) {
        use wasm_bindgen::JsCast;

        self.observer.disconnect();
        let _ = self.window.remove_event_listener_with_callback(
            "resize",
            self.window_callback.as_ref().unchecked_ref(),
        );
        let _ = &self.observer_callback;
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
    selection_handler: Option<(web_sys::EventTarget, DomListener)>,
}

#[cfg(target_arch = "wasm32")]
impl TextInputListeners {
    /// Installs committed-input and composition listeners on the supplied textarea.
    ///
    /// This compatibility adapter emits text only when the browser provides non-empty insertion
    /// data. Use [`Self::attach_detailed`] to observe deletions, full-value snapshots, and
    /// selection.
    pub fn attach<F>(
        textarea: &web_sys::HtmlTextAreaElement,
        mut on_event: F,
    ) -> Result<Self, wasm_bindgen::JsValue>
    where
        F: FnMut(Event) + 'static,
    {
        Self::attach_detailed(textarea, move |event| match event {
            TextAreaEvent::Input(snapshot) => {
                if let Some(event) = map_text_input(snapshot.data, snapshot.is_composing) {
                    on_event(event);
                }
            }
            TextAreaEvent::Composition(event) => on_event(event),
            TextAreaEvent::Selection(_) => {}
        })
    }

    /// Installs listeners that report full textarea input snapshots and selection changes.
    ///
    /// Use this variant when deletions or input types with `InputEvent.data == None` must be
    /// synchronized with the widget. The snapshot includes the post-edit value and UTF-8 selection;
    /// while the textarea is active, document `selectionchange` events report caret-only moves.
    pub fn attach_detailed<F>(
        textarea: &web_sys::HtmlTextAreaElement,
        on_event: F,
    ) -> Result<Self, wasm_bindgen::JsValue>
    where
        F: FnMut(TextAreaEvent) + 'static,
    {
        use std::{
            cell::{Cell, RefCell},
            rc::Rc,
        };
        use wasm_bindgen::{closure::Closure, JsCast};

        let target: web_sys::EventTarget = textarea.clone().unchecked_into();
        let on_event: TextAreaCallback = Rc::new(RefCell::new(Box::new(on_event)));
        let last_selection = Rc::new(Cell::new(textarea_selection(textarea).ok()));
        let event_names = [
            "input",
            "compositionstart",
            "compositionupdate",
            "compositionend",
            "select",
        ];
        let mut handlers: Vec<DomListener> = Vec::with_capacity(event_names.len());

        for event_name in event_names {
            let callback = Rc::clone(&on_event);
            let last_selection = Rc::clone(&last_selection);
            let textarea = textarea.clone();
            let closure =
                Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
                    let translated = match event_name {
                        "input" => event.dyn_ref::<web_sys::InputEvent>().map(|input| {
                            let selection = textarea_selection(&textarea).ok();
                            if let Some(selection) = selection {
                                last_selection.set(Some(selection));
                            }
                            TextAreaEvent::Input(TextInputSnapshot {
                                data: input.data(),
                                value: textarea.value(),
                                selection,
                                input_type: input.input_type(),
                                is_composing: input.is_composing(),
                            })
                        }),
                        "compositionstart" | "compositionupdate" | "compositionend" => event
                            .dyn_ref::<web_sys::CompositionEvent>()
                            .and_then(composition_event_to_rih)
                            .map(TextAreaEvent::Composition),
                        "select" => textarea_selection(&textarea).ok().and_then(|selection| {
                            (last_selection.replace(Some(selection)) != Some(selection))
                                .then_some(TextAreaEvent::Selection(selection))
                        }),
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

        let selection_handler = if let Some(document) = textarea.owner_document() {
            let document_target: web_sys::EventTarget = document.clone().unchecked_into();
            let callback = Rc::clone(&on_event);
            let last_selection = Rc::clone(&last_selection);
            let textarea = textarea.clone();
            let closure = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
                let textarea_node: &web_sys::Node = textarea.unchecked_ref();
                let is_active = document
                    .active_element()
                    .is_some_and(|active| active.is_same_node(Some(textarea_node)));
                if !is_active {
                    return;
                }
                let Ok(selection) = textarea_selection(&textarea) else {
                    return;
                };
                if last_selection.replace(Some(selection)) != Some(selection) {
                    (callback.borrow_mut())(TextAreaEvent::Selection(selection));
                }
            });
            if let Err(error) = document_target.add_event_listener_with_callback(
                "selectionchange",
                closure.as_ref().unchecked_ref(),
            ) {
                for (registered_name, registered) in &handlers {
                    let _ = target.remove_event_listener_with_callback(
                        registered_name,
                        registered.as_ref().unchecked_ref(),
                    );
                }
                return Err(error);
            }
            Some((document_target, ("selectionchange", closure)))
        } else {
            None
        };

        Ok(Self {
            target,
            handlers,
            selection_handler,
        })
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
        if let Some((target, (event_name, handler))) = &self.selection_handler {
            let _ = target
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
    fn converts_utf8_selection_offsets_to_and_from_dom_utf16() {
        let text = "A🌏e\u{301}Z";
        assert_eq!(utf8_byte_offset_to_utf16(text, 0), Some(0));
        assert_eq!(utf8_byte_offset_to_utf16(text, 1), Some(1));
        assert_eq!(utf8_byte_offset_to_utf16(text, 5), Some(3));
        assert_eq!(utf8_byte_offset_to_utf16(text, text.len()), Some(6));
        assert_eq!(utf8_byte_offset_to_utf16(text, 2), None);
        assert_eq!(utf8_byte_offset_to_utf16(text, text.len() + 1), None);

        assert_eq!(utf16_offset_to_utf8_byte(text, 0), Some(0));
        assert_eq!(utf16_offset_to_utf8_byte(text, 3), Some(5));
        assert_eq!(utf16_offset_to_utf8_byte(text, 6), Some(text.len()));
        assert_eq!(utf16_offset_to_utf8_byte(text, 2), None);
        assert_eq!(utf16_offset_to_utf8_byte(text, 7), None);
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

    #[test]
    fn ime_composition_maps_to_preedit_and_commits_separately() {
        assert_eq!(
            map_composition_event("compositionstart", None),
            Some(Event::ImePreedit(String::new()))
        );
        assert_eq!(
            map_composition_event("compositionupdate", Some("ka".to_string())),
            Some(Event::ImePreedit("ka".to_string()))
        );
        assert_eq!(
            map_composition_event("compositionend", Some("ka".to_string())),
            Some(Event::ImePreedit(String::new()))
        );
        assert!(map_text_input(Some("ka".to_string()), true).is_none());
        assert_eq!(
            map_text_input(Some("ka".to_string()), false),
            Some(Event::TextInput("ka".to_string()))
        );
    }
}

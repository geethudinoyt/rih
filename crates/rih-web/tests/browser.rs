#![cfg(target_arch = "wasm32")]

use std::{cell::RefCell, rc::Rc};

use rih_core::{Color, Event, Rect};
use rih_render::{BorderRadius, Brush, DisplayList, DrawCommand};
use rih_web::{
    input::{
        sync_textarea_state, textarea_selection, CanvasInputListeners, CanvasInputOptions,
        CanvasResizeObserver, TextAreaEvent, TextInputListeners, TextSelection,
    },
    WebSurface,
};
use wasm_bindgen::JsCast;
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{
    CanvasRenderingContext2d, CompositionEvent, CompositionEventInit, HtmlCanvasElement,
    HtmlElement, HtmlTextAreaElement, ImageData, InputEvent, InputEventInit, KeyboardEvent,
    KeyboardEventInit, PointerEvent, PointerEventInit, WheelEvent, WheelEventInit,
};

wasm_bindgen_test_configure!(run_in_browser);

fn document() -> web_sys::Document {
    web_sys::window().unwrap().document().unwrap()
}

fn canvas() -> HtmlCanvasElement {
    let canvas: HtmlCanvasElement = document()
        .create_element("canvas")
        .unwrap()
        .dyn_into()
        .unwrap();
    canvas.set_width(16);
    canvas.set_height(12);
    let element: &HtmlElement = canvas.unchecked_ref();
    element.style().set_property("width", "16px").unwrap();
    element.style().set_property("height", "12px").unwrap();
    document().body().unwrap().append_child(&canvas).unwrap();
    canvas
}

fn context(canvas: &HtmlCanvasElement) -> CanvasRenderingContext2d {
    canvas
        .get_context("2d")
        .unwrap()
        .unwrap()
        .dyn_into()
        .unwrap()
}

fn solid_rect(color: Color, rect: Rect) -> DisplayList {
    let mut list = DisplayList::new();
    list.push(DrawCommand::FillRect {
        rect,
        brush: Brush::Solid(color),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    list
}

#[wasm_bindgen_test]
fn browser_canvas_receives_device_scaled_software_frames() {
    let canvas = canvas();
    let context = context(&canvas);
    let mut surface = WebSurface::new();
    surface.resize_for_canvas(&canvas, 2.0).unwrap();
    assert_eq!(
        (surface.framebuffer().width, surface.framebuffer().height),
        (32, 24)
    );

    surface.submit(&solid_rect(
        Color::from_hex(0x12_34_56),
        Rect::new(2.0, 2.0, 4.0, 3.0),
    ));
    surface.present(&context, &canvas).unwrap();
    assert_eq!((canvas.width(), canvas.height()), (32, 24));

    let pixel: ImageData = context.get_image_data(5.0, 5.0, 1.0, 1.0).unwrap();
    let wasm_bindgen::Clamped(rgba) = pixel.data();
    assert_eq!(rgba, [0x12, 0x34, 0x56, 255]);

    document().body().unwrap().remove_child(&canvas).unwrap();
}

#[wasm_bindgen_test]
fn canvas_pointer_wheel_keyboard_and_listener_drop_reach_rih_events() {
    let canvas = canvas();
    canvas.set_attribute("tabindex", "0").unwrap();
    let rect = canvas.get_bounding_client_rect();
    let events = Rc::new(RefCell::new(Vec::<Event>::new()));
    let received = Rc::clone(&events);
    let listeners = CanvasInputListeners::attach(&canvas, (16.0, 12.0), move |event| {
        received.borrow_mut().push(event);
    })
    .unwrap();

    let pointer_init = PointerEventInit::new();
    pointer_init.set_bubbles(true);
    pointer_init.set_pointer_id(42);
    pointer_init.set_pointer_type("mouse");
    pointer_init.set_button(0);
    pointer_init.set_client_x(rect.x().round() as i32 + 4);
    pointer_init.set_client_y(rect.y().round() as i32 + 3);
    let pointer = PointerEvent::new_with_event_init_dict("pointerdown", &pointer_init).unwrap();
    canvas.dispatch_event(&pointer).unwrap();

    let wheel_init = WheelEventInit::new();
    wheel_init.set_bubbles(true);
    wheel_init.set_delta_x(2.0);
    wheel_init.set_delta_y(-3.0);
    wheel_init.set_delta_mode(0);
    wheel_init.set_cancelable(true);
    let wheel = WheelEvent::new_with_event_init_dict("wheel", &wheel_init).unwrap();
    canvas.dispatch_event(&wheel).unwrap();
    assert!(!wheel.default_prevented());

    let key_init = KeyboardEventInit::new();
    key_init.set_bubbles(true);
    key_init.set_key("ArrowLeft");
    key_init.set_repeat(true);
    let key = KeyboardEvent::new_with_keyboard_event_init_dict("keydown", &key_init).unwrap();
    canvas.dispatch_event(&key).unwrap();

    let recorded = events.borrow();
    assert!(matches!(recorded.first(), Some(Event::PointerDown(pointer)) if pointer.id == 42));
    assert!(
        matches!(recorded.get(1), Some(Event::Scroll { delta_x, delta_y }) if *delta_x == 2.0 && *delta_y == -3.0)
    );
    assert!(
        matches!(recorded.get(2), Some(Event::Key(key)) if key.key == "ArrowLeft" && key.repeat)
    );
    drop(recorded);

    for event_type in ["focusin", "focusout"] {
        canvas
            .dispatch_event(&web_sys::Event::new(event_type).unwrap())
            .unwrap();
    }
    for event_type in ["pointerup", "pointercancel"] {
        let end = PointerEvent::new_with_event_init_dict(event_type, &pointer_init).unwrap();
        canvas.dispatch_event(&end).unwrap();
    }
    assert!(events.borrow().contains(&Event::FocusChanged(true)));
    assert!(events.borrow().contains(&Event::FocusChanged(false)));
    assert!(events
        .borrow()
        .iter()
        .any(|event| matches!(event, Event::PointerUp(pointer) if pointer.id == 42)));
    assert!(events
        .borrow()
        .iter()
        .any(|event| matches!(event, Event::PointerCancel(pointer) if pointer.id == 42)));

    let event_count = events.borrow().len();
    drop(listeners);
    let keyup = KeyboardEvent::new("keyup").unwrap();
    canvas.dispatch_event(&keyup).unwrap();
    assert_eq!(events.borrow().len(), event_count);

    let prevent_default_listener = CanvasInputListeners::attach_with_options(
        &canvas,
        (16.0, 12.0),
        CanvasInputOptions {
            prevent_default_on_wheel: true,
        },
        |_| {},
    )
    .unwrap();
    let prevented_wheel = WheelEvent::new_with_event_init_dict("wheel", &wheel_init).unwrap();
    canvas.dispatch_event(&prevented_wheel).unwrap();
    assert!(prevented_wheel.default_prevented());
    drop(prevent_default_listener);

    document().body().unwrap().remove_child(&canvas).unwrap();
}

#[wasm_bindgen_test]
fn canvas_resize_observer_reports_size_dpr_and_detaches_on_drop() {
    let canvas = canvas();
    let measurements = Rc::new(RefCell::new(Vec::<(f64, f64, f64)>::new()));
    let received = Rc::clone(&measurements);
    let observer = CanvasResizeObserver::attach(&canvas, move |width, height, dpr| {
        received.borrow_mut().push((width, height, dpr));
    })
    .unwrap();
    assert_eq!(measurements.borrow().len(), 1);
    assert_eq!(measurements.borrow()[0].0, 16.0);
    assert_eq!(measurements.borrow()[0].1, 12.0);
    assert!(measurements.borrow()[0].2.is_finite());

    canvas.style().set_property("width", "24px").unwrap();
    observer.refresh();
    assert_eq!(measurements.borrow().len(), 2);
    assert_eq!(measurements.borrow()[1].0, 24.0);
    observer.refresh();
    assert_eq!(measurements.borrow().len(), 2);

    drop(observer);
    let resize = web_sys::Event::new("resize").unwrap();
    web_sys::window().unwrap().dispatch_event(&resize).unwrap();
    assert_eq!(measurements.borrow().len(), 2);
    document().body().unwrap().remove_child(&canvas).unwrap();
}

#[wasm_bindgen_test(async)]
async fn canvas_resize_observer_notifies_after_css_layout_changes() {
    let canvas = canvas();
    let measurements = Rc::new(RefCell::new(Vec::<(f64, f64, f64)>::new()));
    let received = Rc::clone(&measurements);
    let observer = CanvasResizeObserver::attach(&canvas, move |width, height, dpr| {
        received.borrow_mut().push((width, height, dpr));
    })
    .unwrap();
    canvas.style().set_property("width", "31px").unwrap();

    let timer = js_sys::Promise::new(&mut |resolve, _reject| {
        web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 100)
            .unwrap();
    });
    wasm_bindgen_futures::JsFuture::from(timer).await.unwrap();

    assert!(measurements
        .borrow()
        .iter()
        .any(|measurement| measurement.0 == 31.0));
    drop(observer);
    document().body().unwrap().remove_child(&canvas).unwrap();
}

#[wasm_bindgen_test]
fn textarea_sync_roundtrips_unicode_selection_and_focus() {
    let textarea: HtmlTextAreaElement = document()
        .create_element("textarea")
        .unwrap()
        .dyn_into()
        .unwrap();
    document().body().unwrap().append_child(&textarea).unwrap();

    textarea.set_value("before");
    assert!(sync_textarea_state(
        &textarea,
        "A🌏",
        TextSelection {
            anchor: 2,
            focus: 2
        },
        true,
    )
    .is_err());
    assert_eq!(textarea.value(), "before");

    let value = "A🌏e\u{301}Z";
    let selection = TextSelection {
        anchor: 5,
        focus: 1,
    };
    sync_textarea_state(&textarea, value, selection, true).unwrap();
    assert_eq!(textarea.value(), value);
    assert_eq!(textarea.selection_start().unwrap(), Some(1));
    assert_eq!(textarea.selection_end().unwrap(), Some(3));
    assert_eq!(
        textarea.selection_direction().unwrap().as_deref(),
        Some("backward")
    );
    assert_eq!(textarea_selection(&textarea).unwrap(), selection);
    assert!(document()
        .active_element()
        .is_some_and(|active| active.is_same_node(Some(textarea.unchecked_ref()))));

    sync_textarea_state(
        &textarea,
        value,
        TextSelection {
            anchor: value.len(),
            focus: value.len(),
        },
        false,
    )
    .unwrap();
    assert_eq!(textarea.selection_start().unwrap(), Some(6));
    assert_eq!(textarea.selection_end().unwrap(), Some(6));
    assert!(!document()
        .active_element()
        .is_some_and(|active| active.is_same_node(Some(textarea.unchecked_ref()))));

    document().body().unwrap().remove_child(&textarea).unwrap();
}

#[wasm_bindgen_test]
fn detailed_textarea_listener_reports_deletions_and_selection_snapshots() {
    let textarea: HtmlTextAreaElement = document()
        .create_element("textarea")
        .unwrap()
        .dyn_into()
        .unwrap();
    textarea.set_value("ab");
    document().body().unwrap().append_child(&textarea).unwrap();

    let events = Rc::new(RefCell::new(Vec::<TextAreaEvent>::new()));
    let received = Rc::clone(&events);
    let listeners = TextInputListeners::attach_detailed(&textarea, move |event| {
        received.borrow_mut().push(event);
    })
    .unwrap();

    textarea.set_value("a");
    textarea.set_selection_range(1, 1).unwrap();
    let delete_init = InputEventInit::new();
    delete_init.set_bubbles(true);
    delete_init.set_data(None);
    delete_init.set_input_type("deleteContentBackward");
    delete_init.set_is_composing(false);
    let delete = InputEvent::new_with_event_init_dict("input", &delete_init).unwrap();
    textarea.dispatch_event(&delete).unwrap();
    assert!(
        matches!(events.borrow().first(), Some(TextAreaEvent::Input(snapshot))
        if snapshot.data.is_none()
            && snapshot.value == "a"
            && snapshot.selection == Some(TextSelection { anchor: 1, focus: 1 })
            && snapshot.input_type == "deleteContentBackward")
    );

    textarea.set_value("A🌏");
    textarea
        .set_selection_range_with_direction(1, 3, "backward")
        .unwrap();
    textarea
        .dispatch_event(&web_sys::Event::new("select").unwrap())
        .unwrap();
    assert_eq!(
        events.borrow().last(),
        Some(&TextAreaEvent::Selection(TextSelection {
            anchor: 5,
            focus: 1,
        }))
    );

    drop(listeners);
    document().body().unwrap().remove_child(&textarea).unwrap();
}

#[wasm_bindgen_test]
fn ime_cancellation_clears_preedit_and_commit_input_is_emitted_once() {
    let textarea: HtmlTextAreaElement = document()
        .create_element("textarea")
        .unwrap()
        .dyn_into()
        .unwrap();
    document().body().unwrap().append_child(&textarea).unwrap();

    let events = Rc::new(RefCell::new(Vec::<Event>::new()));
    let received = Rc::clone(&events);
    let listeners = TextInputListeners::attach(&textarea, move |event| {
        received.borrow_mut().push(event);
    })
    .unwrap();

    let composition = |event_type: &str, data: &str| {
        let init = CompositionEventInit::new();
        init.set_bubbles(true);
        init.set_data(data);
        CompositionEvent::new_with_event_init_dict(event_type, &init).unwrap()
    };
    let provisional_input = |text: &str, is_composing: bool| {
        let init = InputEventInit::new();
        init.set_bubbles(true);
        init.set_data(Some(text));
        init.set_is_composing(is_composing);
        InputEvent::new_with_event_init_dict("input", &init).unwrap()
    };

    // An IME cancellation ends composition without a committed input event.
    textarea
        .dispatch_event(&composition("compositionstart", ""))
        .unwrap();
    textarea
        .dispatch_event(&composition("compositionupdate", "候補"))
        .unwrap();
    textarea
        .dispatch_event(&provisional_input("候補", true))
        .unwrap();
    textarea
        .dispatch_event(&composition("compositionend", ""))
        .unwrap();
    assert_eq!(
        *events.borrow(),
        [
            Event::ImePreedit(String::new()),
            Event::ImePreedit("候補".to_owned()),
            Event::ImePreedit(String::new()),
        ]
    );

    // compositionend may carry the candidate text, but only the subsequent non-composing input
    // commits it. This prevents the adapter itself from committing the same composition twice.
    textarea
        .dispatch_event(&composition("compositionstart", ""))
        .unwrap();
    textarea
        .dispatch_event(&composition("compositionupdate", "漢字"))
        .unwrap();
    textarea
        .dispatch_event(&provisional_input("漢字", true))
        .unwrap();
    textarea
        .dispatch_event(&composition("compositionend", "漢字"))
        .unwrap();
    assert_eq!(
        events
            .borrow()
            .iter()
            .filter(|event| matches!(event, Event::TextInput(_)))
            .count(),
        0
    );
    textarea
        .dispatch_event(&provisional_input("漢字", false))
        .unwrap();
    assert_eq!(
        events
            .borrow()
            .iter()
            .filter(|event| matches!(event, Event::TextInput(text) if text == "漢字"))
            .count(),
        1
    );

    drop(listeners);
    document().body().unwrap().remove_child(&textarea).unwrap();
}

#[wasm_bindgen_test]
fn repeated_canvas_and_textarea_listener_attach_drop_cycles_do_not_leak_callbacks() {
    let canvas = canvas();
    let textarea: HtmlTextAreaElement = document()
        .create_element("textarea")
        .unwrap()
        .dyn_into()
        .unwrap();
    document().body().unwrap().append_child(&textarea).unwrap();
    let canvas_calls = Rc::new(RefCell::new(0usize));
    let textarea_calls = Rc::new(RefCell::new(0usize));

    for expected in 1..=32 {
        let calls = Rc::clone(&canvas_calls);
        let canvas_listeners =
            CanvasInputListeners::attach(&canvas, (16.0, 12.0), move |_| *calls.borrow_mut() += 1)
                .unwrap();
        canvas
            .dispatch_event(&KeyboardEvent::new("keyup").unwrap())
            .unwrap();
        assert_eq!(*canvas_calls.borrow(), expected);
        drop(canvas_listeners);
        canvas
            .dispatch_event(&KeyboardEvent::new("keyup").unwrap())
            .unwrap();
        assert_eq!(*canvas_calls.borrow(), expected);

        let calls = Rc::clone(&textarea_calls);
        let text_listeners =
            TextInputListeners::attach(&textarea, move |_| *calls.borrow_mut() += 1).unwrap();
        let init = InputEventInit::new();
        init.set_data(Some("x"));
        let input = InputEvent::new_with_event_init_dict("input", &init).unwrap();
        textarea.dispatch_event(&input).unwrap();
        assert_eq!(*textarea_calls.borrow(), expected);
        drop(text_listeners);
        textarea.dispatch_event(&input).unwrap();
        assert_eq!(*textarea_calls.borrow(), expected);
    }

    document().body().unwrap().remove_child(&canvas).unwrap();
    document().body().unwrap().remove_child(&textarea).unwrap();
}

#[wasm_bindgen_test]
fn textarea_input_listener_delivers_text_and_ime_preedit_transitions() {
    let textarea: HtmlTextAreaElement = document()
        .create_element("textarea")
        .unwrap()
        .dyn_into()
        .unwrap();
    document().body().unwrap().append_child(&textarea).unwrap();

    let events = Rc::new(RefCell::new(Vec::<Event>::new()));
    let received = Rc::clone(&events);
    let listeners = TextInputListeners::attach(&textarea, move |event| {
        received.borrow_mut().push(event);
    })
    .unwrap();

    let composition_init = CompositionEventInit::new();
    composition_init.set_bubbles(true);
    composition_init.set_data("かな");
    let start =
        CompositionEvent::new_with_event_init_dict("compositionstart", &composition_init).unwrap();
    textarea.dispatch_event(&start).unwrap();
    let update =
        CompositionEvent::new_with_event_init_dict("compositionupdate", &composition_init).unwrap();
    textarea.dispatch_event(&update).unwrap();

    let composing_input_init = InputEventInit::new();
    composing_input_init.set_bubbles(true);
    composing_input_init.set_data(Some("かな"));
    composing_input_init.set_is_composing(true);
    let composing_input =
        InputEvent::new_with_event_init_dict("input", &composing_input_init).unwrap();
    textarea.dispatch_event(&composing_input).unwrap();

    let end =
        CompositionEvent::new_with_event_init_dict("compositionend", &composition_init).unwrap();
    textarea.dispatch_event(&end).unwrap();
    let committed_init = InputEventInit::new();
    committed_init.set_bubbles(true);
    committed_init.set_data(Some("仮名"));
    committed_init.set_is_composing(false);
    let committed = InputEvent::new_with_event_init_dict("input", &committed_init).unwrap();
    textarea.dispatch_event(&committed).unwrap();

    assert_eq!(
        *events.borrow(),
        [
            Event::ImePreedit(String::new()),
            Event::ImePreedit("かな".to_owned()),
            Event::ImePreedit(String::new()),
            Event::TextInput("仮名".to_owned()),
        ]
    );
    drop(listeners);
    document().body().unwrap().remove_child(&textarea).unwrap();
}

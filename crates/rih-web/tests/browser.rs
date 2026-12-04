#![cfg(target_arch = "wasm32")]

use std::{cell::RefCell, rc::Rc};

use rih_core::{Color, Event, Rect};
use rih_render::{BorderRadius, Brush, DisplayList, DrawCommand};
use rih_web::{input::CanvasInputListeners, input::TextInputListeners, WebSurface};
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
    let wheel = WheelEvent::new_with_event_init_dict("wheel", &wheel_init).unwrap();
    canvas.dispatch_event(&wheel).unwrap();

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

    let event_count = events.borrow().len();
    drop(listeners);
    let keyup = KeyboardEvent::new("keyup").unwrap();
    canvas.dispatch_event(&keyup).unwrap();
    assert_eq!(events.borrow().len(), event_count);

    document().body().unwrap().remove_child(&canvas).unwrap();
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

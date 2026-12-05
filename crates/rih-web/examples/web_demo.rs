#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

#[cfg(target_arch = "wasm32")]
use std::{cell::RefCell, rc::Rc};

#[cfg(target_arch = "wasm32")]
use rih_core::{Color, Event, Rect};
#[cfg(target_arch = "wasm32")]
use rih_render::{BorderRadius, Brush, DisplayList, DrawCommand};
#[cfg(target_arch = "wasm32")]
use rih_web::{
    input::{CanvasInputListeners, CanvasResizeObserver},
    WebSurface,
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::{prelude::*, JsCast};
#[cfg(target_arch = "wasm32")]
use web_sys::{CanvasRenderingContext2d, HtmlCanvasElement};

#[cfg(target_arch = "wasm32")]
struct DemoLifetime {
    _resize_observer: CanvasResizeObserver,
    _input_listeners: Rc<RefCell<Option<CanvasInputListeners>>>,
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static DEMO: RefCell<Option<DemoLifetime>> = const { RefCell::new(None) };
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
pub fn start() -> Result<(), JsValue> {
    let window = web_sys::window().ok_or_else(|| JsValue::from_str("window unavailable"))?;
    let document = window
        .document()
        .ok_or_else(|| JsValue::from_str("document unavailable"))?;
    let canvas: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
    canvas.set_attribute("class", "rih-canvas")?;
    canvas.set_attribute("tabindex", "0")?;
    document
        .get_element_by_id("rih-root")
        .ok_or_else(|| JsValue::from_str("demo mount point is missing"))?
        .append_child(&canvas)?;

    let context: CanvasRenderingContext2d = canvas
        .get_context("2d")?
        .ok_or_else(|| JsValue::from_str("Canvas 2D is unavailable"))?
        .dyn_into()?;
    let surface = Rc::new(RefCell::new(WebSurface::new()));
    let mut display_list = DisplayList::new();
    display_list.push(DrawCommand::FillRect {
        rect: Rect::new(24.0, 24.0, 240.0, 120.0),
        brush: Brush::Solid(Color::from_hex(0x3B_82_F6)),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    let display_list = Rc::new(display_list);
    let input_listeners = Rc::new(RefCell::new(None::<CanvasInputListeners>));

    let resize_surface = {
        let canvas = canvas.clone();
        let context = context.clone();
        let surface = Rc::clone(&surface);
        let display_list = Rc::clone(&display_list);
        let input_listeners = Rc::clone(&input_listeners);
        move |dpr: f64| {
            let mut surface = surface.borrow_mut();
            if let Err(error) = surface.resize_for_canvas(&canvas, dpr) {
                web_sys::console::error_1(&JsValue::from_str(&error.to_string()));
                return;
            }
            if let Some(listeners) = input_listeners.borrow().as_ref() {
                listeners.set_logical_size(surface.logical_size());
            }
            surface.submit(&display_list);
            if let Err(error) = surface.present(&context, &canvas) {
                web_sys::console::error_1(&error);
            }
        }
    };

    let resize_observer = CanvasResizeObserver::attach(&canvas, {
        let resize_surface = resize_surface.clone();
        move |_width, _height, dpr| resize_surface(dpr)
    })?;
    *input_listeners.borrow_mut() = Some(CanvasInputListeners::attach(
        &canvas,
        surface.borrow().logical_size(),
        |event: Event| {
            web_sys::console::log_1(&JsValue::from_str(&format!("RIH event: {event:?}")))
        },
    )?);

    DEMO.with(|demo| {
        *demo.borrow_mut() = Some(DemoLifetime {
            _resize_observer: resize_observer,
            _input_listeners: input_listeners,
        });
    });
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}

#[cfg(target_arch = "wasm32")]
fn main() {}

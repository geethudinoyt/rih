#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

#[cfg(target_arch = "wasm32")]
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

#[cfg(target_arch = "wasm32")]
use rih_core::{Color, Event, Rect};
#[cfg(target_arch = "wasm32")]
use rih_render::{
    BorderRadius, Brush, DisplayList, DrawCommand, SemanticAction, SemanticNode, SemanticRole,
};
#[cfg(target_arch = "wasm32")]
use rih_web::{
    accessibility::AccessibilityDomBridge,
    input::{CanvasInputListeners, CanvasResizeObserver},
    WebSurface,
};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::{prelude::*, JsCast};
#[cfg(target_arch = "wasm32")]
use web_sys::{CanvasRenderingContext2d, Element, HtmlCanvasElement};

#[cfg(target_arch = "wasm32")]
struct DemoLifetime {
    _resize_observer: CanvasResizeObserver,
    _input_listeners: Rc<RefCell<Option<CanvasInputListeners>>>,
    _accessibility_bridge: AccessibilityDomBridge,
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static DEMO: RefCell<Option<DemoLifetime>> = const { RefCell::new(None) };
}

#[cfg(target_arch = "wasm32")]
fn demo_display_list(accent: Color) -> DisplayList {
    let mut display_list = DisplayList::new();
    display_list.push(DrawCommand::FillRect {
        rect: Rect::new(24.0, 24.0, 240.0, 120.0),
        brush: Brush::Solid(accent),
        radius: BorderRadius::ZERO,
        border: None,
        shadows: Vec::new(),
        backdrop: None,
    });
    display_list
}

#[cfg(target_arch = "wasm32")]
fn accessible_demo_tree() -> SemanticNode {
    let mut root = SemanticNode::new("demo", SemanticRole::Container, Rect::ZERO);
    let mut button = SemanticNode::new(
        "accent-toggle",
        SemanticRole::Button,
        Rect::new(24.0, 160.0, 200.0, 40.0),
    );
    button.label = Some("Change the card accent color".to_owned());
    button
        .actions
        .extend([SemanticAction::Click, SemanticAction::Focus]);

    let mut input = SemanticNode::new(
        "demo-text",
        SemanticRole::TextInput,
        Rect::new(24.0, 208.0, 240.0, 40.0),
    );
    input.label = Some("Demo text entry".to_owned());
    input.value = Some(String::new());
    input
        .actions
        .extend([SemanticAction::Focus, SemanticAction::SetValue]);

    root.children.extend([button, input]);
    root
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
    canvas.set_attribute("aria-label", "RIH web demo canvas")?;
    document
        .get_element_by_id("rih-root")
        .ok_or_else(|| JsValue::from_str("demo mount point is missing"))?
        .append_child(&canvas)?;
    let a11y_host: Element = document
        .get_element_by_id("rih-a11y")
        .ok_or_else(|| JsValue::from_str("accessibility mount point is missing"))?;

    let context: CanvasRenderingContext2d = canvas
        .get_context("2d")?
        .ok_or_else(|| JsValue::from_str("Canvas 2D is unavailable"))?
        .dyn_into()?;
    let surface = Rc::new(RefCell::new(WebSurface::new()));
    let use_alternate_accent = Rc::new(Cell::new(false));
    let render_frame: Rc<dyn Fn()> = {
        let canvas = canvas.clone();
        let context = context.clone();
        let surface = Rc::clone(&surface);
        let use_alternate_accent = Rc::clone(&use_alternate_accent);
        Rc::new(move || {
            let accent = if use_alternate_accent.get() {
                Color::from_hex(0xF9_73_16)
            } else {
                Color::from_hex(0x3B_82_F6)
            };
            surface.borrow_mut().submit(&demo_display_list(accent));
            if let Err(error) = surface.borrow().present(&context, &canvas) {
                web_sys::console::error_1(&error);
            }
        })
    };
    let input_listeners = Rc::new(RefCell::new(None::<CanvasInputListeners>));

    let resize_surface = {
        let canvas = canvas.clone();
        let surface = Rc::clone(&surface);
        let input_listeners = Rc::clone(&input_listeners);
        let render_frame = Rc::clone(&render_frame);
        move |dpr: f64| {
            let mut surface = surface.borrow_mut();
            if let Err(error) = surface.resize_for_canvas(&canvas, dpr) {
                web_sys::console::error_1(&JsValue::from_str(&error.to_string()));
                return;
            }
            if let Some(listeners) = input_listeners.borrow().as_ref() {
                listeners.set_logical_size(surface.logical_size());
            }
            drop(surface);
            render_frame();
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
            web_sys::console::log_1(&JsValue::from_str(&format!("RIH canvas event: {event:?}")))
        },
    )?);

    let mut accessibility_bridge = AccessibilityDomBridge::attach(&a11y_host, {
        let use_alternate_accent = Rc::clone(&use_alternate_accent);
        let render_frame = Rc::clone(&render_frame);
        move |id, action, value| match action {
            SemanticAction::Click if id == "accent-toggle" => {
                use_alternate_accent.set(!use_alternate_accent.get());
                render_frame();
            }
            SemanticAction::SetValue => {
                web_sys::console::log_1(&JsValue::from_str(&format!(
                    "RIH text input {id}: {}",
                    value.as_deref().unwrap_or_default()
                )));
            }
            _ => web_sys::console::log_1(&JsValue::from_str(&format!(
                "RIH accessibility action: {id} {action:?}"
            ))),
        }
    });
    accessibility_bridge.sync(&accessible_demo_tree())?;

    DEMO.with(|demo| {
        *demo.borrow_mut() = Some(DemoLifetime {
            _resize_observer: resize_observer,
            _input_listeners: input_listeners,
            _accessibility_bridge: accessibility_bridge,
        });
    });
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}

#[cfg(target_arch = "wasm32")]
fn main() {}

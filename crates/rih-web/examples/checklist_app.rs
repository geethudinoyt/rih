//! A real RIH app in the browser: a checklist running through the web backend.
//!
//! Unlike `web_demo` (which hand-builds a semantic tree), this mounts the actual
//! widget runtime: `UiApp` lays out and paints widgets, canvas input is dispatched
//! into it, and its semantic tree is mirrored to the DOM accessibility bridge.
//!
//! Mount points `#rih-root` and `#rih-a11y` must exist in the host page.

#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

#[cfg(target_arch = "wasm32")]
use std::{cell::RefCell, rc::Rc};

#[cfg(target_arch = "wasm32")]
use rih_core::{Event, Size};
#[cfg(target_arch = "wasm32")]
use rih_layout::{AlignItems, Edges, FlexDirection, LayoutStyle};
#[cfg(target_arch = "wasm32")]
use rih_render::SemanticAction;
#[cfg(target_arch = "wasm32")]
use rih_web::{
    accessibility::AccessibilityDomBridge,
    input::{CanvasInputListeners, CanvasResizeObserver},
    WebSurface,
};
#[cfg(target_arch = "wasm32")]
use rih_widgets::{Button, Checkbox, Container, Dynamic, Scrollable, Text, UiApp, Widget};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::{prelude::*, JsCast};
#[cfg(target_arch = "wasm32")]
use web_sys::{CanvasRenderingContext2d, Element, HtmlCanvasElement};

/// Everything the page must keep alive for the app to keep working.
#[cfg(target_arch = "wasm32")]
struct AppLifetime {
    _resize_observer: CanvasResizeObserver,
    _input_listeners: Rc<RefCell<Option<CanvasInputListeners>>>,
    _accessibility_bridge: Rc<RefCell<Option<AccessibilityDomBridge>>>,
    _app: Rc<RefCell<UiApp>>,
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static APP: RefCell<Option<AppLifetime>> = const { RefCell::new(None) };
}

/// App state; the UI rebuilds from it through `Dynamic`.
#[cfg(target_arch = "wasm32")]
#[derive(Default)]
struct Checklist {
    items: Vec<(String, bool)>,
    revision: u64,
}

#[cfg(target_arch = "wasm32")]
fn build_app() -> (UiApp, Rc<RefCell<Checklist>>) {
    let state = Rc::new(RefCell::new(Checklist {
        items: vec![
            ("Read the RIH docs".to_string(), true),
            ("Build a widget".to_string(), false),
            ("Ship it".to_string(), false),
        ],
        revision: 0,
    }));

    let add_state = Rc::clone(&state);
    let add = Button::new("add", "Add item").on_click(move || {
        let mut state = add_state.borrow_mut();
        let index = state.items.len();
        state.items.push((format!("New item {index}"), false));
        state.revision += 1;
    });

    let list_state = Rc::clone(&state);
    let list = Scrollable::new("list").with_child(
        Dynamic::new("items", move || {
            let revision = list_state.borrow().revision;
            let mut column = Container::new("items-column").with_style(LayoutStyle {
                direction: FlexDirection::Column,
                gap: 4.0,
                auto_size: true,
                ..LayoutStyle::default()
            });
            let labels: Vec<(String, bool)> = list_state.borrow().items.clone();
            for (index, (label, done)) in labels.into_iter().enumerate() {
                let toggle_state = Rc::clone(&list_state);
                column.children.push(Box::new(
                    Checkbox::new(format!("item-{index}"), label)
                        .checked(done)
                        .on_change(move |checked| {
                            let mut state = toggle_state.borrow_mut();
                            if let Some(item) = state.items.get_mut(index) {
                                item.1 = checked;
                                state.revision += 1;
                            }
                        }),
                ));
            }
            (revision, Box::new(column) as Box<dyn Widget>)
        })
        .with_style(LayoutStyle {
            auto_size: true,
            ..LayoutStyle::default()
        }),
    );

    let root = Container::new("root")
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            padding: Edges::all(16.0),
            gap: 12.0,
            ..LayoutStyle::default()
        })
        .with_child(Text::new("title", "Checklist").with_size(24.0))
        .with_child(add)
        .with_child(list);

    (UiApp::new(root), state)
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
        .ok_or_else(|| JsValue::from_str("mount point is missing"))?
        .append_child(&canvas)?;
    let a11y_host: Element = document
        .get_element_by_id("rih-a11y")
        .ok_or_else(|| JsValue::from_str("accessibility mount point is missing"))?;
    let context: CanvasRenderingContext2d = canvas
        .get_context("2d")?
        .ok_or_else(|| JsValue::from_str("Canvas 2D is unavailable"))?
        .dyn_into()?;

    let (app, _state) = build_app();
    let app = Rc::new(RefCell::new(app));
    let surface = Rc::new(RefCell::new(WebSurface::new()));
    let bridge: Rc<RefCell<Option<AccessibilityDomBridge>>> = Rc::new(RefCell::new(None));
    let input_listeners = Rc::new(RefCell::new(None::<CanvasInputListeners>));

    // One frame: layout, paint, present, and mirror the semantic tree to the DOM.
    let render: Rc<dyn Fn()> = {
        let app = Rc::clone(&app);
        let surface = Rc::clone(&surface);
        let bridge = Rc::clone(&bridge);
        let canvas = canvas.clone();
        let context = context.clone();
        Rc::new(move || {
            let (width, height) = surface.borrow().logical_size();
            let frame = app
                .borrow_mut()
                .render_frame(Size::new(width as f32, height as f32));
            surface.borrow_mut().submit(&frame.display_list);
            if let Err(error) = surface.borrow().present(&context, &canvas) {
                web_sys::console::error_1(&error);
            }
            if let Some(bridge) = bridge.borrow_mut().as_mut() {
                if let Err(error) = bridge.sync(&frame.semantic_root) {
                    web_sys::console::error_1(&error);
                }
            }
        })
    };

    let resize_surface = {
        let canvas = canvas.clone();
        let surface = Rc::clone(&surface);
        let input_listeners = Rc::clone(&input_listeners);
        let render = Rc::clone(&render);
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
            render();
        }
    };

    let resize_observer = CanvasResizeObserver::attach(&canvas, {
        let resize_surface = resize_surface.clone();
        move |_width, _height, dpr| resize_surface(dpr)
    })?;

    *input_listeners.borrow_mut() = Some(CanvasInputListeners::attach(
        &canvas,
        surface.borrow().logical_size(),
        {
            let app = Rc::clone(&app);
            let render = Rc::clone(&render);
            move |event: Event| {
                if app.borrow_mut().dispatch_event(&event) {
                    render();
                }
            }
        },
    )?);

    let mut accessibility_bridge = AccessibilityDomBridge::attach(&a11y_host, {
        let app = Rc::clone(&app);
        let render = Rc::clone(&render);
        move |id, action, value| {
            let handled = match action {
                SemanticAction::Click => app.borrow_mut().perform_action(&id, action),
                SemanticAction::Focus => app.borrow_mut().perform_action(&id, action),
                SemanticAction::SetValue => match value {
                    Some(value) => app.borrow_mut().set_value(&id, &value),
                    None => false,
                },
                SemanticAction::Scroll => app.borrow_mut().perform_action(&id, action),
            };
            if handled {
                render();
            }
        }
    });

    // Present the first frame, then register the bridge for later frames.
    resize_surface(window.device_pixel_ratio());
    {
        let (width, height) = surface.borrow().logical_size();
        let frame = app
            .borrow_mut()
            .render_frame(Size::new(width as f32, height as f32));
        accessibility_bridge.sync(&frame.semantic_root)?;
    }
    *bridge.borrow_mut() = Some(accessibility_bridge);

    APP.with(|slot| {
        *slot.borrow_mut() = Some(AppLifetime {
            _resize_observer: resize_observer,
            _input_listeners: input_listeners,
            _accessibility_bridge: bridge,
            _app: app,
        });
    });
    Ok(())
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}

#[cfg(target_arch = "wasm32")]
fn main() {}

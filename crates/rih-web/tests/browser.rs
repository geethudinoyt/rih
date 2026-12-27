#![cfg(target_arch = "wasm32")]

use std::{cell::RefCell, rc::Rc};

use rih_core::{Color, Event, Rect, Size};
use rih_render::{
    BorderRadius, Brush, DisplayList, DrawCommand, SemanticAction, SemanticNode, SemanticRole,
};
use rih_web::{
    accessibility::AccessibilityDomBridge,
    input::{
        sync_textarea_state, textarea_selection, CanvasInputListeners, CanvasInputOptions,
        CanvasResizeObserver, TextAreaEvent, TextInputListeners, TextSelection,
    },
    WebSurface,
};
use rih_widgets::{Button, Container, CustomCanvas, TextField, UiApp};
use wasm_bindgen::{closure::Closure, JsCast};
use wasm_bindgen_test::{wasm_bindgen_test, wasm_bindgen_test_configure};
use web_sys::{
    CanvasRenderingContext2d, CompositionEvent, CompositionEventInit, HtmlCanvasElement,
    HtmlElement, HtmlInputElement, HtmlTextAreaElement, ImageData, InputEvent, InputEventInit,
    KeyboardEvent, KeyboardEventInit, PointerEvent, PointerEventInit, WheelEvent, WheelEventInit,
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

fn accessible_sample(value: &str) -> SemanticNode {
    let mut root = SemanticNode::new("app", SemanticRole::Container, Rect::ZERO);
    let mut button = SemanticNode::new(
        "save",
        SemanticRole::Button,
        Rect::new(4.0, 8.0, 80.0, 30.0),
    );
    button.label = Some("Save document".to_owned());
    button
        .actions
        .extend([SemanticAction::Click, SemanticAction::Focus]);
    let mut field = SemanticNode::new(
        "query",
        SemanticRole::TextInput,
        Rect::new(4.0, 48.0, 200.0, 32.0),
    );
    field.label = Some("Search query".to_owned());
    field.value = Some(value.to_owned());
    field.focused = true;
    field
        .actions
        .extend([SemanticAction::Focus, SemanticAction::SetValue]);
    root.children.extend([button, field]);
    root
}

fn focus_tree(target_focusable: bool) -> SemanticNode {
    let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
    let mut target = SemanticNode::new("target", SemanticRole::Container, Rect::ZERO);
    if target_focusable {
        target.actions.push(SemanticAction::Focus);
    }
    root.children.push(target);
    root
}

fn two_button_tree(focused_id: Option<&str>) -> SemanticNode {
    let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
    for (id, label) in [("first", "First"), ("second", "Second")] {
        let mut button = SemanticNode::new(id, SemanticRole::Button, Rect::ZERO);
        button.label = Some(label.to_owned());
        button.focused = focused_id == Some(id);
        button
            .actions
            .extend([SemanticAction::Click, SemanticAction::Focus]);
        root.children.push(button);
    }
    root
}

#[wasm_bindgen_test]
fn accessibility_dom_mirror_matches_semantic_bounds_within_one_pixel() {
    let host: HtmlElement = document()
        .create_element("div")
        .unwrap()
        .dyn_into()
        .unwrap();
    let style = host.style();
    style.set_property("position", "relative").unwrap();
    style.set_property("left", "0px").unwrap();
    style.set_property("top", "0px").unwrap();
    style.set_property("margin", "0px").unwrap();
    document().body().unwrap().append_child(&host).unwrap();

    let mut bridge = AccessibilityDomBridge::attach(&host, |_, _, _| {});
    let sample = accessible_sample("query text");
    bridge.sync(&sample).unwrap();

    let host_rect = host.get_bounding_client_rect();
    for node in [&sample.children[0], &sample.children[1]] {
        let element = document()
            .query_selector(&format!("[data-rih-semantic-id=\"{}\"]", node.id))
            .unwrap()
            .unwrap();
        let rect = element.get_bounding_client_rect();
        let left = rect.left() - host_rect.left();
        let top = rect.top() - host_rect.top();
        assert!(
            (left - node.bounds.origin.x as f64).abs() <= 1.0,
            "{} left {} vs {}",
            node.id,
            left,
            node.bounds.origin.x
        );
        assert!(
            (top - node.bounds.origin.y as f64).abs() <= 1.0,
            "{} top {} vs {}",
            node.id,
            top,
            node.bounds.origin.y
        );
        assert!(
            (rect.width() - node.bounds.size.width as f64).abs() <= 1.0,
            "{} width {} vs {}",
            node.id,
            rect.width(),
            node.bounds.size.width
        );
        assert!(
            (rect.height() - node.bounds.size.height as f64).abs() <= 1.0,
            "{} height {} vs {}",
            node.id,
            rect.height(),
            node.bounds.size.height
        );
    }
}

#[wasm_bindgen_test]
fn textarea_sync_preserves_utf8_selection_and_focus() {
    let textarea: HtmlTextAreaElement = document()
        .create_element("textarea")
        .unwrap()
        .dyn_into()
        .unwrap();
    document().body().unwrap().append_child(&textarea).unwrap();

    let value = "aébc";
    let selection = TextSelection {
        anchor: 1,
        focus: 3,
    };
    sync_textarea_state(&textarea, value, selection, true).unwrap();

    assert_eq!(textarea.value(), value);
    let selection = textarea_selection(&textarea).unwrap();
    assert_eq!(selection.anchor, 1);
    assert_eq!(selection.focus, 3);
    assert!(document()
        .active_element()
        .unwrap()
        .is_same_node(Some(textarea.unchecked_ref())));
}

#[wasm_bindgen_test]
fn accessibility_dom_mirror_matches_semantic_bounds_at_common_scales() {
    let host: HtmlElement = document()
        .create_element("div")
        .unwrap()
        .dyn_into()
        .unwrap();
    let style = host.style();
    style.set_property("position", "relative").unwrap();
    style.set_property("left", "0px").unwrap();
    style.set_property("top", "0px").unwrap();
    document().body().unwrap().append_child(&host).unwrap();

    let mut bridge = AccessibilityDomBridge::attach(&host, |_, _, _| {});
    for scale_percent in [100_u32, 125, 150] {
        let scale = scale_percent as f32 / 100.0;
        let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
        let mut button = SemanticNode::new(
            "scaled",
            SemanticRole::Button,
            Rect::new(10.0 * scale, 20.0 * scale, 80.0 * scale, 30.0 * scale),
        );
        button.label = Some("Scaled".to_owned());
        button
            .actions
            .extend([SemanticAction::Click, SemanticAction::Focus]);
        root.children.push(button);
        bridge.sync(&root).unwrap();

        let element = document()
            .query_selector("[data-rih-semantic-id='scaled']")
            .unwrap()
            .unwrap();
        let host_rect = host.get_bounding_client_rect();
        let rect = element.get_bounding_client_rect();
        let left = rect.left() - host_rect.left();
        let top = rect.top() - host_rect.top();
        assert!(
            (left - (10.0 * scale) as f64).abs() <= 1.0,
            "left {scale_percent}%"
        );
        assert!(
            (top - (20.0 * scale) as f64).abs() <= 1.0,
            "top {scale_percent}%"
        );
        assert!(
            (rect.width() - (80.0 * scale) as f64).abs() <= 1.0,
            "width {scale_percent}%"
        );
        assert!(
            (rect.height() - (30.0 * scale) as f64).abs() <= 1.0,
            "height {scale_percent}%"
        );
    }
    document().body().unwrap().remove_child(&host).unwrap();
}

#[wasm_bindgen_test]
fn accessibility_dom_bridge_reorders_existing_nodes_without_recreating_them() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let mut bridge = AccessibilityDomBridge::attach(&host, |_, _, _| {});
    let mut tree = accessible_sample("query");
    bridge.sync(&tree).unwrap();
    let original_button = host
        .query_selector("button[data-rih-semantic-id='save']")
        .unwrap()
        .unwrap();
    let original_input = host
        .query_selector("input[data-rih-semantic-id='query']")
        .unwrap()
        .unwrap();

    tree.children.swap(0, 1);
    bridge.sync(&tree).unwrap();
    let root = host.first_element_child().unwrap();
    let first = root.first_element_child().unwrap();
    let second = first.next_element_sibling().unwrap();
    assert_eq!(first.tag_name(), "INPUT");
    assert_eq!(second.tag_name(), "BUTTON");
    assert!(first.is_same_node(Some(&original_input)));
    assert!(second.is_same_node(Some(&original_button)));

    drop(bridge);
    document().body().unwrap().remove_child(&host).unwrap();
}

#[wasm_bindgen_test]
fn accessibility_dom_bridge_reconciles_deep_trees_iteratively() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let depth = 4096;
    let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
    let mut current = &mut root;
    for index in 0..depth {
        current.children.push(SemanticNode::new(
            format!("node-{index}"),
            SemanticRole::Container,
            Rect::ZERO,
        ));
        current = current.children.last_mut().unwrap();
    }

    let mut bridge = AccessibilityDomBridge::attach(&host, |_, _, _| {});
    bridge.sync(&root).unwrap();
    assert!(host
        .query_selector(&format!("[data-rih-semantic-id='node-{}']", depth - 1))
        .unwrap()
        .is_some());
    drop(bridge);
    document().body().unwrap().remove_child(&host).unwrap();

    let mut pending = vec![root];
    while let Some(mut node) = pending.pop() {
        pending.append(&mut node.children);
    }
}

#[wasm_bindgen_test]
fn accessibility_dom_bridge_names_only_intentional_container_groups() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let mut bridge = AccessibilityDomBridge::attach(&host, |_, _, _| {});
    let mut root = SemanticNode::new("window", SemanticRole::Window, Rect::ZERO);
    root.label = Some("Search application".to_owned());
    let mut group_node = SemanticNode::new("controls", SemanticRole::Container, Rect::ZERO);
    group_node.label = Some("Search controls".to_owned());
    group_node.description = Some("Filters and actions for search results.".to_owned());
    let mut image = SemanticNode::new("logo", SemanticRole::Image, Rect::ZERO);
    image.label = Some("RIH mark".to_owned());
    group_node.children.push(image);
    let mut chart = SemanticNode::new("chart", SemanticRole::Canvas, Rect::ZERO);
    chart.label = Some("Quarterly revenue chart".to_owned());
    chart.description = Some("Revenue grew steadily across all four quarters.".to_owned());
    let decorative_canvas = SemanticNode::new("decoration", SemanticRole::Canvas, Rect::ZERO);
    root.children.extend([group_node, chart, decorative_canvas]);
    bridge.sync(&root).unwrap();

    let window = host.first_element_child().unwrap();
    assert_eq!(window.tag_name(), "SECTION");
    assert_eq!(window.get_attribute("role").as_deref(), Some("region"));
    assert_eq!(
        window.get_attribute("aria-label").as_deref(),
        Some("Search application")
    );
    let group = window.first_element_child().unwrap();
    assert_eq!(group.get_attribute("role").as_deref(), Some("group"));
    assert_eq!(
        group.get_attribute("aria-label").as_deref(),
        Some("Search controls")
    );
    assert_eq!(
        group.get_attribute("aria-description").as_deref(),
        Some("Filters and actions for search results.")
    );
    let image = group.first_element_child().unwrap();
    assert_eq!(image.get_attribute("role").as_deref(), Some("img"));
    assert_eq!(
        image.get_attribute("aria-label").as_deref(),
        Some("RIH mark")
    );
    let chart = window
        .query_selector("[data-rih-semantic-id='chart']")
        .unwrap()
        .unwrap();
    assert_eq!(chart.get_attribute("role").as_deref(), Some("group"));
    assert_eq!(
        chart.get_attribute("aria-label").as_deref(),
        Some("Quarterly revenue chart")
    );
    assert_eq!(
        chart.get_attribute("aria-description").as_deref(),
        Some("Revenue grew steadily across all four quarters.")
    );
    root.children[1].description = Some("Updated chart description.".to_owned());
    bridge.sync(&root).unwrap();
    assert_eq!(
        chart.get_attribute("aria-description").as_deref(),
        Some("Updated chart description.")
    );
    root.children[1].description = None;
    bridge.sync(&root).unwrap();
    assert_eq!(chart.get_attribute("aria-description"), None);
    let decorative = window
        .query_selector("[data-rih-semantic-id='decoration']")
        .unwrap()
        .unwrap();
    assert_eq!(decorative.get_attribute("role"), None);
    assert_eq!(decorative.get_attribute("aria-label"), None);

    drop(bridge);
    document().body().unwrap().remove_child(&host).unwrap();
}

#[wasm_bindgen_test]
fn widget_canvas_names_and_descriptions_reach_the_accessibility_dom() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let root = Container::new("root").with_child(
        Container::new("analytics")
            .with_accessible_label("Analytics")
            .with_accessible_description("Summary of quarterly business performance.")
            .with_child(
                CustomCanvas::new("revenue-chart", Default::default(), |_, _| {})
                    .with_accessible_label("Quarterly revenue chart")
                    .with_accessible_description(
                        "Revenue increased in each quarter, with the largest gain in Q4.",
                    ),
            )
            .with_child(
                Button::new("export-report", "Export report")
                    .with_accessible_description("Downloads a CSV file of the current report."),
            )
            .with_child(
                TextField::new("report-period", "2026 Q4")
                    .with_accessible_label("Reporting period")
                    .with_accessible_description("Enter a year and quarter, for example 2026 Q4."),
            ),
    );
    let mut app = UiApp::new(root);
    let frame = app.render_frame(Size::new(320.0, 180.0));
    let mut bridge = AccessibilityDomBridge::attach(&host, |_, _, _| {});
    bridge.sync(&frame.semantic_root).unwrap();

    let analytics = host
        .query_selector("[data-rih-semantic-id='analytics']")
        .unwrap()
        .unwrap();
    assert_eq!(analytics.get_attribute("role").as_deref(), Some("group"));
    assert_eq!(
        analytics.get_attribute("aria-label").as_deref(),
        Some("Analytics")
    );
    assert_eq!(
        analytics.get_attribute("aria-description").as_deref(),
        Some("Summary of quarterly business performance.")
    );
    let chart = host
        .query_selector("[data-rih-semantic-id='revenue-chart']")
        .unwrap()
        .unwrap();
    assert_eq!(chart.get_attribute("role").as_deref(), Some("group"));
    assert_eq!(
        chart.get_attribute("aria-label").as_deref(),
        Some("Quarterly revenue chart")
    );
    assert_eq!(
        chart.get_attribute("aria-description").as_deref(),
        Some("Revenue increased in each quarter, with the largest gain in Q4.")
    );
    let export = host
        .query_selector("button[data-rih-semantic-id='export-report']")
        .unwrap()
        .unwrap();
    assert_eq!(
        export.get_attribute("aria-description").as_deref(),
        Some("Downloads a CSV file of the current report.")
    );
    let period = host
        .query_selector("input[data-rih-semantic-id='report-period']")
        .unwrap()
        .unwrap();
    assert_eq!(
        period.get_attribute("aria-description").as_deref(),
        Some("Enter a year and quarter, for example 2026 Q4.")
    );

    drop(bridge);
    document().body().unwrap().remove_child(&host).unwrap();
}

#[wasm_bindgen_test]
fn accessibility_dom_bridge_keeps_text_in_content_without_a_control_label() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let mut bridge = AccessibilityDomBridge::attach(&host, |_, _, _| {});
    let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
    let mut text = SemanticNode::new("welcome", SemanticRole::Text, Rect::ZERO);
    text.label = Some(String::new());
    text.value = Some("Welcome to RIH".to_owned());
    root.children.push(text);
    bridge.sync(&root).unwrap();

    let text = host
        .first_element_child()
        .unwrap()
        .first_element_child()
        .unwrap();
    assert_eq!(text.text_content().as_deref(), Some("Welcome to RIH"));
    assert_eq!(text.get_attribute("aria-label"), None);
    assert_eq!(text.get_attribute("role"), None);

    drop(bridge);
    document().body().unwrap().remove_child(&host).unwrap();
}

#[wasm_bindgen_test]
fn accessibility_dom_bridge_recreates_native_element_when_role_changes() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let actions = Rc::new(RefCell::new(Vec::<SemanticAction>::new()));
    let received = Rc::clone(&actions);
    let mut bridge = AccessibilityDomBridge::attach(&host, move |_, action, _| {
        received.borrow_mut().push(action);
    });
    bridge.sync(&focus_tree(true)).unwrap();
    let original = host
        .query_selector("[data-rih-semantic-id='target']")
        .unwrap()
        .unwrap();
    assert_eq!(original.tag_name(), "DIV");

    let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
    let mut button = SemanticNode::new("target", SemanticRole::Button, Rect::ZERO);
    button.label = Some("Activate target".to_owned());
    button
        .actions
        .extend([SemanticAction::Click, SemanticAction::Focus]);
    root.children.push(button);
    bridge.sync(&root).unwrap();

    let updated = host
        .query_selector("button[data-rih-semantic-id='target']")
        .unwrap()
        .unwrap();
    assert_eq!(updated.tag_name(), "BUTTON");
    assert!(!original.is_same_node(Some(&updated)));
    updated
        .dispatch_event(&web_sys::Event::new("click").unwrap())
        .unwrap();
    assert!(actions.borrow().contains(&SemanticAction::Click));

    drop(bridge);
    document().body().unwrap().remove_child(&host).unwrap();
}

#[wasm_bindgen_test]
fn accessibility_dom_button_does_not_submit_an_embedding_form() {
    let form = document().create_element("form").unwrap();
    let host = document().create_element("div").unwrap();
    form.append_child(&host).unwrap();
    document().body().unwrap().append_child(&form).unwrap();

    let submitted = Rc::new(RefCell::new(false));
    let submitted_by_handler = Rc::clone(&submitted);
    let submit_handler = Closure::<dyn FnMut(web_sys::Event)>::new(move |event: web_sys::Event| {
        event.prevent_default();
        *submitted_by_handler.borrow_mut() = true;
    });
    form.add_event_listener_with_callback("submit", submit_handler.as_ref().unchecked_ref())
        .unwrap();

    let actions = Rc::new(RefCell::new(Vec::<SemanticAction>::new()));
    let received = Rc::clone(&actions);
    let mut bridge = AccessibilityDomBridge::attach(&host, move |_, action, _| {
        received.borrow_mut().push(action);
    });
    let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
    let mut button = SemanticNode::new("save", SemanticRole::Button, Rect::ZERO);
    button.label = Some("Save document".to_owned());
    button
        .actions
        .extend([SemanticAction::Click, SemanticAction::Focus]);
    root.children.push(button);
    bridge.sync(&root).unwrap();

    let button = host
        .query_selector("button[data-rih-semantic-id='save']")
        .unwrap()
        .unwrap();
    assert_eq!(button.get_attribute("type").as_deref(), Some("button"));
    button.unchecked_ref::<HtmlElement>().click();
    assert!(actions.borrow().contains(&SemanticAction::Click));
    assert!(
        !*submitted.borrow(),
        "a semantic action must not submit its host form"
    );

    drop(bridge);
    form.remove_event_listener_with_callback("submit", submit_handler.as_ref().unchecked_ref())
        .unwrap();
    drop(submit_handler);
    document().body().unwrap().remove_child(&form).unwrap();
}

#[wasm_bindgen_test]
fn accessibility_dom_bridge_rebuilds_nodes_when_focus_capabilities_change() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let actions = Rc::new(RefCell::new(Vec::<SemanticAction>::new()));
    let received = Rc::clone(&actions);
    let mut bridge = AccessibilityDomBridge::attach(&host, move |_, action, _| {
        received.borrow_mut().push(action);
    });

    bridge.sync(&focus_tree(true)).unwrap();
    let original = host
        .query_selector("[data-rih-semantic-id='target']")
        .unwrap()
        .unwrap();
    assert_eq!(original.unchecked_ref::<HtmlElement>().tab_index(), 0);

    bridge.sync(&focus_tree(false)).unwrap();
    let updated = host
        .query_selector("[data-rih-semantic-id='target']")
        .unwrap()
        .unwrap();
    assert!(!original.is_same_node(Some(&updated)));
    assert_eq!(updated.unchecked_ref::<HtmlElement>().tab_index(), -1);
    assert!(actions.borrow().is_empty());

    drop(bridge);
    document().body().unwrap().remove_child(&host).unwrap();
}

#[wasm_bindgen_test]
fn accessibility_dom_bridge_queues_reentrant_action_callbacks() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let nested_target = Rc::new(RefCell::new(None::<HtmlElement>));
    let events = Rc::new(RefCell::new(Vec::<(String, SemanticAction)>::new()));
    let target_for_callback = Rc::clone(&nested_target);
    let events_for_callback = Rc::clone(&events);
    let mut bridge = AccessibilityDomBridge::attach(&host, move |id, action, _| {
        events_for_callback.borrow_mut().push((id.clone(), action));
        if id == "first" && action == SemanticAction::Focus {
            target_for_callback
                .borrow()
                .as_ref()
                .unwrap()
                .focus()
                .unwrap();
        }
    });
    bridge.sync(&two_button_tree(None)).unwrap();
    let second: HtmlElement = host
        .query_selector("button[data-rih-semantic-id='second']")
        .unwrap()
        .unwrap()
        .dyn_into()
        .unwrap();
    *nested_target.borrow_mut() = Some(second);
    let first: HtmlElement = host
        .query_selector("button[data-rih-semantic-id='first']")
        .unwrap()
        .unwrap()
        .dyn_into()
        .unwrap();

    first.focus().unwrap();
    assert_eq!(
        *events.borrow(),
        [
            ("first".to_owned(), SemanticAction::Focus),
            ("second".to_owned(), SemanticAction::Focus),
        ]
    );

    drop(bridge);
    document().body().unwrap().remove_child(&host).unwrap();
}

#[wasm_bindgen_test]
fn accessibility_dom_bridge_reports_focus_only_for_the_element_that_received_it() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let actions = Rc::new(RefCell::new(Vec::<(String, SemanticAction)>::new()));
    let received = Rc::clone(&actions);
    let mut bridge = AccessibilityDomBridge::attach(&host, move |id, action, _| {
        received.borrow_mut().push((id, action));
    });

    let mut root = SemanticNode::new("root", SemanticRole::Container, Rect::ZERO);
    let mut group = SemanticNode::new("group", SemanticRole::Container, Rect::ZERO);
    group.actions.push(SemanticAction::Focus);
    let mut button = SemanticNode::new("child", SemanticRole::Button, Rect::ZERO);
    button.label = Some("Child action".to_owned());
    button
        .actions
        .extend([SemanticAction::Click, SemanticAction::Focus]);
    group.children.push(button);
    root.children.push(group);
    bridge.sync(&root).unwrap();

    let child: HtmlElement = host
        .query_selector("button[data-rih-semantic-id='child']")
        .unwrap()
        .unwrap()
        .dyn_into()
        .unwrap();
    child.focus().unwrap();
    assert_eq!(
        *actions.borrow(),
        [("child".to_owned(), SemanticAction::Focus)]
    );

    drop(bridge);
    document().body().unwrap().remove_child(&host).unwrap();
}

#[wasm_bindgen_test]
fn accessibility_dom_bridge_does_not_steal_focus_for_unfocused_snapshots() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let mut bridge = AccessibilityDomBridge::attach(&host, |_, _, _| {});
    bridge.sync(&two_button_tree(Some("first"))).unwrap();

    let first = host
        .query_selector("button[data-rih-semantic-id='first']")
        .unwrap()
        .unwrap();
    let second: HtmlElement = host
        .query_selector("button[data-rih-semantic-id='second']")
        .unwrap()
        .unwrap()
        .dyn_into()
        .unwrap();
    assert!(document()
        .active_element()
        .is_some_and(|active| active.is_same_node(Some(&first))));

    second.focus().unwrap();
    bridge.sync(&two_button_tree(None)).unwrap();
    assert!(document()
        .active_element()
        .is_some_and(|active| active.is_same_node(Some(second.unchecked_ref()))));

    drop(bridge);
    document().body().unwrap().remove_child(&host).unwrap();
}

#[wasm_bindgen_test]
fn accessibility_dom_bridge_drops_removed_nodes_and_their_event_handlers() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();
    let actions = Rc::new(RefCell::new(
        Vec::<(String, SemanticAction, Option<String>)>::new(),
    ));
    let received = Rc::clone(&actions);
    let mut bridge = AccessibilityDomBridge::attach(&host, move |id, action, value| {
        received.borrow_mut().push((id, action, value));
    });

    bridge.sync(&accessible_sample("start")).unwrap();
    let button = host
        .query_selector("button[data-rih-semantic-id='save']")
        .unwrap()
        .unwrap();
    let input: HtmlInputElement = host
        .query_selector("input[data-rih-semantic-id='query']")
        .unwrap()
        .unwrap()
        .dyn_into()
        .unwrap();
    let mut reduced_tree = accessible_sample("start");
    reduced_tree.children.pop();
    bridge.sync(&reduced_tree).unwrap();

    let retained_button = host
        .query_selector("button[data-rih-semantic-id='save']")
        .unwrap()
        .unwrap();
    assert!(button.is_same_node(Some(&retained_button)));
    assert!(host
        .query_selector("input[data-rih-semantic-id='query']")
        .unwrap()
        .is_none());
    let action_count = actions.borrow().len();
    input.set_value("detached edit");
    input
        .dispatch_event(&InputEvent::new("input").unwrap())
        .unwrap();
    assert_eq!(actions.borrow().len(), action_count);

    drop(bridge);
    document().body().unwrap().remove_child(&host).unwrap();
}

#[wasm_bindgen_test]
fn accessibility_dom_bridge_emits_actions_preserves_controls_and_rejects_bad_names() {
    let host = document().create_element("div").unwrap();
    document().body().unwrap().append_child(&host).unwrap();

    let actions = Rc::new(RefCell::new(
        Vec::<(String, SemanticAction, Option<String>)>::new(),
    ));
    let received = Rc::clone(&actions);
    let mut bridge = AccessibilityDomBridge::attach(&host, move |id, action, value| {
        received.borrow_mut().push((id, action, value));
    });
    bridge.sync(&accessible_sample("a🌏")).unwrap();
    let app_container = host
        .query_selector("[data-rih-semantic-id='app']")
        .unwrap()
        .unwrap();
    assert_eq!(app_container.get_attribute("role"), None);

    let initially_focused_input = host
        .query_selector("input[data-rih-semantic-id='query']")
        .unwrap()
        .unwrap();
    assert!(document().active_element().is_some_and(|active| {
        active.is_same_node(Some(initially_focused_input.unchecked_ref()))
    }));

    let button = host
        .query_selector("button[data-rih-semantic-id='save']")
        .unwrap()
        .unwrap();
    assert_eq!(
        button.get_attribute("aria-label").as_deref(),
        Some("Save document")
    );
    assert_eq!(button.get_attribute("role").as_deref(), Some("button"));
    assert_eq!(button.get_attribute("data-rih-x").as_deref(), Some("4"));
    assert_eq!(
        button.get_attribute("data-rih-width").as_deref(),
        Some("80")
    );
    let button_html: HtmlElement = button.clone().dyn_into().unwrap();
    assert_eq!(button_html.tab_index(), 0);
    button_html.focus().unwrap();
    assert!(document()
        .active_element()
        .is_some_and(|active| active.is_same_node(Some(button.unchecked_ref()))));
    button
        .dispatch_event(&web_sys::Event::new("click").unwrap())
        .unwrap();

    let input: HtmlInputElement = host
        .query_selector("input[data-rih-semantic-id='query']")
        .unwrap()
        .unwrap()
        .dyn_into()
        .unwrap();
    assert_eq!(
        input.get_attribute("aria-label").as_deref(),
        Some("Search query")
    );
    assert_eq!(input.get_attribute("role").as_deref(), Some("textbox"));
    assert_eq!(input.value(), "a🌏");
    assert_eq!(input.unchecked_ref::<HtmlElement>().tab_index(), 0);
    assert!(button
        .next_element_sibling()
        .is_some_and(|next| next.is_same_node(Some(input.unchecked_ref()))));
    input.focus().unwrap();
    input.set_selection_range(1, 3).unwrap();
    input.set_value("xy🌏");
    input.set_selection_range(2, 4).unwrap();
    input
        .dispatch_event(&InputEvent::new("input").unwrap())
        .unwrap();
    assert!(actions
        .borrow()
        .contains(&("save".to_owned(), SemanticAction::Click, None,)));
    assert!(actions
        .borrow()
        .contains(&("save".to_owned(), SemanticAction::Focus, None,)));
    assert!(actions
        .borrow()
        .contains(&("query".to_owned(), SemanticAction::Focus, None,)));
    assert!(actions.borrow().contains(&(
        "query".to_owned(),
        SemanticAction::SetValue,
        Some("xy🌏".to_owned()),
    )));

    let updated_input = input.clone();
    bridge.sync(&accessible_sample("xyz🌏")).unwrap();
    let reconciled: HtmlInputElement = host
        .query_selector("input[data-rih-semantic-id='query']")
        .unwrap()
        .unwrap()
        .dyn_into()
        .unwrap();
    assert!(updated_input.is_same_node(Some(reconciled.unchecked_ref())));
    assert_eq!(reconciled.value(), "xyz🌏");
    assert_eq!(reconciled.selection_start().unwrap(), Some(2));
    assert_eq!(reconciled.selection_end().unwrap(), Some(4));

    let mut invalid = SemanticNode::new("app", SemanticRole::Container, Rect::ZERO);
    invalid.children.push(SemanticNode::new(
        "unnamed",
        SemanticRole::TextInput,
        Rect::ZERO,
    ));
    assert!(bridge.sync(&invalid).is_err());
    let still_present = host
        .query_selector("button[data-rih-semantic-id='save']")
        .unwrap()
        .unwrap();
    assert!(button.is_same_node(Some(&still_present)));

    let mut invalid_actions = SemanticNode::new("query", SemanticRole::TextInput, Rect::ZERO);
    invalid_actions.label = Some("Search query".to_owned());
    invalid_actions.actions.push(SemanticAction::Focus);
    assert!(bridge.sync(&invalid_actions).is_err());
    let still_present = host
        .query_selector("button[data-rih-semantic-id='save']")
        .unwrap()
        .unwrap();
    assert!(button.is_same_node(Some(&still_present)));

    let mut invalid_leaf = SemanticNode::new("text", SemanticRole::Text, Rect::ZERO);
    invalid_leaf.label = Some("Parent text".to_owned());
    invalid_leaf.children.push(SemanticNode::new(
        "child-text",
        SemanticRole::Text,
        Rect::ZERO,
    ));
    assert!(bridge.sync(&invalid_leaf).is_err());
    let still_present = host
        .query_selector("button[data-rih-semantic-id='save']")
        .unwrap()
        .unwrap();
    assert!(button.is_same_node(Some(&still_present)));

    let mut parent_button = SemanticNode::new("parent", SemanticRole::Button, Rect::ZERO);
    parent_button.label = Some("Open search".to_owned());
    parent_button
        .actions
        .extend([SemanticAction::Click, SemanticAction::Focus]);
    let mut nested_input = SemanticNode::new("nested", SemanticRole::TextInput, Rect::ZERO);
    nested_input.label = Some("Nested field".to_owned());
    nested_input
        .actions
        .extend([SemanticAction::Focus, SemanticAction::SetValue]);
    parent_button.children.push(nested_input);
    assert!(bridge.sync(&parent_button).is_err());
    let still_present = host
        .query_selector("button[data-rih-semantic-id='save']")
        .unwrap()
        .unwrap();
    assert!(button.is_same_node(Some(&still_present)));

    let before_drop = actions.borrow().len();
    drop(bridge);
    assert!(host.first_child().is_none());
    button
        .dispatch_event(&web_sys::Event::new("click").unwrap())
        .unwrap();
    assert_eq!(actions.borrow().len(), before_drop);
    document().body().unwrap().remove_child(&host).unwrap();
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
    assert!(matches!(
        recorded.get(1),
        Some(Event::Scroll { delta_x, delta_y })
            if *delta_x == 2.0 && *delta_y == -3.0
    ));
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
fn detailed_textarea_listener_observes_caret_moves_and_stops_when_inactive() {
    let textarea: HtmlTextAreaElement = document()
        .create_element("textarea")
        .unwrap()
        .dyn_into()
        .unwrap();
    textarea.set_value("a🌏b");
    document().body().unwrap().append_child(&textarea).unwrap();

    let events = Rc::new(RefCell::new(Vec::<TextAreaEvent>::new()));
    let received = Rc::clone(&events);
    let listeners = TextInputListeners::attach_detailed(&textarea, move |event| {
        received.borrow_mut().push(event);
    })
    .unwrap();
    textarea.focus().unwrap();
    textarea.set_selection_range(1, 1).unwrap();
    document()
        .dispatch_event(&web_sys::Event::new("selectionchange").unwrap())
        .unwrap();
    document()
        .dispatch_event(&web_sys::Event::new("selectionchange").unwrap())
        .unwrap();
    assert_eq!(
        *events.borrow(),
        [TextAreaEvent::Selection(TextSelection {
            anchor: 1,
            focus: 1,
        })]
    );

    textarea.set_selection_range(3, 3).unwrap();
    document()
        .dispatch_event(&web_sys::Event::new("selectionchange").unwrap())
        .unwrap();
    assert_eq!(
        events.borrow().last(),
        Some(&TextAreaEvent::Selection(TextSelection {
            anchor: 5,
            focus: 5,
        }))
    );

    let other: HtmlElement = document()
        .create_element("button")
        .unwrap()
        .dyn_into()
        .unwrap();
    document().body().unwrap().append_child(&other).unwrap();
    other.focus().unwrap();
    textarea.set_selection_range(4, 4).unwrap();
    let count = events.borrow().len();
    document()
        .dispatch_event(&web_sys::Event::new("selectionchange").unwrap())
        .unwrap();
    assert_eq!(events.borrow().len(), count);

    drop(listeners);
    textarea.focus().unwrap();
    textarea.set_selection_range(0, 0).unwrap();
    document()
        .dispatch_event(&web_sys::Event::new("selectionchange").unwrap())
        .unwrap();
    assert_eq!(events.borrow().len(), count);
    document().body().unwrap().remove_child(&other).unwrap();
    document().body().unwrap().remove_child(&textarea).unwrap();
}

#[wasm_bindgen_test]
fn textarea_composition_events_emit_preedit_and_commit() {
    let textarea: HtmlTextAreaElement = document()
        .create_element("textarea")
        .unwrap()
        .dyn_into()
        .unwrap();
    document().body().unwrap().append_child(&textarea).unwrap();
    textarea.focus().unwrap();

    let events = Rc::new(RefCell::new(Vec::<Event>::new()));
    let received = Rc::clone(&events);
    let _listeners = TextInputListeners::attach(&textarea, move |event| {
        received.borrow_mut().push(event);
    })
    .unwrap();

    let start = CompositionEvent::new("compositionstart").unwrap();
    textarea
        .dispatch_event(&web_sys::Event::from(start))
        .unwrap();

    let update_init = CompositionEventInit::new();
    update_init.set_data("ka");
    let update =
        CompositionEvent::new_with_event_init_dict("compositionupdate", &update_init).unwrap();
    textarea
        .dispatch_event(&web_sys::Event::from(update))
        .unwrap();

    let end_init = CompositionEventInit::new();
    end_init.set_data("ka");
    let end = CompositionEvent::new_with_event_init_dict("compositionend", &end_init).unwrap();
    textarea.dispatch_event(&web_sys::Event::from(end)).unwrap();

    let input_init = InputEventInit::new();
    input_init.set_data(Some("ka"));
    input_init.set_input_type("insertCompositionText");
    let input = InputEvent::new_with_event_init_dict("input", &input_init).unwrap();
    textarea.dispatch_event(&input).unwrap();

    assert_eq!(
        *events.borrow(),
        vec![
            Event::ImePreedit(String::new()),
            Event::ImePreedit("ka".to_string()),
            Event::ImePreedit(String::new()),
            Event::TextInput("ka".to_string()),
        ]
    );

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

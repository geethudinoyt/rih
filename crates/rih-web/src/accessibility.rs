//! DOM accessibility mirror for RIH semantic trees.
//!
//! The bridge creates native HTML controls from a validated `SemanticNode` tree, preserving
//! matching DOM elements between sync calls when IDs, roles, and action capabilities stay stable,
//! so focus and ongoing text entry are not routinely discarded. The host owns the mount element
//! and routes the reported actions to its widget tree.

#[cfg(target_arch = "wasm32")]
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet, VecDeque},
    rc::Rc,
};

#[cfg(target_arch = "wasm32")]
use rih_render::{SemanticAction, SemanticNode, SemanticRole};
#[cfg(target_arch = "wasm32")]
use wasm_bindgen::{closure::Closure, JsCast};
#[cfg(target_arch = "wasm32")]
use web_sys::{Element, Event, EventTarget, HtmlInputElement, Node};

#[cfg(target_arch = "wasm32")]
type DomListener = (&'static str, Closure<dyn FnMut(Event)>);

/// Callback emitted when a native semantic DOM control is used.
///
/// The optional value is populated for [`SemanticAction::SetValue`]. Nested DOM actions raised
/// while a callback runs are queued and delivered afterward.
#[cfg(target_arch = "wasm32")]
type ActionHandler = Box<dyn FnMut(String, SemanticAction, Option<String>)>;

#[cfg(target_arch = "wasm32")]
struct QueuedAction {
    id: String,
    action: SemanticAction,
    value: Option<String>,
}

#[cfg(target_arch = "wasm32")]
struct ActionCallbackState {
    handler: Option<ActionHandler>,
    pending: VecDeque<QueuedAction>,
    dispatching: bool,
}

#[cfg(target_arch = "wasm32")]
type ActionCallback = Rc<RefCell<ActionCallbackState>>;

/// An owned DOM representation of a RIH semantic tree.
///
/// Supply a dedicated mount element whose children are owned by this bridge. The bridge creates
/// native buttons and text inputs, plus structural container/text/image elements, in semantic
/// tree order. Stable IDs and roles preserve elements across [`Self::sync`] calls.
/// The bridge does not style or position the mount; applications should place and style the DOM
/// representation alongside their canvas and keep the visual and semantic layouts in sync.
#[cfg(target_arch = "wasm32")]
pub struct AccessibilityDomBridge {
    host: Element,
    nodes: HashMap<String, DomEntry>,
    callback: ActionCallback,
}

#[cfg(target_arch = "wasm32")]
struct DomEntry {
    element: Element,
    role: SemanticRole,
    actions: Vec<SemanticAction>,
    target: EventTarget,
    handlers: Vec<DomListener>,
}

#[cfg(target_arch = "wasm32")]
impl Drop for DomEntry {
    fn drop(&mut self) {
        for (event_name, handler) in &self.handlers {
            let _ = self
                .target
                .remove_event_listener_with_callback(event_name, handler.as_ref().unchecked_ref());
        }
    }
}

#[cfg(target_arch = "wasm32")]
impl AccessibilityDomBridge {
    /// Creates a bridge for a dedicated host element and installs an action callback.
    pub fn attach<F>(host: &Element, on_action: F) -> Self
    where
        F: FnMut(String, SemanticAction, Option<String>) + 'static,
    {
        Self {
            host: host.clone(),
            nodes: HashMap::new(),
            callback: Rc::new(RefCell::new(ActionCallbackState {
                handler: Some(Box::new(on_action)),
                pending: VecDeque::new(),
                dispatching: false,
            })),
        }
    }

    /// Reconciles the DOM with a new semantic tree.
    ///
    /// Validation happens before DOM mutation. Controls and images require a non-empty semantic
    /// label. Existing elements with unchanged IDs, roles, and action capabilities are reused;
    /// updates to an already-focused input preserve its UTF-16 selection when the text value
    /// changes. Focus is moved to nodes
    /// marked focused by RIH, but is not forcibly blurred by a later unfocused snapshot.
    pub fn sync(&mut self, root: &SemanticNode) -> Result<(), wasm_bindgen::JsValue> {
        root.validate_accessible_tree()
            .map_err(|error| wasm_bindgen::JsValue::from_str(&error.to_string()))?;
        let document = self
            .host
            .owner_document()
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("accessibility host has no document"))?;
        let mut live_ids = HashSet::new();
        let mut focused_id = None;
        let mut pending = vec![root];
        while let Some(node) = pending.pop() {
            live_ids.insert(node.id.as_str());
            if node.focused {
                focused_id = Some(node.id.as_str());
            }
            pending.extend(node.children.iter().rev());
        }

        let root_element = self.sync_node(&document, root)?;
        sync_children(&self.host, &[root_element])?;
        // Move focus only after reconciliation: newly created controls cannot receive focus while
        // detached from the document.
        if let Some(id) = focused_id {
            if let Some(entry) = self.nodes.get(id) {
                let active = document
                    .active_element()
                    .is_some_and(|active| active.is_same_node(Some(entry.element.unchecked_ref())));
                if !active {
                    if let Some(html) = entry.element.dyn_ref::<web_sys::HtmlElement>() {
                        html.focus()?;
                    }
                }
            }
        }
        // Entries not encountered in the latest tree are now detached; dropping them removes
        // their listeners and releases the corresponding wasm closures.
        self.nodes.retain(|id, _| live_ids.contains(id.as_str()));
        Ok(())
    }

    fn sync_node(
        &mut self,
        document: &web_sys::Document,
        root: &SemanticNode,
    ) -> Result<Element, wasm_bindgen::JsValue> {
        // Build a post-order traversal iteratively so unusually deep but valid semantic trees do
        // not consume the Rust/Wasm call stack during DOM reconciliation.
        let mut postorder = Vec::new();
        let mut pending = vec![(root, false)];
        while let Some((node, visited)) = pending.pop() {
            if visited {
                postorder.push(node);
            } else {
                pending.push((node, true));
                pending.extend(node.children.iter().rev().map(|child| (child, false)));
            }
        }

        for node in postorder {
            let children = node
                .children
                .iter()
                .map(|child| {
                    self.nodes
                        .get(&child.id)
                        .map(|entry| entry.element.clone())
                        .ok_or_else(|| {
                            wasm_bindgen::JsValue::from_str(
                                "semantic child was not reconciled before its parent",
                            )
                        })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let entry = match self.nodes.remove(&node.id) {
                Some(entry) if entry.role == node.role && entry.actions == node.actions => entry,
                Some(entry) => {
                    drop(entry);
                    create_entry(document, node, Rc::clone(&self.callback))?
                }
                None => create_entry(document, node, Rc::clone(&self.callback))?,
            };
            update_node(&entry.element, node)?;
            if !matches!(
                node.role,
                SemanticRole::Text | SemanticRole::TextInput | SemanticRole::Image
            ) {
                sync_children(&entry.element, &children)?;
            }
            self.nodes.insert(node.id.clone(), entry);
        }

        self.nodes
            .get(&root.id)
            .map(|entry| entry.element.clone())
            .ok_or_else(|| wasm_bindgen::JsValue::from_str("semantic root was not reconciled"))
    }
}

#[cfg(target_arch = "wasm32")]
impl Drop for AccessibilityDomBridge {
    fn drop(&mut self) {
        while let Some(child) = self.host.first_child() {
            let _ = self.host.remove_child(&child);
        }
        self.nodes.clear();
    }
}

#[cfg(target_arch = "wasm32")]
fn emit_action(
    callback: &ActionCallback,
    id: String,
    action: SemanticAction,
    value: Option<String>,
) {
    {
        let mut state = callback.borrow_mut();
        state.pending.push_back(QueuedAction { id, action, value });
        if state.dispatching {
            return;
        }
        state.dispatching = true;
    }

    loop {
        let (pending, mut handler) = {
            let mut state = callback.borrow_mut();
            let Some(pending) = state.pending.pop_front() else {
                state.dispatching = false;
                return;
            };
            let Some(handler) = state.handler.take() else {
                state.dispatching = false;
                return;
            };
            (pending, handler)
        };
        handler(pending.id, pending.action, pending.value);
        callback.borrow_mut().handler = Some(handler);
    }
}

#[cfg(target_arch = "wasm32")]
fn create_entry(
    document: &web_sys::Document,
    node: &SemanticNode,
    callback: ActionCallback,
) -> Result<DomEntry, wasm_bindgen::JsValue> {
    let tag = tag_for_role(node.role);
    let element = document.create_element(tag)?;
    let target: EventTarget = element.clone().unchecked_into();
    let mut handlers = Vec::new();

    if node.actions.contains(&SemanticAction::Focus) {
        let callback = Rc::clone(&callback);
        let id = node.id.clone();
        let closure = Closure::<dyn FnMut(Event)>::new(move |_| {
            emit_action(&callback, id.clone(), SemanticAction::Focus, None);
        });
        target.add_event_listener_with_callback("focus", closure.as_ref().unchecked_ref())?;
        handlers.push(("focus", closure));
    }

    if matches!(
        node.role,
        SemanticRole::Button | SemanticRole::Checkbox | SemanticRole::Switch | SemanticRole::Link
    ) && node.actions.contains(&SemanticAction::Click)
    {
        let callback = Rc::clone(&callback);
        let id = node.id.clone();
        let closure = Closure::<dyn FnMut(Event)>::new(move |_| {
            emit_action(&callback, id.clone(), SemanticAction::Click, None);
        });
        target.add_event_listener_with_callback("click", closure.as_ref().unchecked_ref())?;
        handlers.push(("click", closure));
    }

    if node.role == SemanticRole::TextInput && node.actions.contains(&SemanticAction::SetValue) {
        let callback = Rc::clone(&callback);
        let id = node.id.clone();
        let input: HtmlInputElement = element.clone().dyn_into()?;
        let closure = Closure::<dyn FnMut(Event)>::new(move |_| {
            emit_action(
                &callback,
                id.clone(),
                SemanticAction::SetValue,
                Some(input.value()),
            );
        });
        target.add_event_listener_with_callback("input", closure.as_ref().unchecked_ref())?;
        handlers.push(("input", closure));
    }

    Ok(DomEntry {
        element,
        role: node.role,
        actions: node.actions.clone(),
        target,
        handlers,
    })
}

#[cfg(target_arch = "wasm32")]
fn tag_for_role(role: SemanticRole) -> &'static str {
    match role {
        SemanticRole::Window => "section",
        SemanticRole::Container => "div",
        SemanticRole::Button => "button",
        SemanticRole::Text => "span",
        SemanticRole::TextInput => "input",
        SemanticRole::Image | SemanticRole::Canvas => "div",
        SemanticRole::Checkbox | SemanticRole::Slider => "input",
        SemanticRole::Switch => "button",
        SemanticRole::Link => "a",
        SemanticRole::ProgressBar | SemanticRole::TabList | SemanticRole::ListItem => "div",
        SemanticRole::Tab => "button",
    }
}

#[cfg(target_arch = "wasm32")]
fn aria_role(role: SemanticRole, has_name: bool) -> Option<&'static str> {
    match role {
        SemanticRole::Window => Some("region"),
        SemanticRole::Container | SemanticRole::Canvas if has_name => Some("group"),
        SemanticRole::Container | SemanticRole::Canvas | SemanticRole::Text => None,
        SemanticRole::Button => Some("button"),
        SemanticRole::TextInput => Some("textbox"),
        SemanticRole::Image => Some("img"),
        SemanticRole::Checkbox => Some("checkbox"),
        SemanticRole::Switch => Some("switch"),
        SemanticRole::Slider => Some("slider"),
        SemanticRole::Link => Some("link"),
        SemanticRole::ProgressBar => Some("progressbar"),
        SemanticRole::TabList => Some("tablist"),
        SemanticRole::Tab => Some("tab"),
        SemanticRole::ListItem => Some("listitem"),
    }
}

#[cfg(target_arch = "wasm32")]
fn role_name(role: SemanticRole) -> &'static str {
    match role {
        SemanticRole::Window => "window",
        SemanticRole::Container => "container",
        SemanticRole::Button => "button",
        SemanticRole::Text => "text",
        SemanticRole::TextInput => "text-input",
        SemanticRole::Image => "image",
        SemanticRole::Canvas => "canvas",
        SemanticRole::Checkbox => "checkbox",
        SemanticRole::Switch => "switch",
        SemanticRole::Slider => "slider",
        SemanticRole::Link => "link",
        SemanticRole::ProgressBar => "progress-bar",
        SemanticRole::TabList => "tab-list",
        SemanticRole::Tab => "tab",
        SemanticRole::ListItem => "list-item",
    }
}

#[cfg(target_arch = "wasm32")]
fn update_node(element: &Element, node: &SemanticNode) -> Result<(), wasm_bindgen::JsValue> {
    element.set_attribute("data-rih-semantic-id", &node.id)?;
    element.set_attribute("data-rih-semantic-role", role_name(node.role))?;
    element.set_attribute("data-rih-x", &node.bounds.origin.x.to_string())?;
    element.set_attribute("data-rih-y", &node.bounds.origin.y.to_string())?;
    element.set_attribute("data-rih-width", &node.bounds.size.width.to_string())?;
    element.set_attribute("data-rih-height", &node.bounds.size.height.to_string())?;
    // Mirror the semantic bounds onto the DOM element so the accessibility tree and
    // the rasterized frame stay aligned within one CSS pixel.
    if let Some(html) = element.dyn_ref::<web_sys::HtmlElement>() {
        let style = html.style();
        let _ = style.set_property("position", "absolute");
        let _ = style.set_property("box-sizing", "border-box");
        let _ = style.set_property("left", &format!("{}px", node.bounds.origin.x));
        let _ = style.set_property("top", &format!("{}px", node.bounds.origin.y));
        let _ = style.set_property("width", &format!("{}px", node.bounds.size.width));
        let _ = style.set_property("height", &format!("{}px", node.bounds.size.height));
    }
    let has_name = node
        .label
        .as_deref()
        .is_some_and(|label| !label.trim().is_empty());
    if let Some(role) = aria_role(node.role, has_name) {
        element.set_attribute("role", role)?;
    } else {
        element.remove_attribute("role")?;
    }
    let accessibility_label = if node.role == SemanticRole::Text {
        None
    } else {
        node.label
            .as_deref()
            .filter(|label| !label.trim().is_empty())
    };
    if let Some(label) = accessibility_label {
        element.set_attribute("aria-label", label)?;
    } else {
        element.remove_attribute("aria-label")?;
    }
    if let Some(description) = node
        .description
        .as_deref()
        .filter(|description| !description.trim().is_empty())
    {
        element.set_attribute("aria-description", description)?;
    } else {
        element.remove_attribute("aria-description")?;
    }

    match node.role {
        SemanticRole::Text => {
            let content = node
                .label
                .as_deref()
                .filter(|label| !label.is_empty())
                .or(node.value.as_deref());
            element.set_text_content(content);
        }
        SemanticRole::Button => {
            // A bridged button may live inside an embedding application's form. Never inherit the
            // HTML default `submit` behavior for a semantic action control.
            element.set_attribute("type", "button")?;
            if node.children.is_empty() {
                element.set_text_content(node.label.as_deref());
            }
        }
        SemanticRole::TextInput => {
            element.set_attribute("type", "text")?;
            let input: HtmlInputElement = element.clone().dyn_into()?;
            let value = node.value.as_deref().unwrap_or_default();
            if input.value() != value {
                let document = element
                    .owner_document()
                    .ok_or_else(|| wasm_bindgen::JsValue::from_str("input has no document"))?;
                let active = document
                    .active_element()
                    .is_some_and(|active| active.is_same_node(Some(element.unchecked_ref())));
                let selection = if active {
                    Some((
                        input.selection_start()?,
                        input.selection_end()?,
                        input.selection_direction()?,
                    ))
                } else {
                    None
                };
                input.set_value(value);
                if let Some((Some(start), Some(end), Some(direction))) = selection {
                    let utf16_len = value.encode_utf16().count().min(u32::MAX as usize) as u32;
                    input.set_selection_range_with_direction(
                        start.min(utf16_len),
                        end.min(utf16_len),
                        &direction,
                    )?;
                }
            }
        }
        _ => {}
    }

    if node.actions.contains(&SemanticAction::Focus) {
        element.set_attribute("tabindex", "0")?;
    } else {
        element.remove_attribute("tabindex")?;
    }
    Ok(())
}

#[cfg(target_arch = "wasm32")]
fn sync_children(parent: &Element, desired: &[Element]) -> Result<(), wasm_bindgen::JsValue> {
    let mut cursor = parent.first_child();
    for element in desired {
        let child: &Node = element.unchecked_ref();
        if cursor
            .as_ref()
            .is_some_and(|current| current.is_same_node(Some(child)))
        {
            cursor = cursor.and_then(|current| current.next_sibling());
        } else {
            parent.insert_before(child, cursor.as_ref())?;
        }
    }
    while let Some(current) = cursor {
        cursor = current.next_sibling();
        parent.remove_child(&current)?;
    }
    Ok(())
}

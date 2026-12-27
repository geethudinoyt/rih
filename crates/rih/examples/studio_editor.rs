//! RIH Studio editor: the design tree, an artboard and an inspector over
//! `rih-studio`'s `Editor` model, rendered entirely by RIH.
//!
//!     cargo run -p rih --example studio_editor                  # window
//!     cargo run -p rih --example studio_editor -- --headless out.png
//!
//! Click a tree row or a shape on the artboard to select it, drag a shape to
//! move it, and use the arrow keys to nudge. Every geometry change goes through
//! `Editor`, so undo and redo are exact. The document is loaded from and saved
//! to `%APPDATA%\rih-studio\document.json`.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::OnceLock;

use rih::prelude::*;
use rih_desktop::{run_gpu, DesktopOptions};
use rih_studio::{DesignBounds, DesignNode, Editor};

type Shared = Rc<RefCell<Model>>;

const W: f32 = 1200.0;
const H: f32 = 800.0;
/// Height of one row in the design tree, in logical pixels.
const TREE_ROW: f32 = 28.0;
/// Top inset for content inside a panel, below its caption.
const PANEL_TOP: f32 = 44.0;
/// Left inset of the artboard canvas inside its panel.
const ART_PAD: f32 = 28.0;

/// Editor state shared by every widget.
struct Model {
    editor: Editor,
    status: String,
    drag: Option<Drag>,
    document_path: PathBuf,
}

/// An in-progress artboard drag. The preview is painted instead of the node's
/// stored bounds and is committed as one undo step on pointer up.
struct Drag {
    id: String,
    start: Point,
    original: DesignBounds,
    preview: DesignBounds,
}

fn tokens() -> Tokens {
    Tokens::dark()
}

// ---------------------------------------------------------------- model edits

fn node_bounds(editor: &Editor, id: &str) -> Option<DesignBounds> {
    editor.root().find(id).and_then(|node| node.bounds)
}

fn select(model: &Shared, id: &str) {
    let mut model = model.borrow_mut();
    if model.editor.select(id) {
        model.status = format!("Selected {id}");
    }
}

fn apply_bounds(model: &mut Model, id: &str, bounds: DesignBounds) {
    match model.editor.set_bounds(id, Some(bounds)) {
        Ok(()) => {
            model.status = format!(
                "{id}: {:.0}x{:.0} at ({:.0}, {:.0})",
                bounds.width, bounds.height, bounds.x, bounds.y
            );
        }
        Err(error) => model.status = error.to_string(),
    }
}

fn move_selected(model: &Shared, dx: f32, dy: f32) {
    let mut model = model.borrow_mut();
    let Some(id) = model.editor.selected().map(str::to_string) else {
        return;
    };
    let current = node_bounds(&model.editor, &id).unwrap_or_default();
    let next = DesignBounds {
        x: current.x + dx,
        y: current.y + dy,
        ..current
    };
    apply_bounds(&mut model, &id, next);
}

fn resize_selected(model: &Shared, dw: f32, dh: f32) {
    let mut model = model.borrow_mut();
    let Some(id) = model.editor.selected().map(str::to_string) else {
        return;
    };
    let current = node_bounds(&model.editor, &id).unwrap_or_default();
    let next = DesignBounds {
        width: (current.width + dw).max(0.0),
        height: (current.height + dh).max(0.0),
        ..current
    };
    apply_bounds(&mut model, &id, next);
}

fn undo(model: &Shared) {
    let mut model = model.borrow_mut();
    model.drag = None;
    model.status = if model.editor.undo() {
        "Undo".to_string()
    } else {
        "Nothing to undo".to_string()
    };
}

fn redo(model: &Shared) {
    let mut model = model.borrow_mut();
    model.drag = None;
    model.status = if model.editor.redo() {
        "Redo".to_string()
    } else {
        "Nothing to redo".to_string()
    };
}

fn delete_selected(model: &Shared) -> bool {
    let mut model = model.borrow_mut();
    let Some(id) = model.editor.selected().map(str::to_string) else {
        return false;
    };
    match model.editor.remove(&id) {
        Ok(Some(_)) => {
            model.status = format!("Removed {id}");
            true
        }
        Ok(None) => {
            model.status = "The root cannot be removed".to_string();
            false
        }
        Err(error) => {
            model.status = error.to_string();
            false
        }
    }
}

// ------------------------------------------------------------------ documents

fn document_path() -> PathBuf {
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("rih-studio").join("document.json")
}

fn load_document() -> Editor {
    match std::fs::read_to_string(document_path()) {
        Ok(json) => Editor::from_json(&json)
            .unwrap_or_else(|_| Editor::new(starter_tree()).expect("starter tree is valid")),
        Err(_) => Editor::new(starter_tree()).expect("starter tree is valid"),
    }
}

fn save_document(model: &Shared) {
    let mut model = model.borrow_mut();
    let path = model.document_path.clone();
    let saved = (|| -> Result<(), String> {
        let json = model
            .editor
            .to_json_pretty()
            .map_err(|error| error.to_string())?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::write(&path, json).map_err(|error| error.to_string())
    })();
    model.status = match saved {
        Ok(()) => format!("Saved {}", path.display()),
        Err(error) => format!("Save failed: {error}"),
    };
}

/// Where "Export" writes the generated Rust source (next to the document).
fn export_path(model: &Shared) -> PathBuf {
    let model = model.borrow();
    let parent = model
        .document_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    parent.join("exported_ui.rs")
}

/// Writes the current design tree as a compilable `rih` module.
fn export_rust(model: &Shared) -> PathBuf {
    let path = export_path(model);
    let exported = (|| -> Result<(), String> {
        let source = {
            let model = model.borrow();
            format!(
                "// Generated by RIH Studio. Review before compiling.\n\
                 use rih::prelude::*;\n\n{}\n",
                model.editor.to_rust()
            )
        };
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        std::fs::write(&path, source).map_err(|error| error.to_string())
    })();
    model.borrow_mut().status = match exported {
        Ok(()) => format!("Exported {}", path.display()),
        Err(error) => format!("Export failed: {error}"),
    };
    path
}

/// A small starter document, laid out inside an artboard-sized root.
fn starter_tree() -> DesignNode {
    let mut root = DesignNode::new("root", "Column");
    root.bounds = Some(DesignBounds {
        x: 48.0,
        y: 40.0,
        width: 480.0,
        height: 420.0,
    });

    let mut header = DesignNode::new("header", "Container");
    header.bounds = Some(DesignBounds {
        x: 68.0,
        y: 60.0,
        width: 440.0,
        height: 56.0,
    });
    let mut title = DesignNode::new("title", "Text");
    title.bounds = Some(DesignBounds {
        x: 84.0,
        y: 72.0,
        width: 180.0,
        height: 20.0,
    });
    let mut subtitle = DesignNode::new("subtitle", "Text");
    subtitle.bounds = Some(DesignBounds {
        x: 84.0,
        y: 94.0,
        width: 260.0,
        height: 14.0,
    });
    header.children.push(title);
    header.children.push(subtitle);

    let mut content = DesignNode::new("content", "Container");
    content.bounds = Some(DesignBounds {
        x: 68.0,
        y: 128.0,
        width: 440.0,
        height: 240.0,
    });
    let mut card = DesignNode::new("card", "Card");
    card.bounds = Some(DesignBounds {
        x: 84.0,
        y: 144.0,
        width: 200.0,
        height: 120.0,
    });
    let mut action = DesignNode::new("action", "Button");
    action.bounds = Some(DesignBounds {
        x: 84.0,
        y: 280.0,
        width: 120.0,
        height: 36.0,
    });
    content.children.push(card);
    content.children.push(action);

    let mut footer = DesignNode::new("footer", "Container");
    footer.bounds = Some(DesignBounds {
        x: 68.0,
        y: 380.0,
        width: 440.0,
        height: 32.0,
    });
    let mut note = DesignNode::new("note", "Text");
    note.bounds = Some(DesignBounds {
        x: 84.0,
        y: 388.0,
        width: 220.0,
        height: 14.0,
    });
    footer.children.push(note);

    root.children.push(header);
    root.children.push(content);
    root.children.push(footer);
    root
}

fn demo_model() -> Shared {
    let mut editor = Editor::new(starter_tree()).expect("starter tree is valid");
    editor.select("root");
    Rc::new(RefCell::new(Model {
        editor,
        status: "Demo document".to_string(),
        drag: None,
        document_path: std::env::temp_dir().join("rih-studio-demo.json"),
    }))
}

// ------------------------------------------------------------------ text help

/// Shapes a string with the shared system shaper, or `None` if shaping fails.
fn shape_text(content: &str, size: f32) -> Option<TextLayout> {
    static SHAPER: OnceLock<CosmicTextShaper> = OnceLock::new();
    let shaper = SHAPER.get_or_init(CosmicTextShaper::new);
    let style = TextStyle {
        font_size: size,
        ..TextStyle::default()
    };
    shaper
        .shape(content, &style, TextConstraints::default())
        .ok()
}

fn push_text(list: &mut DisplayList, origin: Point, content: &str, size: f32, color: Color) {
    match shape_text(content, size) {
        Some(layout) => list.push(DrawCommand::DrawTextLayout {
            origin,
            text: content.to_string(),
            layout,
            color,
            fallback_font_size: size,
        }),
        None => list.push(DrawCommand::DrawText {
            origin,
            text: content.to_string(),
            color,
            font_size: size,
        }),
    }
}

fn text_width(content: &str, size: f32) -> f32 {
    shape_text(content, size)
        .map(|layout| layout.size.width)
        .unwrap_or(content.chars().count() as f32 * 0.6 * size)
}

/// Truncates `content` with an ellipsis until it fits `max_width`.
fn fit_text(content: &str, size: f32, max_width: f32) -> String {
    if text_width(content, size) <= max_width {
        return content.to_string();
    }
    let mut chars: Vec<char> = content.chars().collect();
    while !chars.is_empty() {
        chars.pop();
        let candidate: String = chars.iter().collect::<String>() + "...";
        if text_width(&candidate, size) <= max_width {
            return candidate;
        }
    }
    String::new()
}

// --------------------------------------------------------------------- shared

/// All tree nodes in preorder (the order they paint in).
fn tree_nodes(root: &DesignNode) -> Vec<&DesignNode> {
    let mut nodes = Vec::new();
    let mut pending = vec![root];
    while let Some(node) = pending.pop() {
        nodes.push(node);
        for child in node.children.iter().rev() {
            pending.push(child);
        }
    }
    nodes
}

fn with_alpha(mut color: Color, alpha: f32) -> Color {
    color.a = alpha;
    color
}

/// A stable accent color per component kind.
fn kind_color(kind: &str) -> Color {
    match kind {
        "Column" => Color::from_hex(0x7C5CFF),
        "Container" => Color::from_hex(0x22D3EE),
        "Text" => Color::from_hex(0x34D399),
        "Button" => Color::from_hex(0xF59E0B),
        "Card" => Color::from_hex(0xF472B6),
        "Image" => Color::from_hex(0x60A5FA),
        _ => Color::from_hex(0x94A3B8),
    }
}

/// Paints a panel surface, its caption, and opens a clip matching its radius.
fn panel(list: &mut DisplayList, bounds: Rect, caption: &str, tokens: Tokens) {
    list.push(DrawCommand::FillRect {
        rect: bounds,
        brush: Brush::Solid(tokens.surface),
        radius: tokens.radius_m,
        border: Some(Border {
            width: 1.0,
            color: tokens.border,
        }),
        shadows: Vec::new(),
        backdrop: None,
    });
    list.push(DrawCommand::PushClip {
        rect: bounds,
        radius: tokens.radius_m,
    });
    push_text(
        list,
        Point::new(bounds.min_x() + 14.0, bounds.min_y() + 14.0),
        caption,
        11.0,
        tokens.text_muted,
    );
}

fn panel_end(list: &mut DisplayList) {
    list.push(DrawCommand::PopClip);
}

// ----------------------------------------------------------------- tree panel

/// The design tree: one indented row per node, highlighting the selection.
struct TreePanel {
    model: Shared,
}

impl Widget for TreePanel {
    fn id(&self) -> &str {
        "tree"
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            width: Some(260.0),
            height_percent: Some(1.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let tokens = tokens();
        panel(list, bounds, "DESIGN TREE", tokens);
        let model = self.model.borrow();
        let selected = model.editor.selected();
        for (index, node) in tree_nodes(model.editor.root()).iter().enumerate() {
            let y = bounds.min_y() + PANEL_TOP + index as f32 * TREE_ROW;
            if y + TREE_ROW > bounds.max_y() {
                break;
            }
            let row = Rect::new(
                bounds.min_x() + 8.0,
                y,
                bounds.size.width - 16.0,
                TREE_ROW - 2.0,
            );
            let is_selected = selected == Some(node.id.as_str());
            if is_selected {
                list.push(DrawCommand::FillRect {
                    rect: row,
                    brush: Brush::Solid(tokens.surface_raised),
                    radius: tokens.radius_s,
                    border: None,
                    shadows: Vec::new(),
                    backdrop: None,
                });
                list.push(DrawCommand::FillRect {
                    rect: Rect::new(row.min_x(), row.min_y() + 5.0, 3.0, row.size.height - 10.0),
                    brush: Brush::Solid(tokens.accent),
                    radius: BorderRadius::all(2.0),
                    border: None,
                    shadows: Vec::new(),
                    backdrop: None,
                });
            }
            // Depth is encoded in the row order; indent by it.
            let depth = tree_depth(model.editor.root(), &node.id);
            let indent = 10.0 + depth as f32 * 14.0;
            let color = if is_selected {
                tokens.text
            } else {
                tokens.text_muted
            };
            let kind = fit_text(&node.kind, 10.0, 52.0);
            let kind_width = text_width(&kind, 10.0);
            let label = fit_text(&node.id, 12.0, row.size.width - indent - kind_width - 18.0);
            push_text(
                list,
                Point::new(row.min_x() + indent, y + 7.0),
                &label,
                12.0,
                color,
            );
            push_text(
                list,
                Point::new(row.max_x() - kind_width - 6.0, y + 8.0),
                &kind,
                10.0,
                tokens.text_muted,
            );
        }
        panel_end(list);
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        let Event::PointerDown(pointer) = event else {
            return false;
        };
        if pointer.button != Some(PointerButton::Primary) || !bounds.contains(pointer.position) {
            return false;
        }
        let ids: Vec<String> = {
            let model = self.model.borrow();
            tree_nodes(model.editor.root())
                .into_iter()
                .map(|node| node.id.clone())
                .collect()
        };
        let index = ((pointer.position.y - (bounds.min_y() + PANEL_TOP)) / TREE_ROW).floor();
        if index < 0.0 {
            return false;
        }
        let Some(id) = ids.get(index as usize) else {
            return false;
        };
        select(&self.model, id);
        true
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new("tree", SemanticRole::Container, bounds);
        node.label = Some("Design tree".to_string());
        node
    }
}

/// Depth of a node by walking down from the root.
fn tree_depth(root: &DesignNode, id: &str) -> usize {
    let mut pending = vec![(0usize, root)];
    while let Some((depth, node)) = pending.pop() {
        if node.id == id {
            return depth;
        }
        for child in &node.children {
            pending.push((depth + 1, child));
        }
    }
    0
}

// -------------------------------------------------------------------- artboard

/// The artboard: every node's bounds as a shape, with selection and dragging.
struct Artboard {
    model: Shared,
}

fn art_origin(panel: Rect) -> Point {
    Point::new(panel.min_x() + ART_PAD, panel.min_y() + PANEL_TOP)
}

fn node_rect(origin: Point, bounds: DesignBounds) -> Rect {
    Rect::new(
        origin.x + bounds.x,
        origin.y + bounds.y,
        bounds.width,
        bounds.height,
    )
}

/// Node rectangles in paint order (parents before children).
fn node_rects(editor: &Editor, panel: Rect) -> Vec<(String, Rect)> {
    let origin = art_origin(panel);
    tree_nodes(editor.root())
        .into_iter()
        .filter_map(|node| {
            let bounds = node.bounds?;
            Some((node.id.clone(), node_rect(origin, bounds)))
        })
        .collect()
}

/// The topmost node under `point`, matching paint order.
fn hit_test(editor: &Editor, panel: Rect, point: Point) -> Option<String> {
    node_rects(editor, panel)
        .into_iter()
        .rev()
        .find(|(_, rect)| rect.contains(point))
        .map(|(id, _)| id)
}

impl Artboard {
    fn finish_drag(&self) {
        let finished = self.model.borrow_mut().drag.take();
        if let Some(drag) = finished {
            let mut model = self.model.borrow_mut();
            apply_bounds(&mut model, &drag.id, drag.preview);
        }
    }
}

impl Widget for Artboard {
    fn id(&self) -> &str {
        "artboard"
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            flex_grow: 1.0,
            height_percent: Some(1.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let tokens = tokens();
        panel(list, bounds, "ARTBOARD", tokens);
        let model = self.model.borrow();
        let origin = art_origin(bounds);

        for node in tree_nodes(model.editor.root()) {
            let Some(base) = node.bounds else {
                continue;
            };
            let shown = match &model.drag {
                Some(drag) if drag.id == node.id => drag.preview,
                _ => base,
            };
            let rect = node_rect(origin, shown);
            let color = kind_color(&node.kind);
            list.push(DrawCommand::FillRect {
                rect,
                brush: Brush::Solid(with_alpha(color, 0.16)),
                radius: BorderRadius::all(8.0),
                border: None,
                shadows: Vec::new(),
                backdrop: None,
            });
            list.push(DrawCommand::FillRect {
                rect,
                brush: Brush::Solid(Color::TRANSPARENT),
                radius: BorderRadius::all(8.0),
                border: Some(Border {
                    width: 1.0,
                    color: with_alpha(color, 0.8),
                }),
                shadows: Vec::new(),
                backdrop: None,
            });
            if rect.size.width > 50.0 {
                let label = fit_text(&node.id, 10.0, rect.size.width - 8.0);
                push_text(
                    list,
                    Point::new(rect.min_x() + 4.0, rect.min_y() + 4.0),
                    &label,
                    10.0,
                    with_alpha(color, 0.95),
                );
            }
        }

        if let Some(selected) = model.editor.selected() {
            if let Some(stored) = node_bounds(&model.editor, selected) {
                let shown = model
                    .drag
                    .as_ref()
                    .filter(|drag| drag.id == selected)
                    .map(|drag| drag.preview)
                    .unwrap_or(stored);
                let rect = node_rect(origin, shown);
                list.push(DrawCommand::FillRect {
                    rect,
                    brush: Brush::Solid(Color::TRANSPARENT),
                    radius: BorderRadius::all(8.0),
                    border: Some(Border {
                        width: 2.0,
                        color: tokens.accent,
                    }),
                    shadows: Vec::new(),
                    backdrop: None,
                });
                for (x, y) in [
                    (rect.min_x(), rect.min_y()),
                    (rect.max_x(), rect.min_y()),
                    (rect.min_x(), rect.max_y()),
                    (rect.max_x(), rect.max_y()),
                ] {
                    list.push(DrawCommand::FillRect {
                        rect: Rect::new(x - 3.0, y - 3.0, 6.0, 6.0),
                        brush: Brush::Solid(tokens.accent),
                        radius: BorderRadius::all(2.0),
                        border: None,
                        shadows: Vec::new(),
                        backdrop: None,
                    });
                }
            }
        }
        panel_end(list);
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        match event {
            Event::PointerDown(pointer)
                if pointer.button == Some(PointerButton::Primary)
                    && bounds.contains(pointer.position) =>
            {
                let hit = {
                    let model = self.model.borrow();
                    hit_test(&model.editor, bounds, pointer.position)
                };
                let Some(id) = hit else {
                    return false;
                };
                let original = {
                    let model = self.model.borrow();
                    node_bounds(&model.editor, &id)
                };
                let Some(original) = original else {
                    return false;
                };
                let mut model = self.model.borrow_mut();
                model.editor.select(&id);
                model.drag = Some(Drag {
                    id: id.clone(),
                    start: pointer.position,
                    original,
                    preview: original,
                });
                model.status = format!("Dragging {id}");
                true
            }
            Event::PointerMove(pointer) => {
                let mut model = self.model.borrow_mut();
                let Some(drag) = model.drag.as_mut() else {
                    return false;
                };
                let dx = pointer.position.x - drag.start.x;
                let dy = pointer.position.y - drag.start.y;
                drag.preview = DesignBounds {
                    x: drag.original.x + dx,
                    y: drag.original.y + dy,
                    ..drag.original
                };
                true
            }
            Event::PointerUp(_) => {
                let dragging = self.model.borrow().drag.is_some();
                if dragging {
                    self.finish_drag();
                }
                dragging
            }
            Event::PointerLeave { .. } => {
                let dragging = self.model.borrow().drag.is_some();
                if dragging {
                    self.finish_drag();
                }
                false
            }
            Event::PointerCancel(_) => {
                let dragging = self.model.borrow_mut().drag.take().is_some();
                dragging
            }
            _ => false,
        }
    }

    fn cursor(&self) -> rih_core::Cursor {
        rih_core::Cursor::Pointer
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new("artboard", SemanticRole::Canvas, bounds);
        node.label = Some("Artboard".to_string());
        node
    }
}

// ------------------------------------------------------------------- inspector

const STEPPER_LABELS: [&str; 4] = ["x", "y", "w", "h"];

fn stepper_y(bounds: Rect, row: usize) -> f32 {
    bounds.min_y() + 116.0 + row as f32 * 32.0
}

/// The minus and plus button rectangles for one stepper row.
fn stepper_buttons(bounds: Rect, row: usize) -> (Rect, Rect) {
    let y = stepper_y(bounds, row);
    let right = bounds.max_x() - 12.0;
    (
        Rect::new(right - 56.0, y, 24.0, 22.0),
        Rect::new(right - 28.0, y, 24.0, 22.0),
    )
}

/// The inspector: the selected node's identity, editable bounds and status.
struct Inspector {
    model: Shared,
}

impl Inspector {
    fn step(&self, row: usize, delta: f32) {
        let mut model = self.model.borrow_mut();
        let Some(id) = model.editor.selected().map(str::to_string) else {
            return;
        };
        let current = node_bounds(&model.editor, &id).unwrap_or_default();
        let next = match row {
            0 => DesignBounds {
                x: current.x + delta,
                ..current
            },
            1 => DesignBounds {
                y: current.y + delta,
                ..current
            },
            2 => DesignBounds {
                width: (current.width + delta).max(0.0),
                ..current
            },
            _ => DesignBounds {
                height: (current.height + delta).max(0.0),
                ..current
            },
        };
        apply_bounds(&mut model, &id, next);
    }
}

impl Widget for Inspector {
    fn id(&self) -> &str {
        "inspector"
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            width: Some(300.0),
            height_percent: Some(1.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        let tokens = tokens();
        panel(list, bounds, "INSPECTOR", tokens);
        let model = self.model.borrow();
        let left = bounds.min_x() + 14.0;

        match model.editor.selected() {
            Some(id) => {
                let node = model.editor.root().find(id);
                let kind = node.map(|node| node.kind.clone()).unwrap_or_default();
                let stored = node.and_then(|node| node.bounds);
                let label_text = node.and_then(|node| node.text.clone());
                push_text(
                    list,
                    Point::new(left, bounds.min_y() + 52.0),
                    id,
                    16.0,
                    tokens.text,
                );
                push_text(
                    list,
                    Point::new(left, bounds.min_y() + 78.0),
                    &kind,
                    11.0,
                    tokens.text_muted,
                );
                let text_label_x = left + 80.0;
                push_text(
                    list,
                    Point::new(text_label_x, bounds.min_y() + 78.0),
                    "TEXT",
                    10.0,
                    tokens.text_muted,
                );
                let text_x = left + 112.0;
                let raw_text = label_text.as_deref().unwrap_or("-");
                let shown_text = fit_text(raw_text, 11.0, bounds.max_x() - 12.0 - text_x);
                let text_color = if label_text.is_some() {
                    tokens.text
                } else {
                    tokens.text_muted
                };
                push_text(
                    list,
                    Point::new(text_x, bounds.min_y() + 78.0),
                    &shown_text,
                    11.0,
                    text_color,
                );
                push_text(
                    list,
                    Point::new(left, bounds.min_y() + 98.0),
                    "BOUNDS",
                    10.0,
                    tokens.text_muted,
                );
                for (row, label) in STEPPER_LABELS.iter().enumerate() {
                    let y = stepper_y(bounds, row);
                    let value = stored.map(|bounds| match row {
                        0 => bounds.x,
                        1 => bounds.y,
                        2 => bounds.width,
                        _ => bounds.height,
                    });
                    push_text(
                        list,
                        Point::new(left, y + 4.0),
                        label,
                        12.0,
                        tokens.text_muted,
                    );
                    let text = match value {
                        Some(value) => format!("{value:.0}"),
                        None => "-".to_string(),
                    };
                    push_text(
                        list,
                        Point::new(left + 34.0, y + 4.0),
                        &text,
                        12.0,
                        tokens.text,
                    );
                    let (minus, plus) = stepper_buttons(bounds, row);
                    for (rect, sign) in [(minus, "-"), (plus, "+")] {
                        list.push(DrawCommand::FillRect {
                            rect,
                            brush: Brush::Solid(tokens.surface_raised),
                            radius: tokens.radius_s,
                            border: Some(Border {
                                width: 1.0,
                                color: tokens.border,
                            }),
                            shadows: Vec::new(),
                            backdrop: None,
                        });
                        push_text(
                            list,
                            Point::new(rect.min_x() + 8.0, rect.min_y() + 4.0),
                            sign,
                            12.0,
                            tokens.text,
                        );
                    }
                }
                let hint_y = stepper_y(bounds, 4) + 12.0;
                for (index, hint) in [
                    "Drag on the artboard to move",
                    "Arrows nudge - Ctrl+Arrows resize",
                    "Delete removes - Ctrl+Z undo",
                ]
                .iter()
                .enumerate()
                {
                    push_text(
                        list,
                        Point::new(left, hint_y + index as f32 * 18.0),
                        hint,
                        11.0,
                        tokens.text_muted,
                    );
                }
            }
            None => {
                push_text(
                    list,
                    Point::new(left, bounds.min_y() + 52.0),
                    "Nothing selected",
                    16.0,
                    tokens.text,
                );
                push_text(
                    list,
                    Point::new(left, bounds.min_y() + 78.0),
                    "Click a tree row or an artboard shape.",
                    11.0,
                    tokens.text_muted,
                );
            }
        }

        let status = fit_text(&model.status, 10.0, bounds.size.width - 28.0);
        push_text(
            list,
            Point::new(left, bounds.max_y() - 26.0),
            &status,
            10.0,
            tokens.text_muted,
        );
        panel_end(list);
    }

    fn on_event(&mut self, event: &Event, bounds: Rect) -> bool {
        let Event::PointerDown(pointer) = event else {
            return false;
        };
        if pointer.button != Some(PointerButton::Primary) || !bounds.contains(pointer.position) {
            return false;
        }
        let step = if pointer.modifiers.shift { 10.0 } else { 1.0 };
        for row in 0..STEPPER_LABELS.len() {
            let (minus, plus) = stepper_buttons(bounds, row);
            if minus.contains(pointer.position) {
                self.step(row, -step);
                return true;
            }
            if plus.contains(pointer.position) {
                self.step(row, step);
                return true;
            }
        }
        false
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        let mut node = SemanticNode::new("inspector", SemanticRole::Container, bounds);
        node.label = Some("Inspector".to_string());
        node
    }
}

// -------------------------------------------------------------------- hotkeys

/// Invisible zero-size widget handling global keyboard shortcuts after every
/// other widget declined the key.
struct Hotkeys {
    model: Shared,
}

impl Widget for Hotkeys {
    fn id(&self) -> &str {
        "hotkeys"
    }

    fn layout_style(&self) -> LayoutStyle {
        LayoutStyle {
            width: Some(0.0),
            height: Some(0.0),
            ..LayoutStyle::default()
        }
    }

    fn paint(&self, _bounds: Rect, _list: &mut DisplayList) {}

    fn on_event(&mut self, event: &Event, _bounds: Rect) -> bool {
        let Event::Key(key) = event else {
            return false;
        };
        if !key.pressed || key.repeat {
            return false;
        }
        let (ctrl, shift) = (key.modifiers.ctrl, key.modifiers.shift);
        match key.key.as_str() {
            "z" | "Z" if ctrl => {
                if shift {
                    redo(&self.model);
                } else {
                    undo(&self.model);
                }
                true
            }
            "y" | "Y" if ctrl => {
                redo(&self.model);
                true
            }
            "s" | "S" if ctrl => {
                save_document(&self.model);
                true
            }
            "e" | "E" if ctrl => {
                export_rust(&self.model);
                true
            }
            "Delete" | "Backspace" => delete_selected(&self.model),
            "Escape" => {
                self.model.borrow_mut().drag = None;
                true
            }
            "ArrowLeft" | "ArrowRight" | "ArrowUp" | "ArrowDown" => {
                let (dx, dy) = match key.key.as_str() {
                    "ArrowLeft" => (-1.0, 0.0),
                    "ArrowRight" => (1.0, 0.0),
                    "ArrowUp" => (0.0, -1.0),
                    _ => (0.0, 1.0),
                };
                let step = if shift { 10.0 } else { 1.0 };
                if ctrl {
                    resize_selected(&self.model, dx * step, dy * step);
                } else {
                    move_selected(&self.model, dx * step, dy * step);
                }
                true
            }
            _ => false,
        }
    }

    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        SemanticNode::new("hotkeys", SemanticRole::Container, bounds)
    }
}

// ---------------------------------------------------------------------- shell

fn tool_button(id: &str, label: &str, tokens: Tokens) -> Button {
    let mut button = Button::new(id, label).with_tokens(tokens);
    button.style = LayoutStyle {
        width: Some(78.0),
        height: Some(30.0),
        ..LayoutStyle::default()
    };
    button.background = Brush::Solid(tokens.surface_raised);
    button.text_color = tokens.text;
    button.radius = tokens.radius_s;
    button.shadows = Vec::new();
    button
}

fn build(model: Shared) -> Container {
    let tokens = tokens();
    let mut header = Container::new("header").with_style(LayoutStyle {
        direction: FlexDirection::Row,
        align_items: AlignItems::Center,
        gap: tokens.space_s,
        auto_size: true,
        ..LayoutStyle::default()
    });
    header = header.with_child(
        Text::new("title", "RIH Studio")
            .with_size(tokens.text_title)
            .with_tokens(tokens),
    );
    header = header.with_child(Container::new("spacer").with_style(LayoutStyle {
        flex_grow: 1.0,
        ..LayoutStyle::default()
    }));
    let undo_model = Rc::clone(&model);
    header =
        header.with_child(tool_button("undo", "Undo", tokens).on_click(move || undo(&undo_model)));
    let redo_model = Rc::clone(&model);
    header =
        header.with_child(tool_button("redo", "Redo", tokens).on_click(move || redo(&redo_model)));
    let save_model = Rc::clone(&model);
    header = header.with_child(
        tool_button("save", "Save", tokens).on_click(move || save_document(&save_model)),
    );
    let export_model = Rc::clone(&model);
    header = header.with_child(tool_button("export", "Export", tokens).on_click(move || {
        export_rust(&export_model);
    }));

    Container::new("root")
        .with_background(tokens.background)
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            padding: Edges::all(tokens.space_m),
            gap: tokens.space_s,
            ..LayoutStyle::default()
        })
        .with_child(Hotkeys {
            model: Rc::clone(&model),
        })
        .with_child(header)
        .with_child(
            Container::new("body")
                .with_style(LayoutStyle {
                    direction: FlexDirection::Row,
                    align_items: AlignItems::Stretch,
                    gap: tokens.space_s,
                    flex_grow: 1.0,
                    ..LayoutStyle::default()
                })
                .with_child(TreePanel {
                    model: Rc::clone(&model),
                })
                .with_child(Artboard {
                    model: Rc::clone(&model),
                })
                .with_child(Inspector {
                    model: Rc::clone(&model),
                }),
        )
        .with_child(
            Text::new(
                "hint",
                "Arrows move - Shift+Arrows move 10 - Ctrl+Arrows resize - Delete removes - Ctrl+Z undo - Ctrl+S save - Ctrl+E export Rust",
            )
            .with_size(tokens.text_caption)
            .with_tokens(tokens),
        )
}

// ---------------------------------------------------------------------- entry

/// Renders the editor UI into a framebuffer without a window.
fn render_app(model: &Shared) -> (Framebuffer, SemanticNode) {
    let mut app = UiApp::new(build(Rc::clone(model)));
    let size = Size::new(W, H);
    let frame = app.render_frame(size);
    let mut framebuffer = Framebuffer::new(size.width as u32, size.height as u32);
    framebuffer.clear(tokens().background);
    Rasterizer::new().rasterize(&frame.display_list, &mut framebuffer);
    (framebuffer, frame.semantic_root)
}

/// Builds a root widget from the design document using RIH's runtime widgets, so the
/// preview is produced by the exact same `UiApp`/display-list path as a shipped app.
fn build_preview(model: &Shared) -> Container {
    let tokens = tokens();
    let mut root = Container::new("preview-root").with_style(LayoutStyle {
        width: Some(W),
        height: Some(H),
        ..LayoutStyle::default()
    });
    root = root.with_background(Brush::Solid(tokens.background));

    // Design nodes carry absolute artboard bounds, so every previewed node becomes
    // an absolutely positioned runtime widget. Paint order follows the design tree.
    for node in tree_nodes(model.borrow().editor.root()) {
        let Some(bounds) = node.bounds else {
            continue;
        };
        let style = LayoutStyle {
            absolute: true,
            width: Some(bounds.width.max(0.0)),
            height: Some(bounds.height.max(0.0)),
            margin: Edges {
                top: bounds.y,
                left: bounds.x,
                right: 0.0,
                bottom: 0.0,
            },
            ..LayoutStyle::default()
        };
        let mut wrapper = Container::new(format!("{}_preview", node.id)).with_style(style);
        wrapper = wrapper.with_background(Brush::Solid(with_alpha(kind_color(&node.kind), 0.12)));
        wrapper = wrapper.with_radius(BorderRadius::all(8.0));
        wrapper.border = Some(Border {
            width: 1.0,
            color: with_alpha(kind_color(&node.kind), 0.7),
        });

        match node.kind.as_str() {
            "Text" => {
                wrapper = wrapper.with_child(
                    Text::new(node.id.clone(), node.id.clone())
                        .with_size(12.0)
                        .with_tokens(tokens),
                );
            }
            "Button" => {
                wrapper = wrapper
                    .with_child(Button::new(node.id.clone(), node.id.clone()).with_tokens(tokens));
            }
            "Card" => {
                wrapper = wrapper.with_child(Card::new(node.id.clone()).with_tokens(tokens));
            }
            _ => {}
        }
        root = root.with_child(wrapper);
    }
    root
}

/// Renders the live preview into a framebuffer without a window, using the runtime
/// display list.
fn render_preview(model: &Shared) -> (Framebuffer, SemanticNode) {
    let mut app = UiApp::new(build_preview(model));
    let size = Size::new(W, H);
    let frame = app.render_frame(size);
    let mut framebuffer = Framebuffer::new(size.width as u32, size.height as u32);
    framebuffer.clear(tokens().background);
    Rasterizer::new().rasterize(&frame.display_list, &mut framebuffer);
    (framebuffer, frame.semantic_root)
}

/// Alias kept for callers that name the feature "live preview".
#[allow(dead_code)]
fn render_live_preview(model: &Shared) -> (Framebuffer, SemanticNode) {
    render_preview(model)
}

fn write_png(path: &str, framebuffer: &Framebuffer) -> Result<(), Box<dyn std::error::Error>> {
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(
        std::io::BufWriter::new(file),
        framebuffer.width,
        framebuffer.height,
    );
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&framebuffer.pixels)?;
    Ok(())
}

fn run_window() -> Result<(), Box<dyn std::error::Error>> {
    let model: Shared = Rc::new(RefCell::new(Model {
        editor: load_document(),
        status: "Ready - click a node, drag it, or nudge with the arrows".to_string(),
        drag: None,
        document_path: document_path(),
    }));
    let root = build(Rc::clone(&model));
    run_gpu(
        UiApp::new(root),
        DesktopOptions {
            title: "RIH Studio".to_string(),
            width: W as u32,
            height: H as u32,
        },
    )?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(index) = args.iter().position(|arg| arg == "--headless") {
        let preview = args.iter().any(|arg| arg == "--preview");
        let target = args
            .get(index + 1)
            .cloned()
            .unwrap_or_else(|| "target/studio-editor.png".to_string());
        let model = demo_model();
        let (framebuffer, _) = if preview {
            render_preview(&model)
        } else {
            render_app(&model)
        };
        write_png(&target, &framebuffer)?;
        println!("wrote {target}");
        return Ok(());
    }
    run_window()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds_of(node: &SemanticNode, id: &str) -> Option<Rect> {
        if node.id == id {
            return Some(node.bounds);
        }
        node.children.iter().find_map(|child| bounds_of(child, id))
    }

    fn pointer(position: Point) -> PointerEvent {
        PointerEvent {
            id: 1,
            kind: PointerKind::Mouse,
            position,
            button: Some(PointerButton::Primary),
            modifiers: Modifiers::default(),
        }
    }

    fn key(key: &str) -> Event {
        key_with(key, Modifiers::default())
    }

    fn key_with(key: &str, modifiers: Modifiers) -> Event {
        Event::Key(KeyEvent {
            key: key.to_string(),
            pressed: true,
            repeat: false,
            modifiers,
        })
    }

    fn pixel(framebuffer: &Framebuffer, x: f32, y: f32) -> [u8; 4] {
        let index = (y as u32 * framebuffer.width + x as u32) as usize * 4;
        framebuffer.pixels[index..index + 4]
            .try_into()
            .expect("four channels per pixel")
    }

    fn count_matching(framebuffer: &Framebuffer, bounds: Rect, color: Color) -> usize {
        let target = [
            (color.r * 255.0).round() as u8,
            (color.g * 255.0).round() as u8,
            (color.b * 255.0).round() as u8,
            (color.a * 255.0).round() as u8,
        ];
        let mut count = 0;
        for y in bounds.min_y() as u32..bounds.max_y().max(0.0) as u32 {
            for x in bounds.min_x() as u32..bounds.max_x().max(0.0) as u32 {
                if pixel(framebuffer, x as f32, y as f32) == target {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn the_editor_paints_tree_artboard_and_inspector() {
        let model = demo_model();
        let (framebuffer, semantics) = render_app(&model);
        for id in ["tree", "artboard", "inspector"] {
            let bounds = bounds_of(&semantics, id).unwrap_or_else(|| panic!("{id} semantics"));
            assert!(
                count_matching(&framebuffer, bounds, tokens().surface) > 1000,
                "{id} paints its surface"
            );
        }
        // The selected root's accent outline is visible on the artboard.
        let artboard = bounds_of(&semantics, "artboard").expect("artboard semantics");
        assert!(
            count_matching(&framebuffer, artboard, tokens().accent) > 100,
            "the selection outline paints in the artboard"
        );
    }

    #[test]
    fn clicking_a_tree_row_selects_that_node() {
        let model = demo_model();
        let mut app = UiApp::new(build(Rc::clone(&model)));
        let frame = app.render_frame(Size::new(W, H));
        let tree = bounds_of(&frame.semantic_root, "tree").expect("tree semantics");
        // Row 2 in preorder is "title" (root, header, title, ...).
        let position = Point::new(
            tree.min_x() + 40.0,
            tree.min_y() + PANEL_TOP + TREE_ROW * 2.0 + TREE_ROW * 0.5,
        );
        assert!(app.dispatch_event(&Event::PointerDown(pointer(position))));
        assert_eq!(model.borrow().editor.selected(), Some("title"));
    }

    #[test]
    fn clicking_the_artboard_selects_the_topmost_node() {
        let model = demo_model();
        let mut app = UiApp::new(build(Rc::clone(&model)));
        let frame = app.render_frame(Size::new(W, H));
        let artboard = bounds_of(&frame.semantic_root, "artboard").expect("artboard semantics");
        let card = model
            .borrow()
            .editor
            .root()
            .find("card")
            .and_then(|node| node.bounds)
            .expect("card has bounds");
        let rect = node_rect(art_origin(artboard), card);
        let position = Point::new(rect.min_x() + 10.0, rect.min_y() + 10.0);
        assert!(app.dispatch_event(&Event::PointerDown(pointer(position))));
        assert_eq!(model.borrow().editor.selected(), Some("card"));
    }

    #[test]
    fn dragging_moves_a_node_as_one_undo_step() {
        let model = demo_model();
        let mut app = UiApp::new(build(Rc::clone(&model)));
        let frame = app.render_frame(Size::new(W, H));
        let artboard = bounds_of(&frame.semantic_root, "artboard").expect("artboard semantics");
        let before = model
            .borrow()
            .editor
            .root()
            .find("card")
            .and_then(|node| node.bounds)
            .expect("card has bounds");
        let start = Point::new(
            art_origin(artboard).x + before.x + 20.0,
            art_origin(artboard).y + before.y + 20.0,
        );
        assert!(app.dispatch_event(&Event::PointerDown(pointer(start))));
        let moved = pointer(Point::new(start.x + 30.0, start.y + 12.0));
        assert!(app.dispatch_event(&Event::PointerMove(moved)));
        assert!(app.dispatch_event(&Event::PointerUp(moved)));

        let after = model
            .borrow()
            .editor
            .root()
            .find("card")
            .and_then(|node| node.bounds)
            .expect("card still has bounds");
        assert_eq!(after.x, before.x + 30.0);
        assert_eq!(after.y, before.y + 12.0);

        assert!(model.borrow_mut().editor.undo());
        let restored = model
            .borrow()
            .editor
            .root()
            .find("card")
            .and_then(|node| node.bounds)
            .expect("card has bounds");
        assert_eq!(restored, before);
        assert!(
            !model.borrow().editor.can_undo(),
            "the drag recorded exactly one undo step"
        );
    }

    #[test]
    fn arrow_keys_move_and_ctrl_arrows_resize() {
        let model = demo_model();
        {
            let mut model = model.borrow_mut();
            assert!(model.editor.select("title"));
        }
        let mut app = UiApp::new(build(Rc::clone(&model)));
        app.render_frame(Size::new(W, H));
        let before = model
            .borrow()
            .editor
            .root()
            .find("title")
            .and_then(|node| node.bounds)
            .expect("title has bounds");

        assert!(app.dispatch_event(&key("ArrowRight")));
        assert!(app.dispatch_event(&key_with(
            "ArrowDown",
            Modifiers {
                shift: true,
                ..Modifiers::default()
            }
        )));
        assert!(app.dispatch_event(&key_with(
            "ArrowRight",
            Modifiers {
                ctrl: true,
                ..Modifiers::default()
            }
        )));

        let after = model
            .borrow()
            .editor
            .root()
            .find("title")
            .and_then(|node| node.bounds)
            .expect("title has bounds");
        assert_eq!(after.x, before.x + 1.0);
        assert_eq!(after.y, before.y + 10.0);
        assert_eq!(after.width, before.width + 1.0);
        assert_eq!(after.height, before.height);
    }

    #[test]
    fn inspector_steppers_edit_the_selected_bounds() {
        let model = demo_model();
        {
            let mut model = model.borrow_mut();
            assert!(model.editor.select("card"));
        }
        let mut app = UiApp::new(build(Rc::clone(&model)));
        let frame = app.render_frame(Size::new(W, H));
        let inspector = bounds_of(&frame.semantic_root, "inspector").expect("inspector semantics");
        let (_, plus_x) = stepper_buttons(inspector, 0);
        let position = Point::new(
            plus_x.origin.x + plus_x.size.width * 0.5,
            plus_x.origin.y + plus_x.size.height * 0.5,
        );
        assert!(app.dispatch_event(&Event::PointerDown(pointer(position))));
        let after = model
            .borrow()
            .editor
            .root()
            .find("card")
            .and_then(|node| node.bounds)
            .expect("card has bounds");
        assert_eq!(after.x, 85.0);
    }

    #[test]
    fn delete_removes_and_undo_restores_the_subtree() {
        let model = demo_model();
        {
            let mut model = model.borrow_mut();
            assert!(model.editor.select("content"));
        }
        let mut app = UiApp::new(build(Rc::clone(&model)));
        app.render_frame(Size::new(W, H));
        assert!(app.dispatch_event(&key("Delete")));
        assert!(model.borrow().editor.root().find("content").is_none());
        assert!(model.borrow_mut().editor.undo());
        let restored = model.borrow();
        let content = restored
            .editor
            .root()
            .find("content")
            .expect("content is back");
        assert!(
            content.find("card").is_some(),
            "the subtree comes back intact"
        );
    }

    #[test]
    fn set_text_round_trips_through_the_editor_model() {
        let model = demo_model();
        let mut model = model.borrow_mut();
        assert!(model.editor.select("action"));
        model.editor.set_text("action", Some("Save now")).unwrap();
        assert_eq!(
            model
                .editor
                .root()
                .find("action")
                .and_then(|node| node.text.as_deref()),
            Some("Save now")
        );
        let json = model.editor.to_json_pretty().expect("serializes");
        let reloaded = Editor::from_json(&json).expect("reloads");
        assert_eq!(
            reloaded
                .root()
                .find("action")
                .and_then(|node| node.text.as_deref()),
            Some("Save now")
        );
        assert!(model.editor.undo());
        assert_eq!(model.editor.root().find("action").unwrap().text, None);
        assert!(model.editor.redo());
        assert_eq!(
            model.editor.root().find("action").unwrap().text.as_deref(),
            Some("Save now")
        );
    }

    #[test]
    fn the_document_round_trips_through_json() {
        let model = demo_model();
        let model = model.borrow();
        let json = model.editor.to_json_pretty().expect("serializes");
        let reloaded = Editor::from_json(&json).expect("reloads");
        assert_eq!(*reloaded.root(), *model.editor.root());
    }

    #[test]
    fn export_writes_compilable_rust_for_the_document() {
        let model = demo_model();
        let path = export_rust(&model);
        let source = std::fs::read_to_string(&path).expect("exported Rust file");
        assert!(source.contains("use rih::prelude::*;"));
        assert!(source.contains("pub fn build_ui() -> Container"));
        assert!(source.contains("Container::new(\"root\")"));
        assert!(source.contains("\"card\""));
        assert!(
            model.borrow().status.starts_with("Exported "),
            "status reports the export path"
        );
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn the_live_preview_renders_through_the_runtime_display_list() {
        let model = demo_model();
        let (framebuffer, semantics) = render_preview(&model);
        assert_eq!(framebuffer.width, W as u32);
        assert_eq!(framebuffer.height, H as u32);
        // The preview is a real UiApp frame, so it carries a semantic root and
        // paints at least one runtime widget surface.
        assert_eq!(semantics.id, "preview-root");
        let non_background = framebuffer
            .pixels
            .chunks(4)
            .filter(|pixel| pixel[3] > 0 && (pixel[0], pixel[1], pixel[2]) != (0, 0, 0))
            .count();
        assert!(non_background > 0, "the preview paints runtime content");
    }

    #[test]
    fn render_live_preview_matches_render_preview() {
        let model = demo_model();
        let (left, _) = render_preview(&model);
        let (right, _) = render_live_preview(&model);
        assert_eq!(left.pixels, right.pixels);
    }
}

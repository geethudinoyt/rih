//! Three-screen form app defined by a Studio design document.
//!
//! The screens, their widgets, labels and order all come from
//! `form_app.studio.json` (Studio schema v3, the same file `studio_editor`
//! opens). A small runtime maps design-node kinds to RIH widgets, keeps the
//! form state and navigates between the three screens — no `.rs` editing is
//! needed to add a field, a label or a fourth screen.
//!
//!     cargo run -p rih --example form_app
//!     cargo run -p rih --example form_app -- --headless out-dir

use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use rih::prelude::*;
use rih_desktop::{run_gpu, DesktopOptions};
use rih_studio::{DesignNode, Editor};

type Shared = Rc<RefCell<FormModel>>;

const W: f32 = 480.0;
const H: f32 = 640.0;
const DOCUMENT: &str = include_str!("form_app.studio.json");

#[derive(Default)]
struct FormModel {
    screen: usize,
    name: String,
    email: String,
    notes: String,
    notify: bool,
    dark: bool,
    submitted: bool,
    /// Bumped on every navigation so `Dynamic` rebuilds the screen.
    nav_revision: u64,
}

fn app_tree() -> DesignNode {
    Editor::from_json(DOCUMENT)
        .expect("form_app.studio.json is a valid Studio document")
        .root()
        .clone()
}

fn screens(root: &DesignNode) -> Vec<&DesignNode> {
    root.children
        .iter()
        .filter(|node| node.kind == "Screen")
        .collect()
}

fn nav_target(button_id: &str) -> Option<Nav> {
    match button_id {
        "next-1" => Some(Nav::Screen(1)),
        "back-2" => Some(Nav::Screen(0)),
        "next-2" => Some(Nav::Screen(2)),
        "back-3" => Some(Nav::Screen(1)),
        "submit" => Some(Nav::Submit),
        "reset" => Some(Nav::Reset),
        _ => None,
    }
}

#[derive(Clone, Copy)]
enum Nav {
    Screen(usize),
    Submit,
    Reset,
}

fn navigate(model: &Shared, nav: Nav) {
    let mut state = model.borrow_mut();
    match nav {
        Nav::Screen(index) => state.screen = index,
        Nav::Submit => state.submitted = true,
        Nav::Reset => {
            *state = FormModel::default();
        }
    }
    state.nav_revision += 1;
}

fn build(model: Shared) -> Container {
    let tokens = Tokens::dark();
    let builder_model = Rc::clone(&model);
    let form = Dynamic::new("form", move || {
        let state = builder_model.borrow();
        let generation = state.nav_revision;
        let screen = build_screen(Rc::clone(&builder_model), &state);
        (generation, Box::new(screen) as Box<dyn Widget>)
    })
    .with_style(LayoutStyle {
        auto_size: true,
        ..LayoutStyle::default()
    });

    Container::new("root")
        .with_background(Brush::Solid(tokens.background))
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            padding: Edges::all(tokens.space_l),
            gap: tokens.space_m,
            ..LayoutStyle::default()
        })
        .with_child(
            Text::new("app-title", "RIH Studio Form")
                .with_size(tokens.text_title)
                .with_color(tokens.text),
        )
        .with_child(form)
}

fn build_screen(model: Shared, state: &FormModel) -> Container {
    let tokens = Tokens::dark();
    let root = app_tree();
    let screens = screens(&root);
    let mut column = Container::new("screen").with_style(LayoutStyle {
        direction: FlexDirection::Column,
        align_items: AlignItems::Stretch,
        gap: tokens.space_m,
        auto_size: true,
        ..LayoutStyle::default()
    });

    if state.submitted {
        let name = if state.name.trim().is_empty() {
            "your account".to_string()
        } else {
            state.name.trim().to_string()
        };
        let email = if state.email.trim().is_empty() {
            "no email".to_string()
        } else {
            state.email.trim().to_string()
        };
        let extras = [
            state.notify.then_some("product updates on"),
            state.dark.then_some("dark theme on"),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        let detail = if extras.is_empty() {
            format!("We saved {name} <{email}>.")
        } else {
            format!("We saved {name} <{email}> ({}).", extras.join(", "))
        };
        let reset_model = Rc::clone(&model);
        column = column
            .with_child(
                Text::new("done-title", "Thanks!")
                    .with_size(tokens.text_title)
                    .with_color(tokens.text),
            )
            .with_child(
                Text::new("done-detail", detail)
                    .with_size(tokens.text_caption)
                    .with_color(tokens.text_muted),
            )
            .with_child(
                Button::new("reset", "Start over")
                    .with_tokens(tokens)
                    .on_click(move || navigate(&reset_model, Nav::Reset)),
            );
        return column;
    }

    let Some(screen) = screens.get(state.screen) else {
        return column;
    };
    column = column.with_child(
        Text::new(
            "step",
            format!("Step {} of {}", state.screen + 1, screens.len()),
        )
        .with_size(tokens.text_caption)
        .with_color(tokens.text_muted),
    );

    for node in &screen.children {
        let label = node.text.clone().unwrap_or_else(|| node.id.clone());
        match node.kind.as_str() {
            "Title" => {
                column = column.with_child(
                    Text::new(node.id.clone(), label)
                        .with_size(tokens.text_title)
                        .with_color(tokens.text),
                );
            }
            "TextField" => {
                let value = match node.id.as_str() {
                    "name" => state.name.clone(),
                    "email" => state.email.clone(),
                    "notes" => state.notes.clone(),
                    _ => String::new(),
                };
                let change_model = Rc::clone(&model);
                let field_id = node.id.clone();
                let field = TextField::new(node.id.clone(), value)
                    .with_tokens(tokens)
                    .with_placeholder(label.clone())
                    .with_accessible_label(label)
                    .on_change(move |text| {
                        let mut state = change_model.borrow_mut();
                        match field_id.as_str() {
                            "name" => state.name = text.to_string(),
                            "email" => state.email = text.to_string(),
                            "notes" => state.notes = text.to_string(),
                            _ => {}
                        }
                    });
                column = column.with_child(field);
            }
            "Checkbox" => {
                let checked = match node.id.as_str() {
                    "notify" => state.notify,
                    "dark" => state.dark,
                    _ => false,
                };
                let change_model = Rc::clone(&model);
                let checkbox_id = node.id.clone();
                let checkbox = Checkbox::new(node.id.clone(), label)
                    .checked(checked)
                    .on_change(move |value| {
                        let mut state = change_model.borrow_mut();
                        match checkbox_id.as_str() {
                            "notify" => state.notify = value,
                            "dark" => state.dark = value,
                            _ => {}
                        }
                    });
                column = column.with_child(checkbox);
            }
            "Button" => {
                let target = nav_target(&node.id);
                let click_model = Rc::clone(&model);
                let button = Button::new(node.id.clone(), label)
                    .with_tokens(tokens)
                    .on_click(move || {
                        if let Some(target) = target {
                            navigate(&click_model, target);
                        }
                    });
                column = column.with_child(button);
            }
            _ => {}
        }
    }
    column
}

// --------------------------------------------------------------------- headless

fn find_semantic<'a>(node: &'a SemanticNode, id: &str) -> Option<&'a SemanticNode> {
    if node.id == id {
        return Some(node);
    }
    node.children
        .iter()
        .find_map(|child| find_semantic(child, id))
}

fn render_frame(app: &mut UiApp) -> (Framebuffer, SemanticNode) {
    let size = Size::new(W, H);
    let frame = app.render_frame(size);
    let mut framebuffer = Framebuffer::new(size.width as u32, size.height as u32);
    framebuffer.clear(Tokens::dark().background);
    Rasterizer::new().rasterize(&frame.display_list, &mut framebuffer);
    (framebuffer, frame.semantic_root)
}

fn click(app: &mut UiApp, id: &str) -> bool {
    let (_, semantics) = render_frame(app);
    let Some(node) = find_semantic(&semantics, id) else {
        return false;
    };
    let position = Point::new(
        node.bounds.min_x() + node.bounds.size.width * 0.5,
        node.bounds.min_y() + node.bounds.size.height * 0.5,
    );
    let pointer = |button| PointerEvent {
        id: 1,
        kind: PointerKind::Mouse,
        position,
        button: Some(button),
        modifiers: Modifiers::default(),
    };
    app.dispatch_event(&Event::PointerDown(pointer(PointerButton::Primary)));
    app.dispatch_event(&Event::PointerUp(pointer(PointerButton::Primary)));
    true
}

fn write_png(path: &Path, framebuffer: &Framebuffer) -> Result<(), Box<dyn std::error::Error>> {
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

fn run_headless(dir: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(dir)?;
    let model: Shared = Rc::new(RefCell::new(FormModel::default()));
    let mut app = UiApp::new(build(Rc::clone(&model)));
    let steps = [
        ("01-account.png", "next-1"),
        ("02-preferences.png", "next-2"),
        ("03-review.png", "submit"),
        ("04-done.png", "reset"),
    ];
    for (file, next) in steps {
        let (framebuffer, _) = render_frame(&mut app);
        let path = dir.join(file);
        write_png(&path, &framebuffer)?;
        println!("wrote {}", path.display());
        assert!(click(&mut app, next), "button {next} was not found");
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(index) = args.iter().position(|arg| arg == "--headless") {
        let dir = args
            .get(index + 1)
            .map(String::from)
            .unwrap_or_else(|| "target/form-app".to_string());
        return run_headless(Path::new(&dir));
    }
    let model: Shared = Rc::new(RefCell::new(FormModel::default()));
    run_gpu(
        UiApp::new(build(model)),
        DesktopOptions {
            title: "RIH Studio Form".to_string(),
            width: W as u32,
            height: H as u32,
        },
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_studio::DESIGN_SCHEMA_VERSION;

    #[test]
    fn document_is_a_v3_studio_document_with_three_screens() {
        let editor =
            Editor::from_json(DOCUMENT).expect("form_app.studio.json is a valid Studio document");
        assert_eq!(DESIGN_SCHEMA_VERSION, 3);
        let screens = screens(editor.root());
        assert_eq!(screens.len(), 3);
        assert_eq!(screens[0].id, "screen-1");
        assert_eq!(screens[1].text.as_deref(), Some("Preferences"));
        assert!(screens[2]
            .children
            .iter()
            .any(|node| node.id == "submit" && node.kind == "Button"));
        // Every label comes from the document, not from Rust code.
        assert!(screens[0]
            .children
            .iter()
            .any(|node| node.text.as_deref() == Some("Create account")));
    }

    #[test]
    fn form_navigates_through_three_screens_and_submits() {
        let model: Shared = Rc::new(RefCell::new(FormModel::default()));
        let mut app = UiApp::new(build(Rc::clone(&model)));

        let (_, semantics) = render_frame(&mut app);
        assert!(find_semantic(&semantics, "name").is_some());
        assert!(find_semantic(&semantics, "email").is_some());

        assert!(click(&mut app, "next-1"));
        let (_, semantics) = render_frame(&mut app);
        assert_eq!(model.borrow().screen, 1);
        assert!(find_semantic(&semantics, "notify").is_some());
        assert!(find_semantic(&semantics, "next-2").is_some());

        assert!(click(&mut app, "next-2"));
        let (_, semantics) = render_frame(&mut app);
        assert_eq!(model.borrow().screen, 2);
        assert!(find_semantic(&semantics, "notes").is_some());
        assert!(find_semantic(&semantics, "submit").is_some());

        // Back goes to screen 2 again.
        assert!(click(&mut app, "back-3"));
        assert_eq!(model.borrow().screen, 1);
        assert!(click(&mut app, "next-2"));
        assert!(click(&mut app, "submit"));

        let (_, semantics) = render_frame(&mut app);
        assert!(model.borrow().submitted);
        assert!(find_semantic(&semantics, "done-title").is_some());
        assert!(find_semantic(&semantics, "reset").is_some());

        assert!(click(&mut app, "reset"));
        let (_, semantics) = render_frame(&mut app);
        assert_eq!(model.borrow().screen, 0);
        assert!(!model.borrow().submitted);
        assert!(find_semantic(&semantics, "name").is_some());
    }

    #[test]
    fn typed_values_and_checkboxes_survive_navigation() {
        let model: Shared = Rc::new(RefCell::new(FormModel::default()));
        let mut app = UiApp::new(build(Rc::clone(&model)));
        render_frame(&mut app);

        assert!(app.set_value("name", "Ada Lovelace"));
        assert!(app.set_value("email", "ada@example.com"));
        assert_eq!(model.borrow().name, "Ada Lovelace");

        assert!(click(&mut app, "next-1"));
        let (_, semantics) = render_frame(&mut app);
        let notify = find_semantic(&semantics, "notify").expect("notify checkbox");
        let position = Point::new(
            notify.bounds.min_x() + 10.0,
            notify.bounds.min_y() + notify.bounds.size.height * 0.5,
        );
        let pointer = |button| PointerEvent {
            id: 2,
            kind: PointerKind::Mouse,
            position,
            button: Some(button),
            modifiers: Modifiers::default(),
        };
        app.dispatch_event(&Event::PointerDown(pointer(PointerButton::Primary)));
        app.dispatch_event(&Event::PointerUp(pointer(PointerButton::Primary)));
        assert!(model.borrow().notify, "checkbox click flipped notify");

        assert!(click(&mut app, "next-2"));
        assert!(click(&mut app, "submit"));
        let (_, semantics) = render_frame(&mut app);
        let detail = find_semantic(&semantics, "done-detail").expect("done detail");
        let label = detail.label.clone().unwrap_or_default();
        assert!(
            label.contains("Ada Lovelace") && label.contains("ada@example.com"),
            "detail shows typed values: {label}"
        );
        assert!(label.contains("product updates on"), "{label}");
    }
}

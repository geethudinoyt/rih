//! RIH starter: a small todo app.
//!
//! It shows the framework's shape: design tokens, a retained widget tree with a
//! `Dynamic` subtree rebuilt from state, a `Scrollable` list, and a frame tick
//! that drives animation and one-shot UI updates. Run it with `cargo run`.

use std::cell::RefCell;
use std::error::Error;
use std::rc::Rc;
use std::time::Instant;

use rih::prelude::{
    AlignItems, Button, Checkbox, Container, Dynamic, Edges, FlexDirection, LayoutStyle, Scrollable,
    Text, TextField, Tokens, UiApp, Widget,
};
use rih_desktop::{run_with_tick, DesktopOptions};

struct Todo {
    text: String,
    done: bool,
}

#[derive(Default)]
struct Model {
    draft: String,
    todos: Vec<Todo>,
    /// Bumped whenever the todo list changes; `Dynamic` rebuilds on a new value.
    revision: u64,
    /// Set by Add so the next tick can clear the text field.
    clear_draft: bool,
}

type Shared = Rc<RefCell<Model>>;

fn main() -> Result<(), Box<dyn Error>> {
    let tokens = Tokens::dark();
    let model: Shared = Rc::new(RefCell::new(Model::default()));

    // The text field owns its text; the model mirrors it for the Add button.
    let draft_model = Rc::clone(&model);
    let field = TextField::new("draft", "")
        .with_placeholder("What needs doing?")
        .with_accessible_label("New todo")
        .on_change(move |value| draft_model.borrow_mut().draft = value.to_string());

    let add_model = Rc::clone(&model);
    let add = Button::new("add", "Add")
        .with_tokens(tokens)
        .on_click(move || {
            let mut model = add_model.borrow_mut();
            let draft = model.draft.trim().to_string();
            if !draft.is_empty() {
                model.todos.push(Todo { text: draft, done: false });
                model.revision += 1;
                model.clear_draft = true;
            }
        });

    // A `Dynamic` subtree: the builder runs every frame, but the widgets are only
    // replaced when the revision changes, so checkbox state is not reset each frame.
    let list_model = Rc::clone(&model);
    let list = Dynamic::new("todo-list", move || {
        let model = list_model.borrow();
        let revision = model.revision;
        let mut column = Container::new("todo-column").with_style(LayoutStyle {
            direction: FlexDirection::Column,
            gap: Tokens::dark().space_s,
            auto_size: true,
            ..LayoutStyle::default()
        });
        for (index, todo) in model.todos.iter().enumerate() {
            let toggle_model = Rc::clone(&list_model);
            column = column.with_child(
                Checkbox::new(format!("todo-{index}"), todo.text.clone())
                    .checked(todo.done)
                    .on_change(move |checked| {
                        let mut model = toggle_model.borrow_mut();
                        if let Some(todo) = model.todos.get_mut(index) {
                            todo.done = checked;
                            model.revision += 1;
                        }
                    }),
            );
        }
        (revision, Box::new(column) as Box<dyn Widget>)
    })
    .with_style(LayoutStyle {
        auto_size: true,
        ..LayoutStyle::default()
    });

    let list_scroll = Scrollable::new("list-scroll")
        .with_scrollbar_width(6.0)
        .with_accessible_label("Todos")
        .with_child(list);

    let footer_model = Rc::clone(&model);
    let footer = Dynamic::new("footer", move || {
        let model = footer_model.borrow();
        let remaining = model.todos.iter().filter(|todo| !todo.done).count();
        (
            model.revision,
            Box::new(
                Text::new("remaining", format!("{remaining} left"))
                    .with_color(Tokens::dark().text_muted),
            ) as Box<dyn Widget>,
        )
    });

    let root = Container::new("root")
        .with_background(tokens.background)
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            align_items: AlignItems::Stretch,
            padding: Edges::all(tokens.space_l),
            gap: tokens.space_m,
            ..LayoutStyle::default()
        })
        .with_child(
            Text::new("title", "Todos")
                .with_size(tokens.text_title)
                .with_color(tokens.text),
        )
        .with_child(
            Container::new("add-row")
                .with_style(LayoutStyle {
                    direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    gap: tokens.space_s,
                    auto_size: true,
                    ..LayoutStyle::default()
                })
                .with_child(field)
                .with_child(add),
        )
        .with_child(list_scroll)
        .with_child(footer);

    // The tick drives button hover/press springs and clears the draft field.
    let tick_model = Rc::clone(&model);
    let mut last = Instant::now();
    run_with_tick(
        UiApp::new(root),
        DesktopOptions {
            title: "RIH Todos".to_string(),
            ..DesktopOptions::default()
        },
        16,
        move |app| {
            let now = Instant::now();
            let animating = app.tick(now.saturating_duration_since(last));
            last = now;
            let clear = {
                let mut model = tick_model.borrow_mut();
                std::mem::take(&mut model.clear_draft)
            };
            if clear {
                app.set_value("draft", "");
            }
            animating || clear
        },
    )?;
    Ok(())
}

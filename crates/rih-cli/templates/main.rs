//! RIH starter: design tokens, a retained counter, and a scrollable list.
//!
//! Every string is shaped by `rih-text`, every pixel rasterized by `rih-render`,
//! and the window presented by `rih-desktop`. Run it with `cargo run`.

use std::cell::Cell;
use std::error::Error;
use std::rc::Rc;
use std::time::Instant;

use rih::prelude::{
    AlignItems, Button, Container, DisplayList, Edges, Event, FlexDirection, LayoutStyle, Rect,
    Scrollable, SemanticNode, Text, Tokens, UiApp, Widget,
};
use rih_desktop::{run_with_tick, DesktopOptions};

// Text has no built-in reactive binding, so this adapter refreshes it from shared counter state.
struct CounterText {
    text: Text,
    counter: Rc<Cell<u32>>,
}

impl CounterText {
    fn current_text(&self) -> Text {
        let mut text = self.text.clone();
        text.content = format!("Clicks: {}", self.counter.get());
        text
    }
}

impl Widget for CounterText {
    fn id(&self) -> &str {
        "counter"
    }

    fn layout_style(&self) -> LayoutStyle {
        self.current_text().layout_style()
    }

    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        self.current_text().paint(bounds, list);
    }

    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool {
        false
    }

    fn semantic(&self, bounds: Rect, children: Vec<SemanticNode>) -> SemanticNode {
        self.current_text().semantic(bounds, children)
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let tokens = Tokens::dark();
    let counter = Rc::new(Cell::new(0));
    let button_counter = Rc::clone(&counter);

    // A list longer than its viewport: the Scrollable clips, offsets and handles
    // wheel, keyboard (when focused) and scrollbar-drag scrolling.
    let mut list = Scrollable::new("list")
        .with_scrollbar_width(6.0)
        .with_radius(tokens.radius_m)
        .with_accessible_label("Example list");
    for index in 0..40 {
        list = list.with_child(
            Container::new(format!("row-{index}"))
                .with_style(LayoutStyle {
                    height: Some(36.0),
                    align_items: AlignItems::Center,
                    padding: Edges::symmetric(tokens.space_m, 0.0),
                    ..LayoutStyle::default()
                })
                .with_background(if index % 2 == 0 {
                    tokens.surface
                } else {
                    tokens.background
                })
                .with_child(Text::new(
                    format!("row-text-{index}"),
                    format!("List item {index}"),
                )),
        );
    }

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
            Text::new("title", "RIH Starter")
                .with_size(tokens.text_title)
                .with_color(tokens.text),
        )
        .with_child(CounterText {
            text: Text::new("counter", "Clicks: 0").with_color(tokens.text_muted),
            counter: Rc::clone(&counter),
        })
        .with_child(
            Button::new("increment", "Increment")
                .with_tokens(tokens)
                .on_click(move || {
                    button_counter.set(button_counter.get().saturating_add(1));
                }),
        )
        .with_child(list);

    // Ticks drive the button's hover/press springs. Returning `false` when nothing
    // animates lets the event loop sleep until the next input.
    let mut last = Instant::now();
    run_with_tick(
        UiApp::new(root),
        DesktopOptions {
            title: "RIH Starter".to_string(),
            ..DesktopOptions::default()
        },
        16,
        move |app| {
            let now = Instant::now();
            let animating = app.tick(now.saturating_duration_since(last));
            last = now;
            animating
        },
    )?;
    Ok(())
}

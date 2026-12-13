use std::cell::Cell;
use std::error::Error;
use std::rc::Rc;

use rih::prelude::{
    AlignItems, Button, Color, Container, DisplayList, Event, FlexDirection, JustifyContent,
    LayoutStyle, Rect, SemanticNode, Text, UiApp, Widget,
};
use rih_desktop::{run, DesktopOptions};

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
    let counter = Rc::new(Cell::new(0));
    let button_counter = Rc::clone(&counter);
    let root = Container::new("root")
        .with_background(Color::from_hex(0x0F172A))
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..LayoutStyle::default()
        })
        .with_child(CounterText {
            text: Text::new("counter", "Clicks: 0"),
            counter: Rc::clone(&counter),
        })
        .with_child(
            Button::new("increment", "Increment").on_click(move || {
                button_counter.set(button_counter.get().saturating_add(1));
            }),
        );

    run(
        UiApp::new(root),
        DesktopOptions {
            title: "RIH Starter".to_string(),
            ..DesktopOptions::default()
        },
    )?;
    Ok(())
}

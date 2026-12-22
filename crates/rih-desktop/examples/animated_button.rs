//! A hover/press-animated button driven by the frame tick.
//!
//!     cargo run -p rih-desktop --example animated_button
//!
//! The window keeps ticking only while something animates: the intro pulse for
//! the first two seconds, then hover and press transitions, which restart the
//! tick whenever input arrives.

use std::time::{Duration, Instant};

use rih_desktop::{run_with_tick, DesktopOptions};
use rih_layout::{AlignItems, Edges, FlexDirection, JustifyContent, LayoutStyle};
use rih_widgets::{Button, Container, Tokens, UiApp};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = Tokens::dark();
    let root = Container::new("root")
        .with_background(tokens.background)
        .with_style(LayoutStyle {
            direction: FlexDirection::Column,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            padding: Edges::all(tokens.space_xl),
            ..LayoutStyle::default()
        })
        .with_child(Button::new("play", "Play").with_tokens(tokens));

    let app = UiApp::new(root);
    let started = Instant::now();
    let mut last = started;
    run_with_tick(
        app,
        DesktopOptions {
            title: "RIH - animated button".to_string(),
            width: 420,
            height: 200,
        },
        16,
        move |app| {
            let now = Instant::now();
            let delta = now.saturating_duration_since(last);
            last = now;
            let animating = app.tick(delta);
            // Keep ticking through the short intro so the first frames lay out
            // before any input has arrived; afterwards only real motion ticks.
            animating || started.elapsed() < Duration::from_secs(2)
        },
    )?;
    Ok(())
}

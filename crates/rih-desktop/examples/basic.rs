use std::error::Error;

use rih_core::Color;
use rih_desktop::{run, DesktopOptions};
use rih_widgets::{Button, Container, UiApp};

fn main() -> Result<(), Box<dyn Error>> {
    let root = Container::new("root")
        .with_background(Color::from_hex(0x0F172A))
        .with_child(Button::new("hello", "Click or press Enter").on_click(|| {
            println!("RIH desktop button activated");
        }));

    run(
        UiApp::new(root),
        DesktopOptions {
            title: "RIH Desktop Example".to_string(),
            ..DesktopOptions::default()
        },
    )?;
    Ok(())
}

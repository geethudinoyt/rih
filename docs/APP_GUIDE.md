# Building an app with RIH

A practical guide to the public API. Reference docs live next to it in this
folder; this page is the shortest path from `rih new` to a working app.

## The mental model

An app is a **retained widget tree** inside a [`UiApp`]. Each frame the runtime:

1. runs `Widget::on_frame` on every widget (rebuild dynamic subtrees there),
2. builds a layout tree and computes rectangles,
3. hands each widget its bounds (`on_layout`),
4. paints widgets into a `DisplayList` and builds the semantic tree,
5. rasterizes the display list (software) or submits it to a GPU backend.

You never draw to a window directly: a widget paints commands into the list.

## Your first window

```rust
use rih::prelude::*;
use rih_desktop::{run, DesktopOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let tokens = Tokens::dark();
    let root = Container::new("root")
        .with_background(tokens.background)
        .with_style(LayoutStyle { padding: Edges::all(tokens.space_l), ..LayoutStyle::default() })
        .with_child(Text::new("hello", "Hello, RIH").with_tokens(tokens));
    run(UiApp::new(root), DesktopOptions { title: "Hello".into(), ..DesktopOptions::default() })
}
```

Or start from `rih new myapp`, which scaffolds a todo app using tokens, a
scrollable list and a `Dynamic` subtree.

## Layout in one page

`LayoutStyle` is a Flexbox subset. Sizes follow this priority per axis:

1. **Explicit** `width` / `height` (pixels).
2. **Percentage** `width_percent` / `height_percent` of the parent's content box.
3. **Stretch** on the cross axis when the parent's `align_items` is `Stretch`.
4. **Auto** (`auto_size: true`): the measured content size.
5. Otherwise `min_width` / `min_height` (default 0).

Other keys: `direction` (row/column), `gap`, `padding`, `margin`,
`justify_content`, `align_items`, `align_self`, `align_content`, `flex_grow`,
`flex_shrink`, `wrap`, and `absolute` (out of flow, fills the content box minus
margins unless sized).

Rule of thumb: a container in a column needs `height`, `flex_grow`, or
`auto_size` - otherwise it is zero tall.

## The widget set

`rih_widgets` ships 20 primitive types, all styled from `Tokens`:
`Button`, `Checkbox`, `Switch`, `Slider`, `Chip`, `Badge`, `Avatar`, `Link`,
`Tabs`, `ListItem`, `Text`, `TextField`, `ProgressBar`, `Spinner`, `Card`,
`Divider`, `ImageView`, `CustomCanvas`, `Scrollable`, and `Container`.

`Scrollable` clips and offsets oversized content and handles wheel, keyboard
and scrollbar drag. `Dynamic` rebuilds its subtree from state:

```rust
let model = Rc::clone(&model);
let list = Dynamic::new("list", move || {
    let model = model.borrow();
    let mut column = Container::new("column")
        .with_style(LayoutStyle { direction: FlexDirection::Column, auto_size: true, ..LayoutStyle::default() });
    for todo in &model.todos {
        column = column.with_child(Text::new(todo.id.clone(), todo.text.clone()));
    }
    (model.revision, Box::new(column) as Box<dyn Widget>)
});
```

Return a **generation number** with the widget: a new generation replaces the
subtree, the same generation keeps the existing widgets (and their state).

## Tokens

`Tokens::dark()` (or `light()`) carries colour roles, a spacing ladder, a type
scale and radius/elevation helpers. Pass it to widgets with `.with_tokens()`.
Prefer tokens over literals so themes stay swappable.

## Events, focus and cursors

`UiApp::dispatch_event` routes platform events. Pointer events go to the
topmost child first; `PointerMove`, `PointerLeave`, `FocusChanged` and
`Resized` broadcast. Tab moves focus through focusable widgets.
`Widget::cursor` chooses the mouse cursor while hovered, `on_tick` advances
animations, and `UiApp::tick` tells the frame loop whether anything is still
animating (use `rih_desktop::run_with_tick`).

## Writing your own widget

Implement `Widget`:

```rust
struct Clock; // paints the current time

impl Widget for Clock {
    fn id(&self) -> &str { "clock" }
    fn layout_style(&self) -> LayoutStyle { LayoutStyle { height: Some(24.0), auto_size: true, ..LayoutStyle::default() } }
    fn paint(&self, bounds: Rect, list: &mut DisplayList) {
        list.push(DrawCommand::DrawText { origin: bounds.origin, text: "12:00".into(), color: Color::WHITE, font_size: 14.0 });
    }
    fn on_event(&mut self, _event: &Event, _bounds: Rect) -> bool { false }
    fn semantic(&self, bounds: Rect, _children: Vec<SemanticNode>) -> SemanticNode {
        SemanticNode::new("clock", SemanticRole::Text, bounds)
    }
}
```

Useful optional hooks: `on_layout` (bounds after layout), `child_offset` /
`child_clip` (scroll containers), `reveal` / `reveal_bounds` (keep focused
content visible), `on_frame` (rebuild subtrees), `on_tick` (animation),
`cursor`, `paint_overlay`, `perform_action`, `set_value`.

Draw with `DrawCommand`: `FillRect` (brush, radius, border, shadows, backdrop),
`FillPath`/`StrokePath`, `DrawText`/`DrawTextLayout`, `DrawImage`,
`PushClip`/`PopClip`, `PushLayer`/`PopLayer`, or push text through a
`rih_text` shaper for real typography.

## Testing your app without a window

```rust
let mut app = UiApp::new(root);
let frame = app.render_frame(Size::new(800.0, 600.0));
frame.semantic_root.validate_tree().unwrap();      // structure
let mut fb = Framebuffer::new(800, 600);
rasterize(&frame.display_list, &mut fb);           // pixels
assert_eq!(fb.pixel(10, 10), Color::WHITE.to_rgba8());
app.dispatch_event(&Event::PointerDown(pointer)); // simulate input
```

That is exactly how the repository's own widget and app tests work: render
headless, assert semantics, probe pixels, then dispatch events.

## Where to go next

- [`ARCHITECTURE.md`](ARCHITECTURE.md) - layers and contracts.
- [`CLI.md`](CLI.md) - `rih new`, `run`, `doctor`, `render --snapshot`.
- [`VERSIONING.md`](VERSIONING.md) - what stability to expect.
- `crates/rih/examples/` - music app, gallery, hero.

# Three-screen Studio form app

`crates/rih/examples/form_app.rs` is a runnable three-screen form whose screens,
labels, widgets and order are defined by a **Studio design document**
(`crates/rih/examples/form_app.studio.json`, schema v3). No Rust code changes
are needed to rename a label, add a field or add another screen: edit the
document (for example in `studio_editor`, which loads the same JSON format)
and run the app again.

## Run

```sh
cargo run -p rih --example form_app                       # desktop window
cargo run -p rih --example form_app -- --headless out-dir # writes 4 PNGs
cargo test -p rih --example form_app                      # 3 interaction tests
```

`--headless out-dir` renders and clicks through the form, writing
`01-account.png`, `02-preferences.png`, `03-review.png`, `04-done.png`.

## Screens (from the document)

| # | Screen | Widgets (document order) |
| --- | --- | --- |
| 1 | `screen-1` "Account" | `Title` "Create account", `TextField` name, `TextField` email, `Button` next-1 "Next" |
| 2 | `screen-2` "Preferences" | `Title` "Preferences", `Checkbox` notify, `Checkbox` dark, `Button` back-2, `Button` next-2 |
| 3 | `screen-3` "Review" | `Title` "Review your details", `TextField` notes, `Button` back-3, `Button` submit "Submit" |

After **Submit** the app shows a confirmation built from the typed values
(name, email, notifications, dark theme) and a **Start over** button. Text and
checkbox values survive navigation in both directions.

## Runtime mapping

The example's small runtime maps Studio node kinds to RIH widgets:

| Studio `kind` | RIH widget | Notes |
| --- | --- | --- |
| `Screen` | screen root | children rendered top-to-bottom in document order |
| `Title` | `Text` (title size) | label = `text` field |
| `TextField` | `TextField` | placeholder/label = `text`; value stored in form state by node id |
| `Checkbox` | `Checkbox` | label = `text`; state stored by node id |
| `Button` | `Button` | label = `text`; nav targets by node id (`next-N`/`back-N`/`submit`/`reset`) |

Navigation rebuilds the current screen through `Dynamic` (generation =
navigation counter); typing does not rebuild, so the focused field keeps its
caret. Any node kind the runtime does not know is skipped.

## What the tests cover

- the JSON is a valid Studio v3 document with three `Screen` nodes and document
  labels (`text`), not hard-coded Rust strings;
- clicking Next → Next → Back → Next → Submit → Start over renders the expected
  fields/buttons on each screen;
- typing into `name`/`email`, toggling the `notify` checkbox and submitting
  carries the values into the confirmation text.

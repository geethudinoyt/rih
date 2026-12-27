# Native input acceptance checklist

This checklist records the manual native input behavior that must be verified on each
supported desktop OS before a production-support claim. Automated coverage is limited
to the Linux/Xvfb smoke test; everything here is evidence to be filled in, not assumed.

## Scope

- Platforms: Windows, macOS, Linux/X11 (and Wayland where applicable).
- Backends: Winit event loop + Softbuffer software presentation.
- Scale factors: 100%, 125%, 150%, 200%.

## Modifiers

- [ ] Shift, Ctrl/Cmd, Alt, and Meta report the expected `Modifiers` bits.
- [ ] Modifier-only key presses do not generate text input.
- [ ] Modifier state survives focus loss and regain.

## Dead keys and text input

- [ ] Dead keys compose into the expected character.
- [ ] Backspace cancels an in-progress composition.
- [ ] `TextInput` events match the platform's committed text.

## Clipboard

- [ ] Copy/cut/paste shortcuts work in `TextField`.
- [ ] Clipboard unavailable paths degrade gracefully (no panic).
- [ ] Large clipboard payloads do not stall the frame loop.

## Pointer capture and cancel

- [ ] Pointer capture is released on `PointerUp`, `PointerCancel`, and `PointerLeave`.
- [ ] Touch/pen cancellation does not leave a stuck pressed state.
- [ ] Scroll deltas use the documented sign convention.

## Focus loss and regain

- [ ] `Event::FocusChanged(false)` reaches the widget tree.
- [ ] Focus returns to the previously focused widget after regain.
- [ ] IME composition is canceled on focus loss.

## IME candidate window

- [ ] Preedit text renders with an underline.
- [ ] Candidate window follows the caret position.
- [ ] Commit and cancel paths update `TextField` exactly once.

## Automated screen-reader API check (Windows, not a manual pass)

`tools/windows-uia-smoke.ps1` drives the AccessKit bridge through Windows UI
Automation from a separate process (the API NVDA/Narrator use). Run on Windows 11
(2026-12-27 UTC) against `cargo build -p rih-desktop --example basic`:

```
node: ControlType.Edit name='Message' rect=[277,311,240,40] patterns=[ValuePatternIdentifiers.Pattern]
node: ControlType.Button name='Click or press Enter' rect=[517,311,120,40] patterns=[InvokePatternIdentifiers.Pattern]
stdout: RIH desktop button activated | message: Ada
PASS: UIA exposed the RIH window, Edit 'Message' and Button 'Click or press Enter'; InvokePattern + ValuePattern reached UiApp
```

- The UIA tree exposes the TextField as `Edit` named `Message` and the Button as
  `Button` named `Click or press Enter` with matching bounds.
- `InvokePattern.Invoke()` on the button prints `RIH desktop button activated`
  (the button's `on_click` ran through AccessKit → `DesktopRunner` → `UiApp`).
- `ValuePattern.SetValue("Ada")` on the edit prints `message: Ada` (the
  TextField's `on_change` ran).
- While preparing this check the `basic` example was found to panic on its
  first frame (`semantic control has no accessible name: message`) because its
  TextField had no accessible label; the example now sets
  `.with_accessible_label("Message")`.

This is automated evidence for the Windows platform adapter only. It does not
replace a human NVDA/Narrator pass (speech, browse mode, live announcements),
and macOS NSAccessibility / Linux AT-SPI delivery still lacks an equivalent
end-to-end check.

## Evidence

Record the OS version, compositor/window system, input method, and tester for each
completed row. Link the CI run or manual note here.
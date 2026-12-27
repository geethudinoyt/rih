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

## Evidence

Record the OS version, compositor/window system, input method, and tester for each
completed row. Link the CI run or manual note here.
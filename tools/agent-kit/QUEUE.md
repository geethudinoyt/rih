# Agent turn queue — 50 prompts, in order

Paste into the arena agent, one per turn. Each is self-contained because the
sandbox may be reset at any time. The agent reads `docs/STATUS.md` +
`docs/BACKLOG.md` from the repo, so these stay short on purpose.

Universal footer (append to every prompt if the agent drifts):

> Rules: no toolchain installs, `CARGO_TARGET_DIR=/tmp/rih-target`, push before
> you finish, report ≤10 lines.

---

## Phase 0 — layer audit, bottom-up (do these before turn 1)

These implement `docs/LAYERS.md`: freeze the stack from the bottom up. One layer
per turn. Do not start a layer until the one below it is frozen.

A1. **L0 `rih-core` audit.** Read every line. List: public API, invariants,
panics reachable from input, missing property tests. Write `docs/layers/L0_CORE.md`
(what is guaranteed, what is not). Fix the two worst issues. Do not touch other crates.

A2. **L1 `rih-text` audit.** Same procedure. Focus on UTF-8/UTF-16 offset
conversion and grapheme boundaries — that is where silent corruption lives.
`docs/layers/L1_TEXT.md`.

A3. **L2 `rih-layout` audit.** Flexbox spec conformance: list every CSS rule you
implement, every rule you deliberately do not, and every rule you implement
differently. `docs/layers/L2_LAYOUT.md`. Add property tests for size/position
invariants.

A4. **L3 `rih-render` audit.** Separate the display list from the rasterizer in
the docs (not the code): what is a backend contract, what is software-specific.
`docs/layers/L3_RENDER.md`. Name every place a `wgpu` backend would have to
reimplement something.

A5. **L4 `rih-widgets` audit.** Document the runtime contract: event order, focus
model, when a display list is rebuilt. `docs/layers/L4_WIDGETS.md`.

A6. **L5 platform audit.** `docs/layers/L5_PLATFORM.md`: what each backend does,
what it deliberately does not, and the exact list of OS events not yet handled.

---

## M1 — close the loop

1. `git pull main`. Delete local branches that are merged. Confirm `git status` clean and `main == origin/main`. Report the two SHAs.
2. Add `Swatinem/rust-cache@v2` to every CI job. Measure job duration before/after in a comment. Push.
3. Record in `docs/STATUS.md` which browser regression was observed in a **live** browser vs. only compiled. Change no code.
4. README: replace every run-hash claim with the Actions URL. No other edits.
5. Add a CI badge to the README pointing at `main`. Commit.

## M2a — stack safety

6. Make `Debug` for `DesignNode` iterative. Add a 100,000-depth test. Push.
7. Make `Drop` iterative if the tree is deep-owned. Same depth test.
8. Audit every recursive function in `rih-studio` and `rih-widgets`; list them in `docs/STATUS.md`, fix the ones reachable from user input.
9. Write `docs/STACK_SAFETY.md`: what is guaranteed iterative, what is not, and the test that proves it.

## M2b — accessibility (the gate that blocks "production")

10. Write a decision record: `accesskit` vs hand-rolled, with cost, licence, and the rejected option. `docs/ARCHITECTURE.md`.
11. Add `accesskit` behind a default-off feature. Wire the semantic tree → `accesskit::TreeUpdate`. Compiles on all three OSes.
12. Windows: enable the UIA bridge in `rih-desktop`. Manual NVDA pass documented in `docs/A11Y_WINDOWS.md`.
13. macOS: NSAccessibility bridge. Document the manual VoiceOver pass in `docs/A11Y_MACOS.md`.
14. Linux: AT-SPI bridge. Document the manual Orca pass in `docs/A11Y_LINUX.md`.
15. Propagate focus changes to the bridge; add a test that focus moves with Tab.
16. Propagate live value changes (TextField text) without rebuilding the whole tree.
17. Write `docs/A11Y_ACCEPTANCE.md`: exact steps a human follows, per OS, with expected speech.
18. Fix the three worst name/role gaps the bridge exposes.
19. Flip gate 7 in `docs/PRODUCTION_READINESS.md` **only if** the manual passes are done.

## M2c — native input

20. Checklist per OS: modifiers, dead keys, clipboard (text/HTML/files), pointer capture/cancel, focus loss/regain, IME candidate window. `docs/INPUT_MATRIX.md`.
21. Automate what CI can: focus loss/regain and modifier state in the Xvfb smoke.
22. Clipboard round-trip test on Windows and Linux.
23. IME: preedit positioning near the caret on Windows. Document the manual test.
24. Pointer capture: drag outside the window, release outside, no stuck state. Test.

## M2d — DPI

25. Handle `ScaleFactorChanged` end to end; re-rasterize at the new scale. Test at 150%.
26. Real second monitor 100% ↔ 150% ↔ 200%. Record what happens, including mid-drag.
27. Display disconnect while a window is open: no panic, no corruption.

## M2e — contract

28. `docs/SUPPORT_MATRIX.md`: one row per claim, with OS version and limitation.
29. Mark every crate `stable` / `experimental` / `internal` in its README.
30. Write `docs/VERSIONING.md`: semver policy, deprecation window, what "0.1.0-alpha" promises.
31. Set every crate to `0.1.0-alpha.1`, workspace-inherited.
32. Add `#![deny(missing_docs)]` to the stable crates; fix the fallout in one PR.

## M2f — packaging

33. `cargo xtask dist --windows` produces an MSI. Icon, file association, uninstall.
34. `cargo xtask dist --macos` produces `.app` + dmg, ad-hoc signed.
35. `cargo xtask dist --linux` produces AppImage with `.desktop` + icon.
36. One command builds all three; document in `docs/DISTRIBUTION.md`.

## M2g — performance

37. `docs/PERFORMANCE_BASELINE.md`: 1080p dashboard, release build, named machine, frame time. Budget < 8 ms.
38. Run the benchmark in CI on every push; publish the number as a job summary.
39. Fail CI when any benchmark regresses > 20%.

## M3 — web

40. Test: DOM mirror boxes match rasterized boxes within 1 px at 100/125/150% zoom.
41. Two-way focus/selection sync in a real browser, asserted in `browser.rs`.
42. IME end to end: composition → preedit → commit, Chrome and Firefox.
43. Build `examples/form_builder` as the real embedding example; keyboard-only usable.
44. Budgets: wasm < 2 MB gz, first paint < 1 s. Assert in CI.
45. Screen-reader pass on the example, recorded in `docs/WEB_A11Y.md`.

## M4 — studio

46. Interactive editor: select + move + undo/redo on the existing design tree.
47. Resize with constraints; live preview from the same display list.
48. Codegen: design tree → Rust, golden-file tested.
49. Schema migration v1 → v2 with a fixture.

## M5 / M6 — later

50. Android/iOS backend decision record (softbuffer cannot present; pick wgpu). No implementation this quarter.

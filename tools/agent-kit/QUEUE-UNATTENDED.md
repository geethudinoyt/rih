# Unattended queue - additive work only

These prompts are safe to run **without a human between each one**. They add
files, tests, docs and CI steps. None of them changes a public API, a data
structure another crate depends on, or a design decision.

The rule for adding a prompt here:

> If this turn makes a mistake, can the next three turns survive it?
> If no, it does not belong in this file.

High-risk work (widget API, declarative layer, wgpu backend, mobile shell,
anything that renames or reshapes a public type) goes through the reviewed queue
in `QUEUE.md`, one turn at a time.

## The eight prompts

Every one starts with `git fetch origin --prune && git reset --hard origin/main`
and ends with the standing rules: no new dependencies, no line over 100
characters, branch `agent/<topic>`, fetch+rebase before push, never push to main.

1. **CI cache.** Add `Swatinem/rust-cache@v2` to every job. Report duration
   before/after in the PR body. No other CI change.
2. **CI acceptance test for `rih new`.** A job that runs
   `cargo run -p rih-cli -- new demo --dir "$RUNNER_TEMP"` then
   `cargo check` inside the generated project. This makes the ten-minute test
   permanent instead of manual.
3. **`rih doctor`.** Detect: cargo/rustc versions, installed targets, whether a
   linker exists (MSVC `link.exe` or GNU), and whether `wasm32-unknown-unknown`
   is installed. Print what is missing and the exact command to fix it. No
   dependencies. Never installs anything.
4. **`rih render --snapshot <path.png>`.** Headless render of a built-in demo
   scene to a PNG file, no display server. Write a minimal PNG encoder
   (uncompressed or fixed-Huffman zlib) with no dependencies, and a test that
   the file starts with the PNG signature and decodes to the expected size.
5. **README truth pass.** Every claim must be true at the current commit:
   replace run hashes with the Actions URL, add links to `docs/STATUS.md`,
   `docs/BACKLOG.md`, `docs/TARGETS.md`, `docs/DX.md`, and add a short
   "what this is not" section. Change no code.
6. **Rasterizer determinism tests.** The same `DisplayList` must produce
   identical bytes across runs and across `Rasterizer` reuse. Add property tests
   over a few scenes; fix any nondeterminism found.
7. **Benchmark in CI.** Run the dashboard scene benchmark on every push, publish
   frame time as a job summary, and fail on a >20% regression against a recorded
   baseline.
8. **`docs/SUPPORT_MATRIX.md` refresh.** One row per claim, per platform, with
   limitations. Source of truth is `docs/layers/L5_PLATFORM.md`. Change no code.

## What happens after

When the queue empties, the autopilot stops and reports. The reviewed queue then
resumes with API-shaped work.

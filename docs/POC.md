# POC - a working music player built with RIH

The goal is not a demo screenshot. It is an app a person can open, search,
press play in, and leave running for an hour - built only with the public RIH
API, and shipped from the same repo.

Target: **one working week**. Every item below is either engine work that the app
forces, or app work on top of it.

> **Proof rule.** A checklist item is done only when the app does it and
> `docs/POC_PROGRESS.md` records the commit that proves it.

---

## What the app does (v1, no scope creep)

| Screen | Content |
|---|---|
| Search | one text field, results list as you type, keyboard only |
| Now playing | album art, title, artist, duration, progress bar, play/pause, next/prev, volume, seek by click and by arrow key |
| Queue | additive list, reorder later |
| Settings | yt-dlp path, cache folder, volume, theme |

Non-goals for v1: accounts, playlists persisted to disk, lyrics, recommended
feeds, offline library management, video.

---

## Why yt-dlp is the right dependency for the proof

It proves the interop thesis with a real tool nobody can argue with:

- It is a **program**, not a library → Tier 3 (subprocess), exactly as
  `docs/HOST.md` says.
- It is Python → it can never be linked into the app.
- It is slow (1-4 s) → it proves that a slow tool cannot touch the frame loop.
- It downloads ~4 MB per track → it proves progress streaming and cancellation.

If this app works, "RIH can use any tool from any language without that language
entering your process" stops being a claim.

## Engine features the app forces (in order)

Each one is a real gap today, discovered by building a real app - which is the
point of doing it.

| # | Feature | Why the app needs it | Status |
|---|---|---|---|
| 1 | **Real typography** | 5x7 bitmap text cannot carry a music UI | A10 |
| 2 | **Design tokens + motion** | spacing, type scale, hover, press, progress animation | A11 |
| 3 | **`DrawImage`** | album art. The display list has no image command at all | new, L3 |
| 4 | **`rih::process`** | run yt-dlp, stream stdout, cancel, kill the tree | new |
| 5 | **Timers / frame tick** | progress bar advances without input | new |
| 6 | **Scrolling list** | 25+ results, kinetic wheel, keyboard | L4 |
| 7 | **Audio output** | play a decoded file | new crate |
| 8 | **JSON decode** | yt-dlp `--dump-json` output | app dep (`serde_json`) |

Items 3, 4, 5 are engine work that no amount of app code can work around. That
is why the POC is worth doing now: it finds them at 20k lines, not 200k.

---

## Playback strategy - the decision that keeps this shippable

| Option | Verdict |
|---|---|
| Stream the remote URL directly | Needs HTTP + container probing + network retry. Fragile on a first try |
| **Download to cache, then play** | **Chosen.** yt-dlp fetches a ~4 MB audio file in 1-3 s, we play the local file, and the second play is instant |

So playback is: `yt-dlp -x -f bestaudio -o cache/%(id)s.%(ext)s <url>`, then decode
the file. This is honest for a player of this size, and it makes "next track"
instant because the next one prefetches.

## Audio backend

`rodio` (which uses `cpal`) decoding via `symphonia`. App-level dependency only -
never in L0-L4. If `rodio` misbehaves on a target, the app has one file to change.

## Machine setup this must not require

A normal user must not need Python. So `rih doctor` grows a check for `yt-dlp`
and prints the exact install command per OS. The POC is allowed to require it;
the README must say so in the first three lines.

---

## Definition of done

1. `cargo run -p rih-music` opens the window on Windows with no manual setup.
2. Typing a query shows results within 3 s, and the UI never blocks while it does.
3. Pressing play starts audio, and the progress bar advances smoothly for the
   whole track.
4. Seek by clicking the bar and by arrow keys moves the audio.
5. Cancel during download leaves no `yt-dlp` process behind - verified, like the
   `rih run` orphan test.
6. The album art renders inside a rounded rectangle, correctly clipped.
7. Keyboard-only operation works end to end; the semantic tree names every control.
8. Idle CPU under 2 % while playing; under 1 % while paused.
9. A headless snapshot of the now-playing screen is committed and stable.
10. `docs/POC_PROGRESS.md` lists every step with its commit.

## What "great UI" means here, concretely

Not gradients for their own sake. Four things, in order:

1. Real type at two weights and three sizes, correctly spaced.
2. One accent colour, one surface ladder (3 steps), one radius scale.
3. Motion that explains state: press feedback, hover, progress easing, list entry.
4. Album art as the visual anchor, with the background sampled from it.

That is what makes a music app feel finished, and it is exactly the "animation +
tokens + kit" argument from `docs/COMPARISON.md`, tested against a real screen.

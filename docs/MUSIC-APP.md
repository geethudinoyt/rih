# RIH Music - status

A working desktop app built only with RIH, driving the Python tool `yt-dlp` as a
subprocess. Release binary: **5.12 MB**, single file, no runtime.

```
cargo build --release -p rih --example ytdlp_app
# target\release\examples\ytdlp_app.exe
```

## Modes

| Command | What it does |
|---|---|
| `ytdlp_app.exe` | Window: search field, results list, player bar |
| `ytdlp_app.exe --search "query"` | Prints results, no window |
| `ytdlp_app.exe --play "query" 6` | Downloads the first result and plays 6 s |
| `ytdlp_app.exe --headless out.png` | Renders the app UI to a PNG |

## Verified working (Windows, 2026-12-13)

- Search through yt-dlp: **8 real results**, parsed from pretty-printed JSON.
- Results rendered with real system typography, alternating rows, click to play.
- Background threads: search and download never touch the frame loop; results
  arrive through `WakeHandle`.
- Release binary 5.12 MB; `--search` works from it.
- Orphan containment: a killed process leaves no child behind (verified earlier).

## Known broken / unverified

| Item | State | Cause |
|---|---|---|
| Audio decode | **fails** with `cannot decode audio: end of stream` | rodio needed the `symphonia-aac` + `symphonia-isomp4` features; added but not yet re-tested |
| Audio output | unverified | the decode failure happens before the sink runs |
| Download of long mixes | aborted | `--match-filter "duration < 900"` + `--max-filesize 60M` now guard it |
| HTTP 403 on retry | intermittent | YouTube rate-limits rapid repeated downloads from one IP |

## Next three fixes, in order

1. Re-test decode with a short track after the feature change; if it still fails,
   log the first bytes of the file and the decoder error, and fall back to
   `--extract-audio` when ffmpeg is present.
2. Back off and retry on HTTP 403 (sleep 2 s, retry once) instead of surfacing it.
3. Seek by clicking the progress bar; keyboard control (Space, arrows).

## Rules this app follows

- Python never enters the process; `yt-dlp` is Tier 3 in `docs/HOST.md`.
- The frame loop never blocks on a subprocess or on audio.
- Every string goes through `rih-text`; every pixel through `rih-render`.
- No dependency is added to any L0-L4 crate; `rodio` is an app-level dev
  dependency of the example only.

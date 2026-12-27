# Progress Update Instructions (Required)

This project uses `docs/project-status.html` (and `docs/index.html` for GitHub Pages) as the progress check website.

## Who must follow this

Any agent or person working on this project must update the progress page after every meaningful session.

## Rules (honest progress only)

1. **Update every time.** After meaningful work, update:
   - date/time and HEAD/branch
   - overall and sub-progress percentages
   - completed/verified items
   - remaining/not-started/pending items
   - proof commands/results
2. **Only honest progress.** Never mark work complete without evidence.
   - Evidence can be: passing test output, command output, CI run link, screenshot/log, or a manual acceptance record.
3. **Do not hide unfinished work.** If something is not started, pending, or only partially verified, say so clearly.
4. **Manual acceptance must be explicit.** Screen-reader, IME, DPI, keyboard, clipboard, and hardware checks require platform/person/date/evidence. If not run, keep them pending.
5. **Keep docs in sync.** Update these together when relevant:
   - `docs/project-status.html`
   - `docs/index.html`
   - `docs/STATUS.md`
   - `docs/BACKLOG.md`
   - `docs/SUPPORT_MATRIX.md`
   - `docs/PRODUCTION_READINESS.md`

## Production-ready meaning

"Production-ready" means real acceptance evidence across supported platforms, not just passing automated tests. Automated tests are necessary but not enough.

## GitHub Pages

The progress site is intended to be hosted via GitHub Pages from the `docs/` folder.
If Pages is not enabled yet, a repo admin must enable it in GitHub Settings -> Pages -> Deploy from branch -> `main` / `docs`.

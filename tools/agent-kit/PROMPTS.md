# Copy-paste prompts

Keep them short. Long prompts cost turns and invite the agent to ramble.

---

## P0 — Session opener (once)

```text
Read docs/STATUS.md then docs/BACKLOG.md. Do not summarise either.
Reply with one line: the first unchecked, unblocked item, and the exact command
you will run to verify it. Nothing else.
```

---

## P1 — The loop (paste this on every subsequent turn)

```text
Do that item now.

Rules:
- smallest diff that satisfies its acceptance line
- no new dependencies outside rih-core/rih-layout/rih-render/rih-text
- no builds in the sandbox; push and let CI verify
- CARGO_TARGET_DIR=/tmp/rih-target if you must run cargo
- finish with: tree clean, main == origin/main, docs/STATUS.md updated

Report ≤10 lines: changed / verified / next / blocked.
```

---

## P2 — Recovery (new sandbox, dead session, or "I lost the thread")

```text
Fresh sandbox. Recover, do not re-plan.

1. git clone the repo, cd in, git log -3 --oneline
2. read docs/STATUS.md and docs/BACKLOG.md
3. check the latest CI run on main; if red, fix that first and stop
4. otherwise state the first unchecked item and wait

Report ≤8 lines.
```

---

## P3 — Review (run whenever it says "done")

```text
Adversarial review. Do not write features.

Check and answer each with a file path or a command:
1. Which backlog claims are marked done but have no commit that proves them?
2. Which tests pass only because they assert trivia? Name the weakest three.
3. Which README/doc claims are unverifiable from the repo alone?
4. What breaks at 100,000 nodes, 150% DPI, and with a screen reader on?
5. What is the next thing a new contributor will file as a bug?

Fix only the doc lies, in one commit. Report ≤12 lines.
```

---

## P4 — CI is red

```text
CI failed. Fix only the failure.

1. Read the failing job log; quote the first real error (not the summary).
2. Reproduce the smallest case.
3. Fix, push, stop.

Do not bundle anything else into this commit. Do not "improve" adjacent code.
Report: error / cause / fix / run link.
```

---

## P5 — Milestone close

```text
Close milestone M<N>.

For each unchecked item: either tick it with a link to evidence (commit, CI run,
recorded manual test) or leave it unchecked and state what is missing.

Then update docs/PRODUCTION_READINESS.md and docs/SUPPORT_MATRIX.md so their
numbers match reality. One commit, message: "docs: close M<N> with evidence".
Report ≤12 lines.
```

---

## P6 — Release check

```text
Release readiness audit for the next tag. Answer yes/no with evidence:
- every gate in PRODUCTION_READINESS.md for the claimed platforms
- packaging produces an installer on all three desktop OSes
- the example app runs from a clean clone
- docs.rs builds, crates.io dry-run passes
- no secret, no absolute path, no TODO in a public API

Do not tag anything. Report the blockers only.
```

---

## Prompt hygiene

| Don't | Do |
|---|---|
| "build the whole framework" | "do item 2a" |
| paste a 200-line log | "CI is red (link)" |
| ask "what's the plan?" | ask "what's the next item?" |
| let it re-explain the project | tell it to read `docs/STATUS.md` |
| let it build in the sandbox | tell it to push |

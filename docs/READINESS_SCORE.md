# Production readiness score (transparent)

Baseline is the repository state at session start (HEAD a03d272, STATUS says "Studio editor GUI landed; next is live preview..." and backlog had 32 done / 52 total).

Score is weighted by the 8 desktop-alpha gates in PRODUCTION_READINESS.md plus automatable web/studio/readiness criteria. Each sub-criterion is 1 point when evidenced by code/tests/docs/command output.

## Gate 1 - CI quality (4)
- [x] fmt/clippy/tests in CI config
- [x] workspace tests pass locally
- [x] hero pixel regression test exists
- [x] CI workflow runs configured
Baseline: 4/4. Current: 4/4.

## Gate 2 - Linux/X11 smoke (6)
- [x] startup/shutdown
- [x] keyboard
- [x] pointer
- [x] clipboard
- [x] focus loss
- [x] resize/presentation at 100/150%
Baseline: 6/6. Current: 6/6.

## Gate 3 - Windows runtime (4)
- [x] build/examples compile
- [x] resize/presentation smoke
- [ ] native keyboard/clipboard/IME acceptance
- [ ] documented limitations/evidence complete
Baseline: 2/4. Current: 2/4.

## Gate 4 - macOS runtime (4)
- [x] build/examples compile
- [x] resize/presentation smoke
- [ ] native keyboard/clipboard/IME acceptance
- [ ] documented limitations/evidence complete
Baseline: 2/4. Current: 2/4.

## Gate 5 - DPI (2)
- [x] ScaleFactorChanged handled/re-rasterize (code+tests)
- [ ] real multi-monitor 100/150/200 acceptance
Baseline: 1/2. Current: 1/2.

## Gate 6 - Native input acceptance (4)
- [x] checklist documented
- [ ] OS evidence: modifiers/dead keys
- [ ] OS evidence: clipboard/pointer capture/cancel
- [ ] OS evidence: focus loss/regain/IME candidate window
Baseline: 0/4. Current: 1/4 (+1 checklist doc).

## Gate 7 - Accessibility (3)
- [x] bridge chosen/documented
- [x] semantic tree published/actions wired
- [ ] manual NVDA/VoiceOver/Orca acceptance
Baseline: 2/3. Current: 2/3.

## Gate 8 - Release discipline (6)
- [x] support matrix exists
- [x] versioning/deprecation policy exists
- [x] performance baseline + CI regression gate exists
- [x] 0.1.0-alpha versions
- [x] Windows MSI build+extract+version verified
- [ ] macOS/Linux packaging + signing
Baseline: 4/6. Current: 5/6 (+1 MSI extract/version verified this session).

## Automatable web/studio readiness (8)
- [x] Studio live preview from runtime display list
- [x] Studio codegen golden-file tested
- [x] Studio v1->v2 migration fixture
- [x] Web DOM mirror bounds aligned at 100/125/150% scales (browser test)
- [x] Web IME composition browser integration test (Chrome)
- [x] Widget/gallery smoke test
- [x] Framebuffer failure-path test
- [x] Runnable doc examples (framebuffer/signal/color/web input/codegen)
Baseline: 0/8. Current: 8/8 (+8).

## Total
Baseline: 21/41 = 51.2%
Current:  29/41 = 70.7%
Relative improvement: (29-21)/21 = 38.1%

## Caveat
This is a transparent engineering proxy, not a production certification. Manual OS/hardware/accessibility/IME/DPI acceptance, Firefox/manual web acceptance, first-paint measurement, packaging/signing, and GitHub admin actions remain required.

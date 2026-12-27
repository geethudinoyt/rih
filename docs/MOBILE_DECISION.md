# Mobile decision (not implemented)

## Status

No native Android or iOS backend exists in this repository. This is a decision record, not a support claim.

## Why Softbuffer is not the mobile path

Softbuffer is used for desktop software presentation. Android and iOS require platform-native surface ownership and lifecycle integration that Softbuffer does not provide as a production mobile shell here:

- **Android:** rendering/presentation needs an `ANativeWindow`/Surface-backed path integrated with the Android lifecycle, input, and packaging. Softbuffer does not provide that app shell.
- **iOS:** rendering/presentation needs a `UIWindow`/`UIView` + `CAMetalLayer` (or equivalent) path integrated with UIKit lifecycle and touch/input. Softbuffer does not provide that app shell.

## Chosen direction (when started)

Use a GPU-backed presentation path (wgpu) behind the existing display-list boundary, with platform shells:

- Android: `ndk` + `ANativeWindow`, touch, back button, JNI/Gradle sample.
- iOS: `UIWindow` + `CAMetalLayer`, touch, safe areas, Xcode sample.

This keeps the renderer contract (`DisplayList`) stable while swapping presentation.

## Cost / effort

- Expected effort: **6–12 months** for production-grade Android+iOS shells, input, text/IME, accessibility (TalkBack/VoiceOver), packaging, and CI/device validation.
- This is not a sprint. It should start only after desktop alpha acceptance gates are met.

## Acceptance before claiming mobile support

- Native backend builds and runs on real devices/simulators.
- Touch, text/IME, lifecycle, safe areas, and accessibility pass manual acceptance.
- CI/build packaging samples are reproducible.
- Support matrix rows added with evidence.
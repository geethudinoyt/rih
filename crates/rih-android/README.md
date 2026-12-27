# rih-android

Android backend for RIH (prototype). On Android it exports `android_main` for
`NativeActivity`: renders a `UiApp` into an `ANativeWindow` (software
rasterizer), routes touch/key/IME input, and publishes the semantic tree to an
accessibility node provider. On other targets it builds as a portable crate
with the pure input and snapshot helpers.

## Layout

- `src/android_app.rs` — NativeActivity loop, rendering, touch/IME input.
- `src/accessibility.rs` — semantic tree → JSON snapshot (host-testable).
- `src/bridge.rs` — snapshot + accessibility action queue, JNI exports on Android.
- `java/dev/rih/android/` — Java shim: `RihActivity` (NativeActivity subclass),
  `RihAccessibilityView`, `RihNodeProvider` (virtual accessibility nodes),
  `RihAccessibility` (JNI bridge + content-changed events).
- `sample/` — reference Gradle app (AGP 8.7.3, Gradle 8.14.3, cargo-ndk 4.1.2)
  with an instrumentation test for the accessibility bridge.

## Status

Verified on the API 34 x86_64 emulator: rendering, touch, Back key, text/IME
input and caret, Gradle sample APK, and the accessibility bridge
(`uiautomator dump` + `AccessibilityBridgeTest` via `UiAutomation`). See
`docs/ANDROID_BACKEND.md` for evidence and limits. Not verified: arm64 devices,
real TalkBack speech output, real-device acceptance.

The `cargo apk build -p rih-android` route packages no Java, so the
accessibility provider is only present in the Gradle sample / Java shim route.

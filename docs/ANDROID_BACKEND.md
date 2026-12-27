# Android backend (prototype)

`rih-android` is a NativeActivity prototype that renders a RIH widget tree with
the software rasterizer and presents it through `ANativeWindow`.

## What works (verified on API 34 x86_64 emulator)

- `cargo apk build -p rih-android` builds and signs an APK (cargo-apk 0.10,
  NDK 29, `x86_64-linux-android`).
- `android_main` builds a `UiApp` (title, tap counter via `Dynamic`, `Button`,
  hint), rasters to a framebuffer and copies it into the window buffer
  (`R8G8B8A8_UNORM`, RGB565 fallback).
- Touch motion events become `Event::PointerDown/PointerMove/PointerUp`; tapping
  the button increments the counter (screenshot evidence: `TAPS: 3`). Multi-touch
  is mapped per pointer id (`motion_samples`: move/cancel report every active
  pointer, down/up report the pointer at the event's action index).
- IME caret: `split_ime_text` returns the caret position; when the IME reports a
  caret before the end of the committed text the field is moved there with
  Home + ArrowRight. Hardware arrow keys (`AKEYCODE_DPAD_LEFT/RIGHT`) move the
  caret too: emulator `RIO` + 2× DPAD_LEFT + `x` produced `RxIO`.
- Back key logs `back pressed, closing` and exits the event loop.
- The content rect inset keeps the UI below the status bar.
- Text input: tapping the `TextField` focuses it and shows the soft keyboard
  (`set_ime_editor_info` + `show_soft_input`); typing on Gboard commits text
  (`InputEvent::TextEvent` / `KeyCharacterMap` key events) into the field and
  the echo label updates; `Backspace` deletes; tapping the button blurs the
  field and hides the keyboard. Emulator evidence: field shows `RIO` from
  `adb shell input text "Rio"`, Gboard `i`/`o` taps extend it, `KEYCODE_DEL`
  removes a character.

## Build and run

Requirements: Android SDK (`platform-tools`, `build-tools;34.0.0`, `platforms;android-34`),
NDK 29, Rust targets `x86_64-linux-android`/`aarch64-linux-android`, and `cargo-apk`.

```sh
export ANDROID_HOME=.../Sdk
export ANDROID_NDK_HOME=$ANDROID_HOME/ndk/29.0.14206865
cargo apk build -p rih-android
adb install -r target/debug/apk/rih-android.apk
adb shell am start -n dev.rih.android/android.app.NativeActivity
adb logcat -s rih:*
```

`cargo apk run -p rih-android` builds, installs, starts and streams logcat in one step.

## Gradle sample (`crates/rih-android/sample`)

The embedding reference for normal Android projects: a Gradle app module whose
manifest declares `android.app.NativeActivity` (`android.app.lib_name =
"rih_android"`, `android:hasCode="false"`). A Gradle `Exec` task runs
`cargo ndk -t x86_64 -P 23 build -p rih-android --lib --release` into
`app/src/main/jniLibs` before `preBuild`. Wrapper pins Gradle 8.14.3, AGP 8.7.3.

- Run with JDK 17–24 (Gradle 8.14 does not run on JDK 25; tested with JDK 21).
- `./crates/rih-android/sample/gradlew -p crates/rih-android/sample assembleDebug`
  → `BUILD SUCCESSFUL` (34 tasks; `app-debug.apk` 588,634 bytes).
- Installed on the API 34 x86_64 emulator: `render 1080x1920`,
  `present ... R8G8B8A8_UNORM`; tapping `TAP ME` produced `TAPS: 1`.
- Only `x86_64` is wired; add `aarch64`/`armv7` ABI filters for real devices.
  An arm64 device/emulator run is still open (no arm64 target available here).

## NDK r29 note

NDK r29 removed `libnativewindow`; its `ANativeWindow_*` symbols live in
`libandroid`. `crates/rih-android/build.rs` writes an empty `libnativewindow.a`
into `OUT_DIR` and adds it to the link search path so the `-lnativewindow`
link flag from `ndk-sys` still resolves.

## Not implemented yet

- arm64 device/emulator run (Gradle sample is x86_64 only today).
- TalkBack accessibility bridge.
- Real-device acceptance, arm64 emulator run, lifecycle/save-state polish.
- Multi-touch gestures (only the primary pointer is mapped today).
- Caret movement from the soft keyboard (cursor is kept at the end of the text).

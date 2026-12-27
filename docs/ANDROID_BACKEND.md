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
- Accessibility bridge (Gradle sample, Java shim): the RIH semantic tree is
  published as virtual accessibility nodes and handles `ACTION_CLICK`,
  `ACTION_FOCUS`, `ACTION_SET_TEXT` and scroll actions. See the section below.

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
manifest declares `dev.rih.android.RihActivity` (a `NativeActivity` subclass
with `android.app.lib_name = "rih_android"`). The activity adds a transparent
`RihAccessibilityView` overlay that hosts the accessibility node provider.
Java sources come from `crates/rih-android/java` (`sourceSets["main"].java.srcDir`).
A Gradle `Exec` task runs `cargo ndk -t x86_64 -P 23 build -p rih-android --lib
--release` into `app/src/main/jniLibs` before `preBuild`. Wrapper pins Gradle
8.14.3, AGP 8.7.3.

- Run with JDK 17–24 (Gradle 8.14 does not run on JDK 25; tested with JDK 21).
- `./crates/rih-android/sample/gradlew -p crates/rih-android/sample assembleDebug`
  → `BUILD SUCCESSFUL` (35 tasks; `app-debug.apk` ≈ 1.2 MB with the Java shim).
- Installed on the API 34 x86_64 emulator: `render 1080x1920`,
  `present ... R8G8B8A8_UNORM`; tapping `TAP ME` produced `TAPS: 1`.
- Only `x86_64` is wired; add `aarch64`/`armv7` ABI filters for real devices.
  An arm64 device/emulator run is still open (no arm64 target available here).

## Accessibility bridge (TalkBack / UiAutomator path)

The `cargo apk` prototype APK has no Java code, so it exposes no accessibility
provider. The bridge ships with the Gradle sample / Java shim:

- `src/accessibility.rs` serializes the `UiApp` semantic tree after each frame
  to JSON (`id`, `parent`, `role`, label/description/value, focused, bounds,
  actions, children). Host unit tests cover role/action names, JSON escaping,
  pre-order parent/child links and a coordinate-exact leaf snapshot.
- `src/bridge.rs` keeps the latest snapshot and a queue of requested actions
  (portable state unit-tested on the host) and exports the JNI entry points
  `Java_dev_rih_android_RihAccessibility_nativeSnapshot`,
  `..._nativePerformAction` and `..._nativeRegister` on Android.
- `java/dev/rih/android/RihActivity.java` extends `NativeActivity` and adds
  `RihAccessibilityView`; `RihAccessibilityView` returns `RihNodeProvider`, which
  builds one `AccessibilityNodeInfo` per semantic node with stable virtual ids:
  Button → `android.widget.Button`, Text → `TextView`, TextInput → `EditText`
  (label as content description/hint, value as text, editable), Image/Canvas →
  `ImageView`, plus checkbox/switch/seekbar/progressbar/tab/list mappings.
  Bounds are native window pixels converted to screen/parent rects.
- `performAction` maps platform actions back to RIH semantic actions:
  `ACTION_CLICK` → `Click` (for TextInput → `Focus`), `ACTION_FOCUS` → `Focus`,
  `ACTION_SET_TEXT` → `SetValue` with the argument text, scroll actions →
  `Scroll`. The UI loop drains queued actions on its next iteration, calls
  `UiApp::perform_action` / `UiApp::set_value`, logs the result and re-renders.
- When the snapshot changes, Rust calls `RihAccessibility.onSnapshotChanged()`;
  Java posts a `TYPE_WINDOW_CONTENT_CHANGED` subtree event **only when
  accessibility is enabled** (the platform throws if an app sends accessibility
  events while accessibility is off, which was observed and fixed).

### Emulator evidence (API 34 x86_64, 2026-12-27 UTC)

`adb shell uiautomator dump /data/local/tmp/window.xml` on the running sample
reports the RIH nodes under the overlay host:

```
android.widget.TextView  text='RIH on Android'  bounds=[16,226][184,250]
android.widget.TextView  text='Taps: 0'          bounds=[16,262][100,286]
android.widget.Button    desc='Tap me'           clickable=true focusable=true bounds=[16,298][136,338]
android.widget.EditText  desc='Name'             clickable=true focusable=true bounds=[16,350][256,390]
android.widget.TextView  text='Hello, stranger!' bounds=[16,402][122,426]
```

Instrumentation test (`app/src/androidTest/.../AccessibilityBridgeTest.java`)
drives the tree through `UiAutomation` (the accessibility interaction path
TalkBack uses) and asserts, with node lookups re-read from the live tree:

1. the tree exposes the button, counter text, name `EditText` (editable) and echo text;
2. `performAction(ACTION_CLICK)` on the button → `Taps: 1`;
3. `performAction(ACTION_SET_TEXT, "Ada")` on the field → echo `Hello, Ada!` and field text `Ada`;
4. `performAction(ACTION_FOCUS)` → field reports `focused=true`.

Command:

```sh
./gradlew -p crates/rih-android/sample assembleDebug assembleDebugAndroidTest   # JDK 21
adb -s emulator-5556 install -r crates/rih-android/sample/app/build/outputs/apk/debug/app-debug.apk
adb -s emulator-5556 install -r crates/rih-android/sample/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk
adb -s emulator-5556 shell am instrument -w -e class dev.rih.sample.AccessibilityBridgeTest \
  dev.rih.sample.test/androidx.test.runner.AndroidJUnitRunner
```

Result: `OK (1 test)`; logcat shows `a11y request Click on tap` → `a11y Click
on tap -> true`, `SetValue on name value=Some("Ada")` → `true`, `Focus on name
-> true`. `uiautomator dump` after launch shows the same node tree. Run 10/10
times after fixing a real bug the test exposed: rebuilding the UI when the
content rect arrives after the first frame used to reset the `TextField` to
empty while the model kept the typed name; `build_ui` now seeds the field from
the model (`crates/rih-android/src/android_app.rs`).

### Limits (still not claimed)

- Real TalkBack speech output/announcement ordering was not exercised: the AOSP
  emulator has no TalkBack/TTS; the tests use `UiAutomation`, which shares the
  accessibility node/action channel TalkBack uses. A human TalkBack walkthrough
  on a device remains open.
- Accessibility focus traversal order, live-region announcements and text
  selection/caret actions beyond `ACTION_SET_TEXT` are not implemented.
- The `cargo apk build -p rih-android` prototype APK still launches
  `android.app.NativeActivity` without the Java shim, so it has no accessibility
  provider; build through the Gradle sample (or copy `crates/rih-android/java`)
  to get TalkBack support.

## NDK r29 note

NDK r29 removed `libnativewindow`; its `ANativeWindow_*` symbols live in
`libandroid`. `crates/rih-android/build.rs` writes an empty `libnativewindow.a`
into `OUT_DIR` and adds it to the link search path so the `-lnativewindow`
link flag from `ndk-sys` still resolves.

## Not implemented yet

- arm64 device/emulator run (Gradle sample is x86_64 only today).
- Real-device acceptance, arm64 emulator run, lifecycle/save-state polish.
- Real TalkBack speech/walkthrough on a device, accessibility focus order,
  live-region announcements and extra edit actions (`ACTION_SET_SELECTION` etc.).
- Multi-touch gestures (pointer samples are mapped per id, but pinching/gestures are not interpreted).

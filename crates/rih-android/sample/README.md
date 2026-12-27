# RIH Android Gradle sample

The reference way to embed the `rih-android` backend in a normal Android Gradle
project. It is a **host shell**: the manifest declares `dev.rih.android.RihActivity`
(a `NativeActivity` subclass with `android.app.lib_name = "rih_android"`), and a
Gradle `Exec` task compiles the Rust cdylib (`crates/rih-android`) with
`cargo-ndk` into `app/src/main/jniLibs` before `preBuild`. The Java
accessibility shim is shared from `crates/rih-android/java`
(`dev.rih.android.RihAccessibility*`, `RihNodeProvider`).

The UI (title, tap counter, name field with soft-keyboard IME, Back exit) is the
same `android_main` shipped by `rih-android`. TalkBack/UiAutomator see the RIH
semantic tree through the virtual accessibility node provider.

## Prerequisites

- JDK 17–24 on `JAVA_HOME` (Gradle 8.14 does not run on JDK 25; tested with JDK 21)
- Android SDK: `platforms;android-34`, `build-tools;34.0.0`, `platform-tools`
- NDK `29.0.14206865` (`ANDROID_NDK_HOME` pointing at it, or `ANDROID_HOME/ndk/...`)
- Rust targets `x86_64-linux-android` (`rustup target add x86_64-linux-android`)
- `cargo-ndk` on `PATH` (`cargo install cargo-ndk --locked`)
- `ANDROID_HOME` set to the SDK root

## Build and run

```sh
# from the repository root
./crates/rih-android/sample/gradlew -p crates/rih-android/sample assembleDebug
adb install -r crates/rih-android/sample/app/build/outputs/apk/debug/app-debug.apk
adb shell am start -n dev.rih.sample/dev.rih.android.RihActivity
adb logcat -s rih:*
```

The Gradle wrapper pins Gradle 8.14.3; the Android Gradle Plugin is 8.7.3.

## Accessibility test

`app/src/androidTest/java/dev/rih/sample/AccessibilityBridgeTest.java` drives
the virtual node tree through `UiAutomation` (the same accessibility node and
action channel TalkBack uses): it finds the button/counter/name field/echo
nodes, performs `ACTION_CLICK`, `ACTION_SET_TEXT("Ada")` and `ACTION_FOCUS`, and
asserts the Rust UI loop applied them (`Taps: 1`, field text `Ada`, echo
`Hello, Ada!`, field focused).

```sh
./crates/rih-android/sample/gradlew -p crates/rih-android/sample assembleDebug assembleDebugAndroidTest
adb -s emulator-5556 install -r crates/rih-android/sample/app/build/outputs/apk/debug/app-debug.apk
adb -s emulator-5556 install -r crates/rih-android/sample/app/build/outputs/apk/androidTest/debug/app-debug-androidTest.apk
adb -s emulator-5556 shell am instrument -w \
  -e class dev.rih.sample.AccessibilityBridgeTest \
  dev.rih.sample.test/androidx.test.runner.AndroidJUnitRunner
```

Expected: `OK (1 test)`. `uiautomator dump` while the app is open shows the same
nodes (`RIH on Android`, `Taps: 0`, button `Tap me`, `EditText` `Name`, `Hello,
stranger!`).

## Verified

- `gradlew -p crates/rih-android/sample assembleDebug` → `BUILD SUCCESSFUL`
  (`app-debug.apk` ≈ 1.2 MB for x86_64 with the Java shim).
- Installed on the API 34 x86_64 emulator and launched:
  `window buffers configured RGBA_8888`, `render 1080x1920`,
  `present 1080x1920 stride 1080 format R8G8B8A8_UNORM`.
- Tapping `TAP ME` on screen changed the counter to `TAPS: 1`.
- `uiautomator dump` exposes the RIH nodes with correct roles/bounds; the
  instrumentation test passes (rerun 10/10 times after the field-reset fix).

## Notes

- Only `x86_64` is wired in `app/build.gradle.kts` (`cargo ndk -t x86_64`). Add
  `aarch64`/`armv7` to the `-t` list and `abiFilters` for devices.
- The `cargo-apk` route (`cargo apk build -p rih-android`) still works and is
  what `crates/rih-android/README.md` describes; it packages no Java, so it has
  no accessibility provider. This Gradle sample is the embedding reference for
  apps that already use Gradle and want TalkBack support.
- `signingConfig` is the default debug keystore; release signing is not
  configured.

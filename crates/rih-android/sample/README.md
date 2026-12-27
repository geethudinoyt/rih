# RIH Android Gradle sample

The reference way to embed the `rih-android` backend in a normal Android Gradle
project. It is a **host shell**: the manifest declares `android.app.NativeActivity`
with `android.app.lib_name = "rih_android"`, and a Gradle `Exec` task compiles the
Rust cdylib (`crates/rih-android`) with `cargo-ndk` into `app/src/main/jniLibs`
before `preBuild`. No Java/Kotlin code is needed (`android:hasCode="false"`).

The UI (title, tap counter, name field with soft-keyboard IME, Back exit) is the
same `android_main` shipped by `rih-android`.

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
adb shell am start -n dev.rih.sample/android.app.NativeActivity
adb logcat -s rih:*
```

The Gradle wrapper pins Gradle 8.14.3; the Android Gradle Plugin is 8.7.3.

## Verified

- `gradlew -p crates/rih-android/sample assembleDebug` → `BUILD SUCCESSFUL`
  (34 tasks; `app-debug.apk` 588,634 bytes for x86_64).
- Installed on the API 34 x86_64 emulator and launched:
  `window buffers configured RGBA_8888`, `render 1080x1920`,
  `present 1080x1920 stride 1080 format R8G8B8A8_UNORM`.
- Tapping `TAP ME` on screen changed the counter to `TAPS: 1`.

## Notes

- Only `x86_64` is wired in `app/build.gradle.kts` (`cargo ndk -t x86_64`). Add
  `aarch64`/`armv7` to the `-t` list and `abiFilters` for devices.
- The `cargo-apk` route (`cargo apk build -p rih-android`) still works and is
  what `crates/rih-android/README.md` describes; this Gradle sample is the
  embedding reference for apps that already use Gradle.
- The `signingConfig` is the default debug keystore; release signing is not
  configured.

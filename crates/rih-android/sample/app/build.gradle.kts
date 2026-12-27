plugins {
    id("com.android.application")
}

// Repository root: crates/rih-android/sample -> ../../..
val repoRoot = rootProject.projectDir.resolve("../../..").normalize()
val jniLibsDir = layout.projectDirectory.dir("src/main/jniLibs")

// Cross-compile the Rust cdylib with cargo-ndk and drop it into jniLibs so the
// Android Gradle Plugin packages librih_android.so into the APK.
val cargoNdkBuild by tasks.registering(Exec::class) {
    group = "build"
    description = "Builds librih_android.so for x86_64 with cargo-ndk"
    workingDir = repoRoot
    commandLine(
        "cargo", "ndk",
        "-t", "x86_64",
        "-P", "23",
        "-o", jniLibsDir.asFile.absolutePath,
        "build", "-p", "rih-android", "--lib", "--release",
    )
}

android {
    namespace = "dev.rih.sample"
    compileSdk = 34
    ndkVersion = "29.0.14206865"

    defaultConfig {
        applicationId = "dev.rih.sample"
        minSdk = 23
        targetSdk = 34
        versionCode = 1
        versionName = "0.1.0-alpha.1"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    sourceSets["main"].jniLibs.srcDir(jniLibsDir)
    // Java accessibility shim shared with the rih-android crate
    // (dev.rih.android.RihActivity / RihAccessibility / RihAccessibilityView / RihNodeProvider).
    sourceSets["main"].java.srcDir("../../java")

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }
}

dependencies {
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
    androidTestImplementation("androidx.test:runner:1.6.2")
}

tasks.named("preBuild") {
    dependsOn(cargoNdkBuild)
}

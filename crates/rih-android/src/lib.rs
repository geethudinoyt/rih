//! Android backend for RIH (prototype).
//!
//! On Android this crate exports the NativeActivity entry point `android_main`,
//! which renders a small RIH widget tree into an `ANativeWindow` via the
//! software rasterizer and routes touch/back input into the `UiApp`.
//! On other targets it builds as a portable scaffold (status API + tests).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AndroidBackendStatus {
    pub window: bool,
    pub touch_input: bool,
    pub back_button: bool,
    pub accessibility: bool,
}

/// Current scaffold status (not a production support claim).
#[cfg(not(target_os = "android"))]
pub const STATUS: AndroidBackendStatus = AndroidBackendStatus {
    window: false,
    touch_input: false,
    back_button: false,
    accessibility: false,
};

/// Returns a human-readable status line for diagnostics.
#[cfg(not(target_os = "android"))]
pub fn status_line() -> &'static str {
    "rih-android: scaffold only (ANativeWindow/touch/back/accessibility not implemented)"
}

#[cfg(target_os = "android")]
mod android_app;

#[cfg(target_os = "android")]
#[no_mangle]
pub fn android_main(app: android_activity::AndroidApp) {
    let _ = android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("rih"),
    );
    log::info!("rih: android_main started");
    android_app::run(app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(not(target_os = "android"))]
    fn status_is_scaffold() {
        let status = STATUS;
        let line = status_line();
        assert!(!status.window);
        assert!(line.contains("scaffold"));
    }
}

//! Android backend scaffold for RIH.
//!
//! This crate is a prototype scaffold: it defines the integration points for an
//! `ndk` + `ANativeWindow` host. It is not a complete Android backend yet.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AndroidBackendStatus {
    pub window: bool,
    pub touch_input: bool,
    pub back_button: bool,
    pub accessibility: bool,
}

/// Current scaffold status (not a production support claim).
pub const STATUS: AndroidBackendStatus = AndroidBackendStatus {
    window: false,
    touch_input: false,
    back_button: false,
    accessibility: false,
};

/// Returns a human-readable status line for diagnostics.
pub fn status_line() -> &'static str {
    "rih-android: scaffold only (ANativeWindow/touch/back/accessibility not implemented)"
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_is_scaffold() {
        assert!(!STATUS.window);
        assert!(status_line().contains("scaffold"));
    }
}

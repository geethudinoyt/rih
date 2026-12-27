//! iOS backend scaffold for RIH.
//!
//! This crate is a prototype scaffold: it defines the integration points for a
//! `UIWindow` + `CAMetalLayer` host. It is not a complete iOS backend yet.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IosBackendStatus {
    pub window: bool,
    pub touch_input: bool,
    pub safe_areas: bool,
    pub accessibility: bool,
}

/// Current scaffold status (not a production support claim).
pub const STATUS: IosBackendStatus = IosBackendStatus {
    window: false,
    touch_input: false,
    safe_areas: false,
    accessibility: false,
};

/// Returns a human-readable status line for diagnostics.
pub fn status_line() -> &'static str {
    "rih-ios: scaffold only (UIWindow/CAMetalLayer/touch/safe-areas/accessibility not implemented)"
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn status_is_scaffold() {
        let status = STATUS;
        let line = status_line();
        assert!(!status.window);
        assert!(line.contains("scaffold"));
    }
}

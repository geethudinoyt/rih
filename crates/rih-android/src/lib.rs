//! Android backend for RIH (prototype).
//!
//! On Android this crate exports the NativeActivity entry point `android_main`,
//! which renders a small RIH widget tree (counter, button, text field) into an
//! `ANativeWindow` via the software rasterizer and routes touch, key, and IME
//! text input into the `UiApp`. On other targets it builds as a portable crate
//! (status API, pure input helpers and tests).

pub mod accessibility;
pub mod bridge;

/// Android keycodes used for non-text editing keys (raw `AKEYCODE_*` values).
const KEYCODE_DPAD_UP: u32 = 19;
const KEYCODE_DPAD_DOWN: u32 = 20;
const KEYCODE_DPAD_LEFT: u32 = 21;
const KEYCODE_DPAD_RIGHT: u32 = 22;
const KEYCODE_TAB: u32 = 61;
const KEYCODE_ENTER: u32 = 66;
const KEYCODE_DEL: u32 = 67;
const KEYCODE_FORWARD_DEL: u32 = 112;
const KEYCODE_MOVE_HOME: u32 = 122;
const KEYCODE_MOVE_END: u32 = 123;

/// Maps an Android keycode to the RIH [`rih_core::KeyEvent`] key name for
/// non-text editing keys, or `None` for keys that produce characters.
///
/// ```
/// use rih_android::named_key;
///
/// assert_eq!(named_key(67), Some("Backspace"));
/// assert_eq!(named_key(21), Some("ArrowLeft"));
/// assert_eq!(named_key(29), None);
/// ```
pub fn named_key(raw_code: u32) -> Option<&'static str> {
    Some(match raw_code {
        KEYCODE_DEL => "Backspace",
        KEYCODE_FORWARD_DEL => "Delete",
        KEYCODE_ENTER => "Enter",
        KEYCODE_TAB => "Tab",
        KEYCODE_DPAD_LEFT => "ArrowLeft",
        KEYCODE_DPAD_RIGHT => "ArrowRight",
        KEYCODE_DPAD_UP => "ArrowUp",
        KEYCODE_DPAD_DOWN => "ArrowDown",
        KEYCODE_MOVE_HOME => "Home",
        KEYCODE_MOVE_END => "End",
        _ => return None,
    })
}

/// Splits IME text state into `(committed, composing, caret)`.
///
/// `compose` is the optional `(start, end)` composing region in characters and
/// `selection_start` is the caret/selection start reported by the IME, also in
/// characters. The committed text is the full text with the composing region
/// removed; `caret` is the caret position (in characters) inside the committed
/// text.
///
/// ```
/// use rih_android::split_ime_text;
///
/// let (committed, composing, caret) = split_ime_text("hello", Some((2, 4)), 2);
/// assert_eq!(committed, "heo");
/// assert_eq!(composing, "ll");
/// assert_eq!(caret, 2);
///
/// let (committed, composing, caret) = split_ime_text("rio", None, 1);
/// assert_eq!(committed, "rio");
/// assert!(composing.is_empty());
/// assert_eq!(caret, 1);
/// ```
pub fn split_ime_text(
    text: &str,
    compose: Option<(usize, usize)>,
    selection_start: usize,
) -> (String, String, usize) {
    let chars: Vec<char> = text.chars().collect();
    match compose {
        Some((start, end)) => {
            let low = start.min(end).min(chars.len());
            let high = start.max(end).min(chars.len());
            let composing: String = chars[low..high].iter().collect();
            let mut committed: String = chars[..low].iter().collect();
            committed.extend(chars[high..].iter());
            (committed, composing, low)
        }
        None => (
            text.to_string(),
            String::new(),
            selection_start.min(chars.len()),
        ),
    }
}

/// A touch phase that the Android motion-event mapper produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TouchPhase {
    Down,
    Move,
    Up,
    Cancel,
}

/// One mapped pointer sample: `(phase, pointer_id, x, y)`.
pub type TouchSample = (TouchPhase, i32, f32, f32);

/// Maps one Android motion event into zero or more RIH pointer samples.
///
/// `pointers` holds every active pointer as `(pointer_id, x, y)` and
/// `active_index` is the pointer index the motion event refers to:
/// - down/up report only the pointer at `active_index`;
/// - move reports every pointer so each tracked pointer follows its own id;
/// - cancel reports every pointer.
///
/// ```
/// use rih_android::{motion_samples, TouchPhase};
///
/// let pointers = [(0, 10.0, 20.0), (1, 30.0, 40.0)];
/// let move_samples = motion_samples(TouchPhase::Move, &pointers, 0);
/// assert_eq!(move_samples.len(), 2);
/// assert_eq!(move_samples[1], (TouchPhase::Move, 1, 30.0, 40.0));
///
/// let down_samples = motion_samples(TouchPhase::Down, &pointers, 1);
/// assert_eq!(down_samples, vec![(TouchPhase::Down, 1, 30.0, 40.0)]);
/// ```
pub fn motion_samples(
    phase: TouchPhase,
    pointers: &[(i32, f32, f32)],
    active_index: usize,
) -> Vec<TouchSample> {
    match phase {
        TouchPhase::Move | TouchPhase::Cancel => pointers
            .iter()
            .map(|&(id, x, y)| (phase, id, x, y))
            .collect(),
        TouchPhase::Down | TouchPhase::Up => pointers
            .get(active_index)
            .map(|&(id, x, y)| vec![(phase, id, x, y)])
            .unwrap_or_default(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AndroidBackendStatus {
    pub window: bool,
    pub touch_input: bool,
    pub back_button: bool,
    pub accessibility: bool,
}

/// Current status of the portable (non-Android) build. The Android build
/// exports `android_main` and is verified on the API 34 emulator instead.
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
    "rih-android: host build exposes pure helpers; Android backend builds only for target_os=android"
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
        assert!(line.contains("pure helpers"));
    }

    #[test]
    fn named_keys_map_to_rih_names() {
        assert_eq!(named_key(KEYCODE_DEL), Some("Backspace"));
        assert_eq!(named_key(KEYCODE_DPAD_LEFT), Some("ArrowLeft"));
        assert_eq!(named_key(KEYCODE_ENTER), Some("Enter"));
        assert_eq!(named_key(29), None, "keycode A is text, not a named key");
    }

    #[test]
    fn ime_split_removes_composing_region_from_committed_text() {
        let (committed, composing, caret) = split_ime_text("hello", Some((2, 4)), 2);
        assert_eq!(committed, "heo");
        assert_eq!(composing, "ll");
        assert_eq!(caret, 2, "caret sits where the composing region began");
    }

    #[test]
    fn ime_split_without_composition_keeps_full_text_and_caret() {
        let (committed, composing, caret) = split_ime_text("rio", None, 1);
        assert_eq!(committed, "rio");
        assert!(composing.is_empty());
        assert_eq!(caret, 1);
    }

    #[test]
    fn ime_split_clamps_out_of_range_spans() {
        let (committed, composing, caret) = split_ime_text("abc", Some((2, 99)), 3);
        assert_eq!(committed, "ab");
        assert_eq!(composing, "c");
        assert_eq!(caret, 2);
        let (_, _, caret) = split_ime_text("abc", None, 99);
        assert_eq!(caret, 3);
    }

    #[test]
    fn move_and_cancel_report_every_pointer_with_its_own_id() {
        let pointers = [(4, 10.0, 20.0), (9, 30.0, 40.0)];
        let move_samples = motion_samples(TouchPhase::Move, &pointers, 0);
        assert_eq!(
            move_samples,
            vec![
                (TouchPhase::Move, 4, 10.0, 20.0),
                (TouchPhase::Move, 9, 30.0, 40.0)
            ]
        );
        let cancel_samples = motion_samples(TouchPhase::Cancel, &pointers, 1);
        assert_eq!(cancel_samples.len(), 2);
        assert!(cancel_samples.iter().all(|s| s.0 == TouchPhase::Cancel));
    }

    #[test]
    fn down_and_up_report_only_the_active_pointer() {
        let pointers = [(4, 10.0, 20.0), (9, 30.0, 40.0)];
        assert_eq!(
            motion_samples(TouchPhase::Down, &pointers, 1),
            vec![(TouchPhase::Down, 9, 30.0, 40.0)]
        );
        assert_eq!(
            motion_samples(TouchPhase::Up, &pointers, 0),
            vec![(TouchPhase::Up, 4, 10.0, 20.0)]
        );
        assert!(motion_samples(TouchPhase::Down, &pointers, 5).is_empty());
    }
}

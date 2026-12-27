//! Shared state between the RIH Android UI loop and the accessibility shim.
//!
//! - The UI loop publishes the latest semantic snapshot after each frame
//!   ([`publish_snapshot`]); the Java `AccessibilityNodeProvider` reads it via
//!   JNI (`nativeSnapshot`).
//! - The Java provider queues accessibility actions via JNI
//!   (`nativePerformAction`); the UI loop drains them with [`take_actions`] and
//!   applies them to the live `UiApp`.
//!
//! The queue and snapshot state are portable and unit-tested on the host. The
//! JNI entry points (`Java_dev_rih_android_RihAccessibility_*`) are exported on
//! Android only.

use std::sync::Mutex;

use rih_render::{SemanticAction, SemanticNode};

use crate::accessibility::snapshot_json;

/// Accessibility action codes shared with `RihNodeProvider.java`.
pub const CODE_CLICK: i32 = 0;
pub const CODE_FOCUS: i32 = 1;
pub const CODE_SET_VALUE: i32 = 2;
pub const CODE_SCROLL: i32 = 3;

/// One action requested by the platform accessibility framework.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActionRequest {
    pub id: String,
    pub action: SemanticAction,
    pub value: Option<String>,
}

static SNAPSHOT: Mutex<String> = Mutex::new(String::new());
static ACTIONS: Mutex<Vec<ActionRequest>> = Mutex::new(Vec::new());

/// Publishes the latest semantic tree and returns whether the snapshot changed.
pub fn publish_snapshot(root: &SemanticNode) -> bool {
    let json = snapshot_json(root);
    let mut current = SNAPSHOT.lock().unwrap_or_else(|error| error.into_inner());
    if *current == json {
        return false;
    }
    *current = json;
    true
}

/// Returns the latest snapshot JSON (empty before the first render).
pub fn snapshot() -> String {
    SNAPSHOT
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

/// Queues an accessibility action for the UI loop.
pub fn push_action(request: ActionRequest) {
    ACTIONS
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .push(request);
}

/// Drains queued accessibility actions.
pub fn take_actions() -> Vec<ActionRequest> {
    std::mem::take(&mut *ACTIONS.lock().unwrap_or_else(|error| error.into_inner()))
}

/// Maps a Java action code plus arguments into an [`ActionRequest`].
pub fn action_from_code(code: i32, id: String, value: Option<String>) -> Option<ActionRequest> {
    let action = match code {
        CODE_CLICK => SemanticAction::Click,
        CODE_FOCUS => SemanticAction::Focus,
        CODE_SET_VALUE => SemanticAction::SetValue,
        CODE_SCROLL => SemanticAction::Scroll,
        _ => return None,
    };
    Some(ActionRequest { id, action, value })
}

#[cfg(target_os = "android")]
pub use android_jni::notify_snapshot_changed;

#[cfg(not(target_os = "android"))]
pub fn notify_snapshot_changed() {}

#[cfg(target_os = "android")]
mod android_jni {
    use std::sync::Mutex;

    use jni::objects::{GlobalRef, JClass, JString};
    use jni::sys::{jboolean, jint, jstring, JNI_FALSE, JNI_TRUE};
    use jni::{JNIEnv, JavaVM};

    use super::{action_from_code, push_action, snapshot, ActionRequest};

    static NOTIFIER: Mutex<Option<GlobalRef>> = Mutex::new(None);

    /// `static native String nativeSnapshot();`
    #[no_mangle]
    pub extern "system" fn Java_dev_rih_android_RihAccessibility_nativeSnapshot<'local>(
        env: JNIEnv<'local>,
        _class: JClass<'local>,
    ) -> jstring {
        match env.new_string(snapshot()) {
            Ok(text) => text.into_raw(),
            Err(error) => {
                log::warn!("rih: a11y snapshot string failed: {error}");
                std::ptr::null_mut()
            }
        }
    }

    /// `static native boolean nativePerformAction(String id, int action, String value);`
    #[no_mangle]
    pub extern "system" fn Java_dev_rih_android_RihAccessibility_nativePerformAction<'local>(
        mut env: JNIEnv<'local>,
        _class: JClass<'local>,
        id: JString<'local>,
        action: jint,
        value: JString<'local>,
    ) -> jboolean {
        let Ok(id) = env.get_string(&id).map(String::from) else {
            return JNI_FALSE;
        };
        let value = env
            .get_string(&value)
            .map(String::from)
            .ok()
            .filter(|text| !text.is_empty());
        let Some(request): Option<ActionRequest> = action_from_code(action, id, value) else {
            log::warn!("rih: a11y unknown action code {action}");
            return JNI_FALSE;
        };
        log::info!(
            "rih: a11y request {:?} on {} value={:?}",
            request.action,
            request.id,
            request.value
        );
        push_action(request);
        JNI_TRUE
    }

    /// `static native void nativeRegister();` — caches the shim class so the
    /// render thread can notify it without `FindClass` from an attached thread.
    #[no_mangle]
    pub extern "system" fn Java_dev_rih_android_RihAccessibility_nativeRegister<'local>(
        env: JNIEnv<'local>,
        class: JClass<'local>,
    ) {
        match env.new_global_ref(&class) {
            Ok(global) => {
                *NOTIFIER.lock().unwrap_or_else(|error| error.into_inner()) = Some(global);
                log::info!("rih: a11y shim registered");
            }
            Err(error) => log::warn!("rih: a11y register failed: {error}"),
        }
    }

    /// Calls `RihAccessibility.onSnapshotChanged()` from the render thread.
    pub fn notify_snapshot_changed() {
        let guard = NOTIFIER.lock().unwrap_or_else(|error| error.into_inner());
        let Some(class) = guard.as_ref() else {
            return;
        };
        let result = (|| -> jni::errors::Result<()> {
            let context = ndk_context::android_context();
            let vm = unsafe { JavaVM::from_raw(context.vm().cast())? };
            let mut env = vm.attach_current_thread()?;
            let class_ref: &JClass = class.as_obj().into();
            env.call_static_method(class_ref, "onSnapshotChanged", "()V", &[])?;
            if env.exception_check().unwrap_or(false) {
                let _ = env.exception_describe();
                let _ = env.exception_clear();
            }
            Ok(())
        })();
        if let Err(error) = result {
            log::warn!("rih: a11y notify failed: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rih_core::Rect;
    use rih_render::{SemanticNode, SemanticRole};

    #[test]
    fn action_codes_map_to_semantic_actions() {
        let click = action_from_code(CODE_CLICK, "tap".into(), None).unwrap();
        assert_eq!(click.action, SemanticAction::Click);
        assert_eq!(click.id, "tap");
        assert!(click.value.is_none());

        let focus = action_from_code(CODE_FOCUS, "name".into(), None).unwrap();
        assert_eq!(focus.action, SemanticAction::Focus);

        let set_value =
            action_from_code(CODE_SET_VALUE, "name".into(), Some("Ada".into())).unwrap();
        assert_eq!(set_value.action, SemanticAction::SetValue);
        assert_eq!(set_value.value.as_deref(), Some("Ada"));

        let scroll = action_from_code(CODE_SCROLL, "list".into(), None).unwrap();
        assert_eq!(scroll.action, SemanticAction::Scroll);
        assert!(action_from_code(99, "tap".into(), None).is_none());
    }

    #[test]
    fn publish_snapshot_reports_only_actual_changes() {
        let mut node = SemanticNode::new(
            "snap-root",
            SemanticRole::Window,
            Rect::new(0.0, 0.0, 10.0, 10.0),
        );
        node.label = Some("first".to_string());
        let _ = publish_snapshot(&node);
        assert!(
            !publish_snapshot(&node),
            "same tree must not report a change"
        );
        assert!(snapshot().contains("\"id\":\"snap-root\""));

        node.label = Some("second".to_string());
        assert!(
            publish_snapshot(&node),
            "renamed label must report a change"
        );
        assert!(snapshot().contains("\"label\":\"second\""));

        node.label = Some("first".to_string());
        assert!(publish_snapshot(&node));
        assert!(!publish_snapshot(&node));
    }

    #[test]
    fn actions_are_drained_in_order() {
        let _ = take_actions();
        push_action(ActionRequest {
            id: "tap".into(),
            action: SemanticAction::Click,
            value: None,
        });
        push_action(ActionRequest {
            id: "name".into(),
            action: SemanticAction::SetValue,
            value: Some("Ada".into()),
        });
        let drained = take_actions();
        assert_eq!(
            drained,
            vec![
                ActionRequest {
                    id: "tap".into(),
                    action: SemanticAction::Click,
                    value: None,
                },
                ActionRequest {
                    id: "name".into(),
                    action: SemanticAction::SetValue,
                    value: Some("Ada".into()),
                },
            ]
        );
        assert!(take_actions().is_empty());
    }
}

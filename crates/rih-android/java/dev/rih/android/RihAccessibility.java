package dev.rih.android;

import android.content.Context;
import android.view.View;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityManager;
import java.lang.ref.WeakReference;

/**
 * JNI bridge between the Rust UI loop ({@code rih-android/src/bridge.rs}) and the
 * accessibility shim.
 *
 * <p>Rust publishes a JSON snapshot of the RIH semantic tree after each frame;
 * the provider reads it through {@link #nativeSnapshot()} and queues user actions
 * through {@link #nativePerformAction(String, int, String)}.
 */
public final class RihAccessibility {
    static {
        System.loadLibrary("rih_android");
    }

    private static WeakReference<View> sHost = new WeakReference<>(null);

    private RihAccessibility() {}

    static void registerHost(View host) {
        sHost = new WeakReference<>(host);
        nativeRegister();
    }

    /**
     * Posts a subtree content-changed event when accessibility is enabled. Does
     * nothing while accessibility is off: the platform throws if an app sends
     * accessibility events without an active accessibility service.
     */
    static void postContentChanged(final View host) {
        Object service = host.getContext().getSystemService(Context.ACCESSIBILITY_SERVICE);
        AccessibilityManager manager =
                service instanceof AccessibilityManager ? (AccessibilityManager) service : null;
        if (manager == null || !manager.isEnabled()) {
            return;
        }
        host.post(
                new Runnable() {
                    @Override
                    public void run() {
                        AccessibilityEvent event =
                                AccessibilityEvent.obtain(
                                        AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
                        event.setContentChangeTypes(
                                AccessibilityEvent.CONTENT_CHANGE_TYPE_SUBTREE);
                        event.setPackageName(host.getContext().getPackageName());
                        host.sendAccessibilityEventUnchecked(event);
                    }
                });
    }

    /** Called from the Rust render thread when the semantic snapshot changed. */
    static void onSnapshotChanged() {
        final View host = sHost.get();
        if (host != null) {
            postContentChanged(host);
        }
    }

    static native String nativeSnapshot();

    static native boolean nativePerformAction(String id, int action, String value);

    static native void nativeRegister();
}

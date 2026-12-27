package dev.rih.android;

import android.app.NativeActivity;
import android.os.Bundle;
import android.view.ViewGroup;

/**
 * NativeActivity host that adds the transparent RIH accessibility overlay.
 *
 * <p>The manifest activity must declare {@code android.app.lib_name = "rih_android"}
 * so the base class loads the Rust library and calls {@code android_main}.
 */
public class RihActivity extends NativeActivity {
    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        RihAccessibilityView overlay = new RihAccessibilityView(this);
        addContentView(
                overlay,
                new ViewGroup.LayoutParams(
                        ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
    }
}

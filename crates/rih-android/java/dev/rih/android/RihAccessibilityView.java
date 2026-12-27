package dev.rih.android;

import android.content.Context;
import android.view.View;
import android.view.accessibility.AccessibilityNodeProvider;

/**
 * Transparent, non-interactive view layered over the native surface. It does not
 * draw or consume touches; it only hosts the {@link RihNodeProvider} virtual node
 * tree mirroring the RIH semantic tree.
 */
public final class RihAccessibilityView extends View {
    private final RihNodeProvider provider;

    public RihAccessibilityView(Context context) {
        super(context);
        setImportantForAccessibility(IMPORTANT_FOR_ACCESSIBILITY_YES);
        setFocusable(false);
        setClickable(false);
        setLongClickable(false);
        provider = new RihNodeProvider(this);
        RihAccessibility.registerHost(this);
    }

    @Override
    public AccessibilityNodeProvider getAccessibilityNodeProvider() {
        return provider;
    }
}

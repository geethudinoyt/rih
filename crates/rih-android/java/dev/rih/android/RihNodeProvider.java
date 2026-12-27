package dev.rih.android;

import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.view.View;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeProvider;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import org.json.JSONArray;
import org.json.JSONObject;

/**
 * Virtual accessibility node tree mirroring the RIH semantic tree.
 *
 * <p>The native side publishes a JSON snapshot (see
 * {@code crates/rih-android/src/accessibility.rs}); this provider keeps a stable
 * virtual id per semantic id, builds {@link AccessibilityNodeInfo} nodes from the
 * snapshot and forwards accessibility actions back to the Rust UI loop.
 */
final class RihNodeProvider extends AccessibilityNodeProvider {
    // Action codes shared with crates/rih-android/src/bridge.rs.
    private static final int CODE_CLICK = 0;
    private static final int CODE_FOCUS = 1;
    private static final int CODE_SET_VALUE = 2;
    private static final int CODE_SCROLL = 3;

    private final View host;
    private final Map<String, Integer> virtualIds = new HashMap<>();
    private final List<String> idByVirtual = new ArrayList<>();
    private final Map<String, JSONObject> nodes = new HashMap<>();
    private final List<String> roots = new ArrayList<>();

    RihNodeProvider(View host) {
        this.host = host;
    }

    private static String optString(JSONObject object, String key) {
        if (!object.has(key) || object.isNull(key)) {
            return null;
        }
        return object.optString(key, null);
    }

    private static boolean hasAction(JSONObject object, String action) {
        JSONArray actions = object.optJSONArray("actions");
        if (actions == null) {
            return false;
        }
        for (int i = 0; i < actions.length(); i++) {
            if (action.equals(actions.optString(i, ""))) {
                return true;
            }
        }
        return false;
    }

    private void refresh() {
        String raw = RihAccessibility.nativeSnapshot();
        nodes.clear();
        roots.clear();
        if (raw == null || raw.isEmpty()) {
            return;
        }
        try {
            JSONObject root = new JSONObject(raw);
            JSONArray array = root.optJSONArray("nodes");
            if (array == null) {
                return;
            }
            for (int i = 0; i < array.length(); i++) {
                JSONObject node = array.optJSONObject(i);
                if (node == null) {
                    continue;
                }
                String id = optString(node, "id");
                if (id == null || id.isEmpty()) {
                    continue;
                }
                nodes.put(id, node);
                if (!virtualIds.containsKey(id)) {
                    virtualIds.put(id, virtualIds.size() + 1);
                    idByVirtual.add(id);
                }
                String parent = optString(node, "parent");
                if (parent == null || parent.isEmpty()) {
                    roots.add(id);
                }
            }
        } catch (Exception error) {
            nodes.clear();
            roots.clear();
        }
    }

    private String idForVirtualId(int virtualViewId) {
        if (virtualViewId < 1 || virtualViewId > idByVirtual.size()) {
            return null;
        }
        return idByVirtual.get(virtualViewId - 1);
    }

    private static String classNameFor(String role) {
        switch (role) {
            case "button":
                return "android.widget.Button";
            case "text":
                return "android.widget.TextView";
            case "textinput":
                return "android.widget.EditText";
            case "image":
            case "canvas":
                return "android.widget.ImageView";
            case "checkbox":
                return "android.widget.CheckBox";
            case "switch":
                return "android.widget.Switch";
            case "slider":
                return "android.widget.SeekBar";
            case "link":
                return "android.widget.Button";
            case "progressbar":
                return "android.widget.ProgressBar";
            case "tablist":
                return "android.widget.TabWidget";
            case "tab":
                return "android.widget.RadioButton";
            case "listitem":
                return "android.widget.ListView";
            default:
                return "android.view.ViewGroup";
        }
    }

    private Rect localBounds(JSONObject node) {
        double x = node.optDouble("x", 0.0);
        double y = node.optDouble("y", 0.0);
        double w = node.optDouble("w", 0.0);
        double h = node.optDouble("h", 0.0);
        int left = (int) Math.round(x);
        int top = (int) Math.round(y);
        return new Rect(left, top, left + Math.max(0, (int) Math.round(w)), top + Math.max(0, (int) Math.round(h)));
    }

    @Override
    public AccessibilityNodeInfo createAccessibilityNodeInfo(int virtualViewId) {
        refresh();
        if (virtualViewId == HOST_VIEW_ID) {
            return createHostNode();
        }
        String id = idForVirtualId(virtualViewId);
        JSONObject node = id == null ? null : nodes.get(id);
        if (node == null) {
            return null;
        }
        return buildNode(virtualViewId, node);
    }

    @SuppressWarnings("deprecation")
    private AccessibilityNodeInfo createHostNode() {
        AccessibilityNodeInfo info = AccessibilityNodeInfo.obtain(host);
        info.setSource(host);
        info.setPackageName(host.getContext().getPackageName());
        info.setClassName("android.view.View");
        info.setEnabled(true);
        info.setVisibleToUser(true);
        int[] location = new int[2];
        host.getLocationOnScreen(location);
        int width = host.getWidth();
        int height = host.getHeight();
        info.setBoundsInParent(new Rect(0, 0, width, height));
        info.setBoundsInScreen(new Rect(location[0], location[1], location[0] + width, location[1] + height));
        for (String rootId : roots) {
            Integer child = virtualIds.get(rootId);
            if (child != null) {
                info.addChild(host, child);
            }
        }
        return info;
    }

    @SuppressWarnings("deprecation")
    private AccessibilityNodeInfo buildNode(int virtualViewId, JSONObject node) {
        AccessibilityNodeInfo info = AccessibilityNodeInfo.obtain(host, virtualViewId);
        info.setPackageName(host.getContext().getPackageName());
        String role = node.optString("role", "container");
        String label = optString(node, "label");
        String description = optString(node, "description");
        String value = optString(node, "value");
        info.setClassName(classNameFor(role));

        List<String> actions = new ArrayList<>();
        JSONArray actionArray = node.optJSONArray("actions");
        if (actionArray != null) {
            for (int i = 0; i < actionArray.length(); i++) {
                actions.add(actionArray.optString(i, ""));
            }
        }

        if (role.equals("text")) {
            info.setText(label != null ? label : "");
            if (description != null) {
                info.setContentDescription(description);
            }
        } else if (role.equals("textinput")) {
            info.setText(value != null ? value : "");
            info.setEditable(true);
            if (label != null) {
                info.setContentDescription(label);
                if (Build.VERSION.SDK_INT >= 26) {
                    info.setHintText(label);
                }
            }
        } else {
            if (label != null) {
                info.setContentDescription(label);
            }
        }

        boolean clickable = actions.contains("click") || role.equals("textinput");
        boolean focusable = actions.contains("focus") || clickable;
        info.setClickable(clickable);
        info.setFocusable(focusable);
        info.setEnabled(true);
        info.setVisibleToUser(true);
        info.setFocused(node.optBoolean("focused", false));

        if (clickable) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_CLICK);
        }
        if (actions.contains("focus")) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_FOCUS);
        }
        if (actions.contains("setvalue") || role.equals("textinput")) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SET_TEXT);
        }
        if (actions.contains("scroll")) {
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_FORWARD);
            info.addAction(AccessibilityNodeInfo.AccessibilityAction.ACTION_SCROLL_BACKWARD);
        }

        // Snapshot bounds are in native window pixels. The native surface is the
        // whole activity window, while this overlay view sits in the content
        // area below the action bar, so convert through the window origin.
        Rect surfaceBounds = localBounds(node);
        int[] windowLocation = new int[2];
        host.getRootView().getLocationOnScreen(windowLocation);
        Rect screen = new Rect(surfaceBounds);
        screen.offset(windowLocation[0], windowLocation[1]);
        info.setBoundsInScreen(screen);
        int[] hostLocation = new int[2];
        host.getLocationOnScreen(hostLocation);
        Rect parentBounds = new Rect(screen);
        parentBounds.offset(-hostLocation[0], -hostLocation[1]);
        info.setBoundsInParent(parentBounds);

        String parentId = optString(node, "parent");
        if (parentId == null) {
            info.setParent(host);
        } else {
            Integer parent = virtualIds.get(parentId);
            if (parent != null) {
                info.setParent(host, parent);
            }
        }
        JSONArray children = node.optJSONArray("children");
        if (children != null) {
            for (int i = 0; i < children.length(); i++) {
                Integer child = virtualIds.get(children.optString(i, ""));
                if (child != null) {
                    info.addChild(host, child);
                }
            }
        }
        return info;
    }

    @Override
    public boolean performAction(int virtualViewId, int action, Bundle arguments) {
        if (virtualViewId == HOST_VIEW_ID) {
            return false;
        }
        refresh();
        String id = idForVirtualId(virtualViewId);
        JSONObject node = id == null ? null : nodes.get(id);
        if (node == null) {
            return false;
        }
        String role = node.optString("role", "container");
        int code;
        String value = "";
        switch (action) {
            case AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS:
            case AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS:
                return true;
            case AccessibilityNodeInfo.ACTION_FOCUS:
                code = CODE_FOCUS;
                break;
            case AccessibilityNodeInfo.ACTION_CLICK:
                code = role.equals("textinput") ? CODE_FOCUS : CODE_CLICK;
                break;
            case AccessibilityNodeInfo.ACTION_SET_TEXT:
                code = CODE_SET_VALUE;
                if (arguments != null) {
                    CharSequence text =
                            arguments.getCharSequence(
                                    AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE);
                    if (text != null) {
                        value = text.toString();
                    }
                }
                break;
            case AccessibilityNodeInfo.ACTION_SCROLL_FORWARD:
            case AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD:
                code = CODE_SCROLL;
                break;
            default:
                return false;
        }
        if (action == AccessibilityNodeInfo.ACTION_CLICK) {
            if (!role.equals("textinput") && !hasAction(node, "click")) {
                return false;
            }
        }
        boolean handled = RihAccessibility.nativePerformAction(id, code, value);
        if (handled) {
            RihAccessibility.postContentChanged(host);
        }
        return handled;
    }
}

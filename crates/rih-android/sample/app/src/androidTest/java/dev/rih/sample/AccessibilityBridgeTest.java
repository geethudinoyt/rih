package dev.rih.sample;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNotNull;
import static org.junit.Assert.assertTrue;

import android.app.UiAutomation;
import android.content.Context;
import android.content.Intent;
import android.os.Bundle;
import android.view.accessibility.AccessibilityNodeInfo;
import androidx.test.ext.junit.runners.AndroidJUnit4;
import androidx.test.platform.app.InstrumentationRegistry;
import java.util.ArrayList;
import java.util.List;
import org.junit.Test;
import org.junit.runner.RunWith;

/**
 * Drives the RIH Android accessibility bridge through {@link UiAutomation}, the
 * same accessibility interaction path TalkBack uses: it reads the virtual node
 * tree exposed by {@code RihNodeProvider} and performs {@code ACTION_CLICK} /
 * {@code ACTION_SET_TEXT} on nodes, then waits for the Rust UI loop to apply the
 * action and publish the updated semantic snapshot.
 */
@RunWith(AndroidJUnit4.class)
public class AccessibilityBridgeTest {
    private static final String PACKAGE = "dev.rih.sample";
    private static final String ACTIVITY = "dev.rih.android.RihActivity";

    private static List<AccessibilityNodeInfo> flatten(AccessibilityNodeInfo root) {
        List<AccessibilityNodeInfo> nodes = new ArrayList<>();
        if (root == null) {
            return nodes;
        }
        List<AccessibilityNodeInfo> stack = new ArrayList<>();
        stack.add(root);
        while (!stack.isEmpty()) {
            AccessibilityNodeInfo node = stack.remove(stack.size() - 1);
            if (node == null) {
                continue;
            }
            nodes.add(node);
            for (int i = node.getChildCount() - 1; i >= 0; i--) {
                stack.add(node.getChild(i));
            }
        }
        return nodes;
    }

    private static AccessibilityNodeInfo find(
            UiAutomation automation, String field, String value) {
        AccessibilityNodeInfo root = automation.getRootInActiveWindow();
        for (AccessibilityNodeInfo node : flatten(root)) {
            CharSequence text =
                    "contentDescription".equals(field)
                            ? node.getContentDescription()
                            : "className".equals(field) ? node.getClassName() : node.getText();
            if (text != null && value.contentEquals(text)) {
                return node;
            }
        }
        return null;
    }

    private static AccessibilityNodeInfo waitFor(
            UiAutomation automation, String field, String value, long timeoutMs)
            throws InterruptedException {
        long deadline = System.currentTimeMillis() + timeoutMs;
        AccessibilityNodeInfo found = null;
        while (System.currentTimeMillis() < deadline) {
            found = find(automation, field, value);
            if (found != null) {
                return found;
            }
            Thread.sleep(150);
        }
        return found;
    }

    private static String describe(AccessibilityNodeInfo root) {
        StringBuilder builder = new StringBuilder();
        for (AccessibilityNodeInfo node : flatten(root)) {
            builder.append(node.getClassName())
                    .append(" text=")
                    .append(node.getText())
                    .append(" desc=")
                    .append(node.getContentDescription())
                    .append('\n');
        }
        return builder.toString();
    }

    @Test
    public void accessibilityTreeExposesWidgetsAndAppliesActions() throws Exception {
        UiAutomation automation =
                InstrumentationRegistry.getInstrumentation().getUiAutomation();
        Context context = InstrumentationRegistry.getInstrumentation().getTargetContext();
        Intent intent = new Intent();
        intent.setClassName(PACKAGE, ACTIVITY);
        intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
        context.startActivity(intent);

        AccessibilityNodeInfo button = waitFor(automation, "contentDescription", "Tap me", 15000);
        assertNotNull(
                "button node not exposed; tree:\n"
                        + describe(automation.getRootInActiveWindow()),
                button);
        assertEquals("android.widget.Button", button.getClassName().toString());
        assertTrue("button must be clickable", button.isClickable());

        AccessibilityNodeInfo counter = waitFor(automation, "text", "Taps: 0", 5000);
        assertNotNull("initial counter text node missing", counter);
        assertEquals("android.widget.TextView", counter.getClassName().toString());

        AccessibilityNodeInfo field = waitFor(automation, "contentDescription", "Name", 5000);
        assertNotNull("name field node missing", field);
        assertEquals("android.widget.EditText", field.getClassName().toString());
        assertTrue("name field must be editable", field.isEditable());

        AccessibilityNodeInfo echo = waitFor(automation, "text", "Hello, stranger!", 5000);
        assertNotNull("echo text node missing", echo);

        // 1. ACTION_CLICK on the virtual button reaches Button::perform_action in Rust.
        assertTrue("ACTION_CLICK was not handled", button.performAction(AccessibilityNodeInfo.ACTION_CLICK));
        AccessibilityNodeInfo incremented = waitFor(automation, "text", "Taps: 1", 5000);
        assertNotNull(
                "counter did not update after ACTION_CLICK; tree:\n"
                        + describe(automation.getRootInActiveWindow()),
                incremented);

        // 2. ACTION_SET_TEXT on the virtual EditText reaches TextField::set_value and on_change.
        Bundle arguments = new Bundle();
        arguments.putCharSequence(
                AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, "Ada");
        assertTrue(
                "ACTION_SET_TEXT was not handled",
                field.performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, arguments));
        AccessibilityNodeInfo echoUpdated = waitFor(automation, "text", "Hello, Ada!", 5000);
        assertNotNull(
                "echo did not update after ACTION_SET_TEXT; tree:\n"
                        + describe(automation.getRootInActiveWindow()),
                echoUpdated);
        AccessibilityNodeInfo fieldUpdated = waitFor(automation, "text", "Ada", 5000);
        assertNotNull(
                "field value did not update to Ada; tree:\n"
                        + describe(automation.getRootInActiveWindow()),
                fieldUpdated);

        // 3. ACTION_FOCUS on the virtual field is applied by UiApp focus management.
        AccessibilityNodeInfo focusableField = find(automation, "contentDescription", "Name");
        if (focusableField != null) {
            focusableField.performAction(AccessibilityNodeInfo.ACTION_FOCUS);
        }
        long deadline = System.currentTimeMillis() + 3000;
        boolean focused = false;
        while (System.currentTimeMillis() < deadline) {
            AccessibilityNodeInfo current = find(automation, "contentDescription", "Name");
            if (current != null && current.isFocused()) {
                focused = true;
                break;
            }
            Thread.sleep(150);
        }
        assertTrue("field did not report focused after ACTION_FOCUS", focused);
    }
}

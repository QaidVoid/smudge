package dev.smudge.consumer.check;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.Activity;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.content.Intent;
import android.graphics.Rect;
import android.os.Bundle;
import android.os.SystemClock;
import android.system.Os;
import android.util.Log;
import android.view.KeyEvent;
import android.view.View;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.function.BooleanSupplier;

/**
 * Goes through an app with views of Android in it, with the keys of a keyboard and as a screen
 * reader, and checks that both meet the views at their places. It needs a debug build.
 */
public final class Slots extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final int CLICK = AccessibilityNodeInfo.ACTION_CLICK;
    private static final int READ = AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS;
    private static final int SCROLL = AccessibilityNodeInfo.ACTION_SCROLL_FORWARD;
    private static final int KEYS = AccessibilityNodeInfo.FOCUS_INPUT;
    private static final int READER = AccessibilityNodeInfo.FOCUS_ACCESSIBILITY;
    private static final int TAB = KeyEvent.KEYCODE_TAB;

    /** What takes the focus, in the order of the app. */
    private static final List<String> STOPS =
            Arrays.asList(
                    "Before", "First", "Second", "Between", "note", "After", "Remove", "Ask",
                    "Cover");

    /** What is a view of Android or stands in one. */
    private static final List<String> VIEWS =
            Arrays.asList("First", "Second", "note", "row 1", "row 5", "field", "row 7");

    private UiAutomation system;
    private String failure;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    @Override
    public void onStart() {
        super.onStart();
        Bundle result = new Bundle();
        try {
            Os.setenv("SMUDGE_SCENE", "slots", true);
            system = getUiAutomation();
            AccessibilityServiceInfo info = system.getServiceInfo();
            info.eventTypes = AccessibilityEvent.TYPES_ALL_MASK;
            info.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
            info.flags |= AccessibilityServiceInfo.FLAG_REQUEST_TOUCH_EXPLORATION_MODE;
            system.setServiceInfo(info);
            Intent launch =
                    getTargetContext()
                            .getPackageManager()
                            .getLaunchIntentForPackage(getTargetContext().getPackageName());
            Activity activity = startActivitySync(launch);
            Screen.await("the focus", activity::hasWindowFocus);
            order();
            climbs();
            tabs();
            arrows();
            tap();
            types();
            opens();
            closes();
            covers();
            scrolls();
            goes();
        } catch (Exception error) {
            Log.e(TAG, "stopped", error);
            failure = failure == null ? "stopped by " + error : failure;
        }
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    /** Every node stands where the app shows it, and a view inside the node of its element. */
    private void order() {
        find("row 7");
        List<String> names = new ArrayList<>();
        names(root(), names);
        List<String> wanted =
                Arrays.asList(
                        "Before", "First", "Second", "Between", "note", "row 1", "After", "row 5",
                        "Remove", "Ask", "Cover", "Area", "field", "Lines", "Line 0", "row 7",
                        "Line 2");
        int start = Math.max(0, names.indexOf(wanted.get(0)));
        names = names.subList(start, names.size());
        List<String> first = names.subList(0, Math.min(names.size(), wanted.size()));
        holds(first.equals(wanted), "the reader finds " + names);
        for (String view : VIEWS) {
            holds(Collections.frequency(names, view) == 1, view + " is there once");
        }
        AccessibilityNodeInfo frame = find("row 1").getParent();
        AccessibilityNodeInfo slot = frame.getParent();
        Rect[] places = {new Rect(), new Rect()};
        frame.getBoundsInScreen(places[0]);
        slot.getBoundsInScreen(places[1]);
        places[1].inset(-1, -1);
        boolean fills = places[1].contains(places[0]) && places[0].height() > 1;
        holds(fills, "the view lies in its element: " + Arrays.toString(places));
        holds(!slot.isFocusable(), "the reader does not stop at the element");
    }

    /**
     * The way up from a view leads through its element, also for a reader that Android tells nothing
     * of what is unimportant.
     */
    private void climbs() {
        AccessibilityServiceInfo info = system.getServiceInfo();
        int flags = info.flags;
        info.flags &= ~AccessibilityServiceInfo.FLAG_INCLUDE_NOT_IMPORTANT_VIEWS;
        system.setServiceInfo(info);
        AccessibilityNodeInfo app = find("Before").getParent();
        List<AccessibilityNodeInfo> around = new ArrayList<>();
        for (int at = 0; at < app.getChildCount(); at++) {
            around.add(app.getChild(at));
        }
        AccessibilityNodeInfo above = find("note").getParent();
        while (above != null && !above.equals(app) && !around.contains(above)) {
            above = above.getParent();
        }
        holds(around.contains(above), "the way up from the text leads through its element");
        info.flags = flags;
        system.setServiceInfo(info);
    }

    /** Tab goes through the views in both directions, and passes one without anything to focus. */
    private void tabs() {
        holds(find("Before").performAction(AccessibilityNodeInfo.ACTION_FOCUS), "the focus");
        at("Before");
        for (String stop : STOPS.subList(1, STOPS.size())) {
            key(TAB, 0);
            at(stop);
        }
        for (int stop = STOPS.size() - 2; stop >= 0; stop--) {
            key(TAB, KeyEvent.META_SHIFT_ON | KeyEvent.META_SHIFT_LEFT_ON);
            at(STOPS.get(stop));
        }
    }

    /** The arrow keys stay in the view, and Tab leads out of a text with several lines. */
    private void arrows() {
        key(TAB, 0);
        at("First");
        key(KeyEvent.KEYCODE_DPAD_RIGHT, 0);
        at("Second");
        for (int code :
                new int[] {
                    KeyEvent.KEYCODE_DPAD_RIGHT, KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_UP
                }) {
            key(code, 0);
            stays("Second");
        }
        key(KeyEvent.KEYCODE_DPAD_LEFT, 0);
        at("First");
    }

    /** The app learns of a view that took the focus by itself, and goes on from there. */
    private void tap() {
        holds(find("note").performAction(CLICK), "the tap");
        at("note");
        key(TAB, 0);
        at("After");
    }

    /** A text that scrolls out of sight still gets the keys. */
    private void types() {
        holds(find("field").performAction(CLICK), "the tap");
        at("field");
        sendStringSync("a");
        await("the letter", () -> "a".contentEquals(find("field").getText()));
        AccessibilityNodeInfo text = find("field");
        await("the text to go", () -> !sees("field") || moves(SCROLL) && !sees("field"));
        turnsAway(text);
        sendStringSync("b");
        int back = AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD;
        await("the text again", () -> sees("field") || moves(back) && sees("field"));
        await("both letters", () -> "ab".contentEquals(find("field").getText()));
        at("field");
    }

    /** A reader that kept a node which it no longer finds does not stay there. */
    private void turnsAway(AccessibilityNodeInfo hidden) {
        String name = name(hidden);
        hidden.performAction(READ);
        await("no reader on " + name, () -> !name.equals(name(system.findFocus(READER))));
    }

    private boolean moves(int way) {
        return find("Area").performAction(way);
    }

    /** A button of Android opens a dialog, which takes the reader and the keys from it. */
    private void opens() {
        AccessibilityNodeInfo second = find("Second");
        holds(second.performAction(AccessibilityNodeInfo.ACTION_FOCUS), "the focus");
        at("Second");
        read("Second");
        holds(second.performAction(CLICK), "the button opens the dialog");
        await("the dialog", () -> sees("Close") && !sees("Second"));
        List<String> inside = Arrays.asList("Dialog", "row 2", "Close");
        await("the reader in it", () -> inside.contains(name(system.findFocus(READER))));
        await("the keys away", () -> !"Second".equals(name(system.findFocus(KEYS))));
        turnsAway(second);
        holds(find("Close").performAction(CLICK), "the dialog closes");
        reads("Second");
        at("Second");
    }

    /** The reader goes back to where it was in a view once a dialog closes. */
    private void closes() {
        read("Second");
        holds(find("Ask").performAction(CLICK), "the dialog opens");
        read("row 2");
        holds(!sees("Second"), "the dialog hides what is behind it");
        holds(find("Close").performAction(CLICK), "the dialog closes");
        reads("Second");
    }

    /** Neither a reader nor Tab gets to a view that hides because something covers a part of it. */
    private void covers() {
        read("note");
        holds(find("Between").performAction(AccessibilityNodeInfo.ACTION_FOCUS), "the focus");
        at("Between");
        holds(find("Cover").performAction(CLICK), "something covers the text");
        await("the text to hide", () -> !sees("note"));
        await("the reader away", () -> !"note".equals(name(system.findFocus(READER))));
        at("Between");
        key(TAB, 0);
        at("After");
        key(TAB, KeyEvent.META_SHIFT_ON | KeyEvent.META_SHIFT_LEFT_ON);
        at("Between");
        holds(find("Cover").performAction(CLICK), "nothing covers the text");
        await("the text again", () -> sees("note"));
        key(TAB, 0);
        at("note");
    }

    /** The reader stays near a view that scrolls away. */
    private void scrolls() {
        read("row 7");
        holds(find("Lines").performAction(SCROLL), "the list scrolls");
        Screen.await("the view to go", () -> !sees("row 7"));
        Screen.await("another place", () -> name(system.findFocus(READER)).startsWith("Line"));
        holds(true, "the reader is on " + name(system.findFocus(READER)));
    }

    /** The reader and the focus go on when the app takes a view away. */
    private void goes() {
        read("row 5");
        holds(find("Remove").performAction(CLICK), "the view goes");
        reads("Remove");
    }

    /** Takes the reader to a node, unless it is there already. */
    private void read(String name) {
        AccessibilityNodeInfo node = find(name);
        await(
                "the reader on " + name,
                () ->
                        name.equals(name(system.findFocus(READER)))
                                || node.performAction(READ) && false);
    }

    private void reads(String name) {
        await("the reader on " + name, () -> name.equals(name(system.findFocus(READER))));
    }

    private void at(String name) {
        await("the focus on " + name, () -> name.equals(name(system.findFocus(KEYS))));
    }

    private void stays(String name) {
        SystemClock.sleep(300);
        String has = name(system.findFocus(KEYS));
        holds(name.equals(has), "the focus stays on " + has);
    }

    private void key(int code, int state) {
        long now = SystemClock.uptimeMillis();
        for (int action : new int[] {KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP}) {
            sendKeySync(new KeyEvent(now, now, action, code, 0, state));
        }
        waitForIdleSync();
    }

    private AccessibilityNodeInfo root() {
        AccessibilityNodeInfo root = system.getRootInActiveWindow();
        return root != null ? root : new AccessibilityNodeInfo(new View(getTargetContext()));
    }

    private AccessibilityNodeInfo find(String name) {
        AccessibilityNodeInfo[] found = new AccessibilityNodeInfo[1];
        Screen.await(
                "the node " + name,
                () -> {
                    found[0] = search(root(), name);
                    return found[0] != null;
                });
        return found[0];
    }

    private boolean sees(String name) {
        return search(root(), name) != null;
    }

    private static AccessibilityNodeInfo search(AccessibilityNodeInfo node, String name) {
        if (node == null || name.equals(name(node))) {
            return node;
        }
        for (int at = 0; at < node.getChildCount(); at++) {
            AccessibilityNodeInfo found = search(node.getChild(at), name);
            if (found != null) {
                return found;
            }
        }
        return null;
    }

    /** Collects the names below {@code node} that no node around them has already. */
    private static void names(AccessibilityNodeInfo node, List<String> names) {
        if (node == null) {
            return;
        }
        String name = name(node);
        if (!name.isEmpty() && !name.equals(name(node.getParent()))) {
            names.add(name);
        }
        for (int at = 0; at < node.getChildCount(); at++) {
            names(node.getChild(at), names);
        }
    }

    private static String name(AccessibilityNodeInfo node) {
        if (node == null) {
            return "";
        }
        CharSequence name = node.getContentDescription();
        name = name == null ? node.getText() : name;
        return name == null ? "" : name.toString();
    }

    private void await(String what, BooleanSupplier reached) {
        try {
            Screen.await(what, reached);
        } catch (IllegalStateException error) {
            String keys = name(system.findFocus(KEYS));
            String reader = name(system.findFocus(READER));
            Log.i(TAG, "the focus is on " + keys + " and the reader on " + reader);
            throw error;
        }
        holds(true, what);
    }

    private void holds(boolean holds, String what) {
        Log.i(TAG, (holds ? "    ok " : "FAILED ") + what);
        if (!holds && failure == null) {
            failure = what;
        }
    }
}

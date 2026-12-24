package dev.smudge.consumer.check;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.Activity;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorFilter;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;
import android.os.Bundle;
import android.os.Debug;
import android.os.SystemClock;
import android.system.Os;
import android.util.Log;
import android.util.SparseArray;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.PointerIcon;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityWindowInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import java.io.File;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;

/**
 * Looks at the views that the class {@code Views} of the crate {@code android-bridge} makes: where
 * they are in a list that scrolls, what lies above them, and what draws again when only a view or
 * only the app changes. It reads a private field of the library, so it needs a debug build.
 */
public final class Hosted extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final int RED = 0xffd01010;
    private static final int CYAN = 0xff10c0c0;
    private static final int MARK = 0xff00c80a;
    private static final int ABOVE = 0xffc800c8;
    private static final int EVEN = 0xff3060f0;
    private static final int ODD = 0xfff0a030;
    private static final int WHITE = 0xfff0f0f0;
    private static final int YELLOW = 0xffd0d010;
    private static final int BELOW = 0xffc86400;
    private static final int PRESSED = 0xff00dcdc;
    private static final int SWING = 0xff80e020;
    private static final int DIALOG = 0xff285adc;

    /** Logical pixels from the left that show the marks, the views, and the bar above them. */
    private static final int IN_MARK = 30;

    private static final int IN_VIEW = 200;
    private static final int IN_BAR = 290;
    private static final int IN_SWING = 330;

    /** The edges of the area that scrolls. */
    private static final int TOP = 100;

    private static final int BOTTOM = 400;

    private Activity activity;
    private ViewGroup app;
    private Class<?> views;
    private float density;
    private int[] corner;
    private boolean passed = true;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    @Override
    public void onStart() {
        super.onStart();
        try {
            Os.setenv("SMUDGE_SCENE", "hosted", true);
            open();
            places();
            damage();
            grows();
            touches();
            above();
            covered();
            moved();
            pens();
            wheels();
            keys();
            fails();
            frames();
            life();
            rows();
        } catch (Exception error) {
            Log.i(TAG, "stopped", error);
            passed = false;
        }
        Bundle result = new Bundle();
        result.putString("result", passed ? "PASSED" : "FAILED");
        finish(passed ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private void open() throws Exception {
        String name = getTargetContext().getPackageName();
        Intent open = getTargetContext().getPackageManager().getLaunchIntentForPackage(name);
        activity = startActivitySync(open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        Screen.await("the focus", activity::hasWindowFocus);
        views = Class.forName("dev.smudge.echo.Views", true, getTargetContext().getClassLoader());
        find();
        SystemClock.sleep(3000);
    }

    private void find() {
        app = find(activity.getWindow().getDecorView());
        density = activity.getResources().getDisplayMetrics().density;
    }

    /** The views move with the marks beside them, are cut with them, and lie below the bar. */
    private void places() {
        look("at rest");
        long down = SystemClock.uptimeMillis();
        float y = 380;
        touch(down, MotionEvent.ACTION_DOWN, y);
        for (int step = 1; step <= 24; step++) {
            y -= 10.3f;
            touch(down, MotionEvent.ACTION_MOVE, y);
            if (step % 6 == 0) {
                SystemClock.sleep(150);
                look("dragged by " + step + " steps");
            }
        }
        for (int step = 1; step <= 30; step++) {
            y += 12;
            touch(down, MotionEvent.ACTION_MOVE, y);
        }
        SystemClock.sleep(300);
        touch(down, MotionEvent.ACTION_UP, y);
        SystemClock.sleep(1000);
        look("back at rest");
    }

    private void look(String when) {
        Bitmap shown = screen();
        int[] marks = rows(shown, IN_MARK, MARK, MARK);
        int[] hosted = rows(shown, IN_VIEW, RED, CYAN);
        int[] bar = rows(shown, IN_BAR, ABOVE, ABOVE);
        boolean cut =
                hosted[0] >= Math.floor(TOP * density) + corner[1]
                        && hosted[1] <= Math.ceil(BOTTOM * density) + corner[1] + 1;
        check(
                when + ", marks " + Arrays.toString(marks) + ", views " + Arrays.toString(hosted),
                hosted[0] >= 0
                        && cut
                        && Math.abs(marks[0] - hosted[0]) <= 1
                        && Math.abs(marks[1] - hosted[1]) <= 1
                        && Math.abs(marks[2] - hosted[2]) <= 2);
        check(when + ", the bar has " + bar[2] + " rows", Math.abs(bar[2] - 400 * density) <= 2);
    }

    /** What changes alone is all that Android works for. */
    private void damage() throws Exception {
        tell("beat");
        SystemClock.sleep(1000);
        int[] counts = counts();
        long frame = frame();
        SystemClock.sleep(1000);
        int[] after = counts();
        check(
                "the app draws, the view " + Arrays.toString(counts) + Arrays.toString(after),
                frame != frame() && Arrays.equals(counts, after));

        tell("rest");
        SystemClock.sleep(1000);
        Method move = views.getMethod("move", boolean.class);
        runOnMainSync(() -> call(move, true));
        SystemClock.sleep(500);
        counts = counts();
        File calls = new File(activity.getCacheDir(), "calls.trace");
        Debug.startMethodTracing(calls.getPath());
        SystemClock.sleep(1000);
        Debug.stopMethodTracing();
        after = counts();
        runOnMainSync(() -> call(move, false));
        String called = new String(Files.readAllBytes(calls.toPath()), StandardCharsets.ISO_8859_1);
        boolean still = !called.contains("dev.smudge.Native\tframe\t");
        check(
                "the view draws " + (after[2] - counts[2]) + " times, the app draws "
                        + (still ? "nothing" : "too"),
                after[2] - counts[2] >= 15 && called.contains("onDraw") && still);
    }

    /** A view says late how high it is, and what follows it moves once. */
    private void grows() throws Exception {
        grown(30);
        Method grow = views.getMethod("grow", int.class);
        for (int height : new int[] {90, 20, 60}) {
            int[] laid = (int[]) views.getField("LATE").get(null);
            int before = laid[0];
            runOnMainSync(() -> call(grow, Math.round(height * density)));
            SystemClock.sleep(700);
            grown(Math.max(height, 30));
            check("it was laid out " + (laid[0] - before) + " times", laid[0] - before <= 2);
        }
        swings();
    }

    /**
     * An element without any room on an app that rests gets its height. When the view wants another
     * one each time it gets one, it ends with the larger.
     */
    private void swings() throws Exception {
        tell("swing");
        int[] swings = (int[]) views.getField("SWINGS").get(null);
        Screen.await("a view that swings", () -> swings[0] > 0);
        Screen.await(
                "it to rest",
                () -> {
                    int before = swings[0];
                    SystemClock.sleep(600);
                    return before == swings[0];
                });
        int high = rows(screen(), IN_SWING, SWING, SWING)[2];
        check(
                "it swung " + swings[0] + " times and ended " + high + " rows high",
                swings[0] >= 4 && Math.abs(high - 80 * density) <= density);
        tell("still");
        Screen.await("it to leave", () -> ended("swing"));
    }

    private void refuse(boolean on) throws Exception {
        views.getMethod("refuse", boolean.class).invoke(null, on);
    }

    /** The first row of what follows the view that grows. */
    private int below() {
        return rows(screen(), IN_VIEW, BELOW, BELOW)[0];
    }

    private void grown(int height) {
        Bitmap shown = screen();
        int[] late = rows(shown, IN_VIEW, YELLOW, YELLOW);
        int[] below = rows(shown, IN_VIEW, BELOW, BELOW);
        check(
                "the late view " + Arrays.toString(late) + ", below " + Arrays.toString(below),
                late[2] >= height * density - 2
                        && late[2] <= (height + 1) * density
                        && below[0] - late[1] <= 2);
    }

    /** A tap and a drag on a view, on what lies above it, and beside the part that shows. */
    private void touches() throws Exception {
        tap(200, 180);
        heard("a tap", MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP);
        int start = surface();
        drag(IN_MARK, 240, -120);
        int beside = surface();
        tap(200, 85);
        heard("a tap where the list cuts the view");
        tap(200, 120);
        heard("a tap on the part that shows", MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP);
        drag(IN_MARK, 200, 180);
        heard("a drag beside the view");
        check("the list is back at " + surface(), surface() == start);

        drag(200, 240, -120);
        int across = surface();
        check(
                "a drag moves " + (start - beside) + " beside the view and "
                        + (start - across) + " on it",
                start - beside > 90 * density && Math.abs(beside - across) <= 1);
        List<Integer> touches = touched();
        check(
                "the view heard " + touches,
                touches.get(0) == MotionEvent.ACTION_DOWN
                        && touches.indexOf(MotionEvent.ACTION_CANCEL) == touches.size() - 1);
        drag(IN_MARK, 200, 180);

        Method touch = views.getMethod("touch", boolean.class, boolean.class);
        touch.invoke(null, true, true);
        drag(200, 240, -120);
        touches = touched();
        check(
                "a view that keeps the finger heard " + touches,
                surface() == start
                        && touches.size() > 10
                        && !touches.contains(MotionEvent.ACTION_CANCEL));
        views.getMethod("keep", int.class).invoke(null, 4);
        drag(200, 240, -120);
        touches = touched();
        check(
                "a view that lets the finger go again heard " + touches + ", the list moved "
                        + (start - surface()),
                start - surface() > 60 * density
                        && touches.indexOf(MotionEvent.ACTION_CANCEL) == touches.size() - 1);
        drag(IN_MARK, 200, 180);
        touch.invoke(null, false, false);
        drag(200, 240, -120);
        check("a view that wants none lets the list move", surface() == across);
        heard("it", MotionEvent.ACTION_DOWN);
        drag(IN_MARK, 200, 180);
        touch.invoke(null, true, false);
        pinch();
        touches = touched();
        check(
                "a view under two fingers heard " + touches,
                surface() == start
                        && touches.contains(MotionEvent.ACTION_POINTER_DOWN)
                        && !touches.contains(MotionEvent.ACTION_CANCEL));

        tap(IN_BAR, 180);
        heard("a tap on the bar above the view");
        tell("dialog");
        SystemClock.sleep(700);
        tap(196, 240);
        heard("a tap on the dialog");
        tell("closed");
        SystemClock.sleep(700);
        pressed("the dialog", true);
        tap(80, 70);
        SystemClock.sleep(700);
        tap(100, 150);
        heard("a tap on an item of the menu");
        SystemClock.sleep(700);
        pressed("the item", true);
        tap(80, 70);
        SystemClock.sleep(700);
        tap(230, 240);
        heard("a tap that closes the menu");
        SystemClock.sleep(700);
        tap(230, 240);
        heard("a tap after it", MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP);

        tell("unpressed");
        tell("toast");
        SystemClock.sleep(1500);
        float y = 110;
        Bitmap shown = screen();
        while (y < 250
                && (red(shown, 100, y - 8) || red(shown, 100, y) || red(shown, 100, y + 8))) {
            y += 4;
        }
        check("a toast lies over the view at " + y, y < 250);
        tap(100, y);
        heard("a tap on a toast");
        SystemClock.sleep(6000);
        pressed("the toast", true);
    }

    private boolean red(Bitmap shown, float x, float y) {
        return near(
                shown.getPixel(
                        corner[0] + Math.round(x * density), corner[1] + Math.round(y * density)),
                RED);
    }

    /** What comes over a view while it is touched takes the end of the touch from it. */
    private void covered() throws Exception {
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 196, 200);
        tell("dialog");
        Screen.await("the dialog", () -> !near(at(196, 200), RED));
        touch(down, MotionEvent.ACTION_UP, 196, 200);
        heard("a touch that a dialog covers", MotionEvent.ACTION_DOWN, MotionEvent.ACTION_CANCEL);
        tell("closed");
        Screen.await("the dialog to go", () -> near(at(196, 200), RED));

        down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 196, 200);
        see(View.INVISIBLE);
        Screen.await("the handler to hide its view", () -> !near(at(196, 200), RED));
        touch(down, MotionEvent.ACTION_UP, 196, 200);
        heard("a touch as it hides", MotionEvent.ACTION_DOWN, MotionEvent.ACTION_CANCEL);
        tap(196, 200);
        heard("a tap where it is hidden");
        pressed("a tap where it is hidden", true);
        see(View.VISIBLE);
        Screen.await("the view to show", () -> near(at(196, 200), RED));

        Method shift = views.getMethod("shift", int.class);
        runOnMainSync(() -> call(shift, Math.round(40 * density)));
        Screen.await("the view to move", () -> !near(at(50, 200), RED));
        tap(50, 200);
        heard("a tap beside the moved view");
        pressed("a tap beside the moved view", true);
        tap(196, 200);
        heard("a tap on the moved view", MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP);
        float x = ((float[]) views.getField("AT").get(null))[0] / density;
        check("it was at " + x + " of the view", Math.abs(x - (196 - 40 - 40)) < 1);
        runOnMainSync(() -> call(shift, 0));
        Screen.await("the view to move back", () -> near(at(50, 200), RED));

        Method scale = views.getMethod("scale", float.class);
        runOnMainSync(() -> call(scale, 0.5f));
        Screen.await("the view to get narrow", () -> !near(at(196, 200), RED));
        tap(196, 200);
        heard("a tap beside the narrow view");
        pressed("a tap beside the narrow view", true);
        tap(100, 200);
        heard("a tap on the narrow view", MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP);
        x = ((float[]) views.getField("AT").get(null))[0] / density;
        check("it was at " + x + " of the view", Math.abs(x - (100 - 40) * 2) < 1);
        runOnMainSync(() -> call(scale, 1f));
        Screen.await("the view to get wide", () -> near(at(196, 200), RED));

        Method fade = views.getMethod("fade", float.class);
        runOnMainSync(() -> call(fade, 0f));
        Screen.await("the view to fade", () -> !near(at(196, 200), RED));
        tap(196, 200);
        heard("a tap on the faded view");
        pressed("a tap on the faded view", true);
        runOnMainSync(() -> call(fade, 1f));
        Screen.await("the view to come back", () -> near(at(196, 200), RED));
    }

    /** The end of a touch beside the view is a click only if the finger went there itself. */
    private void moved() throws Exception {
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 196, 110);
        tell("push");
        Screen.await("the view to go down", () -> !near(at(196, 110), RED));
        touch(down, MotionEvent.ACTION_UP, 196, 110);
        heard(
                "a touch that the view moved away from",
                MotionEvent.ACTION_DOWN,
                MotionEvent.ACTION_CANCEL);
        tell("pull");
        Screen.await("the view to go up", () -> near(at(196, 110), RED));

        down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 60, 200);
        touch(down, MotionEvent.ACTION_MOVE, IN_MARK, 200);
        touch(down, MotionEvent.ACTION_UP, IN_MARK, 200);
        heard(
                "a finger that left the view",
                MotionEvent.ACTION_DOWN,
                MotionEvent.ACTION_MOVE,
                MotionEvent.ACTION_UP);

        touch(SystemClock.uptimeMillis(), MotionEvent.ACTION_DOWN, 196, 200);
        MotionEvent second =
                MotionEvent.obtain(
                        SystemClock.uptimeMillis(),
                        SystemClock.uptimeMillis(),
                        MotionEvent.ACTION_DOWN,
                        IN_MARK * density,
                        200 * density,
                        0);
        second.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        runOnMainSync(() -> app.dispatchTouchEvent(second));
        heard(
                "a touch without an end before the next",
                MotionEvent.ACTION_DOWN,
                MotionEvent.ACTION_CANCEL);
        touch(SystemClock.uptimeMillis(), MotionEvent.ACTION_UP, IN_MARK, 200);
        second.recycle();
        unpress();
    }

    /** A pen and a mouse press the view alone, and the next finger presses the app as before. */
    private void pens() throws Exception {
        for (int tool : new int[] {MotionEvent.TOOL_TYPE_STYLUS, MotionEvent.TOOL_TYPE_MOUSE}) {
            long down = SystemClock.uptimeMillis();
            hold(down, MotionEvent.ACTION_DOWN, tool);
            hold(down, MotionEvent.ACTION_BUTTON_PRESS, tool);
            hold(down, MotionEvent.ACTION_BUTTON_RELEASE, tool);
            hold(down, MotionEvent.ACTION_UP, tool);
            if (tool == MotionEvent.TOOL_TYPE_MOUSE) {
                heard(
                        "the mouse",
                        MotionEvent.ACTION_DOWN,
                        MotionEvent.ACTION_BUTTON_PRESS,
                        MotionEvent.ACTION_BUTTON_RELEASE,
                        MotionEvent.ACTION_UP);
            } else {
                heard("the pen", MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP);
            }
            pressed("the tool " + tool, false);
            tap(IN_MARK, 200);
            pressed("a finger after it", true);
        }
    }

    /** Hands the app an event of a tool, which cannot come from here with its button. */
    private void hold(long down, int action, int tool) {
        boolean mouse = tool == MotionEvent.TOOL_TYPE_MOUSE;
        boolean held = mouse && action != MotionEvent.ACTION_UP;
        MotionEvent.PointerProperties who = new MotionEvent.PointerProperties();
        who.toolType = tool;
        MotionEvent.PointerCoords place = new MotionEvent.PointerCoords();
        place.x = 196 * density;
        place.y = 200 * density;
        place.pressure = 1;
        MotionEvent event =
                MotionEvent.obtain(
                        down,
                        SystemClock.uptimeMillis(),
                        action,
                        1,
                        new MotionEvent.PointerProperties[] {who},
                        new MotionEvent.PointerCoords[] {place},
                        0,
                        held && action != MotionEvent.ACTION_BUTTON_RELEASE
                                ? MotionEvent.BUTTON_PRIMARY
                                : 0,
                        1, 1, 0, 0,
                        mouse ? InputDevice.SOURCE_MOUSE : InputDevice.SOURCE_STYLUS,
                        0);
        boolean button =
                action == MotionEvent.ACTION_BUTTON_PRESS
                        || action == MotionEvent.ACTION_BUTTON_RELEASE;
        runOnMainSync(
                () -> {
                    if (!button) {
                        app.dispatchTouchEvent(event);
                    } else if (mouse) {
                        app.dispatchGenericMotionEvent(event);
                    }
                });
        event.recycle();
    }

    /** Whether the row around the view was pressed since the last time. */
    private void pressed(String what, boolean expected) throws Exception {
        waitForIdleSync();
        SystemClock.sleep(100);
        Screen.await(
                "the mark without a dialog above it",
                () -> near(at(340, 70), PRESSED) || near(at(340, 70), ABOVE));
        boolean was = near(at(340, 70), PRESSED);
        check(what + (was ? " pressed" : " did not press") + " the app", was == expected);
        unpress();
    }

    /** Takes the mark of a press away, and waits until the screen shows it. */
    private void unpress() throws Exception {
        tell("unpressed");
        Screen.await("the mark to go", () -> near(at(340, 70), ABOVE));
    }

    /** A field in a hosted view takes the keyboard, and a field of the app takes it back. */
    private void keys() throws Exception {
        InputMethodManager manager =
                (InputMethodManager) activity.getSystemService(Context.INPUT_METHOD_SERVICE);
        int low = foot();
        tell("field");
        Screen.await("the field of the handler", () -> find(app, EditText.class) != null);
        View field = find(app, EditText.class);
        tap(350, 500);
        Screen.await("the handler's field to have the keys", () -> manager.isActive(field));
        for (int turn = 0; turn < 2; turn++) {
            tap(200, 74);
            Screen.await("the app's field to have the keys", () -> manager.isActive(app));
            check("the app has the focus", app.isFocused() && app.onCheckIsTextEditor());
            sendStringSync("a");
            tap(350, 500);
            Screen.await("the handler's field again", () -> manager.isActive(field));
            sendStringSync("b");
            if (turn == 0) {
                Effects effects = new Effects(this);
                long down = SystemClock.uptimeMillis();
                touch(down, MotionEvent.ACTION_DOWN, 350, 500);
                SystemClock.sleep(ViewConfiguration.getLongPressTimeout() + 200);
                touch(down, MotionEvent.ACTION_UP, 350, 500);
                boolean once = effects.are("0 finished");
                check("a finger feels the long press of the handler's field once", once);
            }
        }
        CharSequence text = ((EditText) field).getText();
        check("the handler's field has " + text, text.toString().equals("bb"));
        tell("unwritten");
        Screen.await("the app's field to go", () -> !near(at(260, 60), ABOVE));
        SystemClock.sleep(1000);
        check("the keyboard stays for the handler's field", low - foot() > 200);
        tell("written");
        Screen.await("the app's field to come back", () -> near(at(260, 60), ABOVE));
        check("the keyboard has a window", hasKeyboard());
        sendKeyDownUpSync(KeyEvent.KEYCODE_BACK);
        Screen.await("the window of the keyboard to go", () -> !hasKeyboard());
        tap(200, 540);
        Screen.await("the app to have the focus", app::isFocused);
        touched();
    }

    /** Whether the keyboard has a window, which takes the taps on it until it is gone. */
    private boolean hasKeyboard() {
        UiAutomation shell = getUiAutomation();
        AccessibilityServiceInfo wanted = shell.getServiceInfo();
        wanted.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
        shell.setServiceInfo(wanted);
        for (AccessibilityWindowInfo window : shell.getWindows()) {
            if (window.getType() == AccessibilityWindowInfo.TYPE_INPUT_METHOD) {
                return true;
            }
        }
        return false;
    }

    /** The first row of the view that stands on the keyboard. */
    private int foot() {
        return rows(screen(), IN_VIEW, WHITE, WHITE)[0];
    }

    private static View find(View view, Class<?> kind) {
        if (kind.isInstance(view)) {
            return view;
        }
        if (view instanceof ViewGroup group) {
            for (int at = 0; at < group.getChildCount(); at++) {
                View found = find(group.getChildAt(at), kind);
                if (found != null) {
                    return found;
                }
            }
        }
        return null;
    }

    /**
     * The wheel reaches a view unless something of the app lies above it, also while a finger holds
     * the view, and the pointer has the icon of the view in the same places.
     */
    private void wheels() throws Exception {
        wheel(196, 1);
        wheel(IN_BAR, 1);
        heard("the wheel over the view and over the bar", MotionEvent.ACTION_SCROLL);

        long down = SystemClock.uptimeMillis();
        int[] before = rows(screen(), IN_MARK, MARK, MARK);
        touch(down, MotionEvent.ACTION_DOWN, 196, 200);
        wheel(196, 1);
        heard("a finger and the wheel", MotionEvent.ACTION_DOWN, MotionEvent.ACTION_SCROLL);
        wheel(IN_MARK, -1);
        Screen.comes(() -> !Arrays.equals(before, rows(screen(), IN_MARK, MARK, MARK)));
        int[] beside = rows(screen(), IN_MARK, MARK, MARK);
        wheel(IN_MARK, 1);
        Screen.comes(() -> Arrays.equals(before, rows(screen(), IN_MARK, MARK, MARK)));
        int[] after = rows(screen(), IN_MARK, MARK, MARK);
        touch(down, MotionEvent.ACTION_CANCEL, 196, 200);
        SystemClock.sleep(200);
        touched();
        tell("unpressed");
        check(
                "a wheel beside a held view moved the marks from " + Arrays.toString(before)
                        + " to " + Arrays.toString(beside) + " and to " + Arrays.toString(after),
                !Arrays.equals(before, beside) && Arrays.equals(before, after));

        PointerIcon hand = PointerIcon.getSystemIcon(activity, PointerIcon.TYPE_HAND);
        PointerIcon[] icons = new PointerIcon[2];
        runOnMainSync(
                () -> {
                    for (int at = 0; at < app.getChildCount(); at++) {
                        ((ViewGroup) app.getChildAt(at)).getChildAt(0).setPointerIcon(hand);
                    }
                    icons[0] = resolved(196);
                    icons[1] = resolved(IN_BAR);
                    for (int at = 0; at < app.getChildCount(); at++) {
                        ((ViewGroup) app.getChildAt(at)).getChildAt(0).setPointerIcon(null);
                    }
                });
        check(
                "over the view the icon is " + icons[0] + ", over the bar " + icons[1],
                hand.equals(icons[0]) && !hand.equals(icons[1]));
    }

    /** The icon that Android finds for a mouse at a place in logical pixels. */
    private PointerIcon resolved(float x) {
        MotionEvent event = mouse(MotionEvent.ACTION_HOVER_MOVE, x, 0);
        PointerIcon icon = app.onResolvePointerIcon(event, 0);
        event.recycle();
        return icon;
    }

    /** Turns the wheel of a mouse at a place in logical pixels. */
    private void wheel(float x, float steps) {
        MotionEvent event = mouse(MotionEvent.ACTION_SCROLL, x, steps);
        runOnMainSync(() -> app.dispatchGenericMotionEvent(event));
        event.recycle();
    }

    private MotionEvent mouse(int action, float x, float steps) {
        MotionEvent.PointerProperties who = new MotionEvent.PointerProperties();
        who.toolType = MotionEvent.TOOL_TYPE_MOUSE;
        MotionEvent.PointerCoords place = new MotionEvent.PointerCoords();
        place.x = x * density;
        place.y = 200 * density;
        place.setAxisValue(MotionEvent.AXIS_VSCROLL, steps);
        long now = SystemClock.uptimeMillis();
        return MotionEvent.obtain(
                now, now, action, 1,
                new MotionEvent.PointerProperties[] {who},
                new MotionEvent.PointerCoords[] {place}, 0, 0, 1, 1, 0, 0,
                InputDevice.SOURCE_MOUSE, 0);
    }

    /** The color of the screen at a place in logical pixels of the app. */
    private int at(float x, float y) {
        Bitmap shown = screen();
        return shown.getPixel(
                corner[0] + Math.round(x * density), corner[1] + Math.round(y * density));
    }

    private void tap(float x, float y) {
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, x, y);
        touch(down, MotionEvent.ACTION_UP, x, y);
        SystemClock.sleep(200);
    }

    private void drag(float x, float y, float way) {
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, x, y);
        for (int step = 1; step <= 12; step++) {
            touch(down, MotionEvent.ACTION_MOVE, x, y + way * step / 12);
        }
        SystemClock.sleep(300);
        touch(down, MotionEvent.ACTION_UP, x, y + way);
        SystemClock.sleep(700);
    }

    /** Two fingers that go down on the plain view and move up together. */
    private void pinch() {
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 100, 240);
        int second = MotionEvent.ACTION_POINTER_DOWN | 1 << MotionEvent.ACTION_POINTER_INDEX_SHIFT;
        fingers(down, second, 240);
        for (int step = 1; step <= 12; step++) {
            fingers(down, MotionEvent.ACTION_MOVE, 240 - 10 * step);
        }
        int up = MotionEvent.ACTION_POINTER_UP | 1 << MotionEvent.ACTION_POINTER_INDEX_SHIFT;
        fingers(down, up, 120);
        touch(down, MotionEvent.ACTION_UP, 100, 120);
        SystemClock.sleep(700);
    }

    private void fingers(long down, int action, float y) {
        MotionEvent.PointerProperties[] who = new MotionEvent.PointerProperties[2];
        MotionEvent.PointerCoords[] places = new MotionEvent.PointerCoords[2];
        for (int finger = 0; finger < 2; finger++) {
            who[finger] = new MotionEvent.PointerProperties();
            who[finger].id = finger;
            who[finger].toolType = MotionEvent.TOOL_TYPE_FINGER;
            places[finger] = new MotionEvent.PointerCoords();
            places[finger].x = corner[0] + (100 + 100 * finger) * density;
            places[finger].y = corner[1] + y * density;
            places[finger].pressure = 1;
        }
        MotionEvent event =
                MotionEvent.obtain(
                        down, SystemClock.uptimeMillis(), action, 2, who, places, 0, 0, 1, 1, 0, 0,
                        InputDevice.SOURCE_TOUCHSCREEN, 0);
        sendPointerSync(event);
        event.recycle();
        SystemClock.sleep(16);
    }

    /** The first row of the surface, which tells how far the list is. */
    private int surface() {
        return rows(screen(), IN_VIEW, CYAN, CYAN)[0];
    }

    private void heard(String what, Integer... expected) throws Exception {
        List<Integer> touches = touched();
        check(
                what + " told the view " + touches,
                touches.equals(Arrays.asList(expected)));
    }

    private List<Integer> touched() throws Exception {
        @SuppressWarnings("unchecked")
        List<Integer> all = (List<Integer>) views.getField("TOUCHES").get(null);
        List<Integer> heard = new ArrayList<>();
        runOnMainSync(
                () -> {
                    heard.addAll(all);
                    all.clear();
                });
        return heard;
    }

    /**
     * After a turn, after a while in the background and while the keyboard comes, no frame may show
     * a view where the picture of that frame does not have it.
     */
    private void frames() throws Exception {
        Late late = new Late(app);
        runOnMainSync(() -> app.getOverlay().add(late));
        runOnMainSync(
                () -> activity.setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE));
        Screen.await("the turn", () -> app.getWidth() > app.getHeight());
        SystemClock.sleep(2000);
        late.report("the turn");
        runOnMainSync(
                () -> activity.setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT));
        Screen.await("the turn back", () -> app.getWidth() < app.getHeight());
        SystemClock.sleep(2000);
        late.report("the turn back");
        look("after the turns");

        runOnMainSync(() -> activity.moveTaskToBack(true));
        SystemClock.sleep(2000);
        String name = getTargetContext().getPackageName();
        Intent open = getTargetContext().getPackageManager().getLaunchIntentForPackage(name);
        getTargetContext().startActivity(open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        Screen.await("the focus", activity::hasWindowFocus);
        SystemClock.sleep(2000);
        late.report("the background");

        int before = foot();
        tap(200, 74);
        Screen.comes(() -> before - foot() > 200);
        SystemClock.sleep(1000);
        int after = foot();
        check("the keyboard moves a view from " + before + " to " + after, before - after > 200);
        late.report("the keyboard");
        sendKeyDownUpSync(KeyEvent.KEYCODE_BACK);
        SystemClock.sleep(2000);
        late.report("the keyboard going");
        runOnMainSync(() -> app.getOverlay().remove(late));
        seen();
    }

    /** A view and the color beside it cover the same rows of the screen, wherever the list is. */
    private void rows() throws Exception {
        tell("rows");
        SystemClock.sleep(1500);
        Late late = new Late(app);
        runOnMainSync(() -> app.getOverlay().add(late));
        for (int drags = 0; drags < 6; drags++) {
            aligned("after " + drags + " drags");
            drag(IN_VIEW, 560, drags < 4 ? -437 : 301);
        }
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, IN_VIEW, 500);
        for (int step = 1; step <= 40; step++) {
            touch(down, MotionEvent.ACTION_MOVE, IN_VIEW, 500 - 7.3f * step);
            if (step % 8 == 0) {
                SystemClock.sleep(150);
                aligned("at step " + step);
            }
        }
        touch(down, MotionEvent.ACTION_UP, IN_VIEW, 208);
        SystemClock.sleep(1000);
        aligned("at the end");
        late.report("the list");
        runOnMainSync(() -> app.getOverlay().remove(late));
    }

    private void aligned(String when) {
        Bitmap shown = screen();
        int[] columns = {
            corner[0] + Math.round(IN_MARK * density), corner[0] + Math.round(IN_VIEW * density)
        };
        int top = corner[1] + Math.round(TOP * density) + 1;
        int bottom = corner[1] + Math.round(600 * density) - 1;
        int apart = 0;
        int most = 0;
        int edges = 0;
        String foreign = "";
        for (int y = top; y < bottom; y++) {
            boolean same = near(shown.getPixel(columns[0], y), shown.getPixel(columns[1], y));
            apart = same ? 0 : apart + 1;
            most = Math.max(most, apart);
            int here = shown.getPixel(columns[1], y);
            edges += here == shown.getPixel(columns[1], y - 1) ? 0 : 1;
            if (here != EVEN && here != ODD) {
                foreign += foreign.isEmpty() ? ", " + Integer.toHexString(here) + " at " + y : "";
            }
        }
        check(
                when + ", " + edges + " edges, at most " + most + " rows of pixels apart" + foreign,
                edges >= 5 && most <= 1 && foreign.isEmpty());
    }

    /** Runs after each picture of the app and compares the views with their places in it. */
    private final class Late extends Drawable {
        private final SparseArray<?> hosted;
        private int drawn;
        private int late;

        Late(View app) throws Exception {
            Class<?> known =
                    Class.forName("dev.smudge.Hosted", true, app.getClass().getClassLoader());
            Field all = known.getDeclaredField("ALL");
            all.setAccessible(true);
            hosted = (SparseArray<?>) all.get(null);
        }

        @Override
        public void draw(Canvas canvas) {
            drawn++;
            boolean wrong = false;
            for (int at = 0; at < hosted.size(); at++) {
                Object one = hosted.valueAt(at);
                boolean here =
                        (boolean) field(one, "draws")
                                && field(one, "seen").equals(field(one, "picture"))
                                && !(boolean) field(one, "missing");
                if (here) {
                    wrong |=
                            !(field(one, "frame") instanceof View frame)
                                    || frame.getParent() != app
                                    || frame.getVisibility() != View.VISIBLE
                                    || !field(one, "place")
                                            .equals(
                                                    new Rect(
                                                            frame.getLeft(),
                                                            frame.getTop(),
                                                            frame.getRight(),
                                                            frame.getBottom()));
                }
            }
            late += wrong ? 1 : 0;
        }

        private Object field(Object from, String name) {
            try {
                Field field = from.getClass().getDeclaredField(name);
                field.setAccessible(true);
                return field.get(from);
            } catch (ReflectiveOperationException error) {
                throw new IllegalStateException(error);
            }
        }

        void report(String what) {
            runOnMainSync(
                    () -> {
                        check(
                                what + ": " + late + " of " + drawn + " frames late",
                                late == 0 && drawn > 0);
                        late = 0;
                        drawn = 0;
                    });
        }

        @Override
        public void setAlpha(int alpha) {}

        @Override
        public void setColorFilter(ColorFilter filter) {}

        @SuppressWarnings("deprecation")
        @Override
        public int getOpacity() {
            return PixelFormat.TRANSLUCENT;
        }
    }

    /** A menu, a dialog and a toast hide what they cover. */
    private void above() throws Exception {
        int all = red();
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 80, 70);
        touch(down, MotionEvent.ACTION_UP, 80, 70);
        covers("the menu", all);
        down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 180, 600);
        touch(down, MotionEvent.ACTION_UP, 180, 600);
        check("the menu is gone", Screen.comes(() -> red() == all));

        tell("dialog");
        covers("the dialog", all);
        Bitmap shown = screen();
        int middle = corner[0] + app.getWidth() / 2;
        boolean found = false;
        for (int y = 0; y < corner[1] + BOTTOM * density; y++) {
            found |= near(shown.getPixel(middle, y), DIALOG);
        }
        check("the dialog has its color over the views", found);
        tell("closed");
        check("the dialog is gone", Screen.comes(() -> red() == all));

        tell("toast");
        covers("the toast", all);
        check("the toast is gone", Screen.comes(() -> red() == all));
    }

    private void covers(String what, int all) {
        Screen.comes(() -> all - red() > 400 * density);
        SystemClock.sleep(500);
        int left = red();
        check(what + " leaves " + left + " of " + all + " pixels", all - left > 400 * density);
    }

    /** A view that throws leaves the app, which goes on, and the next try is another activity's. */
    private void fails() throws Exception {
        seen(
                "create", "make plain", "make surface", "make late", "make foot", "make swing",
                "end swing", "make field");
        tell("bad");
        Screen.await("the views that throw", () -> ended("measure") && ended("layout"));
        Method fail = views.getMethod("fail", boolean.class);
        runOnMainSync(() -> call(fail, true));
        Screen.await("a view that throws as it draws", () -> ended("draw"));
        tap(160, 570);
        Screen.await("the last of them", () -> ended("touch"));
        look("after the exceptions");
        @SuppressWarnings("unchecked")
        List<String> all = (List<String>) views.getField("SEEN").get(null);
        check("the handler heard " + all, all.size() == 8);
        all.clear();
    }

    private boolean ended(String name) {
        try {
            return ((List<?>) views.getField("SEEN").get(null)).contains("end " + name);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException(error);
        }
    }

    /** One view lives as long as its name, and a new activity gets another. */
    private void life() throws Exception {
        int all = red();
        see(View.GONE);
        Screen.await("the handler to hide its view", () -> red() == 0);
        tell("fade");
        SystemClock.sleep(700);
        tell("whole");
        SystemClock.sleep(700);
        check("a view that its handler hides stays hidden", red() == 0);
        see(View.VISIBLE);
        Screen.await("the view to show", () -> red() == all);
        tell("fade");
        Screen.await("a faded view to go", () -> red() == 0);
        tell("whole");
        Screen.await("it to show again", () -> red() == all);
        tell("away");
        Screen.await("a view without an element to go", () -> red() == 0);
        tell("back");
        Screen.await("it to come back", () -> red() == all);
        seen();

        int below = below();
        refuse(true);
        Activity before = activity;
        ActivityMonitor next = addMonitor(before.getClass().getName(), null, false);
        runOnMainSync(before::recreate);
        activity = waitForMonitorWithTimeout(next, 60000);
        Screen.await("the next activity", activity::hasWindowFocus);
        find();
        SystemClock.sleep(3000);
        look("in the next activity");
        seen(
                "end plain", "end surface", "end late", "end foot", "end field", "destroy", "create",
                "make plain", "make surface", "make late", "make foot", "make field",
                "make measure", "make layout", "make draw", "make touch", "end measure",
                "end layout", "end draw");
        check(
                "a view that the handler did not make again left " + below + " at " + below(),
                Math.abs(below - below() - 30 * density) <= 3);
        tell("drop");
        Screen.await("a dropped view to go", () -> red() == 0);
        seen("end plain");
    }

    /** Compares what the handler heard since the last time. Views come and go in any order. */
    private void seen(String... expected) throws Exception {
        @SuppressWarnings("unchecked")
        List<String> all = (List<String>) views.getField("SEEN").get(null);
        List<String> heard = new ArrayList<>(all);
        all.clear();
        check("the handler heard " + heard, heard.equals(Arrays.asList(expected)));
    }

    private void see(int visibility) throws Exception {
        Method see = views.getMethod("see", int.class);
        runOnMainSync(() -> call(see, visibility));
    }

    private int[] counts() throws Exception {
        return ((int[]) views.getField("COUNTS").get(null)).clone();
    }

    /** When the app drew its last frame. */
    private long frame() throws Exception {
        Field shown = app.getClass().getDeclaredField("shown");
        shown.setAccessible(true);
        return shown.getLong(app);
    }

    private void tell(String command) throws Exception {
        views.getMethod("tell", String.class).invoke(null, command);
    }

    private static void call(Method method, Object argument) {
        try {
            method.invoke(null, argument);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException(error);
        }
    }

    private void check(String what, boolean good) {
        Log.i(TAG, (good ? "ok, " : "WRONG, ") + what);
        passed &= good;
    }

    private void touch(long down, int action, float y) {
        touch(down, action, 200, y);
    }

    /** Sends a finger in logical pixels of the app. */
    private void touch(long down, int action, float x, float y) {
        MotionEvent event =
                MotionEvent.obtain(
                        down,
                        SystemClock.uptimeMillis(),
                        action,
                        corner[0] + x * density,
                        corner[1] + y * density,
                        0);
        event.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        sendPointerSync(event);
        event.recycle();
        SystemClock.sleep(16);
    }

    /** Copies the screen, which has the surfaces below the window too. */
    private Bitmap screen() {
        corner = new int[2];
        app.getLocationOnScreen(corner);
        return getUiAutomation().takeScreenshot().copy(Bitmap.Config.ARGB_8888, false);
    }

    private int red() {
        Bitmap shown = screen();
        int count = 0;
        int[] row = new int[shown.getWidth()];
        for (int y = 0; y < shown.getHeight(); y++) {
            shown.getPixels(row, 0, row.length, 0, y, row.length, 1);
            for (int pixel : row) {
                count += near(pixel, RED) ? 1 : 0;
            }
        }
        return count;
    }

    /** The first row, the last row and the number of rows with one of two colors. */
    private int[] rows(Bitmap shown, int column, int one, int other) {
        int x = corner[0] + Math.round(column * density);
        List<Integer> found = new ArrayList<>();
        for (int y = 0; y < shown.getHeight(); y++) {
            int pixel = shown.getPixel(x, y);
            if (near(pixel, one) || near(pixel, other)) {
                found.add(y);
            }
        }
        return found.isEmpty()
                ? new int[] {-1, -1, 0}
                : new int[] {Collections.min(found), Collections.max(found), found.size()};
    }

    static boolean near(int a, int b) {
        return Math.abs(Color.red(a) - Color.red(b)) < 12
                && Math.abs(Color.green(a) - Color.green(b)) < 12
                && Math.abs(Color.blue(a) - Color.blue(b)) < 12;
    }

    /** Returns the view of the app under {@code view}, or null. */
    static ViewGroup find(View view) {
        if (view.getClass().getName().equals("dev.smudge.SmudgeView")) {
            return (ViewGroup) view;
        }
        if (view instanceof ViewGroup) {
            ViewGroup group = (ViewGroup) view;
            for (int at = 0; at < group.getChildCount(); at++) {
                ViewGroup found = find(group.getChildAt(at));
                if (found != null) {
                    return found;
                }
            }
        }
        return null;
    }
}

package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.os.Build;
import android.os.Bundle;
import android.os.Debug;
import android.os.SystemClock;
import android.system.Os;
import android.util.Log;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.PointerIcon;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.Collections;
import java.util.List;
import java.util.TreeSet;

/**
 * Drags the list of {@code bands} in {@code src/lib.rs}, first on the list itself and then on a view
 * above it that gives the finger up on the way. Both have to scroll it as far. Then two fingers on
 * a touchpad scroll it, and a drag with the button of the touchpad held does not. The app has no
 * hosted view, so no touch may ask for one. The scrollbar shows while a finger scrolls, goes after
 * that and leaves the app at rest, and comes back with a mouse. The wheel of the mouse scrolls the
 * list as far as Android's own lists, and the pointer has the icon that each band asks for.
 */
public final class Hands extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final int STEPS = 12;

    /** The native methods that only an app with a view or a handler of its own needs. */
    private static final List<String> OF_VIEWS =
            List.of("viewAt", "viewHeight", "bridge", "replied", "event", "publish");

    private static final int API_WITH_KINDS = 35;

    /** The icons of the bands, which begin anew after the last one. Zero is none at all. */
    private static final int[] ICONS = {
        -1,
        PointerIcon.TYPE_HAND,
        PointerIcon.TYPE_TEXT,
        PointerIcon.TYPE_NULL,
        PointerIcon.TYPE_HORIZONTAL_DOUBLE_ARROW,
        PointerIcon.TYPE_VERTICAL_DOUBLE_ARROW,
        PointerIcon.TYPE_TOP_RIGHT_DIAGONAL_DOUBLE_ARROW,
        PointerIcon.TYPE_TOP_LEFT_DIAGONAL_DOUBLE_ARROW,
    };

    private Activity activity;
    private ViewGroup app;
    private float density;
    private int source = InputDevice.SOURCE_TOUCHSCREEN;
    private int kind;
    private int buttons;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    @Override
    public void onStart() {
        super.onStart();
        Bundle result = new Bundle();
        boolean passed = false;
        try {
            passed = drags();
        } catch (Exception error) {
            Log.i(TAG, "stopped by " + error);
        }
        result.putString("result", passed ? "PASSED" : "FAILED");
        finish(passed ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private boolean drags() throws Exception {
        Os.setenv("SMUDGE_SCENE", "bands", true);
        String name = getTargetContext().getPackageName();
        Intent open = getTargetContext().getPackageManager().getLaunchIntentForPackage(name);
        activity = startActivitySync(open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        Screen.await("the focus", activity::hasWindowFocus);
        SystemClock.sleep(2000);
        density = activity.getResources().getDisplayMetrics().density;
        app = find(activity.getWindow().getDecorView());
        boolean bars = bars();

        File calls = new File(activity.getCacheDir(), "calls.trace");
        Debug.startMethodTracing(calls.getPath());
        float start = offset();
        drag();
        float alone = offset();
        Debug.stopMethodTracing();
        String called = new String(Files.readAllBytes(calls.toPath()), StandardCharsets.ISO_8859_1);
        TreeSet<String> natives = new TreeSet<>();
        for (String line : called.split("\n")) {
            String[] parts = line.split("\t");
            if (parts.length > 2 && parts[1].equals("dev.smudge.Native")) {
                natives.add(parts[2]);
            }
        }
        Log.i(TAG, "without a hosted view a drag calls " + natives);
        boolean plain =
                natives.contains("motion")
                        && natives.contains("frame")
                        && Collections.disjoint(natives, OF_VIEWS);
        View above = new View(activity);
        int[] heard = new int[1];
        int[] clicks = new int[1];
        above.setOnClickListener(view -> clicks[0]++);
        above.setOnTouchListener(
                (view, event) -> {
                    if (++heard[0] == STEPS / 2) {
                        app.removeView(view);
                    }
                    return view.onTouchEvent(event);
                });
        runOnMainSync(
                () -> {
                    app.addView(above);
                    above.layout(0, 0, app.getWidth(), app.getHeight());
                });
        drag(MotionEvent.ACTION_UP);
        float handed = offset();
        Log.i(TAG, "alone " + (alone - start) + ", handed over " + (handed - alone));
        Log.i(TAG, "the view above was clicked " + clicks[0] + " times");
        boolean swiped = true;
        if (Build.VERSION.SDK_INT >= API_WITH_KINDS) {
            source = InputDevice.SOURCE_MOUSE;
            kind = MotionEvent.CLASSIFICATION_TWO_FINGER_SWIPE;
            drag();
            float swipe = offset();
            SystemClock.sleep(1000);
            int swept = bar();
            kind = MotionEvent.CLASSIFICATION_NONE;
            buttons = MotionEvent.BUTTON_PRIMARY;
            drag();
            float dragged = offset();
            Log.i(TAG, "swiped " + (swipe - handed) + ", dragged " + (dragged - swipe));
            Log.i(TAG, "after the touchpad the scrollbar has " + swept + " rows");
            swiped = swipe - handed > 100 && dragged == swipe && swept > 0;
        }
        hover(app.getHeight() * 0.5f);
        Screen.await("the scrollbar for a mouse", () -> bar() > 0);
        SystemClock.sleep(2000);
        int stays = bar();
        Log.i(TAG, "with a mouse the scrollbar has " + stays + " rows");
        boolean turned = wheel();
        boolean sideways = sideways();
        boolean pointed = icons();
        return swiped
                && turned
                && sideways
                && pointed
                && bars
                && stays > 0
                && plain
                && heard[0] >= STEPS / 2
                && clicks[0] == 0
                && alone - start > 100
                && Math.abs((handed - alone) - (alone - start)) <= 1.5f / density;
    }

    /** Whether the scrollbar shows for a finger only while it scrolls, and rests after that. */
    private boolean bars() throws Exception {
        int before = bar();
        long down = SystemClock.uptimeMillis();
        float x = app.getWidth() * 0.5f;
        float y = app.getHeight() * 0.8f;
        touch(down, MotionEvent.ACTION_DOWN, x, y);
        for (int step = 1; step <= STEPS; step++) {
            SystemClock.sleep(20);
            touch(down, MotionEvent.ACTION_MOVE, x, y - 10 * density * step);
        }
        Screen.await("the scrollbar for a finger", () -> bar() > 0);
        int during = bar();
        SystemClock.sleep(300);
        touch(down, MotionEvent.ACTION_UP, x, y - 10 * density * STEPS);
        long up = SystemClock.uptimeMillis();
        Screen.await("the scrollbar to go", () -> bar() == 0);
        long gone = SystemClock.uptimeMillis() - up;
        SystemClock.sleep(1000);
        File calls = new File(activity.getCacheDir(), "rest.trace");
        Debug.startMethodTracing(calls.getPath());
        SystemClock.sleep(3000);
        Debug.stopMethodTracing();
        String called = new String(Files.readAllBytes(calls.toPath()), StandardCharsets.ISO_8859_1);
        boolean rests = !called.contains("dev.smudge.Native\t");
        Log.i(
                TAG,
                "the scrollbar had " + before + " rows, " + during + " under a finger and went "
                        + gone + " ms after it, then the app " + (rests ? "rests" : "works"));
        return before == 0 && during > 0 && rests;
    }

    /** How many rows of the scrollbar show, beside the content at the right edge of the list. */
    private int bar() {
        Bitmap shown = Screen.copy(activity);
        int[] place = new int[2];
        app.getLocationInWindow(place);
        int right = place[0] + app.getWidth();
        int rows = 0;
        for (int y = place[1]; y < place[1] + app.getHeight(); y++) {
            int beside = shown.getPixel(right - Math.round(16 * density), y);
            rows += shown.getPixel(right - Math.round(4 * density), y) == beside ? 0 : 1;
        }
        return rows;
    }

    /** Whether steps of the wheel, and a part of one, scroll the list as far as Android says. */
    private boolean wheel() {
        float step = ViewConfiguration.get(activity).getScaledVerticalScrollFactor() / density;
        boolean right = true;
        for (float steps : new float[] {-1, -2, -0.25f, 1}) {
            float before = offset();
            turn(MotionEvent.AXIS_VSCROLL, steps, 0);
            float moved = offset() - before;
            Log.i(TAG, steps + " steps of " + step + " scrolled " + moved);
            right &= Math.abs(moved + steps * step) <= 1.5f / density;
        }
        return right;
    }

    /** Whether a wheel that turns sideways, or with Shift, scrolls the list sideways alone. */
    private boolean sideways() {
        ViewConfiguration sizes = ViewConfiguration.get(activity);
        float across = sizes.getScaledHorizontalScrollFactor() / density;
        float down = sizes.getScaledVerticalScrollFactor() / density;
        float top = offset();
        float left = edge();
        turn(MotionEvent.AXIS_HSCROLL, 1, 0);
        float turned = left - edge();
        turn(MotionEvent.AXIS_VSCROLL, 1, KeyEvent.META_SHIFT_ON);
        float back = left - edge();
        turn(MotionEvent.AXIS_VSCROLL, -1, KeyEvent.META_SHIFT_ON);
        float shifted = left - edge();
        float still = offset() - top;
        turn(MotionEvent.AXIS_VSCROLL, -1, 0);
        float after = offset() - top;
        turn(MotionEvent.AXIS_VSCROLL, 1, 0);
        turn(MotionEvent.AXIS_HSCROLL, -10, 0);
        float home = left - edge();
        Log.i(
                TAG,
                "sideways the wheel scrolled " + turned + ", with Shift to " + back + " and "
                        + shifted + ", down " + still + ", then without Shift " + after
                        + ", and home " + home);
        float near = 1.5f / density;
        return Math.abs(turned - across) <= near
                && Math.abs(back - Math.max(0, across - down)) <= near
                && Math.abs(shifted - back - down) <= near
                && Math.abs(still) <= near
                && Math.abs(after - down) <= near
                && Math.abs(home) <= near;
    }

    /** Where the left part of the band in the middle ends, in logical pixels. */
    private float edge() {
        Bitmap shown = Screen.copy(activity);
        int[] place = new int[2];
        app.getLocationInWindow(place);
        int y = place[1] + app.getHeight() / 2;
        int x = place[0];
        while (Color.green(shown.getPixel(x, y)) > 90) {
            x++;
        }
        return (x - place[0]) / density;
    }

    /** Turns the wheel over the middle of the list, and waits until that rests. */
    private void turn(int axis, float steps, int keys) {
        mouse(MotionEvent.ACTION_SCROLL, app.getHeight() * 0.5f, axis, steps, keys);
        SystemClock.sleep(1000);
    }

    /**
     * Whether the pointer has the icon of the band below it. The list scrolls by less than a band
     * until every icon was there, whatever the height of the window.
     */
    private boolean icons() {
        int seen = 0;
        int wrong = 0;
        for (int page = 0; page < 40 && Integer.bitCount(seen) < ICONS.length; page++) {
            float offset = offset();
            for (float y = 100 - offset % 100 + 50; y < app.getHeight() / density; y += 100) {
                hover(y * density);
                SystemClock.sleep(200);
                int icon = (int) ((offset + y) / 100) % ICONS.length;
                PointerIcon wanted =
                        ICONS[icon] < 0 ? null : PointerIcon.getSystemIcon(activity, ICONS[icon]);
                PointerIcon shown = app.getPointerIcon();
                if (wanted == null ? shown != null : !wanted.equals(shown)) {
                    Log.i(TAG, "over icon " + icon + " the pointer has " + shown);
                    wrong++;
                }
                seen |= 1 << icon;
            }
            turn(MotionEvent.AXIS_VSCROLL, -1, 0);
        }
        Log.i(TAG, "the pointer had " + Integer.bitCount(seen) + " icons, " + wrong + " wrong");
        return wrong == 0 && Integer.bitCount(seen) == ICONS.length;
    }

    /** Moves a mouse over the list, which presses nothing. */
    private void hover(float y) {
        mouse(MotionEvent.ACTION_HOVER_MOVE, y, MotionEvent.AXIS_VSCROLL, 0, 0);
    }

    /** Sends an event of a mouse at this height with the keys that are held. */
    private void mouse(int action, float y, int axis, float steps, int keys) {
        MotionEvent.PointerProperties mouse = new MotionEvent.PointerProperties();
        mouse.toolType = MotionEvent.TOOL_TYPE_MOUSE;
        MotionEvent.PointerCoords place = new MotionEvent.PointerCoords();
        place.x = app.getWidth() * 0.5f;
        place.y = y;
        place.setAxisValue(axis, steps);
        long now = SystemClock.uptimeMillis();
        MotionEvent event =
                MotionEvent.obtain(
                        now, now, action, 1,
                        new MotionEvent.PointerProperties[] {mouse},
                        new MotionEvent.PointerCoords[] {place}, keys, 0, 1, 1, 0, 0,
                        InputDevice.SOURCE_MOUSE, 0);
        runOnMainSync(() -> app.dispatchGenericMotionEvent(event));
        event.recycle();
    }

    private void drag() {
        drag(MotionEvent.ACTION_CANCEL);
    }

    /** Moves a finger up by 240 logical pixels, holds it there and ends with {@code last}. */
    private void drag(int last) {
        long down = SystemClock.uptimeMillis();
        float x = app.getWidth() * 0.5f;
        float y = app.getHeight() * 0.8f;
        touch(down, MotionEvent.ACTION_DOWN, x, y);
        for (int step = 1; step <= STEPS; step++) {
            SystemClock.sleep(20);
            touch(down, MotionEvent.ACTION_MOVE, x, y - 20 * density * step);
        }
        SystemClock.sleep(300);
        touch(down, last, x, y - 20 * density * STEPS);
        SystemClock.sleep(1000);
    }

    private void touch(long down, int action, float x, float y) {
        long now = SystemClock.uptimeMillis();
        MotionEvent event;
        if (Build.VERSION.SDK_INT >= API_WITH_KINDS) {
            MotionEvent.PointerProperties finger = new MotionEvent.PointerProperties();
            finger.toolType = MotionEvent.TOOL_TYPE_FINGER;
            MotionEvent.PointerCoords place = new MotionEvent.PointerCoords();
            place.x = x;
            place.y = y;
            place.pressure = 1;
            event =
                    MotionEvent.obtain(
                            down, now, action, 1, new MotionEvent.PointerProperties[] {finger},
                            new MotionEvent.PointerCoords[] {place}, 0, buttons, 1, 1, 0, 0, source,
                            0, 0, kind);
        } else {
            event = MotionEvent.obtain(down, now, action, x, y, 0);
            event.setSource(source);
        }
        runOnMainSync(() -> app.dispatchTouchEvent(event));
        event.recycle();
    }

    /** How far the list has scrolled, in logical pixels, by the end of the band in the middle. */
    private float offset() {
        Bitmap shown = Screen.copy(activity);
        int[] place = new int[2];
        app.getLocationInWindow(place);
        int x = place[0] + app.getWidth() / 2;
        int first = place[1] + app.getHeight() / 2;
        int y = first;
        while (shown.getPixel(x, y) == shown.getPixel(x, first)) {
            y++;
        }
        int band = Color.red(shown.getPixel(x, first)) / 4;
        return (band + 1) * 100 - (y - place[1]) / density;
    }

    private static ViewGroup find(View view) {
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

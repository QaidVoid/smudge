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
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import java.io.File;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;

/**
 * Drags the list of {@code bands} in {@code src/lib.rs}, first on the list itself and then on a view
 * above it that gives the finger up on the way. Both have to scroll it as far. Then two fingers on
 * a touchpad scroll it, and a drag with the button of the touchpad held does not. The app has no
 * hosted view, so no touch may ask for one. The scrollbar shows while a finger scrolls, goes after
 * that and leaves the app at rest, and comes back with a mouse.
 */
public final class Hands extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final int STEPS = 12;
    private static final int API_WITH_KINDS = 35;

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
        boolean plain =
                called.contains("dev.smudge.Native\tmotion\t")
                        && !called.contains("dev.smudge.Native\tviewAt\t");
        Log.i(TAG, "without a hosted view " + (plain ? "no" : "a") + " call asks for one");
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
        hover();
        Screen.await("the scrollbar for a mouse", () -> bar() > 0);
        SystemClock.sleep(2000);
        int stays = bar();
        Log.i(TAG, "with a mouse the scrollbar has " + stays + " rows");
        return swiped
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

    /** Moves a mouse over the list, which presses nothing. */
    private void hover() {
        MotionEvent.PointerProperties mouse = new MotionEvent.PointerProperties();
        mouse.toolType = MotionEvent.TOOL_TYPE_MOUSE;
        MotionEvent.PointerCoords place = new MotionEvent.PointerCoords();
        place.x = app.getWidth() * 0.5f;
        place.y = app.getHeight() * 0.5f;
        long now = SystemClock.uptimeMillis();
        MotionEvent event =
                MotionEvent.obtain(
                        now, now, MotionEvent.ACTION_HOVER_MOVE, 1,
                        new MotionEvent.PointerProperties[] {mouse},
                        new MotionEvent.PointerCoords[] {place}, 0, 0, 1, 1, 0, 0,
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

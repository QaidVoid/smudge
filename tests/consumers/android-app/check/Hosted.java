package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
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
    private static final int YELLOW = 0xffd0d010;
    private static final int BELOW = 0xffc86400;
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
            above();
            fails();
            life();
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
                late[2] >= height * density - 1
                        && late[2] <= (height + 1) * density
                        && below[0] - late[1] <= 2);
    }

    /** A menu, a dialog and a toast hide what they cover. */
    private void above() throws Exception {
        int all = red();
        long down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 80, 70);
        touch(down, MotionEvent.ACTION_UP, 80, 70);
        SystemClock.sleep(1000);
        covers("the menu", all);
        down = SystemClock.uptimeMillis();
        touch(down, MotionEvent.ACTION_DOWN, 180, 600);
        touch(down, MotionEvent.ACTION_UP, 180, 600);
        SystemClock.sleep(1000);
        check("the menu is gone", red() == all);

        tell("dialog");
        SystemClock.sleep(1000);
        covers("the dialog", all);
        Bitmap shown = screen();
        int middle = corner[0] + app.getWidth() / 2;
        boolean found = false;
        for (int y = 0; y < corner[1] + BOTTOM * density; y++) {
            found |= near(shown.getPixel(middle, y), DIALOG);
        }
        check("the dialog has its color over the views", found);
        tell("closed");
        SystemClock.sleep(1000);
        check("the dialog is gone", red() == all);

        tell("toast");
        SystemClock.sleep(1500);
        covers("the toast", all);
        SystemClock.sleep(5000);
        check("the toast is gone", red() == all);
    }

    private void covers(String what, int all) {
        int left = red();
        check(what + " leaves " + left + " of " + all + " pixels", all - left > 400 * density);
    }

    /** A view that throws leaves the app, which goes on, and the next try is another activity's. */
    private void fails() throws Exception {
        seen("create", "make plain", "make surface", "make late", "make swing", "end swing");
        tell("bad");
        Screen.await("the views that throw", () -> ended("measure") && ended("layout"));
        Method fail = views.getMethod("fail", boolean.class);
        runOnMainSync(() -> call(fail, true));
        Screen.await("the last of them", () -> ended("draw"));
        look("after the exceptions");
        @SuppressWarnings("unchecked")
        List<String> all = (List<String>) views.getField("SEEN").get(null);
        check("the handler heard " + all, all.size() == 6);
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
        activity = waitForMonitorWithTimeout(next, 20000);
        Screen.await("the next activity", activity::hasWindowFocus);
        find();
        SystemClock.sleep(3000);
        look("in the next activity");
        seen(
                "end plain", "end surface", "end late", "destroy", "create", "make plain",
                "make surface", "make late", "make measure", "make layout", "make draw",
                "end measure", "end layout", "end draw");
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

    private static boolean near(int a, int b) {
        return Math.abs(Color.red(a) - Color.red(b)) < 12
                && Math.abs(Color.green(a) - Color.green(b)) < 12
                && Math.abs(Color.blue(a) - Color.blue(b)) < 12;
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

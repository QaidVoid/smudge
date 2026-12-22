package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.provider.Settings;
import android.util.DisplayMetrics;
import android.util.Log;
import android.view.PixelCopy;
import android.view.View;
import android.view.ViewGroup;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.BooleanSupplier;

/**
 * Compares what the app shows with the shapes that its {@code src/lib.rs} places, after its start,
 * in the background and back, turned, behind another activity, in two activities at once, in one
 * that Android made anew, and closed and opened. It runs in the app's process.
 */
public final class Check extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final int BACKGROUND = Color.rgb(24, 28, 36);
    private static final int RED = Color.rgb(220, 50, 40);
    private static final int BLUE = Color.rgb(40, 90, 220);
    private static final int YELLOW = Color.rgb(240, 200, 40);
    private static final int GREEN = Color.rgb(40, 160, 80);
    private static final int VIOLET = Color.rgb(150, 70, 200);

    /** The distance from the left edge, the one from the top and the color, in logical pixels. */
    private static final int[][] POINTS = {
        {60, 60, RED},
        {120, 85, BLUE},
        {170, 120, BLUE},
        {90, 190, GREEN},
        {90, 154, YELLOW},
        {44, 190, YELLOW},
        {136, 190, YELLOW},
        {90, 226, YELLOW},
        {42, 152, BACKGROUND},
        {190, 190, VIOLET},
        {225, 190, BLUE},
        {162, 152, BACKGROUND},
        {238, 228, BACKGROUND},
        {155, 190, BACKGROUND},
        {269, 169, RED},
        {271, 200, BACKGROUND},
        {262, 200, RED},
        {300, 200, RED},
        {205, 45, Color.rgb(140, 142, 146)},
        {220, 60, Color.rgb(122, 39, 38)},
    };

    private Activity activity;
    private String failure;
    private int count;

    /** How many points of the current step had the wrong color. */
    private int wrong;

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
            steps();
        } catch (Exception error) {
            failure = "stopped by " + error;
        }
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private void steps() throws Exception {
        Intent open =
                getTargetContext()
                        .getPackageManager()
                        .getLaunchIntentForPackage(getTargetContext().getPackageName());
        activity = startActivitySync(open);
        compare("started");
        SystemClock.sleep(3000);
        compare("three seconds later");

        leave();
        SystemClock.sleep(3000);
        getTargetContext().startActivity(open);
        await("the return", () -> activity.hasWindowFocus());
        compare("returned from the background");

        turn(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE, true);
        compare("turned to landscape");
        turn(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, false);
        compare("turned to portrait");

        runOnMainSync(() -> activity.startActivity(new Intent(Settings.ACTION_SETTINGS)));
        await("the other activity", () -> !activity.hasWindowFocus());
        SystemClock.sleep(3000);
        getTargetContext().startActivity(open.setFlags(CLEAR_TOP));
        await("the end of the other activity", () -> activity.hasWindowFocus());
        compare("uncovered");

        firstDrawingAfterASize();
        firstDrawingAfterADensity();
        expect(!activity.isDestroyed(), "the activity is still the first one");

        two(open);

        replace(activity::recreate);
        compare("recreated");

        runOnMainSync(activity::finish);
        activity = startActivitySync(open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        int last = count;
        count = 0;
        compare("opened again");
        expect(count < last, "an app that was closed starts anew");
    }

    private void leave() throws Exception {
        runOnMainSync(() -> activity.moveTaskToBack(true));
        await("the background", () -> !activity.hasWindowFocus());
    }

    /** Opens a second activity, and goes back to the first one, which shows the app again. */
    private void two(Intent open) throws Exception {
        Activity first = activity;
        View old = view();
        leave();
        int flags = Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_MULTIPLE_TASK;
        activity = startActivitySync(open.setFlags(flags));
        Activity second = activity;
        compare("in a second activity");
        turn(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE, true);
        runOnMainSync(() -> draw("the first view behind the second", old));
        turn(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, false);

        Intent cover = new Intent().setClassName(getContext(), "android.app.Activity");
        runOnMainSync(() -> first.startActivityForResult(cover, 1));
        await("what covers the first activity", () -> !second.hasWindowFocus());
        SystemClock.sleep(1500);
        runOnMainSync(() -> first.finishActivity(1));
        await("the first activity", first::hasWindowFocus);
        activity = first;
        compare("back in the first activity");
        turn(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE, true);
        compare("the first activity turned to landscape");
        turn(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, false);
        runOnMainSync(second::finish);
        await("the end of the second activity", second::isDestroyed);
        compare("the first activity alone");
    }

    /** Runs {@code change} on the UI thread, and takes over the activity that it leads to. */
    private void replace(Runnable change) {
        ActivityMonitor monitor = addMonitor(activity.getClass().getName(), null, false);
        runOnMainSync(change);
        activity = waitForMonitorWithTimeout(monitor, 20000);
        removeMonitor(monitor);
        if (activity == null) {
            throw new IllegalStateException("no activity followed");
        }
    }

    private static final int CLEAR_TOP =
            Intent.FLAG_ACTIVITY_NEW_TASK
                    | Intent.FLAG_ACTIVITY_CLEAR_TOP
                    | Intent.FLAG_ACTIVITY_SINGLE_TOP;

    private void turn(int orientation, boolean wide) throws Exception {
        activity.setRequestedOrientation(orientation);
        View view = view();
        await("a turn", () -> view.getWidth() > view.getHeight() == wide);
        SystemClock.sleep(1500);
    }

    private void await(String what, BooleanSupplier reached) throws Exception {
        long end = SystemClock.uptimeMillis() + 20000;
        while (!reached.getAsBoolean()) {
            if (SystemClock.uptimeMillis() > end) {
                throw new IllegalStateException("waiting for " + what);
            }
            SystemClock.sleep(50);
        }
    }

    /** The view of the app. */
    private View view() {
        return ((ViewGroup) activity.findViewById(android.R.id.content)).getChildAt(0);
    }

    /** Compares the window with the shapes, and its bar with the last one. */
    private void compare(String step) throws Exception {
        waitForIdleSync();
        SystemClock.sleep(500);
        View view = view();
        View window = activity.getWindow().getDecorView();
        expect(
                view.getWidth() == window.getWidth() && view.getHeight() == window.getHeight(),
                step + ": the view covers the window");
        Bitmap shown = copy(window.getWidth(), window.getHeight());
        colors(step, shown);
        int now = bar(shown);
        expect(now >= count, step + ": the count went from " + count + " to " + now);
        long end = SystemClock.uptimeMillis() + 5000;
        for (count = now; count <= now && SystemClock.uptimeMillis() < end; ) {
            SystemClock.sleep(100);
            count = bar(copy(window.getWidth(), window.getHeight()));
        }
        expect(count > now, step + ": the count goes on to " + count);
    }

    private Bitmap copy(int width, int height) throws Exception {
        Bitmap shown = Bitmap.createBitmap(width, height, Bitmap.Config.ARGB_8888);
        AtomicInteger answer = new AtomicInteger(-1);
        PixelCopy.request(
                activity.getWindow(), shown, answer::set, new Handler(Looper.getMainLooper()));
        await("the copy of the window", () -> answer.get() != -1);
        if (answer.get() != PixelCopy.SUCCESS) {
            throw new IllegalStateException("the window cannot be copied");
        }
        return shown;
    }

    /** Compares the points and the corners. A short window ends above the last points. */
    private void colors(String step, Bitmap shown) {
        int right = shown.getWidth() - 1;
        int bottom = shown.getHeight() - 1;
        for (int[] point : POINTS) {
            int x = pixels(point[0]);
            int y = pixels(point[1]);
            if (y <= bottom) {
                color(step, shown, x, y, point[2]);
            }
        }
        int inside = pixels(1);
        color(step, shown, inside, inside, RED);
        color(step, shown, right - inside, inside, GREEN);
        color(step, shown, right - inside, bottom - inside, BLUE);
        color(step, shown, inside, bottom - inside, YELLOW);
        color(step, shown, right, inside, GREEN);
        color(step, shown, right, bottom, BLUE);
        color(step, shown, inside, bottom, YELLOW);
        expect(wrong == 0, step + ": " + wrong + " points have the wrong color");
        wrong = 0;
    }

    private void color(String step, Bitmap shown, int x, int y, int wanted) {
        int found = shown.getPixel(x, y);
        boolean close =
                Math.abs(Color.red(found) - Color.red(wanted)) <= 3
                        && Math.abs(Color.green(found) - Color.green(wanted)) <= 3
                        && Math.abs(Color.blue(found) - Color.blue(wanted)) <= 3;
        if (!close) {
            String text = "%s: %d, %d is #%08x instead of #%08x";
            Log.i(TAG, String.format(text, step, x, y, found, wanted));
            wrong++;
        }
    }

    /** Reads the count from the length of the bar, which grows by two logical pixels. */
    private int bar(Bitmap shown) {
        int y = pixels(258);
        int start = pixels(40);
        int end = start;
        while (end < shown.getWidth() && Color.red(shown.getPixel(end, y)) > 200) {
            end++;
        }
        return Math.round((end - start) / (2 * density()));
    }

    /** Draws a view twice, without a frame between the two. */
    private void draw(String step, View view) {
        for (String time : new String[] {step, step + ", again"}) {
            Bitmap drawn =
                    Bitmap.createBitmap(
                            view.getWidth(), view.getHeight(), Bitmap.Config.ARGB_8888);
            view.draw(new Canvas(drawn));
            colors(time, drawn);
        }
    }

    /** Draws right after the view got another size, before any frame could run. */
    private void firstDrawingAfterASize() {
        View view = view();
        int width = view.getWidth() - 37;
        int height = view.getHeight() - 53;
        runOnMainSync(
                () -> {
                    view.layout(0, 0, width, height);
                    draw("first drawing after a size", view);
                    view.requestLayout();
                });
    }

    /** Draws right after the display got another density, before any frame could run. */
    private void firstDrawingAfterADensity() {
        View view = view();
        DisplayMetrics metrics = activity.getResources().getDisplayMetrics();
        float density = metrics.density;
        runOnMainSync(
                () -> {
                    metrics.density = 1.25f * density;
                    view.dispatchConfigurationChanged(view.getResources().getConfiguration());
                    draw("first drawing after a density", view);
                    metrics.density = density;
                    view.dispatchConfigurationChanged(view.getResources().getConfiguration());
                });
    }

    private int pixels(int length) {
        return Math.round(length * density());
    }

    private float density() {
        return activity.getResources().getDisplayMetrics().density;
    }

    private void expect(boolean holds, String what) {
        Log.i(TAG, (holds ? "ok " : "FAILED ") + what);
        if (!holds && failure == null) {
            failure = what;
        }
    }
}

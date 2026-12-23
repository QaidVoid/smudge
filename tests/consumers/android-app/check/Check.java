package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.RenderNode;
import android.os.Build;
import android.os.Bundle;
import android.os.Debug;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.ParcelFileDescriptor.AutoCloseInputStream;
import android.os.SystemClock;
import android.provider.Settings;
import android.util.DisplayMetrics;
import android.util.Log;
import android.view.Display;
import android.view.FrameMetrics;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewGroup.LayoutParams;
import android.view.Window.OnFrameMetricsAvailableListener;
import android.view.WindowManager;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.Arrays;
import java.util.Locale;
import java.util.Scanner;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Compares what the app shows with the shapes that its {@code src/lib.rs} places, after its start,
 * in the background and back, turned, behind another activity, in two activities at once, behind
 * each other and beside each other, in one that Android made anew, and closed and opened. With the
 * argument {@code pixels} it compares pages of cells with the CPU renderer instead, for which
 * {@code src/pixels.rs} is the app's side. With the argument {@code scroll} it measures a list that
 * scrolls for that many seconds, of cards with the argument {@code cards} and of text without. It
 * runs in the app's process.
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

    /** The activity that Android created last. */
    private volatile Activity newest;

    private String failure;
    private int count;

    /** How far a press moves the count. */
    private static final int PRESS = 20;

    /** How many points of the current step had the wrong color. */
    private int wrong;

    /** Whether to compare pages of cells. */
    private boolean pixels;

    /** For how many seconds to scroll and measure, or 0 to check something else. */
    private int seconds;

    private boolean cards;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        pixels = arguments.containsKey("pixels");
        cards = arguments.containsKey("cards");
        seconds = Integer.parseInt(arguments.getString("scroll", "0"));
        start();
    }

    @Override
    public void onStart() {
        super.onStart();
        Bundle result = new Bundle();
        try {
            if (pixels) {
                inside(this::cells);
            } else if (seconds > 0) {
                inside(this::scroll);
            } else {
                steps();
            }
        } catch (Exception error) {
            failure = "stopped by " + error;
        }
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private Intent launch() {
        return getTargetContext()
                .getPackageManager()
                .getLaunchIntentForPackage(getTargetContext().getPackageName());
    }

    /** The directory through which this check and the app talk. */
    private File folder;

    /** Something to do while the app shows what this check asks for. */
    private interface Work {
        void run() throws Exception;
    }

    /**
     * Opens the app in the mode that follows this check, with the screen kept on, and leaves that
     * mode at the end.
     */
    private void inside(Work work) throws Exception {
        folder = new File(getTargetContext().getFilesDir(), "pixels");
        empty();
        Files.createDirectories(folder.toPath());
        try {
            activity = startActivitySync(launch());
            int awake = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON;
            runOnMainSync(() -> activity.getWindow().addFlags(awake));
            Screen.await("the focus", () -> activity.hasWindowFocus());
            work.run();
        } finally {
            empty();
        }
    }

    /**
     * Compares every page, then the first one again as it was recorded before many others, and at
     * last the first one in a new activity.
     */
    private void cells() throws Exception {
        View view = view();
        RenderNode first = new RenderNode("first page");
        first.setPosition(0, 0, view.getWidth(), view.getHeight());
        for (int page = 0; ; page++) {
            ask(String.valueOf(page));
            if (page == 0) {
                runOnMainSync(
                        () -> {
                            view.draw(first.beginRecording());
                            first.endRecording();
                        });
            }
            objects(page);
            if (!compareCells("")) {
                break;
            }
        }
        ask("letters");
        View cover =
                new View(activity) {
                    @Override
                    protected void onDraw(Canvas canvas) {
                        canvas.drawColor(Color.WHITE);
                        canvas.drawRenderNode(first);
                    }
                };
        LayoutParams whole = new LayoutParams(view.getWidth(), view.getHeight());
        runOnMainSync(() -> activity.addContentView(cover, whole));
        compareCells("kept, ");
        replace(activity::recreate);
        Screen.await(
                "the size of the new view",
                () -> activity.hasWindowFocus() && view().getHeight() == cover.getHeight());
        ask("0");
        compareCells("recreated, ");
    }

    /** Counts the objects that drawing the same picture again creates. */
    @SuppressWarnings("deprecation")
    private void objects(int page) {
        View view = view();
        RenderNode node = new RenderNode("count");
        node.setPosition(0, 0, view.getWidth(), view.getHeight());
        AtomicInteger count = new AtomicInteger();
        runOnMainSync(
                () -> {
                    Canvas canvas = node.beginRecording();
                    view.draw(canvas);
                    Debug.startAllocCounting();
                    Debug.resetThreadAllocCount();
                    view.draw(canvas);
                    count.set(Debug.getThreadAllocCount());
                    Debug.stopAllocCounting();
                    node.endRecording();
                });
        expect(count.get() == 0, "drawing page " + page + " again makes " + count + " objects");
    }

    /** The nanoseconds of one step in the counts of {@link Frames}, and the number of steps. */
    private static final int STEP = 20_000;

    private static final int STEPS = 5000;

    /** Counts the frames of a scroll in memory that does not grow with them. */
    private static final class Frames {
        /** How many frames took how many steps on the UI thread, the render thread and in all. */
        final int[][] times = new int[3][STEPS];

        int frames;

        /** The refreshes between two frames that no frame was made for. */
        long missed;

        private long last;

        /** Takes a frame, and how many before it were not reported. */
        synchronized void add(FrameMetrics metrics, int unreported, float refresh) {
            long due = metrics.getMetric(FrameMetrics.INTENDED_VSYNC_TIMESTAMP);
            if (frames > 0) {
                missed += Math.max(0, Math.round((due - last) / refresh) - 1 - unreported);
            }
            last = due;
            frames += 1 + unreported;
            count(
                    0,
                    metrics.getMetric(FrameMetrics.INPUT_HANDLING_DURATION)
                            + metrics.getMetric(FrameMetrics.ANIMATION_DURATION)
                            + metrics.getMetric(FrameMetrics.LAYOUT_MEASURE_DURATION)
                            + metrics.getMetric(FrameMetrics.DRAW_DURATION));
            count(
                    1,
                    metrics.getMetric(FrameMetrics.SYNC_DURATION)
                            + metrics.getMetric(FrameMetrics.COMMAND_ISSUE_DURATION)
                            + metrics.getMetric(FrameMetrics.SWAP_BUFFERS_DURATION));
            count(2, metrics.getMetric(FrameMetrics.TOTAL_DURATION));
        }

        private void count(int part, long time) {
            times[part][(int) Math.min(time / STEP, STEPS - 1)]++;
        }

        /** Describes the time that this many percent of the frames stay within. */
        synchronized String share(int part, int percent) {
            int left = Arrays.stream(times[part]).sum() * percent / 100;
            int step = 0;
            while (step < STEPS - 1 && left >= times[part][step]) {
                left -= times[part][step++];
            }
            double limit = (step + 1) * STEP / 1e6;
            return String.format(Locale.ROOT, "%d%% within %.2f ms ", percent, limit);
        }

        synchronized int count() {
            return frames;
        }

        synchronized String total() {
            long expected = frames + missed;
            double share = 100.0 * missed / Math.max(expected, 1);
            return String.format(
                    Locale.ROOT,
                    "%d refreshes, of which %d (%.2f%%) got no new frame",
                    expected,
                    missed,
                    share);
        }
    }

    /**
     * Lets the app scroll. The memory at the end may be 5 MB above the memory after a fifth of the
     * time. The times of the frames are logged without a limit.
     */
    private void scroll() throws Exception {
        Frames frames = new Frames();
        ask(cards ? "cards" : "rows");
        Display display = view().getDisplay();
        OnFrameMetricsAvailableListener listener =
                (window, metrics, unreported) ->
                        frames.add(metrics, unreported, 1e9f / display.getRefreshRate());
        HandlerThread thread = new HandlerThread("frame times");
        thread.start();
        Handler handler = new Handler(thread.getLooper());
        activity.getWindow().addOnFrameMetricsAvailableListener(listener, handler);
        SystemClock.sleep(seconds * 200L);
        int early = memory();
        int late = early;
        for (int fifth = 2; fifth <= 5; fifth++) {
            SystemClock.sleep(seconds * 200L);
            late = memory();
        }
        activity.getWindow().removeOnFrameMetricsAvailableListener(listener);
        thread.quitSafely();
        expect(late - early <= 5 * 1024, "the memory went from " + early + " to " + late + " KiB");
        expect(frames.count() > 0, frames.total());
        String[] names = {"UI thread", "render thread", "whole frame"};
        for (int part = 0; part < names.length; part++) {
            String shares = frames.share(part, 50) + frames.share(part, 95) + frames.share(part, 99);
            Log.i(TAG, names[part] + ": " + shares);
        }
    }

    /** Logs and returns the memory of the process in KiB, with what it shares counted in parts. */
    private static int memory() {
        Debug.MemoryInfo info = new Debug.MemoryInfo();
        Debug.getMemoryInfo(info);
        StringBuilder parts = new StringBuilder("memory");
        info.getMemoryStats()
                .forEach((name, size) -> parts.append(' ').append(name).append(' ').append(size));
        Log.i(TAG, parts.toString().replace("summary.", ""));
        return info.getTotalPss();
    }

    private void empty() throws IOException {
        File[] files = folder.listFiles();
        if (files != null) {
            for (File file : files) {
                Files.delete(file.toPath());
            }
            Files.delete(folder.toPath());
        }
    }

    /** Whether this is the emulator of Android 16, which draws free paths without soft edges. */
    private static final boolean JAGGED =
            Build.VERSION.SDK_INT == 36 && Build.HARDWARE.equals("ranchu");

    /** Asks the app for a page or for the letters, and waits until it shows them. */
    private void ask(String what) throws Exception {
        View view = view();
        String size = " " + view.getWidth() + " " + view.getHeight() + " " + density();
        size += JAGGED ? " jagged" : "";
        write("ask", (what + size).getBytes(StandardCharsets.UTF_8));
        read("ready");
        waitForIdleSync();
        SystemClock.sleep(700);
    }

    /** Lets the app compare the window with its page, and returns whether another page follows. */
    private boolean compareCells(String prefix) throws Exception {
        waitForIdleSync();
        SystemClock.sleep(300);
        Bitmap shown = Screen.copy(activity);
        ByteBuffer bytes = ByteBuffer.allocate(shown.getByteCount());
        shown.copyPixelsToBuffer(bytes);
        write("shown", bytes.array());
        String[] lines = read("result").split("\n");
        for (int line = 0; line < lines.length - 1; line++) {
            boolean same = lines[line].startsWith("ok ");
            expect(same, prefix + lines[line].substring(lines[line].indexOf(' ') + 1));
        }
        return lines[lines.length - 1].equals("more");
    }

    private void write(String name, byte[] bytes) throws IOException {
        File part = new File(folder, name + ".part");
        Files.write(part.toPath(), bytes);
        if (!part.renameTo(new File(folder, name))) {
            throw new IOException("cannot write " + name);
        }
    }

    /** Waits for a file of the app, and returns its text. */
    private String read(String name) throws Exception {
        File file = new File(folder, name);
        Screen.await("the app's " + name, file::exists);
        String text = new String(Files.readAllBytes(file.toPath()), StandardCharsets.UTF_8);
        Files.delete(file.toPath());
        return text;
    }

    private void steps() throws Exception {
        Intent open = launch();
        activity = startActivitySync(open);
        compare("started");
        SystemClock.sleep(3000);
        compare("three seconds later");

        leave();
        SystemClock.sleep(3000);
        getTargetContext().startActivity(open);
        Screen.await("the return", () -> activity.hasWindowFocus());
        compare("returned from the background");

        turn(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE, true);
        compare("turned to landscape");
        turn(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, false);
        compare("turned to portrait");

        runOnMainSync(() -> activity.startActivity(new Intent(Settings.ACTION_SETTINGS)));
        Screen.await("the other activity", () -> !activity.hasWindowFocus());
        SystemClock.sleep(3000);
        getTargetContext().startActivity(open.setFlags(CLEAR_TOP));
        Screen.await("the end of the other activity", () -> activity.hasWindowFocus());
        compare("uncovered");

        firstDrawingAfterASize();
        firstDrawingAfterADensity();
        expect(!activity.isDestroyed(), "the activity is still the first one");

        two(open);
        beside(open.setFlags(CLEAR_TOP));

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
        Screen.await("the background", () -> !activity.hasWindowFocus());
    }

    /**
     * Opens a second activity, which leaves the first one without its memory, and goes back to the
     * first one, which shows the app again.
     */
    private void two(Intent open) throws Exception {
        Activity first = activity;
        View old = view();
        leave();
        int flags = Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_MULTIPLE_TASK;
        activity = startActivitySync(open.setFlags(flags));
        Activity second = activity;
        compare("in a second activity");
        turn(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE, true);
        runOnMainSync(() -> expect(blank(old), "the hidden view kept no picture"));
        turn(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, false);

        Intent cover = new Intent().setClassName(getContext(), "android.app.Activity");
        runOnMainSync(() -> first.startActivityForResult(cover, 1));
        Screen.await("what covers the first activity", () -> !second.hasWindowFocus());
        SystemClock.sleep(1500);
        runOnMainSync(() -> first.finishActivity(1));
        Screen.await("the first activity", first::hasWindowFocus);
        activity = first;
        compare("back in the first activity");
        turn(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE, true);
        compare("the first activity turned to landscape");
        turn(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, false);
        runOnMainSync(second::finish);
        Screen.await("the end of the second activity", second::isDestroyed);
        compare("the first activity alone");
    }

    /**
     * Opens two activities beside each other. The app shows in the one that the person touched
     * last, and in the other one when that one ends.
     */
    private void beside(Intent open) throws Exception {
        Activity alone = activity;
        String start = "am start -f 0x18000000 -n " + open.getComponent().flattenToString();
        boolean modes = Build.VERSION.SDK_INT < Build.VERSION_CODES.S;
        leave();
        replace(() -> shell(start + (modes ? " --windowingMode 3" : "")));
        Activity one = activity;
        SystemClock.sleep(3000);
        shell("input keyevent KEYCODE_HOME");
        SystemClock.sleep(2000);
        replace(() -> shell(start + (modes ? " --windowingMode 4" : "")));
        Activity other = activity;
        SystemClock.sleep(3000);
        if (!modes) {
            shell(SPLIT + one.getTaskId() + " 1");
        }
        Screen.await(
                "two activities beside each other",
                () -> one.isInMultiWindowMode() && other.isInMultiWindowMode());
        SystemClock.sleep(3000);
        touch(other, one);
        showsIn(other, one, "the one that opened last");
        touch(one, other);
        showsIn(one, other, "the older one after a touch");
        touch(other, one);
        showsIn(other, one, "the other one after a touch");
        runOnMainSync(other::finish);
        Screen.await("the end of the other one", other::isDestroyed);
        expect(goesOn(one), "the app goes on in the one that is left");
        runOnMainSync(one::finish);
        Screen.await("the end of the older one", one::isDestroyed);
        SystemClock.sleep(2000);
        getTargetContext().startActivity(open);
        Screen.await("the first activity", alone::hasWindowFocus);
        activity = alone;
        compare("the first activity after the two");
    }

    /** Puts a task beside the one on the screen. Its number and the side follow. */
    private static final String SPLIT =
            "dumpsys activity service SystemUIService WMShell splitscreen moveToSideStage ";

    private void showsIn(Activity shown, Activity still, String which) throws Exception {
        expect(goesOn(shown), "the app shows in " + which);
        expect(!goesOn(still), "the app shows in no other than " + which);
    }

    private boolean goesOn(Activity seen) throws Exception {
        int before = bar(Screen.copy(seen));
        SystemClock.sleep(2500);
        return bar(Screen.copy(seen)) > before;
    }

    /** Touches one of two activities, which presses what is there whichever showed the app. */
    private void touch(Activity touched, Activity beside) throws Exception {
        int before = Math.max(bar(Screen.copy(touched)), bar(Screen.copy(beside)));
        View view = touched.getWindow().getDecorView();
        int[] at = new int[2];
        view.getLocationOnScreen(at);
        shell("input tap " + (at[0] + view.getWidth() / 2) + " " + (at[1] + view.getHeight() / 2));
        SystemClock.sleep(1500);
        int after = bar(Screen.copy(touched));
        expect(after >= before + PRESS, "a touch presses: from " + before + " to " + after);
    }

    private void shell(String command) {
        try (InputStream said =
                new AutoCloseInputStream(getUiAutomation().executeShellCommand(command))) {
            Scanner all = new Scanner(said, "UTF-8").useDelimiter("\\A");
            Log.i(TAG, command + ": " + (all.hasNext() ? all.next().trim() : "done"));
        } catch (IOException error) {
            throw new IllegalStateException(command, error);
        }
    }

    /** Runs {@code change} on the UI thread, and takes over the activity that it leads to. */
    private void replace(Runnable change) {
        Activity old = newest;
        runOnMainSync(change);
        Screen.await("another activity", () -> newest != old);
        activity = newest;
    }

    @Override
    public void callActivityOnCreate(Activity created, Bundle state) {
        super.callActivityOnCreate(created, state);
        newest = created;
    }

    private static final int CLEAR_TOP =
            Intent.FLAG_ACTIVITY_NEW_TASK
                    | Intent.FLAG_ACTIVITY_CLEAR_TOP
                    | Intent.FLAG_ACTIVITY_SINGLE_TOP;

    private void turn(int orientation, boolean wide) throws Exception {
        activity.setRequestedOrientation(orientation);
        View view = view();
        Screen.await("a turn", () -> view.getWidth() > view.getHeight() == wide);
        SystemClock.sleep(1500);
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
        Bitmap shown = Screen.copy(activity);
        colors(step, shown);
        int now = bar(shown);
        expect(now >= count, step + ": the count went from " + count + " to " + now);
        long end = SystemClock.uptimeMillis() + 5000;
        for (count = now; count <= now && SystemClock.uptimeMillis() < end; ) {
            SystemClock.sleep(100);
            count = bar(Screen.copy(activity));
        }
        expect(count > now, step + ": the count goes on to " + count);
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

    /** Returns whether a view draws nothing in its middle. */
    private static boolean blank(View view) {
        Bitmap drawn =
                Bitmap.createBitmap(view.getWidth(), view.getHeight(), Bitmap.Config.ARGB_8888);
        view.draw(new Canvas(drawn));
        return drawn.getPixel(view.getWidth() / 2, view.getHeight() / 2) == 0;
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

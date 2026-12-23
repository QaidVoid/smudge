package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorFilter;
import android.graphics.Paint;
import android.graphics.PixelFormat;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Looper;
import android.os.SystemClock;
import android.system.Os;
import android.util.Log;
import android.view.Display;
import android.view.FrameMetrics;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.PixelCopy;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window.OnFrameMetricsAvailableListener;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Locale;
import java.util.TreeSet;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Flings a list whose rows hold views of Android beside a mark that the app draws. The argument
 * {@code scene} is one of these:
 *
 * <ul>
 *   <li>{@code step} compares every picture that the app draws with where its views are, and copies
 *       of the window with both. It reads private fields of the library, so it needs a debug build.
 *   <li>{@code surfaces} does the same with views that have a surface of their own, and measures on
 *       the screen how far these are behind.
 *   <li>{@code tenth} has a view in every tenth row and counts the refreshes that a fling misses.
 * </ul>
 *
 * The argument {@code seconds} is the time to fling for.
 */
public final class Step extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final int EVEN = 0xff3060f0;
    private static final int ODD = 0xfff0a030;
    private static final int CYAN = 0xff10c0c0;

    /** Logical pixels from the left that show the marks and the views. */
    private static final int IN_MARK = 30;

    private static final int IN_VIEW = 100;

    /** The edges of the area that scrolls. */
    private static final int TOP = 100;

    private static final int BOTTOM = 600;

    /** The size of the square whose color is the number of the picture, in pixels. */
    private static final int NUMBER = 8;

    private String scene;
    private int seconds;
    private UiAutomation system;
    private Activity activity;
    private ViewGroup app;
    private float density;
    private boolean passed = true;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        scene = arguments.getString("scene");
        seconds = Integer.parseInt(arguments.getString("seconds"));
        start();
    }

    @Override
    public void onStart() {
        super.onStart();
        try {
            system = getUiAutomation();
            Os.setenv("SMUDGE_SCENE", scene, true);
            String name = getTargetContext().getPackageName();
            Intent open = getTargetContext().getPackageManager().getLaunchIntentForPackage(name);
            activity = startActivitySync(open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
            Screen.await("the focus", activity::hasWindowFocus);
            density = activity.getResources().getDisplayMetrics().density;
            SystemClock.sleep(3000);
            if (scene.equals("tenth")) {
                misses();
            } else {
                steps(scene.equals("surfaces"));
            }
        } catch (Exception error) {
            Log.i(TAG, "stopped", error);
            passed = false;
        }
        Bundle result = new Bundle();
        result.putString("result", passed ? "PASSED" : "FAILED");
        finish(passed ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private void steps(boolean surfaces) throws Exception {
        app = Hosted.find(activity.getWindow().getDecorView());
        Watch watch = new Watch();
        watch.setBounds(0, 0, app.getWidth(), app.getHeight());
        runOnMainSync(() -> app.getOverlay().add(watch));
        SystemClock.sleep(500);
        Thread finger = new Thread(() -> fling(new ArrayList<>()), "finger");
        finger.start();
        Copies copies = new Copies();
        while (finger.isAlive()) {
            if (surfaces) {
                copies.look(system.takeScreenshot());
            } else {
                copies.look(copy());
            }
        }
        finger.join();
        SystemClock.sleep(500);
        runOnMainSync(() -> app.getOverlay().remove(watch));
        List<Picture> pictures = watch.pictures;
        long moved = pictures.stream().filter(picture -> picture.moved).count();
        long wrong = pictures.stream().filter(picture -> picture.off != 0).count();
        int most = pictures.stream().mapToInt(picture -> picture.off).max().orElse(0);
        float rounding = 0;
        for (Picture picture : pictures) {
            rounding = Math.max(rounding, picture.rounding);
        }
        check(
                wrong + " of " + pictures.size() + " pictures have a view elsewhere, at most by "
                        + most + " pixels, and " + moved + " of them moved",
                wrong == 0 && moved > 100);
        check(
                "a view is at most " + rounding + " pixels from the exact place of its row",
                rounding < 1);
        if (surfaces) {
            copies.tellSurfaces(pictures);
        } else {
            copies.compare(pictures);
        }
    }

    /** Copies the left part of the window, which has the number, the marks and the views. */
    private Bitmap copy() {
        int[] at = new int[2];
        app.getLocationInWindow(at);
        int width = Math.round((IN_VIEW + 10) * density);
        Rect part = new Rect(at[0], at[1], at[0] + width, at[1] + app.getHeight());
        Bitmap shown =
                Bitmap.createBitmap(part.width(), part.height(), Bitmap.Config.ARGB_8888);
        AtomicInteger answer = new AtomicInteger(-1);
        PixelCopy.request(
                activity.getWindow(),
                part,
                shown,
                answer::set,
                new Handler(Looper.getMainLooper()));
        while (answer.get() == -1) {
            SystemClock.sleep(1);
        }
        return answer.get() == PixelCopy.SUCCESS ? shown : null;
    }

    /** Flings the list up and down in turn, and notes when the finger left it. */
    private void fling(List<Long> lifted) {
        long end = SystemClock.uptimeMillis() + 1000L * seconds;
        for (int fling = 0;
                SystemClock.uptimeMillis() < end && activity.hasWindowFocus();
                fling++) {
            boolean up = fling / 3 % 2 == 0;
            long down = SystemClock.uptimeMillis();
            for (int step = 0; step <= 10; step++) {
                int action = step == 0 ? MotionEvent.ACTION_DOWN : MotionEvent.ACTION_MOVE;
                send(down, action, up ? 550 - 40 * step : 150 + 40 * step);
                SystemClock.sleep(8);
            }
            send(down, MotionEvent.ACTION_UP, up ? 150 : 550);
            lifted.add(System.nanoTime());
            SystemClock.sleep(1000);
        }
    }

    private void send(long down, int action, float y) {
        MotionEvent event =
                MotionEvent.obtain(
                        down,
                        SystemClock.uptimeMillis(),
                        action,
                        IN_MARK * density,
                        y * density,
                        0);
        event.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        system.injectInputEvent(event, false);
        event.recycle();
    }

    /** At most one of a hundred refreshes comes without a new frame while the list flies. */
    private void misses() throws Exception {
        Display display = activity.getWindow().getDecorView().getDisplay();
        TreeSet<Long> refreshes = new TreeSet<>();
        AtomicInteger lost = new AtomicInteger();
        OnFrameMetricsAvailableListener listener =
                (window, metrics, dropped) -> {
                    synchronized (refreshes) {
                        refreshes.add(metrics.getMetric(FrameMetrics.INTENDED_VSYNC_TIMESTAMP));
                    }
                    lost.addAndGet(dropped);
                };
        HandlerThread thread = new HandlerThread("frame times");
        thread.start();
        activity.getWindow()
                .addOnFrameMetricsAvailableListener(listener, new Handler(thread.getLooper()));
        List<Long> lifted = new ArrayList<>();
        Thread finger = new Thread(() -> fling(lifted), "finger");
        finger.start();
        float slowest = Float.MAX_VALUE;
        while (finger.isAlive()) {
            SystemClock.sleep(200);
            slowest = Math.min(slowest, display.getRefreshRate());
        }
        finger.join();
        activity.getWindow().removeOnFrameMetricsAvailableListener(listener);
        thread.quitSafely();
        thread.join();
        double refresh = 1e9 / display.getRefreshRate();
        long frames = 0;
        long expected = 0;
        for (long up : lifted) {
            List<Long> flight =
                    new ArrayList<>(refreshes.subSet(up + 50_000_000L, up + 650_000_000L));
            if (flight.size() > 1) {
                long time = flight.get(flight.size() - 1) - flight.get(0);
                expected += Math.round(time / refresh) + 1;
                frames += flight.size();
            }
        }
        double share = 100.0 * (expected - frames) / Math.max(1, expected);
        String text =
                "%d flings at %.1f Hz: %d of %d refreshes without a new frame (%.2f%%), %d reports"
                        + " lost";
        check(
                String.format(
                        Locale.ROOT,
                        text,
                        lifted.size(),
                        slowest,
                        expected - frames,
                        expected,
                        share,
                        lost.get()),
                activity.hasWindowFocus()
                        && expected > 0.5e9 / refresh * lifted.size()
                        && !lifted.isEmpty()
                        && share <= 1
                        && lost.get() == 0
                        && slowest > Pace.fastest(display) - 1);
    }

    private void check(String what, boolean good) {
        Log.i(TAG, (good ? "ok " : "FAILED ") + what);
        passed &= good;
    }

    /** Does what the library does to an edge of a view, so half a pixel goes up. */
    private static int whole(float edge) {
        float moved = edge + 0.01f;
        return moved < 0 ? -Math.round(-moved) : Math.round(moved);
    }

    /** What one picture has: the edges of the marks as the app draws them, and of the views. */
    private static final class Picture {
        float[] marks;
        int[] views;
        int[] colors;

        /** Whether it differs from the one before. */
        boolean moved;

        /** How far the view is off that is off the most. */
        int off;

        /** The largest distance between an edge of a mark and of its view. */
        float rounding;

        /** Returns the row at a line of pixels by the edges of the views, or -1. */
        int viewAt(int y) {
            for (int row = 0; 2 * row < views.length; row++) {
                if (y >= views[2 * row] && y < views[2 * row + 1]) {
                    return row;
                }
            }
            return -1;
        }

        /** The same by where the marks say that the views belong. */
        int placeAt(int y) {
            for (int row = 0; row < colors.length; row++) {
                if (y >= whole(marks[2 * row]) && y < whole(marks[2 * row + 1])) {
                    return row;
                }
            }
            return -1;
        }
    }

    /** Keeps the edges of the marks in a picture, and draws nothing. */
    private static final class Marks extends Canvas {
        final List<float[]> found = new ArrayList<>();
        final List<Integer> colors = new ArrayList<>();

        Marks() {
            super(Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888));
        }

        @Override
        public void drawRect(float left, float top, float right, float bottom, Paint paint) {
            int color = paint.getColor();
            if (color == EVEN || color == ODD) {
                found.add(new float[] {top, bottom});
                colors.add(color);
            }
        }
    }

    /**
     * Runs after each picture of the app, in the same frame. It gives the picture a number, which a
     * copy of the window shows, and compares the views with the marks that the picture draws.
     */
    private final class Watch extends Drawable {
        final List<Picture> pictures = new ArrayList<>();
        private final Paint paint = new Paint();
        private final Field replay;
        private final Method run;

        Watch() throws Exception {
            replay = app.getClass().getDeclaredField("replay");
            replay.setAccessible(true);
            run = replay.getType().getDeclaredMethod("run", app.getClass(), Canvas.class);
            run.setAccessible(true);
        }

        @Override
        public void draw(Canvas canvas) {
            Marks marks = new Marks();
            try {
                run.invoke(replay.get(app), null, marks);
            } catch (ReflectiveOperationException error) {
                throw new IllegalStateException(error);
            }
            Picture picture = new Picture();
            int rows = marks.found.size();
            picture.marks = new float[2 * rows];
            picture.colors = new int[rows];
            Integer[] order = new Integer[rows];
            Arrays.setAll(order, at -> at);
            Arrays.sort(
                    order,
                    (a, b) -> Float.compare(marks.found.get(a)[0], marks.found.get(b)[0]));
            for (int row = 0; row < rows; row++) {
                System.arraycopy(marks.found.get(order[row]), 0, picture.marks, 2 * row, 2);
                picture.colors[row] = marks.colors.get(order[row]);
            }
            List<View> shown = new ArrayList<>();
            for (int at = 0; at < app.getChildCount(); at++) {
                if (app.getChildAt(at).getVisibility() == View.VISIBLE) {
                    shown.add(app.getChildAt(at));
                }
            }
            shown.sort((a, b) -> Integer.compare(a.getTop(), b.getTop()));
            picture.views = new int[2 * shown.size()];
            for (int row = 0; row < shown.size(); row++) {
                picture.views[2 * row] = Math.round(shown.get(row).getY());
                picture.views[2 * row + 1] =
                        picture.views[2 * row] + shown.get(row).getHeight();
            }
            if (picture.views.length != picture.marks.length) {
                picture.off = Integer.MAX_VALUE;
            } else {
                for (int edge = 0; edge < picture.marks.length; edge++) {
                    float exact = picture.marks[edge];
                    int view = picture.views[edge];
                    picture.off = Math.max(picture.off, Math.abs(view - whole(exact)));
                    picture.rounding = Math.max(picture.rounding, Math.abs(view - exact));
                }
            }
            Picture last = pictures.isEmpty() ? picture : pictures.get(pictures.size() - 1);
            picture.moved = !Arrays.equals(last.marks, picture.marks);
            pictures.add(picture);
            paint.setColor(Color.BLACK | pictures.size());
            float top = (TOP - 20) * density;
            canvas.drawRect(0, top, NUMBER, top + NUMBER, paint);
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

    /** The columns of the copies, each kept once by the number of its picture. */
    private final class Copies {
        private final List<Integer> numbers = new ArrayList<>();
        private final List<int[]> marks = new ArrayList<>();
        private final List<int[]> views = new ArrayList<>();

        void look(Bitmap shown) {
            if (shown == null) {
                return;
            }
            Bitmap copy = shown.copy(Bitmap.Config.ARGB_8888, false);
            int y = Math.round((TOP - 20) * density) + NUMBER / 2;
            int number = copy.getPixel(NUMBER / 2, y) & 0xffffff;
            if (numbers.contains(number)) {
                return;
            }
            numbers.add(number);
            marks.add(column(copy, IN_MARK));
            views.add(column(copy, IN_VIEW));
        }

        private int[] column(Bitmap shown, int x) {
            int[] column = new int[shown.getHeight()];
            shown.getPixels(column, 0, 1, Math.round(x * density), 0, 1, column.length);
            return column;
        }

        private int first() {
            return (int) Math.ceil(TOP * density) + 1;
        }

        private int end(int[] column) {
            return Math.min(column.length, (int) (BOTTOM * density)) - 1;
        }

        /**
         * The pixels show the marks and the views where the watch says that they are. A line of
         * pixels that an edge of a mark cuts has a mixture of colors, so it is left out there.
         */
        void compare(List<Picture> pictures) {
            int unknown = 0;
            int moved = 0;
            int apart = 0;
            int marksWrong = 0;
            int viewsWrong = 0;
            for (int at = 0; at < numbers.size(); at++) {
                int number = numbers.get(at);
                if (number < 1 || number > pictures.size()) {
                    unknown++;
                    continue;
                }
                Picture picture = pictures.get(number - 1);
                moved += picture.moved ? 1 : 0;
                int[] mark = marks.get(at);
                int[] view = views.get(at);
                boolean markWrong = false;
                int lines = 0;
                boolean viewWrong = false;
                for (int y = first(); y < end(view); y++) {
                    int place = picture.placeAt(y);
                    int row = picture.viewAt(y);
                    lines += place < 0 || !Hosted.near(view[y], picture.colors[place]) ? 1 : 0;
                    viewWrong |= row < 0 || !Hosted.near(view[y], picture.colors[row]);
                    markWrong |=
                            place >= 0
                                    && y >= picture.marks[2 * place]
                                    && y + 1 <= picture.marks[2 * place + 1]
                                    && !Hosted.near(mark[y], picture.colors[place]);
                }
                apart += lines > 0 ? 1 : 0;
                viewsWrong += viewWrong ? 1 : 0;
                marksWrong += markWrong ? 1 : 0;
            }
            String all = " of " + numbers.size() + " copied pictures";
            check(
                    moved + all + " moved, of " + pictures.size() + " drawn, " + unknown
                            + " have no number",
                    moved > 20 && unknown == 0);
            check(apart + all + " have a line of pixels in the wrong color", apart == 0);
            check(
                    viewsWrong + all + " show a view elsewhere than the watch says, and "
                            + marksWrong + " a mark",
                    viewsWrong + marksWrong == 0);
        }

        /**
         * Logs how many lines of pixels the surfaces leave open in the views that are wholly in
         * sight, which is how far a surface is behind. One comes some time after its view, so those
         * that do not show at all are counted alone.
         */
        void tellSurfaces(List<Picture> pictures) {
            int moved = 0;
            int absent = 0;
            List<Integer> open = new ArrayList<>();
            for (int at = 0; at < numbers.size(); at++) {
                int number = numbers.get(at);
                if (number < 1 || number > pictures.size() || !pictures.get(number - 1).moved) {
                    continue;
                }
                Picture picture = pictures.get(number - 1);
                moved++;
                int[] view = views.get(at);
                for (int row = 0; 2 * row < picture.views.length; row++) {
                    int from = picture.views[2 * row];
                    int to = picture.views[2 * row + 1];
                    if (from < first() || to > end(view)) {
                        continue;
                    }
                    int lines = 0;
                    for (int y = from; y < to; y++) {
                        lines += Hosted.near(view[y], CYAN) ? 0 : 1;
                    }
                    if (lines == to - from) {
                        absent++;
                    } else {
                        open.add(lines);
                    }
                }
            }
            open.sort(null);
            check(moved + " pictures of the screen moved", moved > 5 && !open.isEmpty());
            if (!open.isEmpty()) {
                long late = open.stream().filter(lines -> lines > 1).count();
                Log.i(
                        TAG,
                        "of " + open.size() + " surfaces " + late + " are more than a pixel behind"
                                + " their view, one of ten by at least "
                                + open.get(open.size() * 9 / 10) + " and the worst by "
                                + open.get(open.size() - 1) + ", and " + absent
                                + " more do not show yet");
            }
        }
    }
}

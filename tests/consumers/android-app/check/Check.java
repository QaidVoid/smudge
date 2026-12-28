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
import android.os.Process;
import android.os.SystemClock;
import android.provider.Settings;
import android.util.DisplayMetrics;
import android.util.Log;
import android.view.Display;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.PointerIcon;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewGroup.LayoutParams;
import android.view.Window.OnFrameMetricsAvailableListener;
import android.view.WindowManager;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.lang.reflect.Constructor;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.ByteBuffer;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Map;
import java.util.Scanner;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;

/**
 * Compares what the app shows with the shapes that its {@code src/lib.rs} places, after its start,
 * in the background and back, turned, behind another activity, in two activities at once, behind
 * each other and beside each other, in one that Android made anew, and closed and opened. On an
 * emulator the system also takes a finger away for its back gesture. With the argument
 * {@code pixels} it compares pages of cells with the CPU renderer instead, for which
 * {@code src/pixels.rs} is the app's side. A page with a cell that differs stays as two
 * pictures in the app's folder {@code pictures}. With the argument {@code scroll} it measures a list that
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

    /** Where a picture says how many floats it has and where its commands end. */
    private static final int FLOATS = 1;

    private static final int BITMAPS = 6;

    /** The change that lets a kept part go. */
    private static final int DROP = 8;

    private Activity activity;

    /** The activity that Android created last. */
    private volatile Activity newest;

    /** The same for each task, by its number. */
    private final Map<Integer, Activity> made = new ConcurrentHashMap<>();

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
        } finally {
            shell("settings delete secure font_weight_adjustment");
        }
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private Intent launch() {
        return getTargetContext()
                .getPackageManager()
                .getLaunchIntentForPackage(getTargetContext().getPackageName());
    }

    private Folder folder;

    /** Something to do while the app shows what this check asks for. */
    private interface Work {
        void run() throws Exception;
    }

    /**
     * Opens the app in the mode that follows this check, with the screen kept on, and leaves that
     * mode at the end.
     */
    private void inside(Work work) throws Exception {
        folder = new Folder(getTargetContext());
        folder.open();
        try {
            activity = startActivitySync(launch());
            int awake = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON;
            runOnMainSync(() -> activity.getWindow().addFlags(awake));
            Screen.await("the focus", () -> activity.hasWindowFocus());
            work.run();
        } finally {
            folder.close();
        }
    }

    /**
     * Compares every page, drawn for the first time, from the parts that Java keeps, and from the
     * same parts after a scroll. Then it compares the first one again as it was recorded before many
     * others, and at last the first one in a new activity.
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
            boolean more = compareCells("");
            ask("again");
            objects(page);
            compareCells("again, ");
            ask("moved");
            compareCells("moved, ");
            if (!more) {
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

    /**
     * Scrolls a list of the app with a finger. The memory at the end may be 5 MB above the memory
     * after a fifth of the time. Cards that come into view use the objects of others that left it, so
     * the main thread may make few new ones. The times of the frames are logged without a limit.
     */
    @SuppressWarnings("deprecation")
    private void scroll() throws Exception {
        Frames frames = new Frames();
        ask(cards ? "cards" : "rows");
        Display display = view().getDisplay();
        OnFrameMetricsAvailableListener listener =
                (window, metrics, unreported) -> frames.add(metrics, unreported);
        HandlerThread thread = new HandlerThread("frame times");
        thread.start();
        Handler handler = new Handler(thread.getLooper());
        activity.getWindow().addOnFrameMetricsAvailableListener(listener, handler);
        View view = view();
        float speed = 1000 * density();
        float way = (cards ? 20_000 : 220_000) * density();
        Finger finger =
                new Finger(
                        this, activity, view.getWidth() / 2f, view.getHeight() * 0.8f, speed, way);
        finger.start();
        SystemClock.sleep(seconds * 200L);
        int early = memory();
        int late = early;
        runOnMainSync(
                () -> {
                    Debug.startAllocCounting();
                    Debug.resetThreadAllocCount();
                    Debug.resetThreadAllocSize();
                });
        for (int fifth = 2; fifth <= 5; fifth++) {
            SystemClock.sleep(seconds * 200L);
            late = memory();
        }
        int[] made = new int[2];
        runOnMainSync(
                () -> {
                    made[0] = Debug.getThreadAllocCount();
                    made[1] = Debug.getThreadAllocSize();
                    Debug.stopAllocCounting();
                });
        finger.away();
        activity.getWindow().removeOnFrameMetricsAvailableListener(listener);
        thread.quitSafely();
        float passed = seconds * 0.8f;
        Log.i(
                TAG,
                "the main thread made " + made[0] / passed + " objects a second with "
                        + made[1] / passed + " bytes");
        expect(
                !cards || made[1] / passed <= 25_000,
                "cards that come into view cost " + made[1] / passed + " bytes a second");
        expect(late - early <= 5 * 1024, "the memory went from " + early + " to " + late + " KiB");
        expect(frames.log(TAG, "the app", display.getRefreshRate()) > 1, "the app drew frames");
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

    /** Whether this is the emulator of Android 16, which draws free paths without soft edges. */
    private static final boolean JAGGED =
            Build.VERSION.SDK_INT == 36 && Build.HARDWARE.equals("ranchu");

    /** Asks the app for a page or for the letters, and waits until it shows them. */
    private void ask(String what) throws Exception {
        View view = view();
        folder.ask(what, view.getWidth(), view.getHeight(), density(), JAGGED);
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
        folder.write("shown", bytes.array());
        String[] lines = folder.read("result").split("\n");
        for (int line = 0; line < lines.length - 1; line++) {
            boolean same = lines[line].startsWith("ok ");
            expect(same, prefix + lines[line].substring(lines[line].indexOf(' ') + 1));
        }
        if (folder.has("wanted")) {
            byte[] wanted = folder.take("wanted");
            byte[] apart = bytes.array();
            keep(shown, "window");
            for (int at = 0; at < apart.length; at++) {
                boolean opaque = at % 4 == 3;
                int by = Math.abs((apart[at] & 255) - (wanted[at] & 255));
                apart[at] = (byte) (opaque ? 255 : Math.min(4 * by, 255));
            }
            shown.copyPixelsFromBuffer(ByteBuffer.wrap(wanted));
            keep(shown, "wanted");
            shown.copyPixelsFromBuffer(ByteBuffer.wrap(apart));
            keep(shown, "difference");
            pictures++;
        }
        return lines[lines.length - 1].equals("more");
    }

    /** How many pages were kept as pictures because a cell of them differs. */
    private int pictures;

    /** Writes a picture into the app's folder {@code pictures}, for a person to look at. */
    private void keep(Bitmap picture, String what) throws IOException {
        File all = new File(getTargetContext().getFilesDir(), "pictures");
        Files.createDirectories(all.toPath());
        File file = new File(all, pictures + "-" + what + ".png");
        try (FileOutputStream out = new FileOutputStream(file)) {
            picture.compress(Bitmap.CompressFormat.PNG, 100, out);
        }
    }

    /**
     * Hands records of kept parts to the app's code that do not fit the picture they came with. It
     * has to refuse each of them before it copies anything. A release build renames the classes, so
     * this takes a debug build.
     */
    private void records() throws Exception {
        Field field;
        try {
            field = view().getClass().getDeclaredField("replay");
        } catch (NoSuchFieldException renamed) {
            Log.i(TAG, "the records of parts need a debug build");
            return;
        }
        Class<?> kind = field.getType();
        Constructor<?> maker = kind.getDeclaredConstructor();
        maker.setAccessible(true);
        Object replay = maker.newInstance();
        Method keep = kind.getDeclaredMethod("keep", int.class, int.class, int.class);
        keep.setAccessible(true);
        int[] ints = new int[60];
        set(replay, "ints", ints);
        set(replay, "floats", new float[10]);
        ints[FLOATS] = 10;
        ints[BITMAPS] = 40;
        int at = 50;
        int[][] wrong = {
            {-1, 2, 0, 2},
            {30, 11, 0, 2},
            {30, -1, 0, 2},
            {30, Integer.MAX_VALUE, 0, 2},
            {30, 2, 9, 2},
            {30, 2, -2, 2},
        };
        for (int[] record : wrong) {
            System.arraycopy(record, 0, ints, at, record.length);
            boolean kept = (boolean) keep.invoke(replay, 0, at, at + 6);
            expect(!kept, "the record " + Arrays.toString(record) + " was refused");
        }
        System.arraycopy(new int[] {30, 10, 8, 2}, 0, ints, at, 4);
        expect(!(boolean) keep.invoke(replay, -1, at, at + 6), "a part below zero was refused");
        expect(!(boolean) keep.invoke(replay, 0, at, at + 5), "half a record was refused");
        expect((boolean) keep.invoke(replay, 0, at, at + 6), "a part that fits was kept");

        Method changes =
                kind.getDeclaredMethod("changes", int.class, int.class, boolean.class);
        changes.setAccessible(true);
        ints[at] = DROP;
        ints[at + 1] = 0;
        boolean whole = (boolean) changes.invoke(replay, at, at + 2, false);
        expect(!whole, "a picture after a lost one was refused");
        expect(((Object[]) get(replay, "pieces"))[0] != null, "and changed nothing");
        Object part = ((Object[]) get(replay, "pieces"))[0];
        RenderNode node = (RenderNode) get(part, "node");
        node.beginRecording();
        node.endRecording();
        whole = (boolean) changes.invoke(replay, at, at + 2, true);
        expect(whole, "a picture that follows was taken");
        expect(((Object[]) get(replay, "pieces"))[0] == null, "a dropped part is gone");
        expect(!node.hasDisplayList(), "and what was drawn of it");
        System.arraycopy(new int[] {30, 4, 8, 1, 5, 6}, 0, ints, at, 6);
        keep.invoke(replay, 3, at, at + 6);
        expect(((Object[]) get(replay, "pieces"))[3] == part, "the next part uses it again");
        expect(
                (int) get(part, "count") == 4
                        && (int) get(part, "width") == 5
                        && (int) get(part, "height") == 6
                        && !node.hasDisplayList(),
                "with nothing of the one before");
        for (int number = 0; number < 100; number++) {
            keep.invoke(replay, number, at, at + 6);
        }
        int[] drop = {DROP, 0};
        for (int number = 0; number < 100; number++) {
            drop[1] = number;
            System.arraycopy(drop, 0, ints, at, 2);
            changes.invoke(replay, at, at + 2, true);
        }
        int spares = (int) get(replay, "spares");
        expect(spares > 0 && spares < 20, "of 100 dropped parts " + spares + " stay");
        System.arraycopy(new int[] {30, 4, 8, 1, 5, 6}, 0, ints, at, 6);
        keep.invoke(replay, 0, at, at + 6);
        set(((Object[]) get(replay, "pieces"))[0], "ints", new int[100_000]);
        System.arraycopy(new int[] {DROP, 0}, 0, ints, at, 2);
        changes.invoke(replay, at, at + 2, true);
        expect((int) get(replay, "spares") == spares - 1, "a large one does not");
        lost();
    }

    /**
     * Lets the view believe that a picture got lost, so that it refuses the next one and starts
     * with nothing kept. The second time the activity stops before the view has done so.
     */
    private void lost() throws Exception {
        View view = view();
        refuse(false);
        Screen.await("a new start", () -> !(boolean) get(view, "lost"));
        compare("after a refused picture");

        refuse(true);
        SystemClock.sleep(1000);
        expect((boolean) get(view, "lost"), "a stopped view waits for its start");
        runOnMainSync(
                () -> {
                    callActivityOnRestart(activity);
                    callActivityOnStart(activity);
                    callActivityOnResume(activity);
                });
        compare("stopped after a refused picture");
        expect(!(boolean) get(view, "refused"), "the pictures are whole again");
    }

    /** Gives the view another size, for which a picture comes that seems to follow a lost one. */
    private void refuse(boolean stops) {
        View view = view();
        runOnMainSync(
                () -> {
                    Object replay = get(view, "replay");
                    set(replay, "last", (int) get(replay, "last") - 1);
                    view.layout(0, 0, view.getWidth() - 37, view.getHeight() - 53);
                    view.getViewTreeObserver().dispatchOnPreDraw();
                    expect((boolean) get(view, "lost"), "the view refused the picture");
                    if (stops) {
                        callActivityOnPause(activity);
                        callActivityOnStop(activity);
                    }
                    view.requestLayout();
                });
    }

    private static Object get(Object object, String name) {
        try {
            return field(object, name).get(object);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException(name, error);
        }
    }

    private static void set(Object object, String name, Object value) {
        try {
            field(object, name).set(object, value);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException(name, error);
        }
    }

    private static Field field(Object object, String name) throws NoSuchFieldException {
        Field field = object.getClass().getDeclaredField(name);
        field.setAccessible(true);
        return field;
    }

    private void steps() throws Exception {
        Intent open = launch();
        activity = startActivitySync(open);
        compare("started");
        SystemClock.sleep(3000);
        compare("three seconds later");
        records();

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
        String log = shell("logcat -d -v brief -s smudge:I --pid=" + Process.myPid());
        int told = log.split("first content after [0-9]+ ms", -1).length - 1;
        expect(told == 1, "the log tells the first content once, and has it " + told + " times");

        int last = count;
        openAgain(open);
        expect(count < last, "an app that was closed starts anew");
        behind(open);
        openAgain(open);
        besideAnew(open.setFlags(CLEAR_TOP));
        openAgain(open);
        if (Build.HARDWARE.equals("ranchu")) {
            swipeBack();
        }
    }

    /** Ends the app and opens it again, so that its bar has room to grow. */
    private void openAgain(Intent open) throws Exception {
        runOnMainSync(activity::finish);
        activity = startActivitySync(open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        count = 0;
        compare("opened again");
    }

    /**
     * Starts the back gesture of the system at the edge and lets go of it there again. The system
     * takes the finger away from the app, which must not count as a press. Only an emulator is
     * switched to gestures for this, and back at the end. A slow one does not take the first
     * fingers, because it still changes its bar or because the finger took too long.
     */
    private void swipeBack() throws Exception {
        String ways = "com.android.internal.systemui.navbar.";
        String gestures = ways + "gestural";
        String change = "cmd overlay enable-exclusive --category ";
        String back = "cmd overlay disable " + gestures;
        for (String overlay : shell("cmd overlay list").split("\n")) {
            if (overlay.startsWith("[x] " + ways)) {
                back = change + overlay.substring(4).trim();
            }
        }
        shell(change + gestures);
        try {
            SystemClock.sleep(4000);
            activity = newest;
            Screen.await("the focus with gestures", () -> activity.hasWindowFocus());
            View view = view();
            List<Integer> heard = Collections.synchronizedList(new ArrayList<>());
            runOnMainSync(
                    () ->
                            view.setOnTouchListener(
                                    (touched, event) -> {
                                        heard.add(event.getActionMasked());
                                        return false;
                                    }));
            int[] bars = new int[2];
            boolean taken =
                    Screen.comes(
                            () -> {
                                heard.clear();
                                bars[0] = bar(Screen.copy(activity));
                                swipe(view.getHeight() / 2f);
                                bars[1] = bar(Screen.copy(activity));
                                return heard.contains(MotionEvent.ACTION_CANCEL)
                                        && !heard.contains(MotionEvent.ACTION_UP);
                            });
            expect(taken, "the system takes a finger that swipes back: " + heard);
            expect(bars[1] < bars[0] + PRESS, "and it presses nothing: " + Arrays.toString(bars));
            expect(activity.hasWindowFocus(), "the gesture was let go of");
            touch(activity, activity);
        } finally {
            shell(back);
        }
    }

    /** Moves a finger from the left edge and back to it. */
    private void swipe(float y) {
        long down = SystemClock.uptimeMillis();
        inject(down, MotionEvent.ACTION_DOWN, 2, y);
        for (int step = 1; step <= 20; step++) {
            SystemClock.sleep(20);
            inject(down, MotionEvent.ACTION_MOVE, 2 + Math.min(step, 20 - step) * 25, y);
        }
        inject(down, MotionEvent.ACTION_UP, 2, y);
        SystemClock.sleep(1500);
    }

    private void inject(long down, int action, float x, float y) {
        MotionEvent event = MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, x, y, 0);
        event.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        getUiAutomation().injectInputEvent(event, true);
        event.recycle();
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

        raise(first.getTaskId());
        compare("back in the first activity");
        turn(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE, true);
        compare("the first activity turned to landscape");
        turn(ActivityInfo.SCREEN_ORIENTATION_PORTRAIT, false);
        runOnMainSync(second::finish);
        Screen.await("the end of the second activity", second::isDestroyed);
        compare("the first activity alone");
    }

    /**
     * Makes all activities anew while one is behind the other, once for each of them. The app stays
     * in the one in front, whichever Android makes last.
     */
    private void behind(Intent open) throws Exception {
        int one = activity.getTaskId();
        leave();
        int flags = Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_MULTIPLE_TASK;
        activity = startActivitySync(open.setFlags(flags));
        int other = activity.getTaskId();
        remake(true, other);
        activity = made.get(other);
        compare("the second one before a hidden one, made anew");
        raise(one);
        remake(false, one);
        activity = made.get(one);
        compare("the first one before a hidden one, made anew");
        Activity hidden = made.get(other);
        runOnMainSync(hidden::finish);
        Screen.await("the end of the hidden activity", hidden::isDestroyed);
        compare("the first one alone");
    }

    /** Brings a hidden activity to the front, as the list of recent apps does. */
    private void raise(int task) {
        Activity front = activity;
        Activity hidden = made.get(task);
        Intent cover = new Intent().setClassName(getContext(), "android.app.Activity");
        runOnMainSync(() -> hidden.startActivityForResult(cover, 1));
        Screen.await("what covers the hidden activity", () -> !front.hasWindowFocus());
        SystemClock.sleep(1500);
        runOnMainSync(() -> hidden.finishActivity(1));
        Screen.await("the hidden activity", () -> made.get(task).hasWindowFocus());
        activity = made.get(task);
    }

    /**
     * Opens two activities beside each other. The app shows in the one that the person touched
     * last or turned the wheel over, and in the other one when that one ends. Only the one with the
     * app keeps the icon that the app gave the mouse pointer.
     */
    private void beside(Intent open) throws Exception {
        int alone = activity.getTaskId();
        Activity[] two = Screen.openTwo(open.getComponent(), this::shell, () -> newest);
        Activity one = two[0];
        Activity other = two[1];
        touch(other, one);
        showsIn(other, one, "the one that opened last");
        touch(one, other);
        showsIn(one, other, "the older one after a touch");
        touch(other, one);
        showsIn(other, one, "the other one after a touch");
        turn(one);
        showsIn(one, other, "the older one after a wheel");
        expect(icon(one) != null, "the mouse pointer has an icon of the app");
        touch(other, one);
        expect(icon(one) == null, "the icon goes with the app");
        endTwo(other, one);
        backTo(alone, open);
    }

    /**
     * Makes two activities beside each other anew, which leaves the app in the one that the person
     * touched last. The other one shows it while something covers that one, and when it ends.
     */
    private void besideAnew(Intent open) throws Exception {
        int alone = activity.getTaskId();
        Activity[] two = Screen.openTwo(open.getComponent(), this::shell, () -> newest);
        int left = two[0].getTaskId();
        int right = two[1].getTaskId();
        touch(two[1], two[0]);
        remake(true, left, right);
        showsIn(made.get(right), made.get(left), "the one that opened last, made anew");
        touch(made.get(left), made.get(right));
        remake(false, left, right);
        Activity one = made.get(left);
        Activity other = made.get(right);
        showsIn(one, other, "the older one, made anew");

        Intent cover = new Intent().setClassName(getContext(), "android.app.Activity");
        runOnMainSync(() -> one.startActivityForResult(cover, 1));
        SystemClock.sleep(3000);
        expect(goesOn(other), "the app goes on beside the one that is covered");
        runOnMainSync(() -> one.finishActivity(1));
        SystemClock.sleep(3000);
        showsIn(one, other, "the one that is uncovered");
        endTwo(one, other);
        backTo(alone, open);
    }

    /** Ends the activity that shows the app, and then the one that is left. */
    private void endTwo(Activity shown, Activity left) throws Exception {
        runOnMainSync(shown::finish);
        Screen.await("the end of the one that showed the app", shown::isDestroyed);
        expect(goesOn(left), "the app goes on in the one that is left");
        runOnMainSync(left::finish);
        Screen.await("the end of the one that was left", left::isDestroyed);
        SystemClock.sleep(2000);
    }

    private void backTo(int alone, Intent open) throws Exception {
        getTargetContext().startActivity(open);
        Screen.await("the first activity", () -> made.get(alone).hasWindowFocus());
        activity = made.get(alone);
        compare("the first activity after the two");
    }

    private void showsIn(Activity shown, Activity still, String which) throws Exception {
        expect(goesOn(shown), "the app shows in " + which);
        int before = bar(Screen.copy(still));
        SystemClock.sleep(2500);
        boolean stands = bar(Screen.copy(still)) <= before;
        expect(stands, "the app shows in no other than " + which);
    }

    private boolean goesOn(Activity seen) throws Exception {
        int before = bar(Screen.copy(seen));
        return Screen.comes(() -> bar(Screen.copy(seen)) > before);
    }

    /** Touches one of two activities, which presses what is there whichever showed the app. */
    private void touch(Activity touched, Activity beside) throws Exception {
        int before = Math.max(bar(Screen.copy(touched)), bar(Screen.copy(beside)));
        View view = touched.getWindow().getDecorView();
        int[] at = new int[2];
        view.getLocationOnScreen(at);
        shell("input tap " + (at[0] + view.getWidth() / 2) + " " + (at[1] + view.getHeight() / 2));
        Screen.comes(() -> bar(Screen.copy(touched)) >= before + PRESS);
        int after = bar(Screen.copy(touched));
        expect(after >= before + PRESS, "a touch presses: from " + before + " to " + after);
    }

    private static PointerIcon icon(Activity seen) {
        return Hosted.find(seen.getWindow().getDecorView()).getPointerIcon();
    }

    /** Turns the wheel of a mouse over the middle of an activity. */
    private void turn(Activity below) {
        View view = below.getWindow().getDecorView();
        MotionEvent.PointerProperties mouse = new MotionEvent.PointerProperties();
        mouse.toolType = MotionEvent.TOOL_TYPE_MOUSE;
        MotionEvent.PointerCoords place = new MotionEvent.PointerCoords();
        place.x = view.getWidth() * 0.5f;
        place.y = view.getHeight() * 0.5f;
        place.setAxisValue(MotionEvent.AXIS_VSCROLL, 1);
        long now = SystemClock.uptimeMillis();
        MotionEvent event =
                MotionEvent.obtain(
                        now, now, MotionEvent.ACTION_SCROLL, 1,
                        new MotionEvent.PointerProperties[] {mouse},
                        new MotionEvent.PointerCoords[] {place}, 0, 0, 1, 1, 0, 0,
                        InputDevice.SOURCE_MOUSE, 0);
        runOnMainSync(() -> view.dispatchGenericMotionEvent(event));
        event.recycle();
        SystemClock.sleep(1500);
    }

    private String shell(String command) {
        try (InputStream said =
                new AutoCloseInputStream(getUiAutomation().executeShellCommand(command))) {
            Scanner all = new Scanner(said, "UTF-8").useDelimiter("\\A");
            String answer = all.hasNext() ? all.next().trim() : "";
            Log.i(TAG, command + ": " + answer);
            return answer;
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
        made.put(created.getTaskId(), created);
    }

    /**
     * Turns bold text on or off. Android makes the activities of {@code seen} anew for that, and
     * on some versions the ones behind them too.
     */
    private void remake(boolean bold, int... seen) throws Exception {
        List<Activity> old = new ArrayList<>();
        for (int task : seen) {
            old.add(made.get(task));
        }
        Screen.remake(this, this::shell, bold, old);
        Screen.await("new activities", () -> !made.values().stream().anyMatch(old::contains));
        SystemClock.sleep(4000);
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
        while (end < shown.getWidth() && yellow(shown.getPixel(end, y))) {
            end++;
        }
        return Math.round((end - start) / (2 * density()));
    }

    /** A window without the app is white. */
    private static boolean yellow(int color) {
        return Color.red(color) > 200 && Color.blue(color) < 200;
    }

    /** Returns whether a view draws nothing in its middle. */
    private static boolean blank(View view) {
        Bitmap drawn = drawn(view);
        return drawn.getPixel(view.getWidth() / 2, view.getHeight() / 2) == 0;
    }

    /** Draws a view twice, without a frame between the two. */
    private void draw(String step, View view) {
        for (String time : new String[] {step, step + ", again"}) {
            colors(time, drawn(view));
        }
    }

    /** Draws a view as Android does, which tells it before each time that it is about to draw. */
    private static Bitmap drawn(View view) {
        view.getViewTreeObserver().dispatchOnPreDraw();
        Bitmap drawn =
                Bitmap.createBitmap(view.getWidth(), view.getHeight(), Bitmap.Config.ARGB_8888);
        view.draw(new Canvas(drawn));
        return drawn;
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

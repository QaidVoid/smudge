package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Intent;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.Looper;
import android.os.Process;
import android.os.SystemClock;
import android.system.Os;
import android.util.Log;
import android.view.Display;
import android.view.FrameMetrics;
import android.view.View;
import android.view.ViewTreeObserver;
import android.view.Window.OnFrameMetricsAvailableListener;
import java.io.File;
import java.nio.file.Files;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.TreeMap;
import java.util.TreeSet;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.regex.Pattern;

/**
 * Counts what wakes the app while it shows one picture, or the refreshes that a moving list misses.
 * The argument {@code scene} is {@code idle} or {@code motion}, and {@code seconds} the time to
 * count for. An idle app has not used the Java class that another scene calls either.
 */
public final class Pace extends Instrumentation {
    private static final String TAG = "smudge-check";

    /** The threads that belong to Android's runtime, which wake up for the check's own garbage. */
    private static final Pattern RUNTIME =
            Pattern.compile(
                    "\\d+ (HeapTaskDaemon|ReferenceQueueD|Finalizer.*|Signal Catcher|Jit thread.*"
                            + "|Profile Saver|binder:.*|perfetto.*|ADB-JDWP.*)");

    private String scene;
    private int seconds;
    private Activity activity;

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
        Bundle result = new Bundle();
        boolean passed = false;
        try {
            Os.setenv("SMUDGE_SCENE", scene, true);
            Intent open =
                    getTargetContext()
                            .getPackageManager()
                            .getLaunchIntentForPackage(getTargetContext().getPackageName());
            activity = startActivitySync(open);
            SystemClock.sleep(8000);
            passed = scene.equals("idle") ? idle() : motion();
        } catch (Exception error) {
            Log.i(TAG, "stopped by " + error);
        }
        result.putString("result", passed ? "PASSED" : "FAILED");
        finish(passed ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    /** The UI thread runs no message, and no thread of the app wakes up repeatedly. */
    private boolean idle() throws Exception {
        AtomicInteger messages = new AtomicInteger();
        Looper.getMainLooper()
                .setMessageLogging(
                        line -> {
                            if (line.startsWith(">")) {
                                messages.incrementAndGet();
                                Log.i(TAG, line);
                            }
                        });
        SystemClock.sleep(1000);
        messages.set(0);
        Map<String, Integer> before = sleeps();
        SystemClock.sleep(seconds * 1000L);
        Map<String, Integer> after = sleeps();
        int found = messages.get();
        Looper.getMainLooper().setMessageLogging(null);
        String own = Process.myTid() + " ";
        int wakes = 0;
        for (Map.Entry<String, Integer> thread : after.entrySet()) {
            int count = thread.getValue() - before.getOrDefault(thread.getKey(), 0);
            if (thread.getKey().startsWith(own) || RUNTIME.matcher(thread.getKey()).matches()) {
                continue;
            }
            if (count > 0) {
                Log.i(TAG, thread.getKey() + " fell asleep " + count + " times");
                wakes = Math.max(wakes, count);
            }
        }
        Log.i(TAG, "in " + seconds + " s: " + found + " messages, at most " + wakes + " wakes");
        boolean used = used();
        Log.i(TAG, "a class that the app does not call was used: " + used);
        return found == 0 && wakes <= 1 && !used;
    }

    /** Whether the class that another scene calls was used before now. */
    private boolean used() throws Exception {
        long now = SystemClock.uptimeMillis();
        ClassLoader classes = getTargetContext().getClassLoader();
        return classes.loadClass("dev.smudge.echo.Echo").getField("FIRST_USE").getLong(null) < now;
    }

    /** How often each thread of the process has gone to sleep, by its number and name. */
    private static Map<String, Integer> sleeps() throws Exception {
        Map<String, Integer> sleeps = new TreeMap<>();
        for (File task : new File("/proc/self/task").listFiles()) {
            String name = "";
            for (String line : Files.readAllLines(new File(task, "status").toPath())) {
                String value = line.substring(line.indexOf(':') + 1).trim();
                if (line.startsWith("Name:")) {
                    name = task.getName() + " " + value;
                } else if (line.startsWith("voluntary_ctxt_switches:")) {
                    sleeps.put(name, Integer.valueOf(value));
                }
            }
        }
        return sleeps;
    }

    /**
     * The display runs at its fastest rate at this resolution, at most one of 100 refreshes in the
     * whole time comes without a new frame, and none is drawn twice.
     */
    private boolean motion() throws Exception {
        Set<Long> refreshes = Collections.synchronizedSet(new TreeSet<>());
        List<Long> app = Collections.synchronizedList(new ArrayList<>());
        List<Long> total = Collections.synchronizedList(new ArrayList<>());
        AtomicInteger lost = new AtomicInteger();
        AtomicInteger draws = new AtomicInteger();
        View decor = activity.getWindow().getDecorView();
        Display display = decor.getDisplay();
        float wanted = fastest(display);
        HandlerThread thread = new HandlerThread("frame times");
        thread.start();
        OnFrameMetricsAvailableListener listener =
                (window, metrics, dropped) -> {
                    refreshes.add(metrics.getMetric(FrameMetrics.INTENDED_VSYNC_TIMESTAMP));
                    lost.addAndGet(dropped);
                    app.add(metrics.getMetric(FrameMetrics.ANIMATION_DURATION));
                    total.add(metrics.getMetric(FrameMetrics.TOTAL_DURATION));
                };
        ViewTreeObserver.OnDrawListener drawn = draws::incrementAndGet;
        activity.getWindow()
                .addOnFrameMetricsAvailableListener(listener, new Handler(thread.getLooper()));
        runOnMainSync(() -> decor.getViewTreeObserver().addOnDrawListener(drawn));
        long start = System.nanoTime();
        draws.set(0);
        List<Float> rates = new ArrayList<>();
        for (int half = 0; half < 2 * seconds; half++) {
            SystemClock.sleep(500);
            rates.add(display.getRefreshRate());
        }
        int drew = draws.get();
        long end = System.nanoTime();
        SystemClock.sleep(500);
        runOnMainSync(() -> decor.getViewTreeObserver().removeOnDrawListener(drawn));
        activity.getWindow().removeOnFrameMetricsAvailableListener(listener);
        thread.quitSafely();
        thread.join();

        int reports = total.size();
        refreshes.removeIf(time -> time < start || time >= end);
        if (refreshes.isEmpty()) {
            Log.i(TAG, "nothing moved");
            return false;
        }
        Collections.sort(app);
        Collections.sort(total);
        long expected = Math.round((end - start) * (wanted / 1e9));
        long missed = Math.max(0, expected - refreshes.size());
        float share = 100f * missed / expected;
        String text =
                "%.1f to %.1f Hz of %.1f: new frames at %d of %d refreshes, %d missed (%.2f%%),"
                        + " %d draws, %d reports and %d lost, frames took %.1f ms and in the app"
                        + " %.1f ms at the median, at most %.1f and %.1f ms";
        Log.i(
                TAG,
                String.format(
                        Locale.ROOT,
                        text,
                        Collections.min(rates),
                        Collections.max(rates),
                        wanted,
                        refreshes.size(),
                        expected,
                        missed,
                        share,
                        drew,
                        reports,
                        lost.get(),
                        total.get(reports / 2) / 1e6,
                        app.get(reports / 2) / 1e6,
                        Collections.max(total) / 1e6,
                        Collections.max(app) / 1e6));
        return Collections.min(rates) > wanted - 1
                && share <= 1
                && drew <= expected * 1.01f
                && lost.get() == 0;
    }

    private static float fastest(Display display) {
        Display.Mode now = display.getMode();
        float rate = now.getRefreshRate();
        for (Display.Mode mode : display.getSupportedModes()) {
            if (mode.getPhysicalWidth() == now.getPhysicalWidth()
                    && mode.getPhysicalHeight() == now.getPhysicalHeight()) {
                rate = Math.max(rate, mode.getRefreshRate());
            }
        }
        return rate;
    }
}

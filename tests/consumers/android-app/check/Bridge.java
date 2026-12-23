package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Application;
import android.app.Instrumentation;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.os.Bundle;
import android.os.Looper;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import android.system.Os;
import android.util.Log;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import java.io.BufferedReader;
import java.io.FileReader;
import java.lang.reflect.Method;
import java.util.Arrays;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.BooleanSupplier;

/**
 * Has the app call the class {@code Echo} of the crate {@code android-bridge}, which says what the
 * app heard and when the activity came and went. It turns the screen off, so it refuses to run on a
 * phone.
 */
public final class Bridge extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final String ECHO = "dev.smudge.echo.Echo";
    private static final String ASKED = "failed " + ECHO + ", asked for ";

    private Activity activity;
    private List<String> seen;
    private Method tell;
    private Method answerLate;
    private String failure;

    /** Whether the call that is held back gets its answer when an activity pauses next. */
    private volatile boolean answersAtPause;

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
            if (!"1".equals(shell("getprop ro.boot.qemu"))
                    && !"1".equals(shell("getprop ro.kernel.qemu"))) {
                throw new IllegalStateException("a device that is no emulator");
            }
            Os.setenv("SMUDGE_SCENE", "bridge", true);
            open();
            calls();
            mistakes();
            topics();
            comesAndGoes();
            changes();
            types();
            ends();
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

    @SuppressWarnings("unchecked")
    private void open() throws Exception {
        activity = startActivitySync(launch());
        Class<?> echo = getTargetContext().getClassLoader().loadClass(ECHO);
        seen = (List<String>) echo.getField("SEEN").get(null);
        tell = echo.getMethod("tell", String.class);
        answerLate = echo.getMethod("answerLate");
        saw("the handler gets the activity", "new", "create", "resume");
        ((Application) getTargetContext().getApplicationContext())
                .registerActivityLifecycleCallbacks(new Pauses());
    }

    private void calls() throws Exception {
        answers("ok 3", "echo 3", "an answer inside the call");
        answers("ok 1048576", "later 1048576", "the longest message, from another thread");
        answers("ok 0", "chain 500", "500 calls, each in the reply to the last");
        answers("failed no method dance", "dance", "a failure of the handler");
        seen.clear();
        tell.invoke(null, "order");
        saw("an event of another thread before a reply", "report 0", "report ok 0");
    }

    private void mistakes() throws Exception {
        String since = shell("date +%s") + ".000";
        answers(ASKED + "echo, got a message of more than 1 MiB", "echo 1048577", "a long message");
        for (int time = 0; time < 2; time++) {
            String thrown = ask("throw");
            String place = "throw, threw java.lang.IllegalStateException at " + ECHO + ".onCall(";
            holds(thrown.startsWith(ASKED + place), "an exception: " + thrown);
        }
        answers("ok 1", "echo 1", "the app goes on after it");
        answers("ok 1", "twice 1", "the first of two answers");
        answers("ok 4", "nulls", "null is refused");
        answers(ASKED + "silent, failed without a reason", "silent", "a failure without a text");
        String nobody = "dev.smudge.Nobody";
        cannotBeCalled(nobody, "the app has no class " + nobody);
        String view = "dev.smudge.SmudgeActivity";
        cannotBeCalled(view, view + " does not implement dev.smudge.SmudgeHandler");
        String hidden = "dev.smudge.echo.Hidden";
        cannotBeCalled(
                hidden,
                hidden + " is no public class with a public constructor without arguments");
        seen.clear();
        tell.invoke(null, "forget");
        Runtime runtime = Runtime.getRuntime();
        await(
                "the forgotten reply",
                () -> {
                    runtime.gc();
                    runtime.runFinalization();
                    return !seen.isEmpty();
                });
        saw("a reply that nobody gives", "report " + ASKED + "forget, never answered");
        SystemClock.sleep(500);
        String log = shell("logcat -d -v brief -s smudge:E -T " + since);
        holds(log.split("asked for throw", -1).length == 2, "the log has the exception once");
        holds(!log.contains("a secret"), "the log has no text of an exception");
        holds(!log.contains("asked for twice"), "the log has nothing of an answer that is ignored");
        holds(log.contains(nobody + ", asked for any"), "the log names the missing class");
        holds(log.contains("asked for forget"), "the log names the forgotten reply");
    }

    private void cannotBeCalled(String name, String reason) throws Exception {
        String wanted = "failed " + name + ", asked for any, cannot be called: " + reason;
        answers(wanted, "class " + name, name);
    }

    /** Sends 60 pictures each second for five seconds to a thread that takes ten. */
    private void topics() throws Exception {
        AtomicInteger messages = new AtomicInteger();
        seen.clear();
        tell.invoke(null, "watch 300");
        SystemClock.sleep(1000);
        Looper.getMainLooper()
                .setMessageLogging(
                        line -> {
                            if (line.startsWith(">")) {
                                messages.incrementAndGet();
                                Log.i(TAG, line);
                            }
                        });
        SystemClock.sleep(200);
        messages.set(0);
        SystemClock.sleep(3000);
        int found = messages.get();
        Looper.getMainLooper().setMessageLogging(null);
        holds(found == 0, "180 pictures woke the user interface " + found + " times");
        String[] counts = report().split(" ");
        int received = Integer.parseInt(counts[0]);
        int dropped = Integer.parseInt(counts[2].replace(":", ""));
        holds(counts[3].equals("Timeout"), "the thread sees that no more come");
        holds(received + dropped == 300, "of 300 it got " + received + " and lost " + dropped);
        holds(dropped > 100, "it lost most of them");
    }

    private void comesAndGoes() throws Exception {
        seen.clear();
        shell("input keyevent KEYCODE_HOME");
        await("the background", () -> !activity.hasWindowFocus());
        saw("the handler pauses before the activity", "pause", "activity paused");
        getTargetContext().startActivity(launch());
        await("the return", () -> activity.hasWindowFocus());
        saw("the way back", "pause", "activity paused", "resume");

        seen.clear();
        shell("input keyevent KEYCODE_SLEEP");
        saw("a locked screen", "pause", "activity paused");
        shell("input keyevent KEYCODE_WAKEUP");
        shell("wm dismiss-keyguard");
        await("the unlocked screen", () -> activity.hasWindowFocus());
        saw("the unlocked screen", "pause", "activity paused", "resume");

        seen.clear();
        for (int side : new int[] {
            ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE, ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
        }) {
            runOnMainSync(() -> activity.setRequestedOrientation(side));
            SystemClock.sleep(2000);
        }
        saw("a turn keeps the activity");
    }

    private void changes() throws Exception {
        seen.clear();
        tell.invoke(null, "hold");
        SystemClock.sleep(500);
        ActivityMonitor monitor = addMonitor(activity.getClass().getName(), null, false);
        runOnMainSync(activity::recreate);
        activity = waitForMonitorWithTimeout(monitor, 20000);
        removeMonitor(monitor);
        await("the next activity", () -> activity.hasWindowFocus());
        SystemClock.sleep(500);
        saw("a new activity", "pause", "activity paused", "destroy", "create", "resume");
        answers("1", "cancelled", "the call of the old activity is cancelled once");
        seen.clear();
        answerLate.invoke(null);
        saw("its late answer is ignored");
        answers("ok 1", "echo 1", "the same handler goes on");

        tell.invoke(null, "hold");
        SystemClock.sleep(500);
        seen.clear();
        answersAtPause = true;
        monitor = addMonitor(activity.getClass().getName(), null, false);
        runOnMainSync(activity::recreate);
        activity = waitForMonitorWithTimeout(monitor, 20000);
        removeMonitor(monitor);
        await("the activity after that", () -> activity.hasWindowFocus());
        holds(!answersAtPause, "the answer came while the activity went");
        await("the answer", () -> seen.contains("report ok 0"));
        answers("1", "cancelled", "a call that was answered is not cancelled");

        seen.clear();
        Activity first = activity;
        shell("input keyevent KEYCODE_HOME");
        await("the background", () -> !first.hasWindowFocus());
        int flags = Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_MULTIPLE_TASK;
        activity = startActivitySync(launch().setFlags(flags));
        await("the second window", () -> activity.hasWindowFocus());
        saw("another window", "pause", "activity paused", "destroy", "create", "resume");
        answers("ok 2", "echo 2", "a call from the second window");
        seen.clear();
        runOnMainSync(activity::finish);
        saw("the end of the second", "pause", "destroy", "activity paused");
        getTargetContext().startActivity(launch());
        activity = first;
        await("the first window", () -> activity.hasWindowFocus());
        saw("the first window", "pause", "destroy", "activity paused", "create", "resume");
        answers("ok 3", "echo 3", "a call from the first window");
    }

    /** Has the app call the class and hear back while a keyboard has a word in progress. */
    private void types() throws Exception {
        seen.clear();
        tell.invoke(null, "type");
        saw("a field", "report typed ");
        View view = activity.getCurrentFocus();
        shell("input tap " + view.getWidth() / 2 + " " + view.getHeight() / 4);
        await("the field's focus", view::onCheckIsTextEditor);
        runOnMainSync(() -> Typing.standAside(activity));
        SystemClock.sleep(2000);
        InputConnection[] keyboard = new InputConnection[1];
        seen.clear();
        runOnMainSync(
                () -> {
                    keyboard[0] = view.onCreateInputConnection(new EditorInfo());
                    keyboard[0].setComposingText("ab", 1);
                });
        saw("a call inside the edit", "report typed ab");
        String[] text = new String[1];
        runOnMainSync(
                () -> {
                    keyboard[0].beginBatchEdit();
                    keyboard[0].setComposingText("abc", 1);
                    keyboard[0].commitText("abd ", 1);
                    keyboard[0].endBatchEdit();
                    text[0] = keyboard[0].getTextBeforeCursor(20, 0).toString();
                    keyboard[0].closeConnection();
                });
        holds(text[0].equals("abd "), "the word stays in progress through the reply: " + text[0]);
        await("the calls of a batch", () -> seen.contains("report typed abd "));
    }

    private void ends() throws Exception {
        seen.clear();
        runOnMainSync(activity::finish);
        await("the end", activity::isDestroyed);
        saw("the activity ends the app", "report stopped", "pause", "destroy", "activity paused");
        again();
        answers("ok 4", "echo 4", "a call from the next app");

        String thrown = ask("class dev.smudge.echo.Broken");
        holds(thrown.equals("broken create"), "a handler that throws at first: " + thrown);
        await("the failure", () -> seen.size() > 1);
        String told = seen.get(1);
        String failed = "report failed dev.smudge.echo.Broken, asked for any, cannot be called: ";
        holds(told.startsWith(failed), "it cannot be called: " + told);
        seen.clear();
        tell.invoke(null, "close");
        await("the end by itself", activity::isDestroyed);
        saw(
                "the app ends itself",
                "report stopped",
                "pause",
                "destroy",
                "broken destroy",
                "activity paused");
        again();
        answers("ok 5", "echo 5", "a call from the app after that");
    }

    private void again() {
        seen.clear();
        activity = startActivitySync(launch().setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        await("the next app", () -> activity.hasWindowFocus());
        saw("the next app has a handler of its own", "new", "create", "resume");
    }

    /** Notes when an activity has paused, among what the handler saw. */
    private final class Pauses implements Application.ActivityLifecycleCallbacks {
        @Override
        public void onActivityPaused(Activity paused) {
            seen.add("activity paused");
            if (answersAtPause) {
                answersAtPause = false;
                try {
                    answerLate.invoke(null);
                } catch (ReflectiveOperationException error) {
                    seen.add("no answer: " + error);
                }
            }
        }

        @Override
        public void onActivityCreated(Activity created, Bundle state) {}

        @Override
        public void onActivityStarted(Activity started) {}

        @Override
        public void onActivityResumed(Activity resumed) {}

        @Override
        public void onActivityStopped(Activity stopped) {}

        @Override
        public void onActivitySaveInstanceState(Activity saved, Bundle state) {}

        @Override
        public void onActivityDestroyed(Activity destroyed) {}
    }

    private String ask(String command) throws Exception {
        seen.clear();
        tell.invoke(null, command);
        return report();
    }

    /** Waits for what the app says it heard. */
    private String report() {
        await("a report", () -> !seen.isEmpty());
        return seen.get(0).replaceFirst("report ", "");
    }

    private void answers(String wanted, String command, String what) throws Exception {
        String found = ask(command);
        holds(wanted.equals(found), what + ": " + found);
    }

    private void saw(String what, String... wanted) {
        long end = SystemClock.uptimeMillis() + 5000;
        while (seen.size() < wanted.length && SystemClock.uptimeMillis() < end) {
            SystemClock.sleep(50);
        }
        SystemClock.sleep(300);
        Object[] found = seen.toArray();
        holds(Arrays.equals(found, wanted), what + ": " + Arrays.toString(found));
    }

    private static void await(String what, BooleanSupplier reached) {
        long end = SystemClock.uptimeMillis() + 20000;
        while (!reached.getAsBoolean()) {
            if (SystemClock.uptimeMillis() > end) {
                throw new IllegalStateException("waiting for " + what);
            }
            SystemClock.sleep(50);
        }
    }

    /** Runs a command to its end, and returns its output. */
    private String shell(String command) throws Exception {
        ParcelFileDescriptor out = getUiAutomation().executeShellCommand(command);
        StringBuilder all = new StringBuilder();
        try (BufferedReader lines = new BufferedReader(new FileReader(out.getFileDescriptor()))) {
            for (String line = lines.readLine(); line != null; line = lines.readLine()) {
                all.append(all.length() > 0 ? "\n" : "").append(line);
            }
        } finally {
            out.close();
        }
        return all.toString();
    }

    private void holds(boolean holds, String what) {
        Log.i(TAG, (holds ? "ok " : "FAILED ") + what);
        if (!holds && failure == null) {
            failure = what;
        }
    }
}

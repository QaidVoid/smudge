package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.ComponentName;
import android.graphics.Bitmap;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.PixelCopy;
import android.view.View;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.BooleanSupplier;
import java.util.function.Supplier;

/** What the checks see of the screen, and how they wait for it. */
final class Screen {
    /** Puts a task beside the one on the screen. Its number and the side follow. */
    private static final String SPLIT =
            "dumpsys activity service SystemUIService WMShell splitscreen moveToSideStage ";

    /** Runs a command as the shell of the device, and returns what it wrote. */
    interface Shell {
        String run(String command) throws Exception;
    }

    private Screen() {}

    static void await(String what, BooleanSupplier reached) {
        if (!comes(reached)) {
            throw new IllegalStateException("waiting for " + what);
        }
    }

    /** Waits for something, and returns whether it came. */
    static boolean comes(BooleanSupplier reached) {
        long end = SystemClock.uptimeMillis() + 60000;
        while (!reached.getAsBoolean()) {
            if (SystemClock.uptimeMillis() > end) {
                return false;
            }
            SystemClock.sleep(50);
        }
        return true;
    }

    /**
     * Has Android make {@code activities} anew, and maybe others too. Bold text does that since
     * version 12, and no setting does it before. {@code bold} says whether text is bold then.
     */
    static void remake(Instrumentation check, Shell shell, boolean bold, List<Activity> activities)
            throws Exception {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            shell.run("settings put secure font_weight_adjustment " + (bold ? 300 : 0));
        } else {
            check.runOnMainSync(() -> activities.forEach(Activity::recreate));
        }
    }

    /**
     * Opens {@code app} in two new tasks beside each other, from the home screen. Returns their
     * activities, the older one first.
     */
    static Activity[] openTwo(
            ComponentName app, Shell shell, Supplier<Activity> newest) throws Exception {
        String start = "am start -f 0x18000000 -n " + app.flattenToString();
        boolean modes = Build.VERSION.SDK_INT < Build.VERSION_CODES.S;
        Activity[] two = new Activity[2];
        for (int at = 0; at < 2; at++) {
            Activity last = newest.get();
            shell.run("input keyevent KEYCODE_HOME");
            SystemClock.sleep(2000);
            shell.run(start + (modes ? " --windowingMode " + (3 + at) : ""));
            await("another activity", () -> newest.get() != last);
            SystemClock.sleep(3000);
            two[at] = newest.get();
        }
        if (!modes) {
            shell.run(SPLIT + two[0].getTaskId() + " 1");
        }
        await(
                "two activities beside each other",
                () -> two[0].isInMultiWindowMode() && two[1].isInMultiWindowMode());
        SystemClock.sleep(3000);
        return two;
    }

    /**
     * Copies what the window of {@code activity} shows. Android copies nothing while the window
     * waits for its first picture in a new size.
     */
    static Bitmap copy(Activity activity) {
        int error = -1;
        for (int time = 0; time < 20; time++) {
            View window = activity.getWindow().getDecorView();
            Bitmap shown =
                    Bitmap.createBitmap(
                            window.getWidth(), window.getHeight(), Bitmap.Config.ARGB_8888);
            AtomicInteger answer = new AtomicInteger(-1);
            PixelCopy.request(
                    activity.getWindow(), shown, answer::set, new Handler(Looper.getMainLooper()));
            await("the copy of the window", () -> answer.get() != -1);
            if (answer.get() == PixelCopy.SUCCESS) {
                return shown;
            }
            error = answer.get();
            SystemClock.sleep(250);
        }
        throw new IllegalStateException("the window cannot be copied, error " + error);
    }
}

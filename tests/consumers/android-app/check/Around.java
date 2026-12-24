package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Insets;
import android.os.Build;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import android.system.Os;
import android.util.DisplayMetrics;
import android.util.Log;
import android.util.TypedValue;
import android.view.View;
import android.view.WindowInsets;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.widget.FrameLayout;
import java.io.ByteArrayOutputStream;
import java.io.InputStream;
import java.util.Arrays;
import java.util.Locale;

/**
 * Compares what the app knows of the system around it with what Android says: the bars, the
 * keyboard while it comes and goes, the size of text, and who gets the back action. The app shows
 * each number as a bar of that many logical pixels.
 */
public final class Around extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final int WHITE = Color.rgb(255, 255, 255);
    private static final int DIALOG = Color.rgb(40, 90, 220);

    /** The places of the bars from the top, as {@code src/around.rs} orders them. */
    private static final int FIRST_TOP = 0;

    private static final int TOP = 1;
    private static final int BOTTOM = 2;
    private static final int KEYBOARD = 3;
    private static final int SIZES = 4;
    private static final int[] SAMPLED = {8, 10, 12, 14, 16, 18, 20, 24, 30, 48, 64, 96};

    private Activity activity;
    private String failure;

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
            open("around");
            insets();
            fontScale();
            runOnMainSync(activity::finish);
            Screen.await("the end of the activity", activity::isDestroyed);
            openFromHome("dialog");
            back();
        } catch (Exception error) {
            failure = "stopped by " + error;
        }
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private void open(String scene) throws Exception {
        Os.setenv("SMUDGE_SCENE", scene, true);
        Context app = getTargetContext();
        Intent open = app.getPackageManager().getLaunchIntentForPackage(app.getPackageName());
        activity = startActivitySync(open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        Screen.await("the focus", activity::hasWindowFocus);
        SystemClock.sleep(2000);
    }

    /**
     * Opens the app as a person does, from the list of apps. Android sends only an app that was
     * opened there to the background when it goes back.
     */
    private void openFromHome(String scene) throws Exception {
        Os.setenv("SMUDGE_SCENE", scene, true);
        ActivityMonitor monitor = addMonitor("dev.smudge.SmudgeActivity", null, false);
        shell("input keyevent KEYCODE_HOME");
        SystemClock.sleep(2000);
        DisplayMetrics metrics = getTargetContext().getResources().getDisplayMetrics();
        int middle = metrics.widthPixels / 2;
        int low = metrics.heightPixels * 4 / 5;
        int high = metrics.heightPixels / 5;
        String swipe = String.format("input swipe %d %d %d %d 300", middle, low, middle, high);
        for (int page = 0; page < 8; page++) {
            shell(swipe);
            SystemClock.sleep(1500);
            AccessibilityNodeInfo root = getUiAutomation().getRootInActiveWindow();
            if (root == null) {
                continue;
            }
            for (AccessibilityNodeInfo icon : root.findAccessibilityNodeInfosByText("Smudge shapes")) {
                if (icon.performAction(AccessibilityNodeInfo.ACTION_CLICK)) {
                    activity = waitForMonitorWithTimeout(monitor, 60000);
                    removeMonitor(monitor);
                    Screen.await("the focus", activity::hasWindowFocus);
                    SystemClock.sleep(2000);
                    return;
                }
            }
        }
        throw new IllegalStateException("the app is not in the list of apps");
    }

    private void insets() throws Exception {
        float[] bars = bars();
        int[] wanted = system();
        Log.i(TAG, "before the first frame: top " + bars[FIRST_TOP]);
        same("the top in the first frame", bars[FIRST_TOP], wanted[0]);
        same("the top", bars[TOP], wanted[0]);
        same("the bottom", bars[BOTTOM], wanted[1]);
        same("no keyboard", bars[KEYBOARD], 0);

        EditText field = new EditText(activity);
        InputMethodManager keyboard = activity.getSystemService(InputMethodManager.class);
        runOnMainSync(
                () -> {
                    activity.addContentView(field, new FrameLayout.LayoutParams(1, 1));
                    field.requestFocus();
                    keyboard.showSoftInput(field, 0);
                });
        moves("comes", true);
        bars = bars();
        wanted = system();
        same("the bottom under the keyboard", bars[BOTTOM], wanted[1]);
        same("the keyboard", bars[KEYBOARD], Math.max(0, wanted[2] - wanted[1]));
        runOnMainSync(() -> keyboard.hideSoftInputFromWindow(field.getWindowToken(), 0));
        moves("goes", false);
        same("the keyboard after it went", bars()[KEYBOARD], 0);
    }

    /**
     * Reads the bar of the keyboard until it rests, and logs where it was. A keyboard that floats
     * covers nothing at the bottom.
     */
    private void moves(String how, boolean comes) {
        StringBuilder path = new StringBuilder();
        float last = comes ? 0 : -1;
        long end = SystemClock.uptimeMillis() + 5000;
        while (SystemClock.uptimeMillis() < end) {
            float now = bars()[KEYBOARD];
            if (now != last) {
                path.append(' ').append(now);
                last = now;
            }
        }
        Log.i(TAG, "the keyboard " + how + ":" + path);
        int[] wanted = system();
        boolean covers = wanted[2] > wanted[1];
        String place = covers ? " and covers the bottom" : " and leaves the bottom free";
        expect(covers == (last > 0), "the keyboard " + how + place);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            WindowInsets insets = activity.getWindow().getDecorView().getRootWindowInsets();
            expect(insets.isVisible(WindowInsets.Type.ime()) == comes, "Android says so too");
        } else {
            expect(comes || !covers, "Android says so too");
        }
    }

    /**
     * Compares the sizes of text. Only an emulator gets other font scales for that, and its own one
     * back at the end. The setting of a phone stays as it is.
     */
    private void fontScale() throws Exception {
        if (!emulator()) {
            sizes(String.valueOf(activity.getResources().getConfiguration().fontScale));
            return;
        }
        String own = shell("settings get system font_scale").trim();
        try {
            fontScales();
        } finally {
            shell(
                    own.equals("null")
                            ? "settings delete system font_scale"
                            : "settings put system font_scale " + own);
        }
    }

    private boolean emulator() throws Exception {
        return shell("getprop ro.boot.qemu").trim().equals("1")
                || shell("getprop ro.kernel.qemu").trim().equals("1");
    }

    private void fontScales() throws Exception {
        for (String scale : new String[] {"1.0", "2.0", "1.0"}) {
            shell("settings put system font_scale " + scale);
            Screen.await(
                    "the font scale",
                    () ->
                            activity.getResources().getConfiguration().fontScale
                                    == Float.parseFloat(scale));
            Screen.comes(this::fits);
            float[] sizes = sizes(scale);
            if (scale.equals("2.0")) {
                boolean linear = Math.abs(sizes[SAMPLED.length - 1] - 192) < 1;
                expect(
                        linear == Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE,
                        "the largest size grows " + (linear ? "like" : "less than") + " others");
            }
        }
    }

    /** Compares each size of text with what Android makes of it, and returns them. */
    private float[] sizes(String scale) {
        float[] sizes = Arrays.copyOfRange(bars(), SIZES, SIZES + SAMPLED.length);
        Log.i(TAG, "sizes at font scale " + scale + ": " + Arrays.toString(sizes));
        for (int at = 0; at < SAMPLED.length; at++) {
            same(SAMPLED[at] + " at font scale " + scale, sizes[at], size(at));
        }
        return sizes;
    }

    /** What Android makes of a size of text, in pixels. */
    private int size(int at) {
        DisplayMetrics metrics = activity.getResources().getDisplayMetrics();
        return Math.round(
                TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, SAMPLED[at], metrics));
    }

    private boolean fits() {
        float[] bars = bars();
        for (int at = 0; at < SAMPLED.length; at++) {
            if (Math.abs(bars[SIZES + at] - size(at) / density()) >= 1) {
                return false;
            }
        }
        return true;
    }

    private void back() throws Exception {
        expect(dialog(), "the dialog shows");
        callbacks("with a dialog", true);
        shell("input keyevent KEYCODE_BACK");
        expect(Screen.comes(() -> !dialog()), "the back action closes the dialog");
        expect(activity.hasWindowFocus(), "the activity stays");
        callbacks("without a dialog", false);
        shell("input keyevent KEYCODE_BACK");
        Screen.await("the background", () -> !activity.hasWindowFocus());
        boolean ends = Build.VERSION.SDK_INT < Build.VERSION_CODES.S;
        if (ends) {
            Screen.comes(activity::isDestroyed);
        } else {
            SystemClock.sleep(3000);
        }
        expect(
                activity.isDestroyed() == ends,
                "the next one " + (ends ? "ends" : "keeps") + " the activity");
    }

    /** Whether the window asks Android for the back action, which it tells since version 14. */
    private void callbacks(String when, boolean wanted) throws Exception {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            return;
        }
        String own = getTargetContext().getPackageName() + "/dev.smudge.SmudgeActivity";
        boolean asked = false;
        for (String line : shell("dumpsys activity " + own).split("\n")) {
            if (line.contains("Priority=")) {
                Log.i(TAG, when + ": " + line.trim());
                asked |= line.contains("Priority=0");
            }
        }
        expect(asked == wanted, when + (wanted ? " a" : " no") + " callback is registered");
    }

    private boolean dialog() {
        Bitmap shown = Screen.copy(activity);
        return shown.getPixel(shown.getWidth() / 2, shown.getHeight() / 2) == DIALOG;
    }

    /** What Android says of the top, the bottom and the keyboard, in pixels. */
    @SuppressWarnings("deprecation")
    private int[] system() {
        View decor = activity.getWindow().getDecorView();
        WindowInsets insets = decor.getRootWindowInsets();
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.R) {
            int bar = insets.getStableInsetBottom();
            return new int[] {
                insets.getSystemWindowInsetTop(), bar, insets.getSystemWindowInsetBottom()
            };
        }
        Insets bars =
                insets.getInsets(
                        WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
        return new int[] {bars.top, bars.bottom, insets.getInsets(WindowInsets.Type.ime()).bottom};
    }

    /** Reads the lengths of the bars, in logical pixels. */
    private float[] bars() {
        Bitmap shown = Screen.copy(activity);
        float[] lengths = new float[SIZES + SAMPLED.length];
        float density = density();
        int start = Math.round(40 * density);
        for (int at = 0; at < lengths.length; at++) {
            int y = Math.round((60 + 16 * at + 5) * density);
            int end = start;
            while (end < shown.getWidth() && shown.getPixel(end, y) == WHITE) {
                end++;
            }
            lengths[at] = (end - start) / density;
        }
        return lengths;
    }

    private float density() {
        return activity.getResources().getDisplayMetrics().density;
    }

    private String shell(String command) throws Exception {
        ParcelFileDescriptor output = getUiAutomation().executeShellCommand(command);
        ByteArrayOutputStream text = new ByteArrayOutputStream();
        try (InputStream input = new ParcelFileDescriptor.AutoCloseInputStream(output)) {
            byte[] bytes = new byte[8192];
            for (int read; (read = input.read(bytes)) > 0; ) {
                text.write(bytes, 0, read);
            }
        }
        return text.toString("UTF-8");
    }

    /** Compares a length in logical pixels with one in pixels. */
    private void same(String what, float found, int pixels) {
        float wanted = pixels / density();
        expect(
                Math.abs(found - wanted) < 1,
                String.format(Locale.ROOT, "%s: %.2f, and Android says %.2f", what, found, wanted));
    }

    private void expect(boolean holds, String what) {
        Log.i(TAG, (holds ? "ok " : "FAILED ") + what);
        if (!holds && failure == null) {
            failure = what;
        }
    }
}

package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.res.Configuration;
import android.content.res.Resources;
import android.content.res.TypedArray;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.Drawable;
import android.os.Build;
import android.os.Bundle;
import android.os.ParcelFileDescriptor.AutoCloseInputStream;
import android.os.SystemClock;
import android.system.Os;
import android.util.Log;
import android.view.MotionEvent;
import android.view.View;
import android.view.WindowInsetsController;
import java.io.IOException;
import java.io.InputStream;
import java.util.Scanner;

/**
 * Changes how the person wants apps to look while the app runs, and compares what the app shows
 * with that. No change may make the activity anew.
 */
public final class Looks extends Instrumentation {
    private static final String TAG = "smudge-check";

    /** The squares from the top, as {@code src/lib.rs} orders them, and the window behind them. */
    private static final int DARK = 0;

    private static final int STILL = 1;
    private static final int ACCENT = 2;
    private static final int BORDER = 3;
    private static final int WINDOW = -1;

    private static final int NIGHT = Color.rgb(0x1e, 0x1e, 0x1e);
    private static final String SPEED = "global animator_duration_scale";
    private static final String CONTRAST = "secure contrast_level";
    private static final String PALETTE = "secure theme_customization_overlay_packages";

    private Activity activity;
    private volatile Activity newest;
    private String failure;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    /** Notes the newest activity. */
    @Override
    public void callActivityOnCreate(Activity created, Bundle state) {
        super.callActivityOnCreate(created, state);
        newest = created;
    }

    @Override
    public void onStart() {
        super.onStart();
        Bundle result = new Bundle();
        try {
            steps();
        } catch (Exception error) {
            failure = "stopped by " + error;
        } finally {
            shell("cmd uimode night no");
            shell("settings put " + SPEED + " 1");
            shell("settings delete " + CONTRAST);
            shell("settings delete " + PALETTE);
        }
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private void steps() throws Exception {
        Os.setenv("SMUDGE_SCENE", "looks", true);
        shell("settings put " + SPEED + " 1");
        night(false);
        open();
        scheme(false, "from the start");
        Activity first = activity;
        night(true);
        scheme(true, "while the app runs");
        night(false);
        scheme(false, "again");

        expect(square(STILL) == Color.BLACK, "the app moves");
        shell("settings put " + SPEED + " 0");
        expect(Screen.comes(() -> square(STILL) == Color.WHITE), "it stands still without animations");
        int[] bars = lightBars();
        expect(bars[0] == 0 && bars[1] != 0, "only the bar on the dark header has light icons");
        shell("settings put " + SPEED + " 1");
        expect(Screen.comes(() -> square(STILL) == Color.BLACK), "it moves again");

        accent();
        contrast();
        expect(newest == first && !first.isDestroyed(), "the activity is still the first one");
        ComponentName app = activity.getComponentName();
        end(activity);
        night(true);
        open();
        scheme(true, "from the start");
        end(activity);
        night(false);
        beside(app);
    }

    /** Another window can have a display of its own, whose settings are not those of the app. */
    private void beside(ComponentName app) throws Exception {
        Activity[] two = Screen.openTwo(app, this::shell, () -> newest);
        activity = two[1];
        View shows = activity.getWindow().getDecorView();
        long now = SystemClock.uptimeMillis();
        MotionEvent down = MotionEvent.obtain(now, now, MotionEvent.ACTION_DOWN, 200, 400, 0);
        MotionEvent up = MotionEvent.obtain(now, now, MotionEvent.ACTION_CANCEL, 200, 400, 0);
        runOnMainSync(
                () -> {
                    shows.dispatchTouchEvent(down);
                    shows.dispatchTouchEvent(up);
                });
        darken(two[1], true);
        expect(Screen.comes(() -> square(DARK) == Color.WHITE), "a dark window that has the app counts");
        darken(two[1], false);
        expect(Screen.comes(() -> square(DARK) == Color.BLACK), "it is light again");
        darken(two[0], true);
        expect(square(DARK) == Color.BLACK, "a dark window without the app changes nothing");
        end(two[1]);
        end(two[0]);
    }

    /** Gives one window alone the dark theme or the light one, as its display can. */
    @SuppressWarnings("deprecation")
    private void darken(Activity one, boolean dark) {
        Resources own = one.getResources();
        Configuration changed = new Configuration(own.getConfiguration());
        changed.uiMode &= ~Configuration.UI_MODE_NIGHT_MASK;
        changed.uiMode |=
                dark ? Configuration.UI_MODE_NIGHT_YES : Configuration.UI_MODE_NIGHT_NO;
        runOnMainSync(
                () -> {
                    own.updateConfiguration(changed, own.getDisplayMetrics());
                    one.getWindow().getDecorView().dispatchConfigurationChanged(changed);
                });
        SystemClock.sleep(1500);
    }

    private void end(Activity ended) {
        runOnMainSync(ended::finish);
        Screen.await("the end of the activity", ended::isDestroyed);
    }

    private void open() throws Exception {
        Context app = getTargetContext();
        Intent open = app.getPackageManager().getLaunchIntentForPackage(app.getPackageName());
        activity = startActivitySync(open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        Screen.await("the focus", activity::hasWindowFocus);
        SystemClock.sleep(1500);
    }

    /** Switches the dark theme of the system. */
    private void night(boolean on) {
        String wanted = on ? "yes" : "no";
        String now = shell("cmd uimode night " + wanted);
        if (!now.endsWith(wanted)) {
            throw new IllegalStateException("the system keeps its theme, " + now);
        }
        SystemClock.sleep(3000);
        activity = newest;
    }

    /** Compares the app, the icons of the bars, and the color that the window begins in. */
    private void scheme(boolean dark, String when) {
        String which = (dark ? "dark " : "light ") + when;
        Screen.await("the dark theme or the light one", () -> newest.hasWindowFocus());
        activity = newest;
        expect(Screen.comes(() -> (square(DARK) == Color.WHITE) == dark), "the app is " + which);
        int window = dark ? NIGHT : Color.WHITE;
        expect(Screen.comes(() -> square(WINDOW) == window), "the window is " + which);
        Screen.comes(() -> lightBars()[0] != 0 == !dark && lightBars()[1] != 0 == !dark);
        int[] bars = lightBars();
        expect((bars[0] != 0) == !dark, "the icons at the top are right for " + which);
        expect((bars[1] != 0) == !dark, "the icons at the bottom are right for " + which);
        Drawable behind = activity.getWindow().getDecorView().getBackground();
        expect(
                behind instanceof ColorDrawable && ((ColorDrawable) behind).getColor() == window,
                "the background of the window is " + which);
        Configuration changed = activity.getResources().getConfiguration();
        Context context = activity.createConfigurationContext(changed);
        context.setTheme(activity.getApplicationInfo().theme);
        TypedArray theme =
                context.obtainStyledAttributes(new int[] {android.R.attr.windowBackground});
        expect(theme.getColor(0, 0) == window, "a window begins " + which);
        theme.recycle();
    }

    /** Not zero where Android draws dark icons, for the bar at the top and the one below. */
    @SuppressWarnings("deprecation")
    private int[] lightBars() {
        View decor = activity.getWindow().getDecorView();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            int now = decor.getWindowInsetsController().getSystemBarsAppearance();
            return new int[] {
                now & WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS,
                now & WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS
            };
        }
        int now = decor.getSystemUiVisibility();
        return new int[] {
            now & View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR,
            now & View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR
        };
    }

    private void accent() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return;
        }
        int before = activity.getColor(android.R.color.system_accent1_500);
        expect(square(ACCENT) == before, "the accent is the one of the system");
        shell(
                "settings put "
                        + PALETTE
                        + " {\"android.theme.customization.system_palette\":\"B3261E\","
                        + "\"android.theme.customization.accent_color\":\"B3261E\","
                        + "\"android.theme.customization.color_source\":\"preset\"}");
        Screen.await(
                "another palette",
                () -> newest.getColor(android.R.color.system_accent1_500) != before);
        activity = newest;
        int after = activity.getColor(android.R.color.system_accent1_500);
        Screen.comes(() -> square(ACCENT) == after);
        String colors = Integer.toHexString(square(ACCENT)) + ", " + Integer.toHexString(after);
        expect(square(ACCENT) == after, "the accent follows another palette: " + colors);
    }

    private void contrast() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            return;
        }
        int before = square(BORDER);
        shell("settings put " + CONTRAST + " 1.0");
        expect(Screen.comes(() -> square(BORDER) != before), "more contrast changes the palette");
        shell("input keyevent KEYCODE_HOME");
        SystemClock.sleep(3000);
        shell("settings put " + CONTRAST + " 0.0");
        SystemClock.sleep(1000);
        shell("am start -n " + activity.getComponentName().flattenToString());
        Screen.await("the app again", activity::hasWindowFocus);
        activity = newest;
        expect(Screen.comes(() -> square(BORDER) == before), "less contrast counts after the app was away");
    }

    /** Reads the color of a square, or of the window beside them. */
    private int square(int at) {
        Bitmap shown = Screen.copy(activity);
        float density = activity.getResources().getDisplayMetrics().density;
        int x = Math.round((at == WINDOW ? 200 : 60) * density);
        return shown.getPixel(x, Math.round((100 + 60 * Math.max(at, 0)) * density));
    }

    private String shell(String command) {
        try (InputStream said =
                new AutoCloseInputStream(getUiAutomation().executeShellCommand(command))) {
            Scanner all = new Scanner(said, "UTF-8").useDelimiter("\\A");
            return all.hasNext() ? all.next().trim() : "";
        } catch (IOException error) {
            throw new IllegalStateException(command, error);
        }
    }

    private void expect(boolean holds, String what) {
        Log.i(TAG, (holds ? "ok " : "FAILED ") + what);
        if (!holds && failure == null) {
            failure = what;
        }
    }
}

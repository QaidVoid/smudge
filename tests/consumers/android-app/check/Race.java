package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.os.BatteryManager;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.PowerManager;
import android.os.SystemClock;
import android.util.Log;
import android.view.Display;
import android.view.View;
import android.view.ViewGroup;
import android.view.Window.OnFrameMetricsAvailableListener;
import android.view.WindowManager;
import android.widget.ListView;
import java.util.Locale;

/**
 * Scrolls a list of the app and the same list made of Android's own views under the same finger, in
 * the same window and in the order app, views, views, app, so a phone that gets warm slows both.
 * The argument {@code scene} is {@code cards} or {@code rows}, and {@code seconds} the time of each
 * turn. The argument {@code turns} names other turns with commas between them: {@code views} or a
 * list of the app. It logs the times and has no limit for them.
 */
public final class Race extends Instrumentation {
    private static final String TAG = "smudge-check";

    /** The name of a turn of Android's own views. */
    private static final String VIEWS = "views";

    /** How far the finger moves in a second, in logical pixels. */
    private static final int SPEED = 1000;

    private String scene;
    private String[] turns;

    /** Whether the times without a window follow the usual turns. */
    private boolean whole;
    private int seconds;
    private Activity activity;
    private float density;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        scene = arguments.getString("scene");
        whole = !arguments.containsKey("turns");
        String both = scene + "," + VIEWS;
        turns = arguments.getString("turns", both + "," + VIEWS + "," + scene).split(",");
        seconds = Integer.parseInt(arguments.getString("seconds", "15"));
        start();
    }

    @Override
    public void onStart() {
        super.onStart();
        String result = "PASSED";
        Folder folder = new Folder(getTargetContext());
        try {
            folder.open();
            try {
                race(folder);
            } finally {
                folder.close();
            }
        } catch (Exception error) {
            result = "FAILED: stopped by " + error;
        }
        Bundle results = new Bundle();
        results.putString("result", result);
        finish(result.equals("PASSED") ? Activity.RESULT_OK : Activity.RESULT_CANCELED, results);
    }

    private void race(Folder folder) throws Exception {
        Context app = getTargetContext();
        activity =
                startActivitySync(
                        app.getPackageManager().getLaunchIntentForPackage(app.getPackageName()));
        int awake = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON;
        runOnMainSync(() -> activity.getWindow().addFlags(awake));
        Screen.await("the focus", () -> activity.hasWindowFocus());
        density = activity.getResources().getDisplayMetrics().density;
        View own = ((ViewGroup) activity.findViewById(android.R.id.content)).getChildAt(0);
        ListView[] views = new ListView[1];
        runOnMainSync(
                () -> {
                    views[0] = Plain.list(activity, !scene.equals("rows"));
                    views[0].setVisibility(View.INVISIBLE);
                    ViewGroup.LayoutParams whole =
                            new ViewGroup.LayoutParams(own.getWidth(), own.getHeight());
                    activity.addContentView(views[0], whole);
                });
        for (String turn : turns) {
            View shown = turn.equals(VIEWS) ? views[0] : own;
            if (shown == own) {
                folder.ask(turn, own.getWidth(), own.getHeight(), density, false);
            }
            runOnMainSync(
                    () -> {
                        own.setVisibility(shown == own ? View.VISIBLE : View.INVISIBLE);
                        views[0].setVisibility(shown == own ? View.INVISIBLE : View.VISIBLE);
                    });
            SystemClock.sleep(2500);
            turn(shown == own ? "app, " + turn : turn, own.getWidth(), own.getHeight());
        }
        if (!whole) {
            return;
        }
        String profile = folder.ask("profile-" + scene, own.getWidth(), own.getHeight(), density, false);
        for (String line : profile.split("\n")) {
            Log.i(TAG, "without a window, " + line);
        }
    }

    /** Scrolls down and back once, and logs the frames. */
    private void turn(String name, int width, int height) throws Exception {
        Display display = activity.getWindow().getDecorView().getDisplay();
        runOnMainSync(() -> hurry(display));
        SystemClock.sleep(500);
        heat(name);
        Frames frames = new Frames();
        HandlerThread thread = new HandlerThread("frame times");
        thread.start();
        OnFrameMetricsAvailableListener listener =
                (window, metrics, unreported) -> frames.add(metrics, unreported);
        float speed = SPEED * density;
        Finger finger =
                new Finger(
                        this,
                        activity,
                        width / 2f,
                        height * 0.8f,
                        speed,
                        speed * seconds / 2);
        finger.start();
        SystemClock.sleep(300);
        activity.getWindow()
                .addOnFrameMetricsAvailableListener(listener, new Handler(thread.getLooper()));
        int moves = finger.moves;
        SystemClock.sleep(seconds * 1000L);
        moves = finger.moves - moves;
        activity.getWindow().removeOnFrameMetricsAvailableListener(listener);
        finger.away();
        thread.quitSafely();
        Display.Mode mode = display.getMode();
        int count = frames.log(TAG, name, mode.getRefreshRate());
        Log.i(TAG, name + ": " + moves + " moves of the finger gave " + count + " frames");
        if (moves <= count) {
            throw new IllegalStateException("the finger was slower than the frames of " + name);
        }
        if (mode.getModeId() != best(display).getModeId()) {
            Log.w(TAG, "NOT AT THE FASTEST RATE: " + mode + ", power saving " + saving());
            for (Display.Mode other : display.getSupportedModes()) {
                Log.w(TAG, "the display also has " + other);
            }
        }
    }

    /** Asks for the display's fastest rate, which the app also does for itself while it moves. */
    private void hurry(Display display) {
        WindowManager.LayoutParams attributes = activity.getWindow().getAttributes();
        attributes.preferredDisplayModeId = best(display).getModeId();
        activity.getWindow().setAttributes(attributes);
    }

    /** Returns the fastest mode of the display in its present size. */
    private static Display.Mode best(Display display) {
        Display.Mode best = display.getMode();
        for (Display.Mode mode : display.getSupportedModes()) {
            if (mode.getPhysicalWidth() == best.getPhysicalWidth()
                    && mode.getPhysicalHeight() == best.getPhysicalHeight()
                    && mode.getRefreshRate() > best.getRefreshRate()) {
                best = mode;
            }
        }
        return best;
    }

    private boolean saving() {
        return getTargetContext().getSystemService(PowerManager.class).isPowerSaveMode();
    }

    /** Logs how warm the device is. */
    private void heat(String name) {
        Context app = getTargetContext();
        int status = app.getSystemService(PowerManager.class).getCurrentThermalStatus();
        Intent battery =
                app.registerReceiver(null, new IntentFilter(Intent.ACTION_BATTERY_CHANGED));
        int tenths = battery == null ? 0 : battery.getIntExtra(BatteryManager.EXTRA_TEMPERATURE, 0);
        String text = "%s: thermal status %d, battery %.1f degrees";
        Log.i(TAG, String.format(Locale.ROOT, text, name, status, tenths / 10.0));
    }
}

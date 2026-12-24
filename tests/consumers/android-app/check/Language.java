package dev.smudge.consumer.check;

import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.Activity;
import android.app.Instrumentation;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.graphics.Bitmap;
import android.graphics.Color;
import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.os.ParcelFileDescriptor.AutoCloseInputStream;
import android.os.SystemClock;
import android.system.Os;
import android.util.Log;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import java.io.IOException;
import java.io.InputStream;
import java.util.Arrays;
import java.util.Scanner;

/**
 * Changes the languages of the system while the app runs, while the keyboard composes a word and
 * while a finger holds a list, and compares what the app shows with that. No change may make the
 * activity anew. {@code src/language.rs} has the places.
 */
public final class Language extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final String CLOCK = "system time_12_24";
    private static final String ARABIC = "ar-EG,en-US";
    private static final String ENGLISH = "en-US,ar-EG";

    /** Android names the text of an item in its floating toolbar so. */
    private static final String ITEM = "android:id/floating_toolbar_menu_item_text";

    private static final int GREEN = Color.rgb(0, 160, 0);

    /** The middles of the two squares, the field and the list, from the top. */
    private static final int SPOKEN = 100;

    private static final int HOURS = 140;
    private static final int FIELD = 190;
    private static final int LIST = 370;

    private Activity activity;
    private volatile Activity newest;
    private String spoken;
    private String own;
    private String clock;
    private String keyboard;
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
            AccessibilityServiceInfo info = getUiAutomation().getServiceInfo();
            info.flags |=
                    AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
                            | AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS;
            getUiAutomation().setServiceInfo(info);
            spoken = speak("");
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                String app = getTargetContext().getPackageName();
                String said = shell("cmd locale get-app-locales " + app + " --user 0");
                own = said.substring(said.indexOf('[') + 1, said.indexOf(']'));
                alone("");
            }
            clock = shell("settings get " + CLOCK);
            keyboard = shell("settings get secure default_input_method");
            steps();
        } catch (Exception error) {
            failure = "stopped by " + error;
        } finally {
            if (own != null) {
                alone(own);
            }
            if (spoken != null) {
                speak(spoken);
            }
            if (clock != null) {
                boolean unset = clock.equals("null");
                shell("settings " + (unset ? "delete " + CLOCK : "put " + CLOCK + " " + clock));
            }
        }
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private void steps() throws Exception {
        shell("settings put " + CLOCK + " 24");
        change(ENGLISH);
        open("language");
        Activity first = activity;
        shows(false, Color.BLACK, "in English");
        change(ARABIC);
        shows(true, Color.WHITE, "after a change to Arabic");
        change("fr-FR");
        shows(false, Color.BLACK, "in a language that the app lacks");
        compose();
        menu(true);
        drag();
        change(ENGLISH);
        menu(false);
        change(ARABIC);
        expect(at(HOURS, true) == Color.WHITE, "the clock counts 24 hours");
        shell("input keyevent KEYCODE_HOME");
        SystemClock.sleep(2000);
        shell("settings put " + CLOCK + " 12");
        shell("am start -n " + activity.getComponentName().flattenToString());
        Screen.await("the app again", activity::hasWindowFocus);
        SystemClock.sleep(1500);
        expect(at(HOURS, true) == Color.BLACK, "the clock counts twelve hours after a change");
        expect(newest == first && !first.isDestroyed(), "the activity is still the first one");
        end();

        open("language");
        shows(true, Color.WHITE, "from the start");
        end();
        open("untranslated");
        shows(false, GREEN, "without texts in Arabic");
        change(ENGLISH);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            end();
            open("language");
            shows(false, Color.BLACK, "before the choice for this app");
            alone("ar");
            shows(true, Color.WHITE, "in Arabic for this app alone");
            alone("");
            shows(false, Color.BLACK, "after the choice for this app");
        }
        end();
    }

    /**
     * The app keeps the word that is composed. The keyboard of the system marks words by itself and
     * ends a word when the language changes, so {@link Keys} stands in for it, which leaves a field
     * with a text alone.
     */
    private void compose() {
        change(ENGLISH);
        String quiet = new ComponentName(getContext(), Keys.class).flattenToShortString();
        shell("ime enable " + quiet);
        shell("ime set " + quiet);
        touch(MotionEvent.ACTION_DOWN, 150, FIELD);
        touch(MotionEvent.ACTION_UP, 150, FIELD);
        SystemClock.sleep(1000);
        InputConnection[] field = new InputConnection[1];
        CharSequence[] text = new CharSequence[1];
        runOnMainSync(
                () -> {
                    field[0] = view().onCreateInputConnection(new EditorInfo());
                    field[0].setSelection(5, 5);
                    field[0].commitText(" ", 1);
                    field[0].setComposingText("Has", 1);
                });
        change(ARABIC);
        runOnMainSync(
                () -> {
                    field[0].setComposingText("Hassan", 1);
                    field[0].finishComposingText();
                    text[0] = field[0].getTextBeforeCursor(100, 0);
                });
        shell("ime set " + keyboard);
        SystemClock.sleep(1000);
        expect("Layla Hassan".contentEquals(text[0]), "the word is written once: " + text[0]);
        shows(true, Color.WHITE, "after the word");
    }

    /** The menu of Android over a selection has the direction of its own language. */
    private void menu(boolean mirrored) {
        View decor = activity.getWindow().getDecorView();
        float density = activity.getResources().getDisplayMetrics().density;
        int x = mirrored ? Math.round(decor.getWidth() / density) - 30 : 30;
        touch(MotionEvent.ACTION_DOWN, x, FIELD);
        SystemClock.sleep(900);
        touch(MotionEvent.ACTION_UP, x, FIELD);
        Rect[] items = new Rect[2];
        boolean both =
                Screen.comes(
                        () -> {
                            items[0] = item(activity.getString(android.R.string.cut));
                            items[1] = item(activity.getString(android.R.string.copy));
                            return items[0] != null && items[1] != null;
                        });
        expect(
                both && (items[0].left > items[1].left) == mirrored,
                "the menu begins where its language does, " + Arrays.toString(items));
        touch(MotionEvent.ACTION_DOWN, x, FIELD);
        touch(MotionEvent.ACTION_UP, x, FIELD);
        SystemClock.sleep(1000);
    }

    /** Where the menu shows an item, or null. */
    private Rect item(String label) {
        for (AccessibilityWindowInfo window : getUiAutomation().getWindows()) {
            AccessibilityNodeInfo root = window.getRoot();
            if (root == null) {
                continue;
            }
            for (AccessibilityNodeInfo node : root.findAccessibilityNodeInfosByViewId(ITEM)) {
                if (node.isVisibleToUser() && label.contentEquals(node.getText())) {
                    Rect place = new Rect();
                    node.getBoundsInScreen(place);
                    return place;
                }
            }
        }
        return null;
    }

    /** The list stays with the finger that holds it. */
    private void drag() {
        change(ENGLISH);
        touch(MotionEvent.ACTION_DOWN, 60, LIST);
        for (int y = LIST; y >= LIST - 220; y -= 10) {
            touch(MotionEvent.ACTION_MOVE, 60, y);
        }
        SystemClock.sleep(500);
        int before = band(false);
        expect(before >= 2, "the finger moves the list, " + before);
        change(ARABIC);
        expect(band(true) == before, "the change does not move the list, " + band(true));
        for (int y = LIST - 220; y >= LIST - 320; y -= 10) {
            touch(MotionEvent.ACTION_MOVE, 60, y);
        }
        SystemClock.sleep(500);
        expect(band(true) == before + 1, "the finger moves it on, " + band(true));
        touch(MotionEvent.ACTION_MOVE, 60, LIST - 320);
        touch(MotionEvent.ACTION_UP, 60, LIST - 320);
        SystemClock.sleep(1500);
        expect(band(true) == before + 1, "it rests once the finger is gone, " + band(true));
    }

    /** The number of the band in the middle of the list. */
    private int band(boolean mirrored) {
        return Math.round(Color.red(at(LIST, mirrored)) / 4f);
    }

    private void shows(boolean mirrored, int color, String when) {
        expect(at(SPOKEN, mirrored) == color, "the language is right " + when);
        int other = at(SPOKEN, !mirrored);
        expect(other != color, "nothing is left at the other edge " + when);
        View field = view();
        while (field instanceof ViewGroup) {
            field = ((ViewGroup) field).getChildAt(0);
        }
        int direction = field.getLayoutDirection();
        int[] place = new int[2];
        field.getLocationInWindow(place);
        expect(
                (direction == View.LAYOUT_DIRECTION_RTL) == mirrored,
                "a view of Android has the direction of the app " + when);
        expect((place[0] > 0) == mirrored, "it is at the edge of the app " + when);
    }

    /** The color 20 logical pixels from the left edge, or from the right one. */
    private int at(int y, boolean right) {
        Bitmap shown = Screen.copy(activity);
        float density = activity.getResources().getDisplayMetrics().density;
        int x = Math.round(20 * density);
        return shown.getPixel(right ? shown.getWidth() - x : x, Math.round(y * density));
    }

    private void touch(int action, int x, int y) {
        float density = activity.getResources().getDisplayMetrics().density;
        long now = SystemClock.uptimeMillis();
        MotionEvent event = MotionEvent.obtain(now, now, action, x * density, y * density, 0);
        runOnMainSync(() -> activity.getWindow().getDecorView().dispatchTouchEvent(event));
        SystemClock.sleep(16);
    }

    private View view() {
        ViewGroup content = activity.findViewById(android.R.id.content);
        return content.getChildAt(0);
    }

    private void open(String scene) throws Exception {
        Os.setenv("SMUDGE_SCENE", scene, true);
        Context app = getTargetContext();
        Intent open = app.getPackageManager().getLaunchIntentForPackage(app.getPackageName());
        activity = startActivitySync(open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        Screen.await("the focus", activity::hasWindowFocus);
        SystemClock.sleep(1500);
    }

    private void end() {
        runOnMainSync(activity::finish);
        Screen.await("the end of the activity", activity::isDestroyed);
    }

    /** Changes the languages of the system. */
    private void change(String languages) {
        speak(languages);
        Screen.await("the system in " + languages, () -> speak("").equals(languages));
        SystemClock.sleep(1500);
    }

    /** Changes the language of this app alone, as the settings of Android do. */
    private void alone(String languages) {
        String app = getTargetContext().getPackageName();
        shell("cmd locale set-app-locales " + app + " --user 0 --locales " + languages);
        SystemClock.sleep(2500);
    }

    private String speak(String languages) {
        String checks = getContext().getPackageCodePath();
        String name = Speak.class.getName();
        String command = "env CLASSPATH=" + checks + " app_process / " + name + " " + languages;
        return shell(command.trim());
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

package dev.smudge.consumer.check;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.Activity;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.graphics.Rect;
import android.os.Build;
import android.os.Bundle;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import android.system.Os;
import android.text.InputType;
import android.util.Log;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityWindowInfo;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.widget.EditText;
import android.widget.FrameLayout;
import java.io.IOException;
import java.io.InputStream;
import java.lang.reflect.Method;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeSet;

/**
 * Opens the menu over the fields of {@code src/typing.rs} and over an {@link EditText} at the same
 * place, with a finger, and compares when it opens, what it holds and what each item does. Then it
 * opens it while the app calls Java code of its own, and over the text of {@code src/reading.rs}. It
 * also compares what the finger feels, where Android tells. It writes to the clipboard, so it refuses
 * to run on a phone.
 */
public final class Menus extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final String TEXT = "wonderful day";
    private static final String HELD = "held";

    /** Android names the text of an item in its floating toolbar so. */
    private static final String ITEM = "android:id/floating_toolbar_menu_item_text";

    private static final String MORE = "android:id/overflow";

    /** The items that both sides are compared by. An EditText also shares and fills in. */
    private final List<String> labels = new ArrayList<>();

    private Activity activity;
    private View view;
    private EditText edit;
    private ClipboardManager clipboard;
    private UiAutomation system;
    private Effects effects;
    private float density;
    private String failure;

    /** A field that a finger works on. */
    private abstract static class Side {
        /** The left end of the text and the middle and the end of its line, in pixels. */
        float left;

        float middle;
        float bottom;

        abstract void begin(String text);

        /** The text with its selection. */
        abstract String state();

        /** Where the selection starts. Unlike the state it can be asked for again and again. */
        abstract int start();
    }

    private final class Reference extends Side {
        private final int type;

        Reference(int type) {
            this.type = InputType.TYPE_CLASS_TEXT | type;
        }

        @Override
        void begin(String text) {
            main(
                    () -> {
                        edit.setVisibility(View.VISIBLE);
                        edit.setInputType(type);
                        edit.setText(text);
                        edit.requestFocus();
                    });
            waitForIdleSync();
            int[] at = new int[2];
            edit.getLocationOnScreen(at);
            left = at[0] + edit.getTotalPaddingLeft();
            middle = at[1] + edit.getHeight() * 0.5f;
            bottom = at[1] + edit.getTotalPaddingTop() + edit.getLayout().getLineBottom(0);
        }

        @Override
        String state() {
            return edit.getText() + " " + edit.getSelectionStart() + " " + edit.getSelectionEnd();
        }

        @Override
        int start() {
            return edit.getSelectionStart();
        }
    }

    private final class Own extends Side {
        private final float top;
        private final float shown;

        /** The field at {@code top}, whose text can be read in the one at {@code shown}. */
        Own(float top, float shown) {
            this.top = top;
            this.shown = shown;
        }

        @Override
        void begin(String text) {
            main(
                    () -> {
                        edit.setVisibility(View.GONE);
                        view.requestFocus();
                    });
            int[] at = new int[2];
            view.getLocationOnScreen(at);
            left = at[0] + 20 * density;
            middle = at[1] + top * density;
            bottom = middle + 10 * density;
            tap(left + 200 * density, middle);
            SystemClock.sleep(500);
            main(
                    () -> {
                        InputConnection connection = connect(new EditorInfo());
                        connection.finishComposingText();
                        connection.performContextMenuAction(android.R.id.selectAll);
                        connection.commitText(text, 1);
                    });
        }

        private InputConnection connect(EditorInfo info) {
            return view.onCreateInputConnection(info);
        }

        @Override
        String state() {
            EditorInfo info = new EditorInfo();
            String[] text = new String[1];
            main(() -> connect(info));
            if (shown != top) {
                tap(left + 200 * density, middle + (shown - top) * density);
                SystemClock.sleep(200);
            }
            main(
                    () -> {
                        InputConnection connection = connect(new EditorInfo());
                        connection.performContextMenuAction(android.R.id.selectAll);
                        CharSequence all = connection.getSelectedText(0);
                        text[0] = all == null ? "" : all.toString();
                        connection.setSelection(info.initialSelStart, info.initialSelEnd);
                    });
            return text[0] + " " + info.initialSelStart + " " + info.initialSelEnd;
        }

        @Override
        int start() {
            EditorInfo info = new EditorInfo();
            main(() -> connect(info));
            return info.initialSelStart;
        }
    }

    /** What a finger does on a field. */
    private interface Gesture {
        void run(Side side);
    }

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    @Override
    public void onStart() {
        super.onStart();
        try {
            if (!Build.HARDWARE.equals("ranchu")) {
                throw new IllegalStateException("a device that is no emulator");
            }
            open();
            compare();
            secrets();
            returns();
            early();
            scrolls();
            lives();
            calls();
            reads();
        } catch (Exception error) {
            Log.i(TAG, "stopped", error);
            failure = "stopped by " + error;
        }
        Bundle result = new Bundle();
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private void open() throws Exception {
        system = getUiAutomation();
        AccessibilityServiceInfo info = system.getServiceInfo();
        info.flags |=
                AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS
                        | AccessibilityServiceInfo.FLAG_REPORT_VIEW_IDS;
        system.setServiceInfo(info);
        effects = new Effects(this);
        launch("typing");
        density = activity.getResources().getDisplayMetrics().density;
        clipboard = activity.getSystemService(ClipboardManager.class);
        for (int label :
                new int[] {
                    android.R.string.cut,
                    android.R.string.copy,
                    android.R.string.paste,
                    android.R.string.selectAll
                }) {
            labels.add(activity.getString(label));
        }
        main(
                () -> {
                    edit = new EditText(activity);
                    edit.setBackgroundColor(0xffffffff);
                    FrameLayout.LayoutParams place =
                            new FrameLayout.LayoutParams(
                                    (int) (280 * density), (int) (48 * density));
                    place.leftMargin = (int) (20 * density);
                    place.topMargin = (int) (166 * density);
                    activity.addContentView(edit, place);
                });
    }

    /** Opens the app with one of its scenes. */
    private void launch(String scene) throws Exception {
        Os.setenv("SMUDGE_SCENE", scene, true);
        Context app = getTargetContext();
        Intent open = app.getPackageManager().getLaunchIntentForPackage(app.getPackageName());
        activity = startActivitySync(open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        Screen.await("the focus", activity::hasWindowFocus);
        SystemClock.sleep(2000);
        view = ((ViewGroup) activity.findViewById(android.R.id.content)).getChildAt(0);
    }

    /** Compares what opens the menu, what it holds and what each item leaves behind. */
    private void compare() {
        Side[] sides = {new Reference(0), new Own(190, 190)};
        Map<String, Gesture> gestures = new LinkedHashMap<>();
        gestures.put("a long press on a word", side -> press(side.left + 30 * density, side.middle));
        gestures.put("a double tap on a word", side -> twice(side.left + 30 * density, side.middle));
        gestures.put("a tap", side -> tap(side.left + 1, side.middle));
        gestures.put(
                "a tap on the handle",
                side -> {
                    tap(side.left + 1, side.middle);
                    SystemClock.sleep(700);
                    tap(side.left + 1, side.bottom + 12 * density);
                });
        for (boolean empty : new boolean[] {false, true}) {
            for (Map.Entry<String, Gesture> gesture : gestures.entrySet()) {
                if (empty && gesture.getKey().endsWith("handle")) {
                    continue;
                }
                String name = gesture.getKey() + (empty ? " in an empty field" : "");
                String[] found = new String[2];
                for (int at = 0; at < 2; at++) {
                    hold(HELD);
                    sides[at].begin(empty ? "" : TEXT);
                    SystemClock.sleep(400);
                    effects.next();
                    gesture.getValue().run(sides[at]);
                    boolean comes =
                            at == 0
                                    ? edit.getSelectionStart() != edit.getSelectionEnd()
                                    : !found[0].startsWith("[]");
                    Map<String, Rect> menu = menu(comes ? 20000 : 1500);
                    found[at] = known(menu) + " feeling " + effects.next();
                    found[at] += " in " + sides[at].state();
                    if (at == 1) {
                        only(menu, name);
                        clear(menu, sides[at], name);
                    }
                }
                same(name, found);
            }
        }
        for (String label : labels) {
            String[] found = new String[2];
            for (int at = 0; at < 2; at++) {
                hold(HELD);
                sides[at].begin(TEXT);
                SystemClock.sleep(400);
                press(sides[at].left + 30 * density, sides[at].middle);
                choose(label);
                SystemClock.sleep(600);
                String menu = known(menu());
                found[at] = menu + " in " + sides[at].state() + " with " + held();
                if (labels.indexOf(label) < 2) {
                    tap(sides[at].left + 1, sides[at].middle);
                    found[at] += " and after a tap " + known(menu());
                }
            }
            same("the item " + label, found);
        }
    }

    /** Compares which menus come back after another window and after another app. */
    private void returns() {
        Side[] sides = {new Reference(0), new Own(190, 190)};
        for (boolean home : new boolean[] {false, true}) {
            for (String text : new String[] {TEXT, ""}) {
                String name = (home ? "another app" : "the notifications") + " over '" + text + "'";
                String[] found = new String[2];
                for (int at = 0; at < 2; at++) {
                    hold(HELD);
                    sides[at].begin(text);
                    SystemClock.sleep(400);
                    press(sides[at].left + 30 * density, sides[at].middle);
                    found[at] = known(menu());
                    leave(home);
                    found[at] += known(menu()) + " in " + sides[at].state();
                }
                same(name, found);
            }
        }
    }

    /** Goes to another window or to another app, and comes back. */
    private void leave(boolean home) {
        system.performGlobalAction(
                home
                        ? AccessibilityService.GLOBAL_ACTION_HOME
                        : AccessibilityService.GLOBAL_ACTION_NOTIFICATIONS);
        Screen.await("another window", () -> !activity.hasWindowFocus());
        SystemClock.sleep(1000);
        if (home) {
            String app = activity.getComponentName().flattenToString();
            String open = "am start -a android.intent.action.MAIN -c android.intent.category.LAUNCHER";
            try (InputStream said =
                    new ParcelFileDescriptor.AutoCloseInputStream(
                            system.executeShellCommand(open + " -n " + app))) {
                while (said.read() >= 0) {}
            } catch (IOException error) {
                throw new IllegalStateException(error);
            }
        } else {
            system.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK);
        }
        Screen.await("the focus", activity::hasWindowFocus);
        SystemClock.sleep(500);
    }

    /** What happens before the menu had time to open ends it as well. */
    private void early() {
        Side own = new Own(190, 190);
        float x = own(own);
        press(x, own.middle);
        main(
                () -> {
                    edit.setVisibility(View.VISIBLE);
                    edit.requestFocus();
                });
        holds(menu().isEmpty(), "another field ends a menu that is about to open");

        x = own(own);
        boolean keyboard = keyboard();
        press(x, own.middle);
        system.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK);
        holds(menu().isEmpty(), "the back action ends it too");
        holds(keyboard() == keyboard, "and leaves the keyboard, which was there: " + keyboard);
        holds(!activity.isFinishing() && activity.hasWindowFocus(), "and the app");
        holds(own.state().equals(TEXT + " 9 9"), "and ends the selection");
    }

    /** Begins with the text in the app's field, and returns where its first word is. */
    private float own(Side own) {
        hold(HELD);
        own.begin(TEXT);
        SystemClock.sleep(400);
        return own.left + 30 * density;
    }

    /** The menu hides while a text scrolls whose selection fills the field throughout. */
    private void scrolls() {
        Side area = new Own(110, 110);
        StringBuilder rows = new StringBuilder();
        for (int row = 0; row < 60; row++) {
            rows.append("some words in a row\n");
        }
        area.begin(rows + "the last");
        SystemClock.sleep(400);
        float x = area.left + 30 * density;
        press(x, area.middle);
        choose(activity.getString(android.R.string.selectAll));
        holds(!menu().isEmpty(), "the menu is open over a long text");
        long down = touch(0, MotionEvent.ACTION_DOWN, x, area.middle);
        for (int step = 1; step <= 12; step++) {
            touch(down, MotionEvent.ACTION_MOVE, x, area.middle + step * 12 * density);
            SystemClock.sleep(50);
        }
        Map<String, Rect> meanwhile = new LinkedHashMap<>();
        read(meanwhile);
        holds(meanwhile.isEmpty(), "it hides while the text scrolls");
        SystemClock.sleep(300);
        touch(down, MotionEvent.ACTION_UP, x, area.middle + 144 * density);
        holds(!menu().isEmpty(), "and comes back");
    }

    /** A field that keeps its text to itself offers no copy, also while it shows the text. */
    private void secrets() {
        String[] found = new String[2];
        Side[] sides = {
            new Reference(InputType.TYPE_TEXT_VARIATION_PASSWORD), new Own(290, 340),
        };
        for (int at = 0; at < 2; at++) {
            hold(HELD);
            sides[at].begin(TEXT);
            SystemClock.sleep(400);
            press(sides[at].left + 30 * density, sides[at].middle);
            found[at] = known(menu());
            choose(activity.getString(android.R.string.paste));
            Side side = sides[at];
            String field = at == 0 ? "the EditText" : "the app";
            Screen.await("the paste in " + field, () -> side.start() == HELD.length());
            found[at] += " and then " + side.state();
        }
        same("a hidden password", found);
        Side revealed = new Own(390, 340);
        revealed.begin(TEXT);
        SystemClock.sleep(400);
        press(revealed.left + 30 * density, revealed.middle);
        TreeSet<String> items = new TreeSet<>(menu().keySet());
        boolean kept = items.equals(new TreeSet<>(labels.subList(2, 4)));
        holds(kept, "a shown password offers no cut and no copy, but " + items);
    }

    /** Follows the menu through a drag, the back action and a turn. */
    private void lives() throws Exception {
        Side own = new Own(190, 190);
        float x = own(own);
        press(x, own.middle);
        holds(!menu().isEmpty(), "the menu is open");
        long down = touch(0, MotionEvent.ACTION_DOWN, x, own.middle);
        touch(down, MotionEvent.ACTION_UP, x, own.middle);
        holds(menu().isEmpty(), "a tap in the selection closes it");

        SystemClock.sleep(400);
        down = touch(0, MotionEvent.ACTION_DOWN, x, own.middle);
        SystemClock.sleep(ViewConfiguration.getLongPressTimeout() + 200);
        holds(menu().isEmpty(), "it waits for the finger");
        touch(down, MotionEvent.ACTION_UP, x, own.middle);
        holds(!menu().isEmpty(), "it opens once the finger lifts");

        boolean keyboard = keyboard();
        system.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK);
        SystemClock.sleep(500);
        holds(menu().isEmpty(), "the back action closes it");
        holds(keyboard() == keyboard, "and leaves the keyboard, which was there: " + keyboard);
        holds(!activity.isFinishing() && activity.hasWindowFocus(), "and the app");
        holds(own.state().equals(TEXT + " 9 9"), "and ends the selection");

        press(x, own.middle);
        holds(!menu().isEmpty(), "it is open again");
        activity.setRequestedOrientation(ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE);
        Screen.await("the turn", () -> view.getWidth() > view.getHeight());
        SystemClock.sleep(1000);
        holds(menu().isEmpty(), "a turn closes it");
        holds(own.state().equals(TEXT + " 0 9"), "and keeps the selection");
    }

    /** The app calls Java code of its own and gets the answers while the menu is open. */
    @SuppressWarnings("unchecked")
    private void calls() throws Exception {
        main(activity::finish);
        Screen.await("the end", activity::isDestroyed);
        launch("bridge");
        Class<?> echo = getTargetContext().getClassLoader().loadClass("dev.smudge.echo.Echo");
        List<String> seen = (List<String>) echo.getField("SEEN").get(null);
        Method tell = echo.getMethod("tell", String.class);
        tell.invoke(null, "type");
        SystemClock.sleep(1000);
        Side own = new Own(150, 150);
        float x = own(own);
        press(x, own.middle);
        tell.invoke(null, "hold");
        holds(!menu().isEmpty(), "the menu opens while a call waits for its answer");
        seen.clear();
        echo.getMethod("answerLate").invoke(null);
        Screen.await("the answer", () -> seen.contains("report ok 0"));
        holds(!menu().isEmpty(), "and stays when the answer comes");
        choose(activity.getString(android.R.string.cut));
        Screen.await("the call of the cut", () -> seen.contains("report typed  day"));
        holds(held().equals("wonderful"), "a cut that makes a call copies the word");
        holds(menu().isEmpty(), "and closes the menu");
        holds(own.state().equals(" day 0 0"), "and removes the word");
    }

    /** Selects text outside of a field, in the rows of a list. */
    private void reads() throws Exception {
        main(activity::finish);
        Screen.await("the end", activity::isDestroyed);
        launch("reading");
        String copy = labels.get(1);
        String all = labels.get(3);
        int[] at = new int[2];
        view.getLocationOnScreen(at);
        float x = at[0] + 30 * density;

        hold(HELD);
        effects.next();
        press(x, row(at, 3));
        holds(effects.are("0 finished"), "the finger feels once that it selects a word");
        TreeSet<String> items = new TreeSet<>(menu().keySet());
        holds(
                items.equals(new TreeSet<>(Arrays.asList(copy, all))),
                "text to read offers a copy and everything, and it was " + items);
        choose(copy);
        copied("line3", "the word of a long press");
        holds(menu().isEmpty(), "and the menu closes");

        press(x, row(at, 3));
        grip(at, row(at, 3), row(at, 2) + 22 * density, 0);
        choose(copy);
        copied("line2 of the page\nline3", "what a handle selects over two rows");

        press(x, row(at, 3));
        choose(all);
        SystemClock.sleep(500);
        choose(copy);
        SystemClock.sleep(600);
        String[] lines = held().split("\n");
        holds(
                lines.length == 200
                        && lines[0].equals("opened 0")
                        && lines[199].equals("line199 of the page"),
                "everything has the rows that no list shows, and it has " + lines.length);

        press(x, row(at, 3));
        holds(!menu().isEmpty(), "the menu is open");
        system.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK);
        SystemClock.sleep(500);
        holds(menu().isEmpty(), "the back action closes it");
        holds(!activity.isFinishing() && activity.hasWindowFocus(), "and leaves the app");

        tap(x, row(at, 1));
        SystemClock.sleep(500);
        press(x, row(at, 1));
        choose(copy);
        copied("guide", "the word of a link");

        hold(HELD);
        for (int times = 0; times < 2; times++) {
            swipe(x, row(at, 6), row(at, 1));
        }
        holds(menu().isEmpty(), "a swipe over text opens no menu");
        effects.next();
        press(activity.getWindow().getDecorView().getWidth() - 20 * density, row(at, 6));
        holds(effects.are(), "a finger beside the text feels nothing");
        float line = row(at, 5);
        press(x, line);
        for (int look = 0; look < 5 && menu().isEmpty(); look++) {
            line += 10 * density;
            press(x, line);
        }
        choose(copy);
        SystemClock.sleep(600);
        String below = held();
        holds(below.matches("line1[0-9]"), "it scrolls the list, here to " + below);

        press(x, line);
        grip(at, line, at[1] + 104 * density, 4000);
        choose(copy);
        SystemClock.sleep(600);
        holds(
                held().startsWith("opened 1\nguide to read\nline2 of the page\n")
                        && held().endsWith("\n" + below),
                "a handle at the edge scrolls and selects, and the link opened once");
    }

    /** The middle of a row of the list, on the screen. */
    private float row(int[] at, int row) {
        return at[1] + (130 + 60 * row) * density;
    }

    /** Drags the handle at the start of a line to a height, and holds it there. */
    private void grip(int[] at, float line, float to, long rest) {
        SystemClock.sleep(500);
        float x = at[0] + 10 * density;
        float from = line + 22 * density;
        long down = touch(0, MotionEvent.ACTION_DOWN, x, from);
        for (int step = 1; step <= 10; step++) {
            SystemClock.sleep(20);
            touch(down, MotionEvent.ACTION_MOVE, x, from + (to - from) * step / 10);
        }
        SystemClock.sleep(300 + rest);
        holds(empty(), "no menu while a finger holds a handle");
        touch(down, MotionEvent.ACTION_UP, x, to);
    }

    private boolean empty() {
        Map<String, Rect> now = new LinkedHashMap<>();
        read(now);
        return now.isEmpty();
    }

    private void swipe(float x, float from, float to) {
        long down = touch(0, MotionEvent.ACTION_DOWN, x, from);
        for (int step = 1; step <= 12; step++) {
            SystemClock.sleep(20);
            touch(down, MotionEvent.ACTION_MOVE, x, from + (to - from) * step / 12);
        }
        SystemClock.sleep(300);
        touch(down, MotionEvent.ACTION_UP, x, to);
        SystemClock.sleep(500);
    }

    private void copied(String text, String what) {
        SystemClock.sleep(600);
        holds(held().equals(text), what + " is copied, and it was " + held());
    }

    private boolean keyboard() {
        boolean[] shown = new boolean[1];
        main(
                () -> {
                    WindowInsets insets = view.getRootWindowInsets();
                    shown[0] =
                            Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
                                    ? insets.isVisible(WindowInsets.Type.ime())
                                    : bottom(insets) > 100 * density;
                });
        return shown[0];
    }

    @SuppressWarnings("deprecation")
    private static int bottom(WindowInsets insets) {
        return insets.getSystemWindowInsetBottom();
    }

    /** The items that the system shows, with their places, or none after a while without. */
    private Map<String, Rect> menu() {
        return menu(1500);
    }

    /** Does so, and takes that many milliseconds for a while. */
    private Map<String, Rect> menu(long limit) {
        Map<String, Rect> items = new LinkedHashMap<>();
        long end = SystemClock.uptimeMillis() + limit;
        while (items.isEmpty() && SystemClock.uptimeMillis() < end) {
            SystemClock.sleep(100);
            read(items);
        }
        if (items.isEmpty()) {
            return items;
        }
        SystemClock.sleep(300);
        items.clear();
        Rect more = read(items);
        if (more != null) {
            tap(more.exactCenterX(), more.exactCenterY());
            SystemClock.sleep(700);
            read(items);
        }
        return items;
    }

    /** Adds the items that show, and returns where the button for the others is, or null. */
    private Rect read(Map<String, Rect> items) {
        Rect more = null;
        for (AccessibilityWindowInfo window : system.getWindows()) {
            AccessibilityNodeInfo root = window.getRoot();
            if (root == null) {
                continue;
            }
            for (AccessibilityNodeInfo node : root.findAccessibilityNodeInfosByViewId(ITEM)) {
                if (node.isVisibleToUser() && node.getText() != null) {
                    Rect place = new Rect();
                    node.getBoundsInScreen(place);
                    items.put(node.getText().toString(), place);
                }
            }
            for (AccessibilityNodeInfo node : root.findAccessibilityNodeInfosByViewId(MORE)) {
                if (node.isVisibleToUser()) {
                    more = new Rect();
                    node.getBoundsInScreen(more);
                }
            }
        }
        return more;
    }

    /** The items that both sides know, in one order. */
    private String known(Map<String, Rect> menu) {
        TreeSet<String> known = new TreeSet<>(menu.keySet());
        known.retainAll(labels);
        return known.toString();
    }

    private void only(Map<String, Rect> menu, String name) {
        holds(labels.containsAll(menu.keySet()), "no other items after " + name);
    }

    /** The menu covers neither the line nor what lies outside the visible part of the window. */
    private void clear(Map<String, Rect> menu, Side side, String name) {
        Rect seen = new Rect();
        main(() -> view.getWindowVisibleDisplayFrame(seen));
        for (Rect place : menu.values()) {
            boolean clear = place.bottom <= side.middle || place.top >= side.middle;
            holds(clear && seen.contains(place), "a clear place after " + name);
        }
    }

    private void choose(String label) {
        Rect place = null;
        for (int look = 0; look < 5 && place == null; look++) {
            place = menu().get(label);
        }
        if (place == null) {
            holds(false, "the menu has " + label);
            return;
        }
        tap(place.exactCenterX(), place.exactCenterY());
    }

    private void hold(String text) {
        clipboard.setPrimaryClip(ClipData.newPlainText(null, text));
    }

    private String held() {
        return String.valueOf(clipboard.getPrimaryClip().getItemAt(0).getText());
    }

    private void tap(float x, float y) {
        long down = touch(0, MotionEvent.ACTION_DOWN, x, y);
        touch(down, MotionEvent.ACTION_UP, x, y);
    }

    /**
     * Taps twice, and anew only when a busy machine took longer for it than a double tap may take.
     * Android 10 counts until a field handles the second touch, and later versions count until that
     * touch was made. They also want the first one to be short.
     */
    private void twice(float x, float y) {
        int limit = ViewConfiguration.getDoubleTapTimeout();
        long took;
        do {
            SystemClock.sleep(limit);
            long down = touch(0, MotionEvent.ACTION_DOWN, x, y);
            long up = SystemClock.uptimeMillis();
            touch(down, MotionEvent.ACTION_UP, x, y);
            SystemClock.sleep(60);
            long second = touch(0, MotionEvent.ACTION_DOWN, x, y);
            took = Math.max(up - down, SystemClock.uptimeMillis() - up);
            touch(second, MotionEvent.ACTION_UP, x, y);
            Log.i(TAG, "    a double tap took " + took + " ms of " + limit);
        } while (took > limit);
    }

    private void press(float x, float y) {
        long down = touch(0, MotionEvent.ACTION_DOWN, x, y);
        SystemClock.sleep(ViewConfiguration.getLongPressTimeout() + 200);
        touch(down, MotionEvent.ACTION_UP, x, y);
    }

    /** Sends one event of a finger, and returns when the finger went down. */
    private long touch(long down, int action, float x, float y) {
        long now = SystemClock.uptimeMillis();
        long first = down == 0 ? now : down;
        MotionEvent event = MotionEvent.obtain(first, now, action, x, y, 0);
        event.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        sendPointerSync(event);
        event.recycle();
        return first;
    }

    private void main(Runnable run) {
        runOnMainSync(run);
    }

    private void same(String name, String[] found) {
        holds(found[0].equals(found[1]), name + " as in an EditText");
        if (!found[0].equals(found[1])) {
            Log.i(TAG, "found " + Arrays.toString(found));
        }
    }

    private void holds(boolean holds, String what) {
        Log.i(TAG, (holds ? "ok " : "FAILED ") + what);
        if (!holds && failure == null) {
            failure = what;
        }
    }
}

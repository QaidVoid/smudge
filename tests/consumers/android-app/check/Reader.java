package dev.smudge.consumer.check;

import android.accessibilityservice.AccessibilityService;
import android.accessibilityservice.AccessibilityServiceInfo;
import android.app.Activity;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.content.ComponentName;
import android.content.Intent;
import android.graphics.Rect;
import android.os.Bundle;
import android.os.ParcelFileDescriptor.AutoCloseInputStream;
import android.os.SystemClock;
import android.system.Os;
import android.text.Spanned;
import android.text.TextUtils;
import android.text.style.URLSpan;
import android.util.Log;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityManager;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeProvider;
import android.view.accessibility.AccessibilityWindowInfo;
import android.view.inputmethod.InputMethodManager;
import java.io.IOException;
import java.io.InputStream;
import java.lang.reflect.Field;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Scanner;
import java.util.concurrent.TimeoutException;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.function.BooleanSupplier;
import java.util.function.Predicate;
import java.util.function.Supplier;

/**
 * Reads the scene of {@code src/reader.rs} as a screen reader does, through the connection that
 * Android gives to tests, and acts in it. It needs no reader and changes no setting. The calls that
 * newer versions of Android replaced are the ones that Android 10 has.
 */
@SuppressWarnings("deprecation")
public final class Reader extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final int CLICK = AccessibilityNodeInfo.ACTION_CLICK;
    private static final int READ = AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS;

    private final List<AccessibilityEvent> events = Collections.synchronizedList(new ArrayList<>());

    private UiAutomation system;
    private Activity activity;
    private volatile Activity newest;
    private View view;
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
            Os.setenv("SMUDGE_SCENE", "reader", true);
            system = getUiAutomation();
            AccessibilityServiceInfo info = system.getServiceInfo();
            info.eventTypes = AccessibilityEvent.TYPES_ALL_MASK;
            info.flags |= AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS;
            system.setServiceInfo(info);
            system.setOnAccessibilityEventListener(
                    event -> events.add(AccessibilityEvent.obtain(event)));
            open();
            names();
            whole();
            edits();
            presses();
            returns();
            tall();
            explores();
            behind();
            passwords();
            keyboard();
            scrolls();
            handler();
            beside();
        } catch (Exception error) {
            failure = "stopped by " + error;
        }
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private void open() {
        Intent launch =
                getTargetContext()
                        .getPackageManager()
                        .getLaunchIntentForPackage(getTargetContext().getPackageName());
        activity = startActivitySync(launch);
        view = shown(activity);
        await("the focus", activity::hasWindowFocus);
    }

    private static View shown(Activity activity) {
        return ((ViewGroup) activity.findViewById(android.R.id.content)).getChildAt(0);
    }

    /** Without a focus in the app Android finds the whole view, with what is around and in it. */
    private void whole() {
        AccessibilityNodeInfo focus = system.findFocus(AccessibilityNodeInfo.FOCUS_INPUT);
        holds(focus != null && focus.getParent() != null, "the whole view is in the window");
        boolean hosts = search(focus, node -> says(node, "row 1")) != null;
        holds(hosts, "the whole view has the hosted one");
    }

    /**
     * A finger that explores goes from the app to a hosted view and back, and only one of them has
     * it. A mouse hovers for the app, also while a reader is on.
     */
    private void explores() {
        explore(true);
        int enter = AccessibilityEvent.TYPE_VIEW_HOVER_ENTER;
        int exit = AccessibilityEvent.TYPE_VIEW_HOVER_EXIT;
        events.clear();
        hover(MotionEvent.ACTION_HOVER_ENTER, "Settings", InputDevice.SOURCE_TOUCHSCREEN);
        hears(enter, "Settings");
        hover(MotionEvent.ACTION_HOVER_MOVE, "row 1", InputDevice.SOURCE_TOUCHSCREEN);
        hears(exit, "Settings");
        hears(enter, "row 1");
        hover(MotionEvent.ACTION_HOVER_MOVE, "Settings", InputDevice.SOURCE_TOUCHSCREEN);
        hears(exit, "row 1");
        await("Settings again", () -> count(enter) == 3);
        hover(MotionEvent.ACTION_HOVER_EXIT, "Settings", InputDevice.SOURCE_TOUCHSCREEN);
        await("the end", () -> count(exit) == 3);
        holds(count(enter) == 3, "nothing else is entered");
        events.clear();
        hover(MotionEvent.ACTION_HOVER_ENTER, "Settings", InputDevice.SOURCE_MOUSE);
        hover(MotionEvent.ACTION_HOVER_EXIT, "Settings", InputDevice.SOURCE_MOUSE);
        hover(MotionEvent.ACTION_HOVER_ENTER, "row 1", InputDevice.SOURCE_TOUCHSCREEN);
        hears(enter, "row 1");
        hover(MotionEvent.ACTION_HOVER_EXIT, "row 1", InputDevice.SOURCE_TOUCHSCREEN);
        hears(exit, "row 1");
        holds(count(enter) == 1, "a mouse explores nothing");
        explore(false);
    }

    /** While a finger explores, Android keeps each tap and each swipe from the app. */
    private void explore(boolean on) {
        AccessibilityServiceInfo info = system.getServiceInfo();
        int explores = AccessibilityServiceInfo.FLAG_REQUEST_TOUCH_EXPLORATION_MODE;
        info.flags = on ? info.flags | explores : info.flags & ~explores;
        system.setServiceInfo(info);
        AccessibilityManager manager =
                getTargetContext().getSystemService(AccessibilityManager.class);
        await("the exploring finger", () -> manager.isTouchExplorationEnabled() == on);
    }

    private void hover(int action, String over, int source) {
        Rect place = new Rect();
        named(over).getBoundsInScreen(place);
        int[] at = new int[2];
        view.getLocationOnScreen(at);
        long now = SystemClock.uptimeMillis();
        float x = place.exactCenterX() - at[0];
        float y = place.exactCenterY() - at[1];
        MotionEvent event = MotionEvent.obtain(now, now, action, x, y, 0);
        event.setSource(source);
        main(() -> view.dispatchGenericMotionEvent(event));
    }

    private int count(int type) {
        synchronized (events) {
            return (int) events.stream().filter(event -> event.getEventType() == type).count();
        }
    }

    private void hears(int type, String name) {
        heard(
                AccessibilityEvent.eventTypeToString(type) + " of " + name,
                event -> event.getEventType() == type && says(event.getSource(), name));
    }

    private static boolean says(AccessibilityNodeInfo node, String name) {
        return node != null && name.contentEquals(orEmpty(node.getContentDescription()));
    }

    /** A dialog hides the hosted view behind it, and not the one inside it. */
    private void behind() {
        named("row 1");
        holds(named("Delete").performAction(CLICK), "the dialog opens");
        named("row 2");
        named("Keep it");
        await("the view behind the dialog to go", () -> !sees("row 1"));
        holds(named("Keep it").performAction(CLICK), "the dialog closes");
        named("row 1");
        await("the view of the dialog to go", () -> !sees("row 2"));
    }

    private boolean sees(String name) {
        Predicate<AccessibilityNodeInfo> says = node -> says(node, name);
        return windows().stream().anyMatch(window -> search(window, says) != null);
    }

    /**
     * Of two windows beside each other the one without the app is a plain view, and a tap there gives
     * it the app and the reader. The first window then ends without taking the reader along.
     */
    private void beside() throws Exception {
        ComponentName app = activity.getComponentName();
        Activity[] two = Screen.openTwo(app, this::shell, () -> newest);
        tap(shown(two[1]));
        await("the window that opened last", () -> reads(two[1]) && !reads(two[0]));
        tap(shown(two[0]));
        await("the other window", () -> reads(two[0]) && !reads(two[1]));
        activity = two[0];
        view = shown(activity);
        holds(text("Account") != null, "the reader reads it");
        main(two[1]::finish);
        await("the end of the first window", two[1]::isDestroyed);
        events.clear();
        holds(named("Settings").performAction(CLICK), "the press is taken there");
        heard(
                "the change there",
                event -> event.getEventType() == AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
    }

    /** Whether the view of {@code activity} has more to say than that it is there. */
    private boolean reads(Activity activity) {
        AtomicBoolean reads = new AtomicBoolean();
        main(() -> reads.set(shown(activity).getAccessibilityNodeProvider() != null));
        return reads.get();
    }

    /** Taps where the app has nothing, so that no keyboard moves the windows. */
    private void tap(View tapped) {
        int[] at = new int[2];
        tapped.getLocationOnScreen(at);
        float x = at[0] + tapped.getWidth() * 0.9f;
        float y = at[1] + tapped.getHeight() * 0.2f;
        shell("input tap " + x + " " + y);
        quiet();
    }

    private String shell(String command) {
        try (InputStream said = new AutoCloseInputStream(system.executeShellCommand(command))) {
            Scanner all = new Scanner(said, "UTF-8").useDelimiter("\\A");
            return all.hasNext() ? all.next().trim() : "";
        } catch (IOException error) {
            throw new IllegalStateException(command, error);
        }
    }

    /** Everything has its name and its kind, and lies where it is drawn. */
    private void names() {
        holds(named("Account").isHeading(), "a heading");
        AccessibilityNodeInfo settings = named("Settings");
        kind(settings, "android.widget.Button");
        Rect place = new Rect();
        settings.getBoundsInScreen(place);
        float side = 40 * activity.getResources().getDisplayMetrics().density;
        holds(Math.abs(place.width() - side) <= 2, "the button is " + place + " wide");
        kind(field("Name"), "android.widget.EditText");
        kind(field("Password"), "android.widget.EditText");
        holds(field("Password").isPassword(), "the password is one");
        AccessibilityNodeInfo check = named("Show the password");
        kind(check, "android.widget.CheckBox");
        holds(check.isCheckable() && !check.isChecked(), "the box is not checked");
        holds(!named("Rows").getPackageName().toString().isEmpty(), "the list has a package");
    }

    /** A field says what goes into it and what is wrong with it, and takes a text from the reader. */
    private void edits() {
        AccessibilityNodeInfo name = field("Name");
        holds("First and last".contentEquals(orEmpty(name.getHintText())), "the field has a hint");
        holds(name.getError() == null && !name.isContentInvalid(), "nothing is wrong");
        holds(write("Ada 4"), "the field takes a text");
        holds(text("Hello Ada 4") != null, "the app has the text");
        await("the error", () -> field("Name").isContentInvalid());
        holds(
                "A name has no digits".contentEquals(orEmpty(field("Name").getError())),
                "the field says what is wrong");
        holds(field("Name").performAction(AccessibilityNodeInfo.ACTION_FOCUS), "the focus");
        await("the field", () -> field("Name").isFocused());
        await("its longest text", () -> field("Name").getMaxTextLength() == 30);
        Bundle all = new Bundle();
        all.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, 0);
        all.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, 3);
        holds(
                field("Name").performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, all),
                "the reader selects");
        await("the selection", () -> field("Name").getTextSelectionEnd() == 3);
        holds(field("Name").performAction(AccessibilityNodeInfo.ACTION_COPY), "the reader copies");
        holds(write(""), "the field is emptied");
        await(
                "the paste",
                () ->
                        field("Name").getActionList()
                                .contains(AccessibilityNodeInfo.AccessibilityAction.ACTION_PASTE));
        holds(field("Name").performAction(AccessibilityNodeInfo.ACTION_PASTE), "the reader pastes");
        holds(text("Hello Ada") != null, "the field has the copy");
        await("no error", () -> !field("Name").isContentInvalid());
    }

    private boolean write(String text) {
        Bundle bundle = new Bundle();
        bundle.putCharSequence(
                AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE, text);
        return field("Name").performAction(AccessibilityNodeInfo.ACTION_SET_TEXT, bundle);
    }

    /** The reader is back where it was once a list, a dialog or a window over the app has closed. */
    private void returns() {
        read("Size");
        holds(named("Size").performAction(AccessibilityNodeInfo.ACTION_EXPAND), "the list opens");
        holds(named("Large") != null, "the list is open");
        holds(
                named("Size").performAction(AccessibilityNodeInfo.ACTION_COLLAPSE),
                "the list closes");
        holds(named("Size").performAction(AccessibilityNodeInfo.ACTION_EXPAND), "it opens again");
        AccessibilityNodeInfo large = named("Large");
        AccessibilityNodeInfo.CollectionItemInfo place = large.getCollectionItemInfo();
        holds(place != null && place.getRowIndex() == 1, "the second choice says its place");
        AccessibilityNodeInfo.CollectionInfo size = large.getParent().getCollectionInfo();
        holds(size != null && size.getRowCount() == 24, "the list says its size");
        read("Large");
        holds(named("Large").performAction(CLICK), "the choice is taken");
        await("the way back from the list", () -> isRead("Size"));
        holds("Large".contentEquals(orEmpty(named("Size").getText())), "the box has the choice");

        read("Delete");
        holds(named("Delete").performAction(CLICK), "the dialog opens");
        read("Keep it");
        holds(
                find("the dialog", node -> node.getPaneTitle() != null) != null,
                "the dialog has a title");
        AccessibilityNodeInfo rules = text("the rules");
        holds(rules != null && rules.getText() instanceof Spanned, "the link has a text");
        Spanned link = (Spanned) rules.getText();
        holds(link.getSpans(0, link.length(), URLSpan.class).length == 1, "it says that it is one");
        holds(rules.performAction(READ), "the reader goes to the link");
        await("the reader at the link", () -> rules.refresh() && rules.isAccessibilityFocused());
        holds(named("Keep it").performAction(CLICK), "the dialog closes");
        await("the way back from the dialog", () -> isRead("Delete"));
        holds(!named("Delete").performAction(READ), "the reader is there already");
        SystemClock.sleep(500);
        holds(isRead("Delete"), "and it stays there");

        holds(named("Delete").performAction(CLICK), "the dialog opens again");
        holds(named("Keep it").performAction(CLICK), "it closes, and the reader was not in it");
        quiet();
        await(
                "the button that knows whether the reader is on it",
                () -> named("Delete").isAccessibilityFocused() == isRead("Delete"));
        if (!isRead("Delete")) {
            read("Delete");
        }

        AccessibilityNodeInfo before = named("Delete");
        system.performGlobalAction(AccessibilityService.GLOBAL_ACTION_NOTIFICATIONS);
        await("the shade", () -> !activity.hasWindowFocus());
        quiet();
        system.performGlobalAction(AccessibilityService.GLOBAL_ACTION_BACK);
        await("the app again", activity::hasWindowFocus);
        await("the button after the shade", before::refresh);
        quiet();
        Log.i(TAG, "    after the shade the reader is on " + says(readers()));
        await(
                "the reader back at Delete",
                () -> isRead("Delete") || before.performAction(READ) && isRead("Delete"));
    }

    /** A list with more choices than fit scrolls to both ends, for a reader and for a finger. */
    private void tall() {
        Rect screen = new Rect();
        main(() -> view.getWindowVisibleDisplayFrame(screen));
        holds(named("Size").performAction(AccessibilityNodeInfo.ACTION_EXPAND), "the list opens");
        await("a choice that shows", () -> inList("Large"));
        Rect place = list();
        holds(screen.contains(place), "the list at " + place + " is inside " + screen);
        holds(!inList("Size 24"), "its end is out of sight");
        turn(AccessibilityNodeInfo.ACTION_SCROLL_FORWARD, "Size 24");
        turn(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD, "Small");
        for (int at = 0; at < 20 && !inList("Size 24"); at++) {
            int middle = place.centerX();
            int far = place.height() / 4;
            shell(
                    String.format(
                            "input swipe %d %d %d %d 200",
                            middle, place.centerY() + far, middle, place.centerY() - far));
            SystemClock.sleep(500);
        }
        holds(inList("Size 24"), "a finger reaches the end");
        SystemClock.sleep(1000);
        Rect last = new Rect();
        search(choices(), node -> says(node, "Size 24")).getBoundsInScreen(last);
        shell("input tap " + last.centerX() + " " + last.centerY());
        await(
                "the choice of the finger",
                () -> "Size 24".contentEquals(orEmpty(named("Size").getText())));
        holds(named("Size").performAction(AccessibilityNodeInfo.ACTION_EXPAND), "it opens again");
        await("the choice in the list", () -> inList("Size 24"));
        holds(
                named("Size").performAction(AccessibilityNodeInfo.ACTION_COLLAPSE),
                "the list closes");
    }

    /** Scrolls the open list by pages until it ends, and has {@code last} in sight there. */
    private void turn(int way, String last) {
        int pages = 0;
        while (pages < 20 && choices().performAction(way)) {
            pages++;
            SystemClock.sleep(300);
        }
        holds(pages > 0 && pages < 20, "the list ends after " + pages + " pages");
        await(last + " in sight", () -> inList(last));
    }

    private AccessibilityNodeInfo choices() {
        return find(
                "the open list",
                node ->
                        node.getCollectionInfo() != null
                                && node.getCollectionInfo().getRowCount() == 24);
    }

    private Rect list() {
        Rect place = new Rect();
        choices().getBoundsInScreen(place);
        return place;
    }

    /** Whether all of a choice shows in the open list. */
    private boolean inList(String name) {
        AccessibilityNodeInfo choice = search(choices(), node -> says(node, name));
        if (choice == null) {
            return false;
        }
        Rect place = new Rect();
        choice.getBoundsInScreen(place);
        return choice.isVisibleToUser() && place.height() > 0 && list().contains(place);
    }

    private void read(String name) {
        holds(isRead(name) || named(name).performAction(READ), "the reader goes to " + name);
        await("the reader at " + name, () -> isRead(name));
    }

    /** Whether Android says that the reader is on the node with this name. */
    private boolean isRead(String name) {
        AccessibilityNodeInfo node = readers();
        return node != null && says(node, name);
    }

    /** A press runs the handler, and the reader hears of what it changed. */
    private void presses() {
        holds(text("Pressed 0") != null, "no press");
        events.clear();
        holds(named("Settings").performAction(CLICK), "the press is taken");
        holds(text("Pressed 1") != null, "one press");
        heard("the press", event -> event.getEventType() == AccessibilityEvent.TYPE_VIEW_CLICKED);
        heard(
                "the change",
                event -> event.getEventType() == AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
        AccessibilityNodeInfo settings = named("Settings");
        holds(settings.performAction(READ), "the reader goes there");
        await("the focus of the reader", () -> named("Settings").isAccessibilityFocused());
        AccessibilityNodeInfo read = system.findFocus(AccessibilityNodeInfo.FOCUS_ACCESSIBILITY);
        holds(read != null && read.equals(named("Settings")), "Android finds the reader's focus");
    }

    /** What is typed into a hidden field shows up nowhere, not even as its length. */
    private void passwords() {
        String secret = "quixotry";
        holds(field("Password").performAction(CLICK), "the field takes the focus");
        await("the field", () -> field("Password").isFocused());
        quiet();
        events.clear();
        sendStringSync(secret);
        quiet();
        holds(TextUtils.isEmpty(field("Password").getText()), "the field gives no text");
        holds(!spilled(secret), "no event has the text or its length");
        carets(secret);
        holds(named("Show the password").performAction(CLICK), "the box is pressed");
        await("the text", () -> secret.contentEquals(orEmpty(field("Password").getText())));
        holds(!field("Password").isPassword(), "a password that shows is a text");
        quiet();
        events.clear();
        holds(named("Show the password").performAction(CLICK), "the box is pressed again");
        await("no text", () -> TextUtils.isEmpty(field("Password").getText()));
        quiet();
        holds(!spilled(secret), "hiding the text tells nobody what it was");
        heard(
                "the hidden field",
                event -> event.getEventType() == AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
    }

    /** Moves the caret of the hidden field in each way that there is. */
    private void carets(String secret) {
        events.clear();
        sendKeyDownUpSync(KeyEvent.KEYCODE_DPAD_LEFT);
        sendKeyDownUpSync(KeyEvent.KEYCODE_DPAD_LEFT);
        Bundle letter = new Bundle();
        letter.putInt(
                AccessibilityNodeInfo.ACTION_ARGUMENT_MOVEMENT_GRANULARITY_INT,
                AccessibilityNodeInfo.MOVEMENT_GRANULARITY_CHARACTER);
        field("Password")
                .performAction(
                        AccessibilityNodeInfo.ACTION_PREVIOUS_AT_MOVEMENT_GRANULARITY, letter);
        field("Password")
                .performAction(AccessibilityNodeInfo.ACTION_NEXT_AT_MOVEMENT_GRANULARITY, letter);
        Bundle all = new Bundle();
        all.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_START_INT, 0);
        all.putInt(AccessibilityNodeInfo.ACTION_ARGUMENT_SELECTION_END_INT, secret.length());
        field("Password").performAction(AccessibilityNodeInfo.ACTION_SET_SELECTION, all);
        quiet();
        holds(!spilled(secret), "the caret does not say where it is");
        AccessibilityNodeInfo field = field("Password");
        holds(
                field.getTextSelectionStart() <= 0 && field.getTextSelectionEnd() <= 0,
                "the field has no selection");
    }

    /** Whether an event has the text, a bullet for a letter, or a number that tells the length. */
    private boolean spilled(String secret) {
        synchronized (events) {
            for (AccessibilityEvent event : events) {
                int type = event.getEventType();
                boolean moves =
                        type == AccessibilityEvent.TYPE_VIEW_TEXT_SELECTION_CHANGED
                                || type
                                        == AccessibilityEvent
                                                .TYPE_VIEW_TEXT_TRAVERSED_AT_MOVEMENT_GRANULARITY;
                boolean counts =
                        moves
                                && (event.getItemCount() > 0
                                        || event.getFromIndex() > 0
                                        || event.getToIndex() > 0);
                String all = event.toString();
                if (type == AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED
                        || counts
                        || all.contains(secret)
                        || all.contains("\u2022")) {
                    Log.i(TAG, "this event spills: " + event);
                    return true;
                }
            }
        }
        return false;
    }

    /** Only a double tap on a field shows the keyboard, and the reader's own focus does not. */
    private void keyboard() {
        hideKeyboard();
        await("no keyboard", () -> !keyboardShows());
        field("Name").performAction(READ);
        field("Name").performAction(AccessibilityNodeInfo.ACTION_FOCUS);
        await("the field", () -> field("Name").isFocused());
        SystemClock.sleep(1500);
        holds(!keyboardShows(), "the focus shows no keyboard");
        field("Name").performAction(CLICK);
        await("the keyboard", this::keyboardShows);
        hideKeyboard();
        await("no keyboard again", () -> !keyboardShows());
    }

    private void hideKeyboard() {
        InputMethodManager keyboard =
                getTargetContext().getSystemService(InputMethodManager.class);
        main(() -> keyboard.hideSoftInputFromWindow(view.getWindowToken(), 0));
    }

    private boolean keyboardShows() {
        AtomicBoolean shows = new AtomicBoolean();
        main(
                () -> {
                    WindowInsets insets = view.getRootWindowInsets();
                    shows.set(insets.getSystemWindowInsetBottom() > insets.getStableInsetBottom());
                });
        return shows.get();
    }

    /** A list goes by the page to its last row, and says when it is there. */
    private void scrolls() {
        int down = AccessibilityNodeInfo.ACTION_SCROLL_FORWARD;
        holds(named("Rows").isScrollable(), "the list scrolls");
        await(
                "the rows below the keyboard",
                () -> {
                    forget();
                    List<AccessibilityNodeInfo> rows = rows();
                    return rows.size() > 5
                            && rows.stream().allMatch(AccessibilityNodeInfo::isVisibleToUser);
                });
        inside();
        quiet();
        events.clear();
        int pages = 0;
        while (named("Rows").performAction(down)) {
            pages++;
            SystemClock.sleep(200);
            if (pages > 100) {
                break;
            }
        }
        holds(pages > 2 && pages <= 100, "the list ends after " + pages + " pages");
        holds(text("Row 99") != null, "the last row is there");
        heard("the scroll", event -> event.getEventType() == AccessibilityEvent.TYPE_VIEW_SCROLLED);
        holds(count(AccessibilityEvent.TYPE_VIEW_TEXT_CHANGED) == 0, "a row that comes is no change");
        inside();
        holds(
                named("Rows").performAction(AccessibilityNodeInfo.ACTION_SCROLL_BACKWARD),
                "the list goes back");
        fling();
        header();
    }

    /**
     * Drops the answers that Android keeps. One from the moment in which the keyboard goes can still
     * say that the keyboard covers a row, and Android does not ask again.
     */
    private void forget() {
        system.setServiceInfo(system.getServiceInfo());
    }

    /** Every row that is there lies inside the list, and the list has no other. */
    private void inside() {
        await(
                "the rows in the list",
                () -> {
                    Rect list = new Rect();
                    named("Rows").getBoundsInScreen(list);
                    List<AccessibilityNodeInfo> rows = rows();
                    return !rows.isEmpty() && rows.stream().allMatch(row -> liesIn(row, list));
                });
    }

    private static boolean liesIn(AccessibilityNodeInfo row, Rect list) {
        Rect place = new Rect();
        row.getBoundsInScreen(place);
        return row.isVisibleToUser() && !place.isEmpty() && list.contains(place);
    }

    private List<AccessibilityNodeInfo> rows() {
        List<AccessibilityNodeInfo> rows = new ArrayList<>();
        rows(named("Rows"), rows);
        return rows;
    }

    private static void rows(AccessibilityNodeInfo node, List<AccessibilityNodeInfo> found) {
        if (orEmpty(node.getText()).toString().startsWith("Row ")) {
            found.add(node);
        }
        for (int at = 0; at < node.getChildCount(); at++) {
            AccessibilityNodeInfo child = node.getChild(at);
            if (child != null) {
                rows(child, found);
            }
        }
    }

    /** Notes what is left of the reader's focus once a fling took its row away. */
    private void fling() {
        quiet();
        AccessibilityNodeInfo read = rows().get(1);
        String name = read.getText().toString();
        holds(read.performAction(READ), "the reader goes to " + name);
        await("its focus", () -> says(readers()).startsWith(name));
        Rect list = new Rect();
        named("Rows").getBoundsInScreen(list);
        String way = list.centerX() + " " + (list.top + 8) + " " + list.centerX() + " ";
        shell("input touchscreen swipe " + way + (list.bottom - 8) + " 60");
        await(
                "the row that flies away",
                () -> rows().stream().noneMatch(row -> name.contentEquals(row.getText())));
        quiet();
        await(
                "a reader on nothing or on what shows",
                () -> {
                    AccessibilityNodeInfo focus = readers();
                    return focus == null || focus.isVisibleToUser();
                });
        inside();
    }

    /** What the reader is on. */
    private AccessibilityNodeInfo readers() {
        return system.findFocus(AccessibilityNodeInfo.FOCUS_ACCESSIBILITY);
    }

    private static String says(AccessibilityNodeInfo node) {
        return node == null ? "nothing" : node.getText() + " / " + node.getContentDescription();
    }

    /** What lies above a list that has scrolled is found there, and not a row behind it. */
    private void header() {
        int enter = AccessibilityEvent.TYPE_VIEW_HOVER_ENTER;
        explore(true);
        events.clear();
        hover(MotionEvent.ACTION_HOVER_ENTER, "Ask Java", InputDevice.SOURCE_TOUCHSCREEN);
        hears(enter, "Ask Java");
        hover(MotionEvent.ACTION_HOVER_EXIT, "Ask Java", InputDevice.SOURCE_TOUCHSCREEN);
        hears(AccessibilityEvent.TYPE_VIEW_HOVER_EXIT, "Ask Java");
        holds(count(enter) == 1, "only the button is under the finger");
        explore(false);
    }

    /** A question in the middle of a handler gets no answer, and the app goes on. */
    private void handler() throws Exception {
        Class<?> echo =
                getTargetContext().getClassLoader().loadClass("dev.smudge.echo.Echo");
        Field screen = echo.getField("screen");
        Supplier<String> ask =
                () -> {
                    AccessibilityNodeProvider tree = view.getAccessibilityNodeProvider();
                    return tree.createAccessibilityNodeInfo(View.NO_ID)
                            + " "
                            + tree.findFocus(AccessibilityNodeInfo.FOCUS_INPUT)
                            + " "
                            + tree.performAction(View.NO_ID, CLICK, null);
                };
        screen.set(null, ask);
        holds(named("Ask Java").performAction(CLICK), "the handler runs");
        holds(text("null null false") != null, "no answer inside the handler");
        holds(named("Settings").performAction(CLICK), "the app goes on");
        holds(text("Pressed 2") != null, "the second press");
    }

    private static CharSequence orEmpty(CharSequence text) {
        return text == null ? "" : text;
    }

    private void kind(AccessibilityNodeInfo node, String name) {
        holds(name.contentEquals(node.getClassName()), node.getClassName() + " is " + name);
    }

    /** The node with this description, which has to be there soon. */
    private AccessibilityNodeInfo named(String name) {
        return find("the node " + name, node -> name.contentEquals(orEmpty(node.getContentDescription())));
    }

    /** The field with this name, which a label beside it can have too. */
    private AccessibilityNodeInfo field(String name) {
        return find(
                "the field " + name,
                node -> node.isEditable() && name.contentEquals(orEmpty(node.getContentDescription())));
    }

    /** The node with this text or description, or null when none comes. */
    private AccessibilityNodeInfo text(String text) {
        try {
            return find(
                    "the text " + text,
                    node ->
                            text.contentEquals(orEmpty(node.getText()))
                                    || text.contentEquals(orEmpty(node.getContentDescription())));
        } catch (IllegalStateException error) {
            return null;
        }
    }

    private AccessibilityNodeInfo find(String what, Predicate<AccessibilityNodeInfo> fits) {
        long end = SystemClock.uptimeMillis() + 20000;
        while (SystemClock.uptimeMillis() < end) {
            for (AccessibilityNodeInfo window : windows()) {
                AccessibilityNodeInfo found = search(window, fits);
                if (found != null) {
                    return found;
                }
            }
            SystemClock.sleep(50);
        }
        windows().forEach(window -> list(window, ""));
        throw new IllegalStateException("no sign of " + what);
    }

    /** The windows of the app, also of an activity beside the one that Android calls active. */
    private List<AccessibilityNodeInfo> windows() {
        List<AccessibilityNodeInfo> own = new ArrayList<>();
        for (AccessibilityWindowInfo window : system.getWindows()) {
            AccessibilityNodeInfo root = window.getRoot();
            if (root != null
                    && getTargetContext().getPackageName().contentEquals(root.getPackageName())) {
                own.add(root);
            }
        }
        return own;
    }

    private static void list(AccessibilityNodeInfo node, String indent) {
        if (node == null) {
            Log.i(TAG, indent + "nothing");
            return;
        }
        String name = node.getText() + " / " + node.getContentDescription();
        Log.i(TAG, indent + node.getClassName() + " " + name);
        for (int at = 0; at < node.getChildCount(); at++) {
            list(node.getChild(at), indent + "  ");
        }
    }

    private static AccessibilityNodeInfo search(
            AccessibilityNodeInfo node, Predicate<AccessibilityNodeInfo> fits) {
        if (node == null || fits.test(node)) {
            return node;
        }
        for (int at = 0; at < node.getChildCount(); at++) {
            AccessibilityNodeInfo found = search(node.getChild(at), fits);
            if (found != null) {
                return found;
            }
        }
        return null;
    }

    private void heard(String what, Predicate<AccessibilityEvent> fits) {
        await(
                "the event of " + what,
                () -> {
                    synchronized (events) {
                        return events.stream().anyMatch(fits);
                    }
                });
    }

    private void main(Runnable work) {
        runOnMainSync(work);
    }

    /** Waits until Android has told of nothing new for a second. */
    private void quiet() {
        try {
            system.waitForIdle(1000, 20000);
        } catch (TimeoutException error) {
            throw new IllegalStateException("waiting for an end of the events", error);
        }
    }

    private static void await(String what, BooleanSupplier reached) {
        Screen.await(what, reached);
    }

    private void holds(boolean holds, String what) {
        Log.i(TAG, (holds ? "    ok " : "FAILED ") + what);
        if (!holds && failure == null) {
            failure = what;
        }
    }
}

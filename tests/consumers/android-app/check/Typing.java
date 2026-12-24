package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.os.Build;
import android.os.Bundle;
import android.os.SystemClock;
import android.system.Os;
import android.text.Editable;
import android.text.InputFilter;
import android.text.InputType;
import android.text.Selection;
import android.text.TextUtils;
import android.util.Log;
import android.view.Gravity;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.SurroundingText;
import android.widget.EditText;
import android.widget.FrameLayout;
import android.widget.PopupWindow;
import java.lang.reflect.Method;
import java.util.ArrayDeque;
import java.util.Arrays;
import java.util.concurrent.atomic.AtomicBoolean;

/**
 * Sends the same calls to the fields of the app and to an {@link EditText}, and compares what they
 * hold and answer after each one.
 */
public final class Typing extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final int STEPS = 60;

    /** The first of the numbers that Android gives to the entries of a menu, behind all keys. */
    private static final int MENU = 0x01000000;

    private static final int CAPS =
            TextUtils.CAP_MODE_CHARACTERS
                    | TextUtils.CAP_MODE_WORDS
                    | TextUtils.CAP_MODE_SENTENCES;

    /** The places of the selection and the mark in the header, as the crate orders them. */
    private static final int SELECTION_START = 11;

    /** The kinds of fields with their places from the top, as {@code src/typing.rs} has them. */
    private enum Kind {
        TEXT(110, InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES),
        LINE(190, InputType.TYPE_TEXT_FLAG_CAP_SENTENCES),
        EMAIL(240, InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS),
        PASSWORD(290, InputType.TYPE_TEXT_VARIATION_PASSWORD),
        SHOWN_PASSWORD(340, 0),
        REVEALED(390, 0),
        LIMITED(440, InputType.TYPE_TEXT_FLAG_MULTI_LINE | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES),
        PHONE(490, InputType.TYPE_CLASS_PHONE),
        URL(540, InputType.TYPE_TEXT_VARIATION_URI);

        final int top;
        final int type;

        Kind(int top, int type) {
            this.top = top;
            boolean text = (type & InputType.TYPE_MASK_CLASS) == 0;
            this.type = text ? InputType.TYPE_CLASS_TEXT | type : type;
        }
    }

    /** The kinds of the random sequences, by their numbers. */
    private static final Kind[] SEQUENCES = {
        Kind.TEXT, Kind.TEXT, Kind.LINE, Kind.EMAIL, Kind.PASSWORD, Kind.LIMITED,
    };

    private Bundle arguments;
    private Activity activity;
    private View view;
    private Method header;
    private EditText edit;
    private final Reference reference = new Reference();
    private final Own own = new Own();

    private int calls;
    private int failed;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        this.arguments = arguments;
        start();
    }

    @Override
    public void onStart() {
        super.onStart();
        String failure = null;
        try {
            open();
            if (arguments.containsKey("quiet")) {
                failure = quiet();
            } else if (arguments.containsKey("edits")) {
                failure = edits();
            } else {
                failure = compare();
            }
        } catch (Exception error) {
            failure = "stopped by " + error;
        }
        Bundle result = new Bundle();
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    private int argument(String name, int otherwise) {
        return Integer.parseInt(arguments.getString(name, String.valueOf(otherwise)));
    }

    private void open() throws Exception {
        Os.setenv("SMUDGE_SCENE", "typing", true);
        Context app = getTargetContext();
        Intent open = app.getPackageManager().getLaunchIntentForPackage(app.getPackageName());
        activity = startActivitySync(open.setFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        Screen.await("the focus", activity::hasWindowFocus);
        SystemClock.sleep(2000);
        view = ((ViewGroup) activity.findViewById(android.R.id.content)).getChildAt(0);
    }

    /** Runs this on the UI thread, and throws here what it throws there. */
    private void onMain(Runnable run) {
        RuntimeException[] thrown = new RuntimeException[1];
        runOnMainSync(
                () -> {
                    try {
                        run.run();
                    } catch (RuntimeException error) {
                        Log.i(TAG, "stopped", error);
                        thrown[0] = error;
                    }
                });
        if (thrown[0] != null) {
            throw thrown[0];
        }
    }

    private int header(int place) {
        try {
            return (Integer) header.invoke(null, place);
        } catch (ReflectiveOperationException error) {
            throw new IllegalStateException(error);
        }
    }

    /** Taps the field of this kind, which gives it the focus. */
    private void tap(Kind kind) {
        float density = view.getResources().getDisplayMetrics().density;
        long now = SystemClock.uptimeMillis();
        for (int action : new int[] {MotionEvent.ACTION_DOWN, MotionEvent.ACTION_UP}) {
            MotionEvent event =
                    MotionEvent.obtain(now, now, action, 150 * density, kind.top * density, 0);
            view.dispatchTouchEvent(event);
            event.recycle();
        }
    }

    /** Lets the test keyboard type a word into a field and into a password. */
    private String quiet() {
        for (Kind kind : new Kind[] {Kind.LINE, Kind.PASSWORD}) {
            String word = kind == Kind.LINE ? Keys.WORD : Keys.SECRET;
            onMain(() -> tap(kind));
            AtomicBoolean typed = new AtomicBoolean();
            Screen.await(
                    "the word",
                    () -> {
                        onMain(
                                () -> {
                                    EditorInfo info = new EditorInfo();
                                    view.onCreateInputConnection(info);
                                    typed.set(info.initialSelEnd == word.length());
                                });
                        return typed.get();
                    });
            SystemClock.sleep(1000);
            String[] shown = new String[1];
            onMain(
                    () -> {
                        tap(kind == Kind.LINE ? kind : Kind.SHOWN_PASSWORD);
                        own.connect();
                        shown[0] = own.text();
                        own.close();
                    });
            if (!word.equals(shown[0])) {
                return "the field " + kind + " holds another text";
            }
        }
        return null;
    }

    /**
     * Times whole edits in a text of 100,000 characters, with frames between them, first in the app
     * and then in an {@link EditText}. In a release build the app may take no longer, neither in the
     * middle nor at 95%. The slowest edit is only told, because one pause of the system decides it.
     */
    private String edits() {
        StringBuilder text = new StringBuilder();
        while (text.length() < 100_000) {
            text.append("Some words, and \ud83d\ude00 now and then.\n");
        }
        int middle = text.indexOf("Some", text.length() / 2);
        onMain(() -> standAside(activity));
        showReference();
        onMain(() -> begin(Kind.TEXT));
        long[][] times = new long[2][];
        Side[] sides = {own, reference};
        for (int side = 0; side < sides.length; side++) {
            times[side] = time(sides[side], text.toString(), middle);
            if (times[side] == null) {
                return "a field does not hold the long text";
            }
        }
        text.insert(middle, "letters ".repeat(times[0].length / 8));
        boolean[] whole = {true};
        for (int at = 0; at <= text.length(); at += 20_000) {
            int from = Script.whole(text.toString(), at);
            int to = Script.whole(text.toString(), Math.min(text.length(), from + 20_002));
            onMain(
                    () -> {
                        for (Side side : sides) {
                            side.connection().setSelection(from, from);
                            CharSequence held = side.connection().getTextAfterCursor(to - from, 0);
                            whole[0] &= text.substring(from, to).contentEquals(held);
                        }
                    });
        }
        if (!whole[0]) {
            return "an edit did not reach the long text";
        }
        boolean slower = false;
        for (int part : new int[] {100, 190, 199}) {
            slower |= part < 199 && times[0][part] > times[1][part];
            Log.i(
                    TAG,
                    String.format(
                            "%d of 200 edits of %d units took at most %d us in the app and %d us in"
                                    + " an EditText",
                            part + 1, text.length(), times[0][part] / 1000, times[1][part] / 1000));
        }
        int flags = getTargetContext().getApplicationInfo().flags;
        boolean release = (flags & ApplicationInfo.FLAG_DEBUGGABLE) == 0;
        return slower && release ? "an edit takes longer than in an EditText" : null;
    }

    /** Types 200 times into a field with this text, and sorts how long each edit took. */
    private long[] time(Side side, String text, int middle) {
        long[] times = new long[200];
        boolean[] whole = {true};
        onMain(
                () -> {
                    whole[0] &= side.connection().commitText(text, 1);
                    whole[0] &= side.connection().setSelection(middle, middle);
                });
        SystemClock.sleep(1000);
        String letters = "abcdefgh";
        for (int i = 0; i < times.length; i++) {
            int at = i;
            onMain(
                    () -> {
                        String word = letters.substring(0, 1 + at % letters.length());
                        long begun = System.nanoTime();
                        whole[0] &=
                                word.length() == letters.length()
                                        ? side.connection().commitText("letters ", 1)
                                        : side.connection().setComposingText(word, 1);
                        times[at] = System.nanoTime() - begun;
                    });
            SystemClock.sleep(20);
        }
        Arrays.sort(times);
        return whole[0] ? times : null;
    }

    private static boolean emulator() {
        return Build.HARDWARE.equals("ranchu");
    }

    /** Takes the system's keyboard away from the app, so that only the check types. */
    static void standAside(Activity activity) {
        View other = new View(activity);
        other.setFocusableInTouchMode(true);
        activity.addContentView(other, new FrameLayout.LayoutParams(1, 1));
        other.requestFocus();
    }

    /** Empties both fields and connects to them. */
    private void begin(Kind kind) {
        edit.setInputType(kind.type);
        edit.setFilters(
                kind == Kind.LIMITED
                        ? new InputFilter[] {new InputFilter.LengthFilter(12)}
                        : new InputFilter[0]);
        edit.setText("");
        reference.connect();
        tap(kind);
        own.connect();
        own.connection().performContextMenuAction(android.R.id.selectAll);
        own.connection().commitText("", 1);
    }

    /** Logs a difference, and counts it. */
    private void fail(String name, String difference) {
        if (difference != null) {
            failed++;
            Log.i(TAG, "FAILED " + name + "\n" + difference);
        }
    }

    /** Checks that a field asks for the keyboard that suits its text. */
    private void purposes() {
        for (Kind kind : new Kind[] {Kind.LINE, Kind.EMAIL, Kind.PASSWORD, Kind.PHONE, Kind.URL}) {
            tap(kind);
            EditorInfo info = new EditorInfo();
            view.onCreateInputConnection(info);
            int mask = InputType.TYPE_MASK_CLASS | InputType.TYPE_MASK_VARIATION;
            boolean same = (info.inputType & mask) == (kind.type & mask);
            fail("the keyboard for " + kind, same ? null : "asked for " + info.inputType);
        }
    }

    /** Compares what random calls do not reach. */
    private void fixed() {
        int accent = KeyEvent.KEYCODE_E;
        int alt = KeyEvent.META_ALT_ON | KeyEvent.META_ALT_LEFT_ON;
        KeyCharacterMap map = KeyCharacterMap.load(KeyCharacterMap.VIRTUAL_KEYBOARD);
        if ((map.get(accent, alt) & KeyCharacterMap.COMBINING_ACCENT) == 0
                || map.get(KeyEvent.KEYCODE_C, alt) == 0) {
            throw new IllegalStateException("the test keyboard types no accent");
        }
        int[][] keys = {
            {-accent, accent},
            {-accent, KeyEvent.KEYCODE_X},
            {-accent, KeyEvent.KEYCODE_SPACE},
            {-accent, -accent},
            {-accent, KeyEvent.KEYCODE_ENTER},
            {-accent, KeyEvent.KEYCODE_DEL},
            {-accent, KeyEvent.KEYCODE_FORWARD_DEL},
            {-accent, KeyEvent.KEYCODE_DPAD_LEFT},
            {-KeyEvent.KEYCODE_C},
        };
        for (int[] codes : keys) {
            begin(Kind.TEXT);
            String name = "the keys " + Arrays.toString(codes);
            Script.Call typed =
                    new Script.Call(
                            name,
                            side -> {
                                side.connection().commitText("ab", 1);
                                for (int code : codes) {
                                    side.press(Math.abs(code), code < 0 ? alt : 0);
                                }
                                side.press(KeyEvent.KEYCODE_B, 0);
                                return null;
                            });
            String difference = differ(typed, Kind.TEXT, 9, 9);
            own.close();
            reference.close();
            fail(name, difference);
        }
        for (int spaces : new int[] {1, 511, 512, 600, 5000}) {
            for (String first : new String[] {"", "x", "x.", "x\n"}) {
                begin(Kind.TEXT);
                String text = first + " ".repeat(spaces);
                String name = "capitals behind " + Script.show(first) + " and " + spaces;
                Script.Call typed =
                        new Script.Call(name, side -> side.connection().commitText(text, 1));
                String difference = differ(typed, Kind.TEXT, 9, 9);
                own.close();
                reference.close();
                fail(name, difference);
            }
        }
        begin(Kind.TEXT);
        int marker = InputConnection.CURSOR_UPDATE_FILTER_INSERTION_MARKER;
        int once = InputConnection.CURSOR_UPDATE_IMMEDIATE;
        boolean taken =
                own.connection().requestCursorUpdates(once | marker)
                        && !own.connection().requestCursorUpdates(once | 1 << 20);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            taken &=
                    own.connection().requestCursorUpdates(once, marker)
                            && !own.connection().requestCursorUpdates(once, 1 << 20);
        }
        own.close();
        reference.close();
        fail("requests for the caret", taken ? null : "the app takes the wrong ones");
    }

    /**
     * Copies, cuts and pastes on both sides through the clipboard, first with calls as the panel of
     * a keyboard makes them and then with keys. The clipboard of a phone belongs to its owner, so
     * this runs only on an emulator.
     */
    private void panel() {
        if (!emulator()) {
            Log.i(TAG, "no emulator, so nothing is copied");
            return;
        }
        int[] calls = {
            android.R.id.copy,
            android.R.id.cut,
            android.R.id.paste,
            android.R.id.pasteAsPlainText,
            KeyEvent.KEYCODE_COPY,
            KeyEvent.KEYCODE_CUT,
            KeyEvent.KEYCODE_PASTE,
        };
        ClipboardManager clipboard = activity.getSystemService(ClipboardManager.class);
        for (Kind kind : new Kind[] {Kind.TEXT, Kind.LINE, Kind.EMAIL}) {
            for (int call : calls) {
                for (boolean marked : new boolean[] {false, true}) {
                    begin(kind);
                    String name = "the panel's " + call + " in " + kind + " marked " + marked;
                    String clip = kind == Kind.TEXT ? "a\nb \ud83d\ude00" : "a b";
                    Script.Call steps =
                            new Script.Call(name, side -> panel(side, clipboard, clip, call, marked));
                    String difference = differ(steps, kind, 9, 9);
                    own.close();
                    reference.close();
                    fail(name, difference);
                }
            }
        }
        begin(Kind.TEXT);
        InputConnection left = own.connection();
        tap(Kind.LINE);
        boolean refused = !left.performContextMenuAction(android.R.id.paste);
        reference.close();
        fail("a paste for a field that was left", refused ? null : "the app took it");
        for (Kind kind : new Kind[] {Kind.PASSWORD, Kind.REVEALED}) {
            fail("a secret in " + kind, secret(kind, clipboard));
        }
    }

    /** Asks in every way for a password, and returns what gave it away or removed it. */
    private String secret(Kind kind, ClipboardManager clipboard) {
        int control = KeyEvent.META_CTRL_ON | KeyEvent.META_CTRL_LEFT_ON;
        int both = control | KeyEvent.META_SHIFT_ON | KeyEvent.META_SHIFT_LEFT_ON;
        int[][] ways = {
            {android.R.id.copy, 0},
            {android.R.id.cut, 0},
            {KeyEvent.KEYCODE_COPY, 0},
            {KeyEvent.KEYCODE_CUT, 0},
            {KeyEvent.KEYCODE_C, control},
            {KeyEvent.KEYCODE_X, control},
            {KeyEvent.KEYCODE_C, both},
            {KeyEvent.KEYCODE_X, both},
        };
        String hidden = "hidden";
        String found = null;
        begin(kind);
        reference.close();
        own.connection().commitText(hidden, 1);
        for (int[] way : ways) {
            own.connection().performContextMenuAction(android.R.id.selectAll);
            clipboard.setPrimaryClip(ClipData.newPlainText(null, "kept"));
            if (way[0] >= MENU) {
                own.connection().performContextMenuAction(way[0]);
            } else {
                own.press(way[0], way[1]);
            }
            boolean kept = "kept".equals(held(clipboard)) && own.marks()[1] == hidden.length();
            found = found == null && !kept ? "by " + Arrays.toString(way) : found;
        }
        own.close();
        tap(Kind.SHOWN_PASSWORD);
        own.connect();
        found = found == null && !hidden.equals(own.text()) ? "the text changed" : found;
        own.close();
        return found;
    }

    private static String panel(
            Script.Target side, ClipboardManager clipboard, String clip, int call, boolean marked) {
        InputConnection connection = side.connection();
        clipboard.setPrimaryClip(ClipData.newPlainText(null, clip));
        connection.commitText("one two", 1);
        if (marked) {
            connection.setComposingRegion(4, 7);
        }
        if (!marked || call == android.R.id.copy || call == android.R.id.cut) {
            connection.setSelection(1, 6);
        }
        if (call >= MENU) {
            connection.performContextMenuAction(call);
        } else {
            side.press(call, 0);
        }
        return held(clipboard);
    }

    private static String held(ClipboardManager clipboard) {
        return clipboard.getPrimaryClip().getItemAt(0).getText().toString();
    }

    /** Shows the {@link EditText} in a window of its own, with the focus in it. */
    private void showReference() {
        onMain(
                () -> {
                    edit = new EditText(activity);
                    edit.setImportantForAutofill(View.IMPORTANT_FOR_AUTOFILL_NO);
                    edit.setShowSoftInputOnFocus(false);
                    edit.setGravity(Gravity.TOP);
                    new PopupWindow(edit, view.getWidth(), 400)
                            .showAtLocation(view, Gravity.BOTTOM, 0, 0);
                });
        waitForIdleSync();
        onMain(() -> edit.requestFocus());
    }

    private String compare() throws ReflectiveOperationException {
        ClassLoader classes = activity.getClass().getClassLoader();
        header = classes.loadClass("dev.smudge.Replay").getDeclaredMethod("header", int.class);
        header.setAccessible(true);
        onMain(() -> standAside(activity));
        int count = argument("count", 1500);
        int first = argument("seed", 1);
        showReference();
        onMain(this::purposes);
        onMain(this::fixed);
        onMain(this::panel);
        for (int seed = first; seed < first + count; seed++) {
            int now = seed;
            onMain(() -> sequence(now));
        }
        Log.i(
                TAG,
                String.format(
                        "%d sequences with %d calls, and %d differ", count, calls, failed));
        return failed == 0 ? null : failed + " differ";
    }

    private void sequence(int seed) {
        Kind kind = SEQUENCES[seed % SEQUENCES.length];
        begin(kind);
        boolean lines = kind == Kind.TEXT || kind == Kind.LIMITED;
        boolean pairs = kind != Kind.LIMITED;
        Script script = new Script(seed, lines, pairs && kind != Kind.PASSWORD, pairs);
        ArrayDeque<String> last = new ArrayDeque<>();
        String difference = null;
        for (int step = 0; step < STEPS && difference == null; step++) {
            int[] marks = reference.marks();
            Script.Call call =
                    script.next(reference.text(), marks[0], marks[1], marks[2], marks[3]);
            last.add(call.name);
            if (last.size() > 6) {
                last.removeFirst();
            }
            calls++;
            difference = differ(call, kind, script.number(12), script.number(12));
        }
        own.close();
        reference.close();
        if (difference == null && kind == Kind.PASSWORD) {
            tap(Kind.SHOWN_PASSWORD);
            own.connect();
            difference = differ("the text", reference.text(), own.text());
            own.close();
        }
        if (difference != null) {
            failed++;
            String after = String.join(" | ", last);
            Log.i(TAG, "FAILED seed " + seed + " " + kind + " after " + after + "\n" + difference);
        }
    }

    private static String differ(String what, Object wanted, Object found) {
        return wanted.equals(found)
                ? null
                : what + "\n  EditText " + wanted + "\n  the app  " + found;
    }

    /**
     * Makes the call on both sides and compares them. The app never answers with half of a
     * character, so the questions reach a unit further where they would cut one.
     */
    private String differ(Script.Call call, Kind kind, int first, int last) {
        Object wanted = call.step.run(reference);
        Object found = call.step.run(own);
        if (wanted != null && !wanted.equals(found)) {
            return differ("the answer", wanted, found);
        }
        boolean secret = kind == Kind.PASSWORD;
        String text = reference.text();
        int[] marks = reference.marks();
        int low = Math.max(0, Math.min(marks[0], marks[1]) - first);
        int high = Math.max(marks[0], marks[1]) + last;
        int before = first + low - Script.whole(text, low);
        int after = last + high - Script.whole(text, high);
        return differ(
                "the state",
                reference.describe(before, after, secret),
                own.describe(before, after, secret));
    }

    /** One side of the comparison. */
    private abstract class Side implements Script.Target {
        InputConnection connection;

        /** The selection and the mark. */
        abstract int[] marks();

        abstract String text();

        abstract InputConnection create();

        @Override
        public InputConnection connection() {
            return connection;
        }

        @Override
        public void drop() {
            create();
        }

        void connect() {
            connection = create();
        }

        void close() {
            connection.closeConnection();
        }

        @Override
        public void press(int code, int state) {
            for (int action : new int[] {KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP}) {
                key(Script.event(action, code, state));
            }
        }

        String describe(int before, int after, boolean secret) {
            StringBuilder out = new StringBuilder(Arrays.toString(marks()));
            if (secret) {
                return out.toString();
            }
            ExtractedText all = connection.getExtractedText(new ExtractedTextRequest(), 0);
            out.append(' ').append(Script.show(all.text));
            for (int number :
                    new int[] {
                        all.startOffset,
                        all.partialStartOffset,
                        all.partialEndOffset,
                        all.selectionStart,
                        all.selectionEnd,
                        all.flags
                    }) {
                out.append(' ').append(number);
            }
            out.append(" before ")
                    .append(Script.show(connection.getTextBeforeCursor(before, 0)))
                    .append(" after ")
                    .append(Script.show(connection.getTextAfterCursor(after, 0)))
                    .append(" selected ")
                    .append(Script.show(connection.getSelectedText(0)))
                    .append(" capitals ")
                    .append(connection.getCursorCapsMode(CAPS));
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                SurroundingText around = connection.getSurroundingText(before, after, 0);
                out.append(" around ")
                        .append(Script.show(around.getText()))
                        .append(' ')
                        .append(around.getSelectionStart())
                        .append(' ')
                        .append(around.getSelectionEnd())
                        .append(' ')
                        .append(around.getOffset());
            }
            return out.toString();
        }
    }

    private final class Reference extends Side {
        @Override
        InputConnection create() {
            return edit.onCreateInputConnection(new EditorInfo());
        }

        @Override
        public void key(KeyEvent event) {
            if (edit.getLayout() == null) {
                edit.measure(
                        View.MeasureSpec.makeMeasureSpec(
                                edit.getWidth(), View.MeasureSpec.EXACTLY),
                        View.MeasureSpec.makeMeasureSpec(
                                edit.getHeight(), View.MeasureSpec.EXACTLY));
            }
            edit.dispatchKeyEvent(event);
        }

        @Override
        int[] marks() {
            Editable text = edit.getText();
            return new int[] {
                Selection.getSelectionStart(text),
                Selection.getSelectionEnd(text),
                BaseInputConnection.getComposingSpanStart(text),
                BaseInputConnection.getComposingSpanEnd(text)
            };
        }

        @Override
        String text() {
            return edit.getText().toString();
        }
    }

    private final class Own extends Side {
        @Override
        InputConnection create() {
            return view.onCreateInputConnection(new EditorInfo());
        }

        @Override
        public void key(KeyEvent event) {
            connection.sendKeyEvent(event);
        }

        @Override
        int[] marks() {
            int[] marks = new int[4];
            for (int at = 0; at < marks.length; at++) {
                marks[at] = header(SELECTION_START + at);
            }
            return marks;
        }

        @Override
        String text() {
            return connection.getExtractedText(new ExtractedTextRequest(), 0).text.toString();
        }
    }
}

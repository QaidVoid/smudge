package dev.smudge;

import android.content.Context;
import android.graphics.Matrix;
import android.os.Build;
import android.text.InputType;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.CursorAnchorInfo;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;

/**
 * Connects the focused field of a view with the keyboard. It holds none of the text, only the
 * numbers that Rust gave with the last answer.
 *
 * <p>The module {@code wire} of the crate describes the numbers, and a test compares them with the
 * ones here.
 */
final class SmudgeInput {
    static final int ANSWER = 7;
    static final int KIND = 8;
    static final int CONNECTION = 9;
    static final int ACTION_KEY = 10;
    static final int SELECTION_START = 11;
    static final int SELECTION_END = 12;
    static final int MARK_START = 13;
    static final int MARK_END = 14;

    static final int BEGIN = 64;
    static final int SELECTION = 128;
    static final int TEXT = 256;
    static final int CARET = 512;
    static final int SHOW = 1024;
    static final int HIDE = 2048;

    static final int PLAIN = 1;
    static final int NUMBER = 2;
    static final int EMAIL = 3;
    static final int PASSWORD = 4;
    static final int PHONE = 5;
    static final int URL = 6;
    static final int LINES = 16;
    static final int SECRET = 32;

    static final int NEXT = 5;
    static final int DONE = 6;

    static final int KEY_UP = 1;
    static final int KEY_REPEAT = 2;
    static final int ALT_TYPED = 16777216;

    /** How many units on each side of the caret a keyboard is given at once. */
    private static final int CONTEXT = 1024;

    /** How many units on each side of the selection an extracted text holds at most. */
    static final int EXTRACT = 1 << 15;

    private final SmudgeView view;
    private final InputMethodManager manager;

    /** The kind of the focused field, or zero without one. */
    private int kind;

    /** The accent of a real keyboard. */
    final Accent accent = new Accent();

    /** The name that the keyboard gave its request to watch the text. */
    private int textToken;

    SmudgeInput(SmudgeView view) {
        this.view = view;
        manager =
                (InputMethodManager)
                        view.getContext().getSystemService(Context.INPUT_METHOD_SERVICE);
    }

    boolean editsText() {
        return kind != 0;
    }

    /**
     * Tells Android what the last call changed. Android can connect again before one of its methods
     * returns, and that call writes the header anew, so everything is copied first. A view inside
     * this one can have the keys, and the keyboard comes only for the one that has them.
     */
    void answer(int requests) {
        kind = Replay.header(KIND);
        int start = Replay.header(SELECTION_START);
        int end = Replay.header(SELECTION_END);
        int markStart = Replay.header(MARK_START);
        int markEnd = Replay.header(MARK_END);
        if ((requests & BEGIN) != 0) {
            accent.waiting = 0;
            manager.restartInput(view);
        }
        if ((requests & TEXT) != 0) {
            ExtractedText text = extract(0);
            if (text != null) {
                manager.updateExtractedText(view, textToken, text);
            }
        }
        if ((requests & SELECTION) != 0) {
            manager.updateSelection(view, start, end, markStart, markEnd);
        }
        if ((requests & CARET) != 0) {
            CursorAnchorInfo places = places();
            if (places != null) {
                manager.updateCursorAnchorInfo(view, places);
            }
        }
        if ((requests & SHOW) != 0) {
            view.requestFocus();
            manager.showSoftInput(view, 0);
        }
        if ((requests & HIDE) != 0 && view.getFocusedChild() == null) {
            manager.hideSoftInputFromWindow(view.getWindowToken(), 0);
        }
    }

    InputConnection connect(int number, EditorInfo info) {
        int[] reply = new int[Replay.HEADER];
        SmudgeView.follow(Native.connect(number), reply);
        int connection = reply[CONNECTION];
        int kind = reply[KIND];
        if (connection == 0) {
            return null;
        }
        info.inputType = inputType(kind);
        info.imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN;
        if ((kind & LINES) != 0) {
            info.imeOptions |= EditorInfo.IME_ACTION_NONE | EditorInfo.IME_FLAG_NO_ENTER_ACTION;
        } else {
            info.imeOptions |= reply[ACTION_KEY];
        }
        if (secret(kind)) {
            info.imeOptions |= EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING;
        }
        info.initialSelStart = reply[SELECTION_START];
        info.initialSelEnd = reply[SELECTION_END];
        SmudgeConnection made = new SmudgeConnection(this, view, connection);
        info.initialCapsMode = made.getCursorCapsMode(info.inputType);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Answer around = ask(connection, SmudgeConnection.AROUND, CONTEXT, CONTEXT);
            if (around != null) {
                info.setInitialSurroundingSubText(around.text, around.start);
            }
        }
        return made;
    }

    boolean hasLines() {
        return (kind & LINES) != 0;
    }

    private static boolean secret(int kind) {
        return (kind & SECRET) != 0 || (kind & ~LINES) == PASSWORD;
    }

    private static int inputType(int kind) {
        int type;
        boolean secret = (kind & SECRET) != 0;
        switch (kind & ~LINES & ~SECRET) {
            case NUMBER:
                if (secret) {
                    return InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_VARIATION_PASSWORD;
                }
                return InputType.TYPE_CLASS_NUMBER
                        | InputType.TYPE_NUMBER_FLAG_SIGNED
                        | InputType.TYPE_NUMBER_FLAG_DECIMAL;
            case EMAIL:
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS;
                break;
            case PHONE:
                type = InputType.TYPE_CLASS_PHONE;
                break;
            case URL:
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI;
                break;
            case PASSWORD:
                type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD;
                break;
            default:
                type =
                        InputType.TYPE_CLASS_TEXT
                                | InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
                                | InputType.TYPE_TEXT_FLAG_AUTO_CORRECT;
        }
        if (secret) {
            type = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD;
        }
        return (kind & LINES) != 0 ? type | InputType.TYPE_TEXT_FLAG_MULTI_LINE : type;
    }

    /** The accent that a keyboard typed and that its next letter takes, or zero. */
    static final class Accent {
        private int waiting;
    }

    /** Text of the focused field, with offsets that count from the start of the whole text. */
    static final class Answer {
        int start;
        int anchor;
        int caret;
        String text;

        /** Returns where an offset lies in the text of the answer, or the end nearest to it. */
        int inside(int offset) {
            return Math.max(0, Math.min(offset - start, text.length()));
        }
    }

    /** Asks for text, and returns null when the field gives none. */
    static Answer ask(int connection, int what, int a, int b) {
        ByteBuffer buffer = Native.read(connection, what, a, b);
        if (buffer == null) {
            return null;
        }
        buffer.order(ByteOrder.nativeOrder());
        Answer answer = new Answer();
        answer.start = buffer.getInt();
        answer.anchor = buffer.getInt();
        answer.caret = buffer.getInt();
        buffer.position(5 * Integer.BYTES);
        answer.text = buffer.asCharBuffer().toString();
        return answer;
    }

    void watchText(int token) {
        textToken = token;
    }

    /**
     * Returns the text around the selection, or null when the field gives none. The connection zero
     * stands for the focused field.
     */
    ExtractedText extract(int connection) {
        Answer answer = ask(connection, SmudgeConnection.AROUND, EXTRACT, EXTRACT);
        if (answer == null) {
            return null;
        }
        ExtractedText text = new ExtractedText();
        text.text = answer.text;
        text.startOffset = answer.start;
        text.partialStartOffset = -1;
        text.partialEndOffset = -1;
        text.selectionStart = answer.inside(answer.anchor);
        text.selectionEnd = answer.inside(answer.caret);
        text.flags = hasLines() ? 0 : ExtractedText.FLAG_SINGLE_LINE;
        return text;
    }

    private CursorAnchorInfo places() {
        ByteBuffer places = Native.read(0, SmudgeConnection.PLACES, 0, 0);
        if (places == null) {
            return null;
        }
        places.order(ByteOrder.nativeOrder());
        CursorAnchorInfo.Builder info = new CursorAnchorInfo.Builder();
        Matrix matrix = new Matrix();
        view.transformMatrixToGlobal(matrix);
        info.setMatrix(matrix);
        info.setSelectionRange(places.getInt(), places.getInt());
        int at = places.getInt();
        int flags = places.getInt();
        float left = places.getFloat();
        float top = places.getFloat();
        places.getFloat();
        float bottom = places.getFloat();
        if (flags != 0) {
            info.setInsertionMarkerLocation(left, top, bottom, bottom, flags);
        }
        int start = at;
        StringBuilder marked = new StringBuilder();
        while (places.hasRemaining()) {
            int character = places.getInt();
            int shows = places.getInt();
            float x = places.getFloat();
            float y = places.getFloat();
            float right = places.getFloat();
            float under = places.getFloat();
            marked.appendCodePoint(character);
            for (int unit = Character.charCount(character); unit > 0; unit--) {
                info.addCharacterBounds(at++, x, y, right, under, shows);
            }
        }
        if (marked.length() > 0) {
            info.setComposingText(start, marked);
        }
        return info.build();
    }

    /**
     * Hands a key to the app, and returns whether the app has a name for it. An accent waits for the
     * next key. It joins the letter of that key, or else comes before it, and a key that deletes
     * takes it away.
     */
    boolean key(int number, int connection, Accent accent, KeyEvent event) {
        int action = event.getAction();
        if (action != KeyEvent.ACTION_DOWN && action != KeyEvent.ACTION_UP) {
            return false;
        }
        int state = event.getMetaState();
        int unshifted = KeyEvent.META_CTRL_MASK | KeyEvent.META_META_MASK;
        int character = event.getUnicodeChar(state & ~unshifted);
        if (character != event.getUnicodeChar(state & ~unshifted & ~KeyEvent.META_ALT_MASK)) {
            state = state & ~KeyEvent.META_ALT_MASK | ALT_TYPED;
        }
        int code = event.getKeyCode();
        if (action == KeyEvent.ACTION_DOWN && !KeyEvent.isModifierKey(code)) {
            boolean waits = (character & KeyCharacterMap.COMBINING_ACCENT) != 0;
            int typed = character & KeyCharacterMap.COMBINING_ACCENT_MASK;
            int before = accent.waiting;
            accent.waiting = 0;
            int joined =
                    before != 0 && typed != 0 ? KeyCharacterMap.getDeadChar(before, typed) : 0;
            if (joined != 0) {
                code = KeyEvent.KEYCODE_UNKNOWN;
                character = joined;
                waits = false;
            } else if (before != 0) {
                if (code == KeyEvent.KEYCODE_DEL || code == KeyEvent.KEYCODE_FORWARD_DEL) {
                    return true;
                }
                for (int step : new int[] {0, KEY_UP}) {
                    SmudgeView.follow(Native.key(number, connection, step, 0, ALT_TYPED, before));
                }
            }
            if (waits) {
                accent.waiting = typed;
                return true;
            }
        }
        int what = action == KeyEvent.ACTION_UP ? KEY_UP : event.getRepeatCount() > 0 ? KEY_REPEAT : 0;
        return SmudgeView.follow(
                Native.key(number, connection, what, code, state, character));
    }
}

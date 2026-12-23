package dev.smudge.consumer.check;

import android.os.Build;
import android.view.KeyCharacterMap;
import android.view.KeyEvent;
import android.view.inputmethod.InputConnection;
import java.util.Random;

/** Random calls in the shapes that keyboards make them. */
final class Script {
    /** A field that takes the calls. */
    interface Target {
        InputConnection connection();

        void key(KeyEvent event);

        /** Presses a key, with these other keys held, and lets it go. */
        void press(int code, int state);

        /** Makes a connection that is never used and never closed. */
        void drop();
    }

    /** One call, which returns what the field answered. */
    interface Step {
        Object run(Target target);
    }

    /** A call and a line that describes it. */
    static final class Call {
        final String name;
        final Step step;

        Call(String name, Step step) {
            this.name = name;
            this.step = step;
        }
    }

    /** Text that is one character for a reader where it is one for Android, except at the end. */
    private static final String[] PIECES = {
        "a",
        "b",
        "the",
        "Hello",
        "word",
        "it's",
        " ",
        " ",
        ". ",
        "7",
        "42",
        "3x9",
        "\ud83d\ude00",
        "\u304b\u306a",
        "\u6f22\u5b57",
        "\ud55c",
        "",
        "\n",
        "\n",
        "\ud83d\udc4d\ud83c\udffd",
        "\ud83d\udc68\u200d\ud83d\udc69\u200d\ud83d\udc67",
        "\ud83c\uddf3\ud83c\uddf5",
        "\u2764\ufe0f",
        "1\ufe0f\u20e3",
        "e\u0301",
        "a\u0323\u0302",
        "\u0301",
        "\u0928\u093f",
        "\u0915\u094d\u0937",
        "\u1112\u1161\u11ab",
    };

    /** Where the pieces with a line break begin, and those that join characters. */
    private static final int BREAKS = 17;

    private static final int JOINED = 19;

    /** The piece that Android counts as two characters. */
    private static final int PAIR = 12;

    private static final int[] KEYS = {
        KeyEvent.KEYCODE_7,
        KeyEvent.KEYCODE_B,
        KeyEvent.KEYCODE_ENTER,
        KeyEvent.KEYCODE_DEL,
        KeyEvent.KEYCODE_DEL,
        KeyEvent.KEYCODE_FORWARD_DEL,
    };

    private final Random random;
    private final boolean lines;
    private final boolean joins;
    private final boolean pairs;

    /**
     * A script for a field that takes line breaks, characters that join others, and characters that
     * Android counts twice.
     */
    Script(long seed, boolean lines, boolean joins, boolean pairs) {
        random = new Random(seed);
        this.lines = lines;
        this.joins = joins;
        this.pairs = pairs;
    }

    int number(int bound) {
        return random.nextInt(bound);
    }

    private String piece() {
        StringBuilder out = new StringBuilder();
        for (int i = number(10) < 7 ? 1 : 1 + number(4); i > 0; i--) {
            int piece = number(joins ? PIECES.length : JOINED);
            boolean fits = lines || piece < BREAKS || piece >= JOINED;
            out.append(PIECES[fits && (pairs || piece != PAIR) ? piece : 0]);
        }
        return out.toString();
    }

    /** A place for the caret beside a text that takes the place of a range. */
    private int caret(String text, int start, int end) {
        int roll = number(20);
        int caret = roll < 14 ? 1 : roll < 16 ? 0 : number(9) - 4;
        int at = caret > 0 ? end + caret - 1 : start + caret;
        return at < 0 || at > text.length() || whole(text, at) == at ? caret : caret - 1;
    }

    static int whole(String text, int at) {
        boolean inside =
                at > 0
                        && at < text.length()
                        && Character.isSurrogatePair(text.charAt(at - 1), text.charAt(at));
        return inside ? at - 1 : at;
    }

    private int offset(String text) {
        int roll = number(20);
        if (roll == 0) {
            return text.length() + 1 + number(3);
        }
        if (roll == 1) {
            return 0;
        }
        return roll < 5 ? text.length() : whole(text, number(text.length() + 1));
    }

    private int near() {
        int roll = number(10);
        return roll < 5 ? 1 : roll < 8 ? number(4) : roll == 8 ? 0 : number(40);
    }

    /**
     * The next call for a field with this text, selection and mark. No key replaces a selection
     * around the whole mark, because that ends the mark in the app and not in Android's field.
     */
    Call next(String text, int start, int end, int from, int to) {
        if (number(30) == 0) {
            return new Call(
                    "an unused connection",
                    t -> {
                        t.drop();
                        return null;
                    });
        }
        int roll = number(100);
        int low = from >= 0 ? from : Math.min(start, end);
        int high = from >= 0 ? to : Math.max(start, end);
        if (roll < 20) {
            String piece = piece();
            int caret = caret(text, low, high);
            return new Call(
                    "commitText " + show(piece) + " " + caret,
                    t -> t.connection().commitText(piece, caret));
        }
        if (roll < 46) {
            String old = from >= 0 && to <= text.length() ? text.substring(from, to) : "";
            String piece =
                    number(10) < 6
                            ? old + piece()
                            : old.isEmpty()
                                    ? piece()
                                    : old.substring(0, old.offsetByCodePoints(old.length(), -1));
            int caret = caret(text, low, high);
            return new Call(
                    "setComposingText " + show(piece) + " " + caret,
                    t -> t.connection().setComposingText(piece, caret));
        }
        if (roll < 51) {
            return new Call("finishComposingText", t -> t.connection().finishComposingText());
        }
        if (roll < 57) {
            int a = offset(text);
            int b = number(8) == 0 ? a : offset(text);
            return new Call(
                    "setComposingRegion " + a + " " + b,
                    t -> t.connection().setComposingRegion(a, b));
        }
        if (roll < 65) {
            int a = offset(text);
            int b = number(10) < 6 ? a : offset(text);
            return new Call(
                    "setSelection " + a + " " + b, t -> t.connection().setSelection(a, b));
        }
        if (roll < 72) {
            int first = Math.min(low, Math.min(start, end));
            int last = Math.max(high, Math.max(start, end));
            int before = first - whole(text, Math.max(0, first - near()));
            int after = whole(text, Math.min(text.length(), last + near())) - last;
            int reach = before == first && number(12) == 0 ? before + 50 : before;
            return new Call(
                    "deleteSurroundingText " + reach + " " + after,
                    t -> t.connection().deleteSurroundingText(reach, after));
        }
        if (roll < 78) {
            int before = near();
            int after = near();
            return new Call(
                    "deleteSurroundingTextInCodePoints " + before + " " + after,
                    t -> t.connection().deleteSurroundingTextInCodePoints(before, after));
        }
        if (roll < 82) {
            return new Call("beginBatchEdit", t -> t.connection().beginBatchEdit());
        }
        if (roll < 86) {
            return new Call(
                    "endBatchEdit",
                    t -> {
                        t.connection().endBatchEdit();
                        return null;
                    });
        }
        if (roll < 95) {
            if (from >= 0 && Math.min(start, end) <= from && to <= Math.max(start, end)) {
                return next(text, start, end, from, to);
            }
            int key = KEYS[number(plain(text, start, end) ? KEYS.length : 3)];
            int code = !lines && key == KeyEvent.KEYCODE_ENTER ? KeyEvent.KEYCODE_B : key;
            return new Call(
                    "key " + KeyEvent.keyCodeToString(code),
                    t -> {
                        t.press(code, 0);
                        return null;
                    });
        }
        if (roll < 98 || Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            return new Call(
                    "select all",
                    t -> t.connection().performContextMenuAction(android.R.id.selectAll));
        }
        int a = offset(text);
        int b = offset(text);
        int first = Math.min(Math.min(a, b), text.length());
        int last = Math.min(Math.max(a, b), text.length());
        String piece = piece();
        int caret = caret(text, first, last);
        return new Call(
                "replaceText " + a + " " + b + " " + show(piece) + " " + caret,
                t -> t.connection().replaceText(a, b, piece, caret, null));
    }

    /**
     * Whether a delete key takes the same from both fields. Android's takes the last part of some
     * joined characters, and the app's always takes the whole one.
     */
    private static boolean plain(String text, int start, int end) {
        if (start != end) {
            return true;
        }
        int from = Math.max(0, start - 16);
        String around = text.substring(from, Math.min(text.length(), start + 16));
        for (int at = JOINED; at < PIECES.length; at++) {
            for (int i = 0; i < PIECES[at].length(); i++) {
                char c = PIECES[at].charAt(i);
                if (c > 127 && c != '\ud83d' && around.indexOf(c) >= 0) {
                    return false;
                }
            }
        }
        return true;
    }

    static KeyEvent event(int action, int code, int state) {
        return new KeyEvent(
                1,
                1,
                action,
                code,
                0,
                state,
                KeyCharacterMap.VIRTUAL_KEYBOARD,
                0,
                KeyEvent.FLAG_SOFT_KEYBOARD);
    }

    /** Text as escapes, so that a report shows what is in it. */
    static String show(CharSequence text) {
        if (text == null) {
            return "null";
        }
        StringBuilder out = new StringBuilder("\"");
        for (int i = 0; i < text.length(); i++) {
            char c = text.charAt(i);
            boolean plain = c >= ' ' && c < 127;
            out.append(plain ? String.valueOf(c) : String.format("\\u%04x", (int) c));
        }
        return out.append('"').toString();
    }
}

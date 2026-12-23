package dev.smudge;

import android.os.Bundle;
import android.text.Editable;
import android.text.Selection;
import android.text.SpannableStringBuilder;
import android.text.TextUtils;
import android.view.KeyEvent;
import android.view.View;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.CompletionInfo;
import android.view.inputmethod.CorrectionInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.SurroundingText;
import android.view.inputmethod.TextAttribute;

/**
 * What the keyboard talks to. It keeps no text. Rust answers every question in the same call, so an
 * answer is never old.
 */
final class SmudgeConnection extends BaseInputConnection {
    static final int COMMIT = 1;
    static final int COMPOSE = 2;
    static final int REGION = 3;
    static final int FINISH_MARK = 4;
    static final int DELETE = 5;
    static final int DELETE_POINTS = 6;
    static final int SELECT = 7;
    static final int SELECT_ALL = 8;
    static final int REPLACE = 9;
    static final int BATCH = 10;
    static final int BATCH_END = 11;
    static final int ACTION = 12;
    static final int WATCH_TEXT = 13;
    static final int WATCH_PLACES = 14;
    static final int CLOSE_CONNECTION = 15;

    static final int BEFORE = 1;
    static final int AFTER = 2;
    static final int SELECTED = 3;
    static final int AROUND = 4;
    static final int PLACES = 5;

    /** How many units before the caret decide whether the next letter is a capital. */
    private static final int CONTEXT = 512;

    /** One where this version of Android puts the caret behind a text that was put in front of it. */
    private static int behind = -1;

    private final SmudgeInput input;
    private final SmudgeView view;

    /** The number that Rust knows this connection by. */
    private final int number;

    private final SmudgeInput.Accent accent = new SmudgeInput.Accent();

    private boolean closed;

    SmudgeConnection(SmudgeInput input, SmudgeView view, int number) {
        super(view, true);
        this.input = input;
        this.view = view;
        this.number = number;
        if (behind < 0) {
            behind = behind(view);
        }
    }

    private static int behind(View view) {
        Editable text = new SpannableStringBuilder();
        Selection.setSelection(text, 0);
        new BaseInputConnection(view, true) {
            @Override
            public Editable getEditable() {
                return text;
            }
        }.commitText("a", 0);
        return Selection.getSelectionEnd(text);
    }

    private boolean edit(int what, int a, int b, int caret, CharSequence text) {
        if (closed) {
            return false;
        }
        return SmudgeView.follow(
                Native.edit(number, what, a, b, caret, text == null ? null : text.toString()));
    }

    private boolean clipboard(int action) {
        return !closed && SmudgeView.follow(Native.clipboard(view.number, number, action, null));
    }

    private SmudgeInput.Answer ask(int what, int a, int b) {
        return closed ? null : SmudgeInput.ask(number, what, a, b);
    }

    @Override
    public Editable getEditable() {
        return null;
    }

    @Override
    public boolean commitText(CharSequence text, int caret) {
        return edit(COMMIT, behind, 0, caret, text);
    }

    @Override
    public boolean setComposingText(CharSequence text, int caret) {
        return edit(COMPOSE, behind, 0, caret, text);
    }

    @Override
    public boolean setComposingRegion(int start, int end) {
        return edit(REGION, start, end, 0, null);
    }

    @Override
    public boolean finishComposingText() {
        return edit(FINISH_MARK, 0, 0, 0, null);
    }

    @Override
    public boolean deleteSurroundingText(int before, int after) {
        return edit(DELETE, before, after, 0, null);
    }

    @Override
    public boolean deleteSurroundingTextInCodePoints(int before, int after) {
        return edit(DELETE_POINTS, before, after, 0, null);
    }

    @Override
    public boolean setSelection(int start, int end) {
        return edit(SELECT, start, end, 0, null);
    }

    @Override
    public boolean replaceText(
            int start, int end, CharSequence text, int caret, TextAttribute attribute) {
        if (start < 0 || end < 0) {
            throw new IllegalArgumentException("a negative offset");
        }
        return edit(REPLACE, start, end, caret, text);
    }

    /** Pasted text has no styles, so both ways to paste do the same. */
    @Override
    public boolean performContextMenuAction(int id) {
        switch (id) {
            case android.R.id.selectAll:
                return edit(SELECT_ALL, 0, 0, 0, null);
            case android.R.id.copy:
                return clipboard(Services.WANTS_COPY);
            case android.R.id.cut:
                return clipboard(Services.WANTS_CUT);
            case android.R.id.paste:
            case android.R.id.pasteAsPlainText:
                return clipboard(Services.WANTS_PASTE);
            default:
                return false;
        }
    }

    @Override
    public boolean performEditorAction(int action) {
        return edit(ACTION, action, 0, 0, null);
    }

    /** Hands the key on at once. Android's own way queues it behind the calls that follow. */
    @Override
    public boolean sendKeyEvent(KeyEvent event) {
        return !closed && view.key(number, accent, event);
    }

    @Override
    public boolean commitCompletion(CompletionInfo completion) {
        return !closed;
    }

    @Override
    public boolean commitCorrection(CorrectionInfo correction) {
        return !closed;
    }

    @Override
    public boolean performPrivateCommand(String action, Bundle data) {
        return false;
    }

    @Override
    public boolean beginBatchEdit() {
        return edit(BATCH, 0, 0, 0, null);
    }

    @Override
    public boolean endBatchEdit() {
        return edit(BATCH_END, 0, 0, 0, null);
    }

    @Override
    public CharSequence getTextBeforeCursor(int length, int flags) {
        SmudgeInput.Answer answer = ask(BEFORE, length, 0);
        return answer == null ? null : answer.text;
    }

    @Override
    public CharSequence getTextAfterCursor(int length, int flags) {
        SmudgeInput.Answer answer = ask(AFTER, length, 0);
        return answer == null ? null : answer.text;
    }

    @Override
    public CharSequence getSelectedText(int flags) {
        SmudgeInput.Answer answer = ask(SELECTED, 0, 0);
        return answer == null || answer.text.isEmpty() ? null : answer.text;
    }

    @Override
    public SurroundingText getSurroundingText(int before, int after, int flags) {
        SmudgeInput.Answer answer = ask(AROUND, before, after);
        if (answer == null) {
            return null;
        }
        return new SurroundingText(
                answer.text,
                answer.inside(Math.min(answer.anchor, answer.caret)),
                answer.inside(Math.max(answer.anchor, answer.caret)),
                answer.start);
    }

    @Override
    public ExtractedText getExtractedText(ExtractedTextRequest request, int flags) {
        if (request == null || closed) {
            return null;
        }
        ExtractedText text = input.extract(number);
        if (text != null && (flags & GET_EXTRACTED_TEXT_MONITOR) != 0) {
            input.watchText(request.token);
            edit(WATCH_TEXT, 1, 0, 0, null);
        }
        return text;
    }

    /** Reads further back while other text before what it has read could change the result. */
    @Override
    public int getCursorCapsMode(int modes) {
        for (int length = CONTEXT; ; length *= 8) {
            SmudgeInput.Answer answer = ask(BEFORE, length, 0);
            if (answer == null) {
                return 0;
            }
            String text = answer.text;
            int found = TextUtils.getCapsMode(text, text.length(), modes);
            String other = ".a" + text;
            if (answer.start == 0
                    || length > SmudgeInput.EXTRACT
                    || TextUtils.getCapsMode(other, other.length(), modes) == found) {
                return found;
            }
        }
    }

    /** Every answer holds the caret and the marked characters, whichever of them is asked for. */
    @Override
    public boolean requestCursorUpdates(int mode) {
        int when = CURSOR_UPDATE_IMMEDIATE | CURSOR_UPDATE_MONITOR;
        int what = CURSOR_UPDATE_FILTER_INSERTION_MARKER | CURSOR_UPDATE_FILTER_CHARACTER_BOUNDS;
        if ((mode & ~when & ~what) != 0) {
            return false;
        }
        return edit(WATCH_PLACES, mode & when, 0, 0, null);
    }

    @Override
    public boolean requestCursorUpdates(int mode, int filter) {
        return requestCursorUpdates(mode | filter);
    }

    /** Android calls this once, and may ask for connections that it never closes. */
    @Override
    public void closeConnection() {
        edit(CLOSE_CONNECTION, 0, 0, 0, null);
        closed = true;
        super.closeConnection();
    }
}

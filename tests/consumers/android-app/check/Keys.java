package dev.smudge.consumer.check;

import android.inputmethodservice.InputMethodService;
import android.text.InputType;
import android.view.View;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;

/** A keyboard in a process of its own, which types one word into each field. */
public final class Keys extends InputMethodService {
    static final String WORD = "quixotry";
    static final String SECRET = "zyzzyva";

    @Override
    public View onCreateInputView() {
        View view = new View(this);
        view.setMinimumHeight(300);
        return view;
    }

    @Override
    public boolean onEvaluateFullscreenMode() {
        return false;
    }

    @Override
    public void onStartInputView(EditorInfo info, boolean restarting) {
        InputConnection field = getCurrentInputConnection();
        if (field == null || info.initialSelEnd != 0) {
            return;
        }
        int variation = info.inputType & InputType.TYPE_MASK_VARIATION;
        String word = variation == InputType.TYPE_TEXT_VARIATION_PASSWORD ? SECRET : WORD;
        for (int end = 1; end <= word.length(); end++) {
            field.setComposingText(word.substring(0, end), 1);
        }
        field.commitText(word, 1);
    }
}

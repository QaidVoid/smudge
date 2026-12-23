package dev.smudge.consumer.check;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.view.MotionEvent;

/** Stands in for the system's screen that picks a document. A touch chooses the one it was given. */
public final class Picker extends Activity {
    static final String CHOICE = "choice";

    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (event.getActionMasked() == MotionEvent.ACTION_UP) {
            Uri choice = Uri.parse(getIntent().getStringExtra(CHOICE));
            setResult(RESULT_OK, new Intent().setData(choice));
            finish();
        }
        return true;
    }
}

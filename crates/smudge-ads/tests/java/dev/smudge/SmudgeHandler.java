package dev.smudge;

import android.app.Activity;

public interface SmudgeHandler {
    default void onCreate(Activity activity, SmudgeSender sender) {}

    void onCall(Activity activity, String method, byte[] message, SmudgeReply reply);

    default void onResume(Activity activity) {}

    default void onPause(Activity activity) {}

    default void onDestroy(Activity activity) {}
}

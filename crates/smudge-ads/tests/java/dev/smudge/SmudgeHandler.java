package dev.smudge;

import android.app.Activity;
import android.view.View;

public interface SmudgeHandler {
    default void onCreate(Activity activity, SmudgeSender sender) {}

    void onCall(Activity activity, String method, byte[] message, SmudgeReply reply);

    default View onCreateView(Activity activity, String name) {
        return null;
    }

    default void onDestroyView(Activity activity, String name, View view) {}

    default void onResume(Activity activity) {}

    default void onPause(Activity activity) {}

    default void onDestroy(Activity activity) {}
}

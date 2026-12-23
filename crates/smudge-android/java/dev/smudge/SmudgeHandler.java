package dev.smudge;

import android.app.Activity;

/**
 * Java code that the app calls. The app names a public class that implements this and has a public
 * constructor without arguments.
 *
 * <p>There is one object of the class from its first use until the app ends. Every method runs on
 * the UI thread, which is also the thread of the app, so slow work belongs on another thread. An
 * exception in any of them goes to the log once, without its text, and never ends the app.
 *
 * <p>The object outlives an activity, so let go of everything that belongs to the activity in {@link
 * #onDestroy}. When the app shows in another window, that also counts as a new activity.
 */
public interface SmudgeHandler {
    /**
     * Comes before every other method, and again with each new activity.
     *
     * @param sender sends to the app from any thread, and stays the same
     */
    default void onCreate(Activity activity, SmudgeSender sender) {}

    /**
     * The app calls a method. Answer once through {@code reply}, now or later and from any thread.
     */
    void onCall(Activity activity, String method, byte[] message, SmudgeReply reply);

    /** The activity has the person's attention. Comes at once when it had that already. */
    default void onResume(Activity activity) {}

    /** Something else gets the person's attention. The activity waits until this returns. */
    default void onPause(Activity activity) {}

    /**
     * The activity goes, or the app shows in another window from now on. Comes after each {@link
     * #onCreate}, also after one that threw.
     */
    default void onDestroy(Activity activity) {}
}

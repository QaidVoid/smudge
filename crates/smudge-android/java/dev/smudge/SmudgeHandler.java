package dev.smudge;

import android.app.Activity;
import android.view.View;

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

    /**
     * Makes a view that the app places in its layout, once for each view that the app names and
     * again with each new activity. It comes when the view is about to show, or when the app needs to
     * know how high it is. The view has no parent yet, and the app gives it its size.
     *
     * <p>A view that throws an exception while Android measures, lays out, draws or touches it leaves
     * the app. After that, and after null, this is not called for the view again in this activity. To
     * show something later, return an empty container now and add it there.
     */
    default View onCreateView(Activity activity, String name) {
        return null;
    }

    /**
     * The app shows this view no more, or the activity goes. The view is off the window. Comes once
     * for each view and before {@link #onDestroy}.
     */
    default void onDestroyView(Activity activity, String name, View view) {}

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

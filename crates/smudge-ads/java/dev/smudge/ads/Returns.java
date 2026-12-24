package dev.smudge.ads;

import android.app.Activity;
import android.app.ActivityManager;
import android.content.Context;
import android.os.PowerManager;

/**
 * Knows whether the person left the app and came back. Android stops the activity in other cases too,
 * which do not count: when something that the app opened covers it, such as a file picker or an ad, and
 * when the screen goes off.
 */
final class Returns extends Lifecycle {
    /** The activity that shows the app, or null. */
    private Activity activity;

    /** Whether the person left the app and has not come back. */
    private boolean left;

    /** The app shows in this activity from now on. */
    void follow(Activity next) {
        activity = next;
    }

    /** Returns whether the person has just come back, once for each time. */
    boolean take() {
        boolean returned = left;
        left = false;
        return returned;
    }

    @Override
    public void onActivityStopped(Activity stopped) {
        if (stopped == activity && !stopped.isChangingConfigurations()) {
            PowerManager power = (PowerManager) stopped.getSystemService(Context.POWER_SERVICE);
            left = power.isInteractive() && isOnTop(stopped);
        }
    }

    @Override
    public void onActivityDestroyed(Activity destroyed) {
        if (destroyed == activity) {
            activity = null;
        }
    }

    /** Whether nothing covers the activity in its own task. */
    private static boolean isOnTop(Activity activity) {
        ActivityManager manager =
                (ActivityManager) activity.getSystemService(Context.ACTIVITY_SERVICE);
        for (ActivityManager.AppTask task : manager.getAppTasks()) {
            ActivityManager.RecentTaskInfo info;
            try {
                info = task.getTaskInfo();
            } catch (RuntimeException gone) {
                continue;
            }
            if (info.taskId == activity.getTaskId()) {
                return activity.getComponentName().equals(info.topActivity);
            }
        }
        return false;
    }
}

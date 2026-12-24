package dev.smudge;

import android.app.Activity;
import android.app.ActivityManager;
import android.os.Bundle;
import java.io.File;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.UUID;

/**
 * Keeps the state of the app in what Android keeps for an activity whose process it ends. The
 * module {@code host::saved} of the crate describes the record and the file of the task.
 */
final class SavedState {
    private static final String TASK = "dev.smudge.task";
    private static final String RECORD = "dev.smudge.record";

    /** The state of the task in a folder of its own, which no backup takes. */
    private final String file;

    private final String task;

    /** Gives the app what {@code state} has from before. The first view starts it. */
    SavedState(Activity activity, Bundle state) {
        String before = state != null ? state.getString(TASK) : null;
        byte[] record = state != null ? state.getByteArray(RECORD) : null;
        String folder = new File(activity.getNoBackupFilesDir(), "smudge-state").getPath();
        String files = activity.getFilesDir().getPath();
        boolean goesOn =
                Native.restore(
                        files, folder, before != null ? before : "", record, tasks(activity));
        task = goesOn ? before : UUID.randomUUID() + "-" + activity.getTaskId();
        file = new File(folder, task).getPath();
    }

    void save(Bundle state, int view) {
        state.putString(TASK, task);
        state.putByteArray(RECORD, Native.save(view, file));
    }

    /** The activity finished, so Android never gives its state back. */
    void forget() {
        Native.forget(file);
    }

    /** The task of the activity, and then every task of the app that Android still knows. */
    private static int[] tasks(Activity activity) {
        List<ActivityManager.AppTask> known = Collections.emptyList();
        ActivityManager manager = activity.getSystemService(ActivityManager.class);
        if (manager != null) {
            known = manager.getAppTasks();
        }
        int[] tasks = new int[known.size() + 1];
        int count = 0;
        tasks[count++] = activity.getTaskId();
        for (ActivityManager.AppTask one : known) {
            try {
                tasks[count] = one.getTaskInfo().taskId;
                count++;
            } catch (IllegalArgumentException gone) {
                continue;
            }
        }
        return Arrays.copyOf(tasks, count);
    }
}

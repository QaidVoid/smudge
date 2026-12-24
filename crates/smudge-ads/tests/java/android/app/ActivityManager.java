package android.app;

import android.content.ComponentName;
import java.util.List;

public final class ActivityManager {
    /** What is on top of the task of the app. */
    public static ComponentName top = ComponentName.APP;

    /** The task that goes while the app looks at it, or 0. */
    public static int gone;

    public List<AppTask> getAppTasks() {
        return List.of(new AppTask(6, ComponentName.OTHER), new AppTask(1, top));
    }

    public static final class AppTask {
        private final RecentTaskInfo info = new RecentTaskInfo();

        AppTask(int id, ComponentName top) {
            info.taskId = id;
            info.topActivity = top;
        }

        public RecentTaskInfo getTaskInfo() {
            if (info.taskId == gone) {
                throw new IllegalArgumentException("Unable to find task ID " + gone);
            }
            return info;
        }
    }

    public static final class RecentTaskInfo {
        public int taskId;
        public ComponentName topActivity;
    }
}

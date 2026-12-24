package android.app;

import android.content.ComponentName;

public class Activity extends android.content.Context {
    private static final Application APPLICATION = new Application();

    public boolean finishing;
    public boolean changing;

    /** The window of the app that this activity belongs to. */
    public int task = 1;

    public Application getApplication() {
        return APPLICATION;
    }

    public ComponentName getComponentName() {
        return ComponentName.APP;
    }

    public boolean isChangingConfigurations() {
        return changing;
    }

    public boolean isFinishing() {
        return finishing;
    }

    public int getTaskId() {
        return task;
    }
}

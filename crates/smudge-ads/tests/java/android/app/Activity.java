package android.app;

public class Activity extends android.content.Context {
    private static final Application APPLICATION = new Application();

    public boolean finishing;

    /** The window of the app that this activity belongs to. */
    public int task = 1;

    public Application getApplication() {
        return APPLICATION;
    }

    public boolean isFinishing() {
        return finishing;
    }

    public int getTaskId() {
        return task;
    }
}

package android.content;

public class Context {
    public static final String ACTIVITY_SERVICE = "activity";
    public static final String POWER_SERVICE = "power";

    public Object getSystemService(String name) {
        return name.equals(POWER_SERVICE)
                ? new android.os.PowerManager()
                : new android.app.ActivityManager();
    }

    /** The folder that no backup has. */
    public static java.io.File folder;

    public java.io.File getNoBackupFilesDir() {
        return folder;
    }

    public Context getApplicationContext() {
        return this;
    }

    public String getPackageName() {
        return "app";
    }

    public android.content.pm.PackageManager getPackageManager() {
        return new android.content.pm.PackageManager();
    }
}

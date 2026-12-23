package android.content;

public class Context {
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

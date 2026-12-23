package android.content;

public class Context {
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

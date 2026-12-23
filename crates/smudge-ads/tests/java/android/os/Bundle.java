package android.os;

public class Bundle {
    /** Whether the manifest marks the app as a release. */
    public static boolean real;

    public String getString(String name) {
        return name.equals("com.google.android.gms.ads.APPLICATION_ID") ? "the app id" : null;
    }

    public boolean getBoolean(String name) {
        return name.equals("dev.smudge.ads.REAL") && real;
    }
}

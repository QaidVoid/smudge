package android.os;

import java.util.HashMap;
import java.util.Map;

public class Bundle {
    /** Whether the manifest marks the app as a release. */
    public static boolean real;

    private final Map<String, String> texts = new HashMap<>();

    public Bundle() {
        putString("com.google.android.gms.ads.APPLICATION_ID", "the app id");
    }

    public String getString(String name) {
        return texts.get(name);
    }

    public void putString(String name, String text) {
        texts.put(name, text);
    }

    public boolean getBoolean(String name) {
        return name.equals("dev.smudge.ads.REAL") && real;
    }
}

package android.util;

public final class Log {
    public static final java.util.List<String> LINES = new java.util.ArrayList<>();

    public static int w(String tag, String text) {
        LINES.add(text);
        return 0;
    }
}

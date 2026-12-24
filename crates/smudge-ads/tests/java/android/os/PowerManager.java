package android.os;

public final class PowerManager {
    public static boolean on = true;

    public boolean isInteractive() {
        return on;
    }
}

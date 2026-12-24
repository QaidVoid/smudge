package dev.smudge.consumer.check;

import android.app.Instrumentation;
import android.os.Build;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import java.io.BufferedReader;
import java.io.FileReader;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/**
 * What a finger felt, as the log of Android's vibrator tells. This reads the one of Android 16. An
 * emulator with Android 10 plays no effect, so nothing can be told there.
 */
final class Effects {
    static final boolean TOLD = Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA;

    private static final Pattern EFFECT =
            Pattern.compile("\\| +(\\w+) \\| duration.*performHapticFeedback\\(constant=(\\d+)\\)");

    /** Android's number for the effect of a handle that moves over a character. */
    private static final String HANDLE = "9";

    private final Instrumentation check;
    private final Set<String> seen = new HashSet<>();

    Effects(Instrumentation check) {
        this.check = check;
        next();
    }

    /** Returns whether these are all that came since the last time, where that can be told. */
    boolean are(String... wanted) {
        List<String> all = new ArrayList<>();
        long end = SystemClock.uptimeMillis() + 20000;
        while (TOLD && all.size() < wanted.length && SystemClock.uptimeMillis() < end) {
            SystemClock.sleep(100);
            all.addAll(next());
        }
        SystemClock.sleep(TOLD ? 500 : 0);
        all.addAll(next());
        return !TOLD || all.equals(Arrays.asList(wanted));
    }

    /** Returns the number and the end of each that came since the last time. */
    List<String> next() {
        List<String> next = new ArrayList<>();
        if (!TOLD) {
            return next;
        }
        ParcelFileDescriptor out =
                check.getUiAutomation().executeShellCommand("dumpsys vibrator_manager");
        try (BufferedReader lines = new BufferedReader(new FileReader(out.getFileDescriptor()))) {
            boolean recent = false;
            for (String line = lines.readLine(); line != null; line = lines.readLine()) {
                recent = recent ? !line.contains("Aggregated") : line.contains("Recent vibrations");
                Matcher effect = EFFECT.matcher(line);
                if (recent
                        && effect.find()
                        && !effect.group(2).equals(HANDLE)
                        && seen.add(line)) {
                    next.add(effect.group(2) + " " + effect.group(1));
                }
            }
            out.close();
        } catch (IOException error) {
            throw new IllegalStateException(error);
        }
        return next;
    }
}

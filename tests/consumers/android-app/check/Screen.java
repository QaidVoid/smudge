package dev.smudge.consumer.check;

import android.app.Activity;
import android.graphics.Bitmap;
import android.os.Handler;
import android.os.Looper;
import android.os.SystemClock;
import android.view.PixelCopy;
import android.view.View;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.function.BooleanSupplier;

/** What the checks see of the screen, and how they wait for it. */
final class Screen {
    private Screen() {}

    static void await(String what, BooleanSupplier reached) {
        long end = SystemClock.uptimeMillis() + 20000;
        while (!reached.getAsBoolean()) {
            if (SystemClock.uptimeMillis() > end) {
                throw new IllegalStateException("waiting for " + what);
            }
            SystemClock.sleep(50);
        }
    }

    /** Copies what the window of {@code activity} shows. */
    static Bitmap copy(Activity activity) {
        View window = activity.getWindow().getDecorView();
        Bitmap shown =
                Bitmap.createBitmap(
                        window.getWidth(), window.getHeight(), Bitmap.Config.ARGB_8888);
        AtomicInteger answer = new AtomicInteger(-1);
        PixelCopy.request(
                activity.getWindow(), shown, answer::set, new Handler(Looper.getMainLooper()));
        await("the copy of the window", () -> answer.get() != -1);
        if (answer.get() != PixelCopy.SUCCESS) {
            throw new IllegalStateException("the window cannot be copied");
        }
        return shown;
    }
}

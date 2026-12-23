package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.app.UiAutomation;
import android.os.Build;
import android.os.SystemClock;
import android.view.InputDevice;
import android.view.MotionEvent;
import java.util.concurrent.locks.LockSupport;

/**
 * A finger that drags a list at a constant speed. Its events come through the system without
 * waiting for the app, as often as those of a touch screen, so it never holds a frame back. It
 * leaves the window, because a drag goes on there, so one drag can be as long as it has to.
 *
 * <p>Android accepts these events for every window, so the finger only goes down on the check's own
 * one, and goes away when that loses the focus.
 */
final class Finger extends Thread {
    /** The time between two moves, in nanoseconds. */
    private static final long PAUSE = 1_000_000_000 / 240;

    private final Activity activity;
    private final UiAutomation system;
    private final float x;
    private final float speed;

    /** How far to go up before turning back, in pixels, and the place where the finger goes down. */
    private final float way;

    private final float start;
    private volatile boolean lifted;
    private volatile boolean lost;

    /** How many moves were sent. */
    volatile int moves;

    /** Drags over {@code way} pixels and back, at {@code speed} pixels per second. */
    Finger(
            Instrumentation check,
            Activity activity,
            float x,
            float start,
            float speed,
            float way) {
        super("finger");
        this.activity = activity;
        this.x = x;
        this.start = start;
        this.speed = speed;
        this.way = way;
        boolean apart = Build.VERSION.SDK_INT >= Build.VERSION_CODES.S;
        system =
                check.getUiAutomation(
                        apart
                                ? UiAutomation.FLAG_DONT_USE_ACCESSIBILITY
                                : UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES);
    }

    @Override
    public void run() {
        if (!activity.hasWindowFocus()) {
            lost = true;
            return;
        }
        long down = SystemClock.uptimeMillis();
        long first = System.nanoTime();
        send(down, MotionEvent.ACTION_DOWN, start);
        long next = first;
        while (!lifted && !lost) {
            next += PAUSE;
            LockSupport.parkNanos(next - System.nanoTime());
            double gone = (System.nanoTime() - first) / 1e9 * speed % (2.0 * way);
            float moved = (float) Math.min(gone, 2.0 * way - gone);
            send(down, MotionEvent.ACTION_MOVE, start - moved);
            moves++;
            lost = !activity.hasWindowFocus();
        }
        send(down, MotionEvent.ACTION_CANCEL, start);
    }

    /** Takes the finger away without a fling. Fails when the window had lost the focus. */
    void away() throws InterruptedException {
        lifted = true;
        join();
        if (lost) {
            throw new IllegalStateException("the window lost the focus");
        }
    }

    private void send(long down, int action, float y) {
        MotionEvent event =
                MotionEvent.obtain(down, SystemClock.uptimeMillis(), action, x, y, 0);
        event.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        system.injectInputEvent(event, false);
        event.recycle();
    }
}

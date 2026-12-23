package dev.smudge;

import android.os.SystemClock;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.View;

/**
 * The touches on a hosted view.
 *
 * <p>The app follows the first finger beside the view, and takes it from the view once it scrolls
 * something with it. The view can keep it with {@code requestDisallowInterceptTouchEvent}, as in any
 * list of Android, and a second finger belongs to the view in any case. So do a mouse and a pen,
 * which scroll nothing.
 *
 * <p>A view hears the end of a touch only while it shows with nothing above it, as it did when the
 * touch began. Otherwise it hears that the touch is cancelled, so it cannot take what follows for a
 * click that the person meant for something else.
 */
final class HostedTouch {
    private final SmudgeView parent;
    private final Motion motion;

    /** The place of the view that has the touch, or null. */
    private HostedFrame view;

    /** Where the touch began, and where the view was then. */
    private float startX;

    private float startY;

    private int startLeft;

    private int startTop;

    /** Whether it is a finger, which the app follows too. */
    private boolean finger;

    /** Whether the view has the touch for itself, and whether the app knows that. */
    private boolean claims;

    private boolean claimed;

    HostedTouch(SmudgeView parent, Motion motion) {
        this.parent = parent;
        this.motion = motion;
    }

    /** Whether a view has a touch now. */
    boolean isBusy() {
        return view != null;
    }

    /** Hands an event to the view that has the touch. Returns false when it is for the app. */
    boolean take(MotionEvent event) {
        int action = event.getActionMasked();
        if (action == MotionEvent.ACTION_DOWN) {
            return down(event);
        }
        if (view == null) {
            return false;
        }
        claims |= action == MotionEvent.ACTION_POINTER_DOWN;
        if (claims != claimed && (claims || event.getPointerCount() == 1)) {
            claimed = claims;
            SmudgeView.follow(
                    claims
                            ? motion.cancel(parent.number, event)
                            : motion.enter(parent.number, event));
        }
        boolean pans = !claimed && SmudgeView.pans(motion.send(parent.number, event));
        boolean ends = action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_POINTER_UP;
        if (view != null) {
            if (pans || ends && !shows(event)) {
                cancel();
            } else {
                pass(event);
            }
        }
        if (action == MotionEvent.ACTION_UP || action == MotionEvent.ACTION_CANCEL) {
            view = null;
        }
        return true;
    }

    /** A finger that stops a list that moves belongs to the list, also on a view. */
    private boolean down(MotionEvent event) {
        if (view != null) {
            cancel();
        }
        finger = Motion.isFinger(event);
        view = Hosted.under(parent, event.getX(), event.getY(), finger);
        if (view == null) {
            return false;
        }
        startX = event.getX();
        startY = event.getY();
        startLeft = view.getLeft();
        startTop = view.getTop();
        claims = !finger;
        claimed = claims;
        if (finger && SmudgeView.pans(motion.enter(parent.number, event))) {
            view = null;
            return true;
        }
        if (view != null && pass(event)) {
            return true;
        }
        view = null;
        return false;
    }

    /**
     * Whether nothing lies above the view where the finger leaves it. Beside the view that counts
     * where the touch began, as long as the finger went there and not the view.
     */
    private boolean shows(MotionEvent event) {
        int which = event.getActionIndex();
        float x = event.getX(which);
        float y = event.getY(which);
        boolean inside =
                x >= view.getLeft()
                        && x < view.getRight()
                        && y >= view.getTop()
                        && y < view.getBottom();
        boolean stayed = view.getLeft() == startLeft && view.getTop() == startTop;
        return (inside || stayed)
                && view == Hosted.under(parent, inside ? x : startX, inside ? y : startY, finger);
    }

    /** The view asked its parents to leave the finger to it, or lets them have it again. */
    void claim(boolean wants) {
        claims = wants || !finger;
    }

    /** Ends the touch of a view that leaves the window. */
    void left(View child) {
        if (child == view) {
            cancel();
        }
    }

    private void cancel() {
        long now = SystemClock.uptimeMillis();
        MotionEvent end = MotionEvent.obtain(now, now, MotionEvent.ACTION_CANCEL, 0, 0, 0);
        end.setSource(InputDevice.SOURCE_TOUCHSCREEN);
        View from = view;
        view = null;
        from.dispatchTouchEvent(end);
        end.recycle();
    }

    private boolean pass(MotionEvent event) {
        MotionEvent copy = MotionEvent.obtain(event);
        copy.offsetLocation(-view.getLeft(), -view.getTop());
        boolean taken = view.dispatchTouchEvent(copy);
        copy.recycle();
        return taken;
    }
}

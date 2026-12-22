package dev.smudge;

import android.app.Activity;
import android.content.res.Configuration;
import android.graphics.Canvas;
import android.os.Handler;
import android.os.Looper;
import android.view.Choreographer;
import android.view.ViewGroup;

/**
 * The view that shows the app.
 *
 * <p>One view shows the app at a time, and it has the highest number. Rust ignores the calls with
 * any other, because Android can destroy an activity after it created the next one. A view that
 * starts while another one shows the app takes over with a new number.
 */
final class SmudgeView extends ViewGroup implements Choreographer.FrameCallback {
    private static final Handler HANDLER = new Handler(Looper.getMainLooper());
    private static final Runnable TURN = () -> follow(Native.woke());

    /** The highest number that a view has. */
    private static int last;

    /** The view that shows the app, until its activity ends. */
    private static SmudgeView current;

    /** How many views have an activity that has not ended. */
    private static int open;

    private final Activity activity;
    private final Replay replay = new Replay();
    private int number;

    /** Whether the activity has ended. */
    private boolean ended;

    /** The density that Rust was last told. */
    private float density;

    /** Whether the choreographer owes this view a call. */
    private boolean posted;

    /** Whether {@link #onDraw} runs. */
    private boolean drawing;

    /** Whether the replay holds a picture of this density, drawn since this view started. */
    private boolean fresh;

    SmudgeView(Activity activity) {
        super(activity);
        this.activity = activity;
        setWillNotDraw(false);
        setForceDarkAllowed(false);
    }

    void create() {
        open++;
        takeOver();
    }

    private void takeOver() {
        if (current != null) {
            current.cancelFrame();
        }
        current = this;
        number = ++last;
        density = density();
        follow(Native.create(number, getWidth(), getHeight(), density));
    }

    void started() {
        if (current != this) {
            takeOver();
        }
        fresh = false;
        follow(Native.started(number));
    }

    void stopped() {
        cancelFrame();
        follow(Native.stopped(number));
    }

    /** Takes the end of the activity. The last one that finishes ends the app. */
    void end(boolean finishing) {
        if (ended) {
            return;
        }
        ended = true;
        open--;
        cancelFrame();
        if (current == this) {
            current = null;
        }
        follow(Native.destroyed(number, finishing && open == 0));
    }

    private void cancelFrame() {
        Choreographer.getInstance().removeFrameCallback(this);
        posted = false;
    }

    /**
     * Carries out what the app asked for during the native call that returned {@code memory}. No
     * call may start before the one it follows has returned, so this never runs inside one.
     */
    static void follow(int memory) {
        Replay.open(memory);
        HANDLER.removeCallbacks(TURN);
        int wait = Replay.header(Replay.WAIT);
        if (wait >= 0) {
            HANDLER.postDelayed(TURN, wait);
        }
        if (current != null) {
            current.answer(Replay.header(Replay.REQUESTS));
        }
    }

    private void answer(int requests) {
        if ((requests & Replay.PICTURE) != 0) {
            replay.fetch();
            fresh = true;
            if (!drawing) {
                invalidate();
            }
        }
        if ((requests & Replay.FRAME) != 0 && !posted) {
            posted = true;
            Choreographer.getInstance().postFrameCallback(this);
        }
        if ((requests & Replay.FINISH) != 0) {
            activity.finish();
        }
    }

    @Override
    public void doFrame(long time) {
        posted = false;
        follow(Native.frame(number));
    }

    /** Draws the last picture again, or a new one first when that one does not fit this view. */
    @Override
    protected void onDraw(Canvas canvas) {
        if (current == this && !(fresh && replay.fits(getWidth(), getHeight()))) {
            drawing = true;
            cancelFrame();
            follow(Native.frame(number));
            drawing = false;
        }
        replay.run(canvas);
    }

    @Override
    protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
        resized();
    }

    @Override
    protected void onConfigurationChanged(Configuration configuration) {
        resized();
    }

    private void resized() {
        fresh &= density == density();
        density = density();
        follow(Native.resized(number, getWidth(), getHeight(), density));
    }

    @Override
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {}

    private float density() {
        return getResources().getDisplayMetrics().density;
    }
}

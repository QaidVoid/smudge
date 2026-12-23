package dev.smudge;

import android.app.Activity;
import android.content.res.Configuration;
import android.graphics.Canvas;
import android.os.Build;
import android.os.Handler;
import android.os.Looper;
import android.view.Choreographer;
import android.view.Display;
import android.view.MotionEvent;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.Window;
import android.view.WindowManager;
import java.util.ArrayList;
import java.util.List;

/**
 * The view that shows the app.
 *
 * <p>One view shows the app at a time, and it has the highest number. Rust ignores the calls with
 * any other, because Android can destroy an activity after it created the next one. A view that
 * starts, or that the person turns to, while another one shows the app takes over with a new number.
 * When the view that shows the app ends, one that is still on the screen takes over.
 */
final class SmudgeView extends ViewGroup implements Choreographer.FrameCallback {
    private static final Handler HANDLER = new Handler(Looper.getMainLooper());
    private static final Runnable TURN = () -> follow(Native.woke());

    /** How long the display stays fast after the last frame that wanted it fast. */
    private static final int REST = 2000;

    /**
     * How many nanoseconds lie between two frames in a row at most: one refresh of a display at its
     * slow rate, and some room.
     */
    private static final long STEP = 25_000_000;

    /** How many frames in a row make drawing continuous, whatever asked for each of them. */
    private static final int ROW = 10;

    /** The highest number that a view has. */
    private static int last;

    /** The view that shows the app, until its activity ends. */
    private static SmudgeView current;

    /** The views whose activity has not ended, oldest first. */
    private static final List<SmudgeView> OPEN = new ArrayList<>();

    private final Activity activity;
    private final Motion motion = new Motion();

    /** Keeps what the pictures need. Rust sends all of it again to a view that takes over. */
    private Replay replay = new Replay();

    private int number;

    /** Whether the activity has ended. */
    private boolean ended;

    /** The density that Rust was last told. */
    private float density;

    private final Runnable slow = () -> hurry(false);

    /** Whether the choreographer owes this view a call. */
    private boolean posted;

    /** Whether the activity is between its start and its stop. */
    private boolean started;

    /** Whether the activity is paused. */
    private boolean paused;

    /** Whether the memory has to go when the activity stops. */
    private boolean trimming;

    /** Whether the last frame asked for another one. */
    private boolean flowing;

    /** The time of the last frame, and how many came in a row before it. */
    private long shown;

    private int row;

    /** Whether the window asks for the fastest mode. */
    private boolean fast;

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
        OPEN.add(this);
        takeOver();
    }

    private void takeOver() {
        if (current != null) {
            current.rest();
        }
        current = this;
        forget();
        number = ++last;
        density = density();
        follow(Native.create(number, getWidth(), getHeight(), density));
    }

    /** Lets go of the picture and of everything that was kept for it. */
    private void forget() {
        replay.free();
        replay = new Replay();
    }

    void started() {
        if (current != this) {
            takeOver();
        }
        started = true;
        show();
    }

    private void show() {
        trimming = false;
        fresh = false;
        follow(Native.started(number));
        tellLongPress();
    }

    /** Takes over from a view beside this one, because the person turned to this one. */
    void chosen() {
        if (started && current != this) {
            takeOver();
            follow(Native.paused(number, paused));
            show();
        }
    }

    void paused(boolean paused) {
        this.paused = paused;
        follow(Native.paused(number, paused));
    }

    void stopped() {
        started = false;
        rest();
        follow(Native.stopped(number));
        if (trimming || current != this) {
            trim();
        }
    }

    /**
     * Frees what the next start draws anew. While the view can still be seen, this waits for its
     * stop, because Android asks only once and can do so before.
     */
    void trim() {
        trimming = started;
        if (started) {
            return;
        }
        forget();
        if (current == this) {
            follow(Native.trim());
        }
    }

    /**
     * Takes the end of the activity. The last one that finishes ends the app. Before that, a view
     * that is still on the screen takes over.
     */
    void end(boolean finishing) {
        if (ended) {
            return;
        }
        ended = true;
        OPEN.remove(this);
        rest();
        if (current == this) {
            current = null;
        }
        follow(Native.destroyed(number, finishing && OPEN.isEmpty()));
        for (SmudgeView view : new ArrayList<>(OPEN)) {
            if (current == null) {
                view.chosen();
            }
        }
    }

    private void askForFrame() {
        if (!posted) {
            posted = true;
            Choreographer.getInstance().postFrameCallback(this);
        }
    }

    private void cancelFrame() {
        if (posted) {
            posted = false;
            Choreographer.getInstance().removeFrameCallback(this);
        }
    }

    /** Ends the frames, and the hurry of the display with them. */
    private void rest() {
        cancelFrame();
        flowing = false;
        row = 0;
        hurry(false);
    }

    /**
     * Asks for the fastest mode that the display can change to without a flicker, or leaves the
     * choice to Android again.
     */
    private void hurry(boolean fast) {
        HANDLER.removeCallbacks(slow);
        this.fast = fast;
        Display display = getDisplay();
        int wanted = 0;
        if (fast && display != null) {
            Display.Mode now = display.getMode();
            Display.Mode best = now;
            boolean choice = false;
            for (Display.Mode mode : display.getSupportedModes()) {
                if (seamless(now, mode)) {
                    choice = true;
                    best = mode.getRefreshRate() > best.getRefreshRate() ? mode : best;
                }
            }
            wanted = choice ? best.getModeId() : 0;
        }
        Window window = activity.getWindow();
        WindowManager.LayoutParams attributes = window.getAttributes();
        if (attributes.preferredDisplayModeId != wanted) {
            attributes.preferredDisplayModeId = wanted;
            window.setAttributes(attributes);
        }
    }

    /** Android tells this since version 12. */
    private static boolean seamless(Display.Mode from, Display.Mode to) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S
                || to.getPhysicalWidth() != from.getPhysicalWidth()
                || to.getPhysicalHeight() != from.getPhysicalHeight()) {
            return false;
        }
        for (float rate : from.getAlternativeRefreshRates()) {
            if (rate == to.getRefreshRate()) {
                return true;
            }
        }
        return false;
    }

    /** Leaves the choice of the mode to Android in a while. */
    private void hurryNoLonger() {
        HANDLER.removeCallbacks(slow);
        if (fast) {
            HANDLER.postDelayed(slow, REST);
        }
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
        if ((requests & Replay.FRAME) != 0) {
            askForFrame();
        } else {
            cancelFrame();
            if (flowing) {
                flowing = false;
                hurryNoLonger();
            }
        }
        if ((requests & Replay.FINISH) != 0) {
            activity.finish();
        }
    }

    /**
     * Runs one frame. When the last one asked for another, this one probably does too. The display
     * is asked for it first, because a frame that takes long would ask too late for the next
     * refresh.
     */
    @Override
    public void doFrame(long time) {
        posted = false;
        row = time - shown < STEP ? row + 1 : 0;
        shown = time;
        if (flowing) {
            askForFrame();
        }
        follow(Native.frame(number, time));
        if (!fast && (posted || row >= ROW)) {
            hurry(true);
        }
        if (!posted) {
            if (row >= ROW) {
                hurryNoLonger();
            }
        } else if (!flowing) {
            flowing = true;
            HANDLER.removeCallbacks(slow);
        }
    }

    /** Draws the last picture again, or a new one first when that one does not fit this view. */
    @Override
    protected void onDraw(Canvas canvas) {
        if (current == this && !(fresh && replay.fits(getWidth(), getHeight()))) {
            drawing = true;
            cancelFrame();
            follow(Native.frame(number, System.nanoTime()));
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
        tellLongPress();
    }

    /** People who need longer for a tap set this time in the settings of Android. */
    private static void tellLongPress() {
        follow(Native.longPress(ViewConfiguration.getLongPressTimeout()));
    }

    /** A view inside this one can give a finger up at any time, so its way is noted until then. */
    @Override
    public boolean dispatchTouchEvent(MotionEvent event) {
        boolean taken = super.dispatchTouchEvent(event);
        motion.watch(event, getChildCount() > 0);
        return taken;
    }

    /**
     * A touch that turns to this window counts in the app too, which draws for this window before it
     * hears of it.
     */
    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (event.getActionMasked() == MotionEvent.ACTION_DOWN && started && current != this) {
            chosen();
            follow(Native.frame(number, System.nanoTime()));
        }
        for (int pointer = 0; pointer < event.getPointerCount(); pointer++) {
            if (motion.had(event, pointer)) {
                follow(motion.hand(number, event, pointer));
            }
        }
        follow(motion.send(number, event));
        return true;
    }

    @Override
    public boolean onHoverEvent(MotionEvent event) {
        follow(motion.send(number, event));
        return true;
    }

    /** Takes the buttons of a mouse and of a pen. */
    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        int action = event.getActionMasked();
        if (action != MotionEvent.ACTION_BUTTON_PRESS
                && action != MotionEvent.ACTION_BUTTON_RELEASE) {
            return super.onGenericMotionEvent(event);
        }
        follow(motion.send(number, event));
        return true;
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

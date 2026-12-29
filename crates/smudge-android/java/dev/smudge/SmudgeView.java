package dev.smudge;

import android.app.LocaleConfig;
import android.app.UiModeManager;
import android.content.pm.ApplicationInfo;
import android.content.res.Configuration;
import android.content.res.Resources;
import android.graphics.Canvas;
import android.graphics.Insets;
import android.graphics.Rect;
import android.graphics.Region;
import android.os.Build;
import android.os.Handler;
import android.os.LocaleList;
import android.os.Looper;
import android.os.Process;
import android.os.SystemClock;
import android.provider.Settings;
import android.text.format.DateFormat;
import android.util.DisplayMetrics;
import android.util.Log;
import android.util.TypedValue;
import android.view.Choreographer;
import android.view.Display;
import android.view.DisplayCutout;
import android.view.InputDevice;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.PointerIcon;
import android.view.View;
import android.view.ViewConfiguration;
import android.view.ViewGroup;
import android.view.ViewTreeObserver;
import android.view.Window;
import android.view.WindowInsets;
import android.view.WindowInsetsAnimation;
import android.view.WindowManager;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityNodeProvider;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Locale;
import java.util.Set;

/**
 * The view that shows the app.
 *
 * <p>One view shows the app at a time, and it has the highest number. Rust ignores the calls with
 * any other, because Android can destroy an activity after it created the next one. A view that the
 * person turns to takes over with a new number, and so does one that starts while the app is in no
 * view on the screen. When the view that shows the app ends or leaves the screen, one that is still
 * there takes over.
 */
final class SmudgeView extends ViewGroup
        implements Choreographer.FrameCallback, ViewTreeObserver.OnPreDrawListener {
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

    /** Whether this process has drawn the app. */
    private static boolean drew;

    /** The views whose activity has not ended, oldest first. */
    private static final List<SmudgeView> OPEN = new ArrayList<>();

    /** The header of the last call for a finger on a hosted view. */
    private static final int[] HEARD = new int[Replay.HEADER];

    private final SmudgeActivity activity;
    private final Motion motion = new Motion();
    private final HostedTouch fingers = new HostedTouch(this, motion);
    private final SmudgeInput input;
    private final SmudgeMenu menu = new SmudgeMenu(this);

    /** Answers a screen reader, unless the app was built without that. */
    private final SmudgeReader reader;

    /** Keeps what the pictures need. Rust sends all of it again to a view that takes over. */
    private Replay replay = new Replay();

    int number;

    /** Whether the activity has ended. */
    private boolean ended;

    /** The density that Rust was last told. */
    private float density;

    private final Runnable slow = () -> hurry(false);

    /** The type of the pointer's icon, or -1 for the one that the system chooses. */
    private int icon = -1;

    /** Whether the choreographer owes this view a call. */
    private boolean posted;

    /** Whether the activity is between its start and its stop. */
    private boolean started;

    /** Whether the activity is paused. */
    private boolean paused;

    /** Whether the activity has the person's attention. */
    private boolean resumed;

    /** Whether the memory has to go when the activity stops. */
    private boolean trimming;

    /** Whether the last frame asked for another one. */
    private boolean flowing;

    /** The time of the last frame, and how many came in a row before it. */
    private long shown;

    private int row;

    /** Whether the window asks for the fastest mode. */
    private boolean fast;

    /** Whether the app limits its frame rate, and with it this. */
    private boolean limited;

    /** The refresh rate of the display that Rust was last told. */
    private float rate;

    /** The movement of the keyboard that Android announced and that has not ended. */
    private Object moving;

    /** Whether that movement has begun. */
    private boolean begun;

    /** Whether the last picture was not whole. */
    private boolean refused;

    /** Whether nothing is kept while Rust counts on it, until this view takes over anew. */
    private boolean lost;

    /** Whether the app wants the screen to stay on. */
    private boolean awake;

    /** Whether the replay holds a picture of this density, drawn since this view started. */
    private boolean fresh;

    /**
     * The number of the hosted view whose element has the focus of the app, or zero, also where
     * another element shows that view.
     */
    private int holder;

    /** The number of that element, or zero. */
    private int stop;

    /**
     * The direction in which the focus still has to go into that view, or zero. It is {@code
     * FOCUS_DOWN} when no Tab brought it there.
     */
    private int enters;

    /** The last picture before that, which can still lack the view. */
    private int since;

    /** Whether the app waits for a frame. */
    private boolean draws;

    /** The direction of the Tab that the app hears now, or {@code FOCUS_DOWN}. */
    private int way = FOCUS_DOWN;

    /** The direction in which the focus leaves a hosted view now, or zero. */
    private int leaves;

    /** The elements of hosted views that had nothing to take the focus from this Tab. */
    private final Set<Integer> passed = new HashSet<>();

    SmudgeView(SmudgeActivity activity) {
        super(activity);
        this.activity = activity;
        setWillNotDraw(false);
        setForceDarkAllowed(false);
        input = new SmudgeInput(this);
        reader = Native.reads() ? new SmudgeReader(this) : null;
        setFocusable(true);
        setFocusableInTouchMode(true);
        setDefaultFocusHighlightEnabled(false);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            setWindowInsetsAnimationCallback(new Movement());
        }
        Services.attach(this);
    }

    void create() {
        OPEN.add(this);
        takeOverIfUnseen();
    }

    /**
     * Takes over unless the app shows in a window on the screen. Android can make all windows anew
     * at once, in any order, and calls the one that the person turned to the top one.
     */
    private void takeOverIfUnseen() {
        if (current == null || (current == this ? lost : !current.started)) {
            takeOver();
        }
    }

    /**
     * Moves the app to a window that is still on the screen. An activity that Android makes anew
     * keeps the app, because the next one follows at once.
     */
    private void handOver() {
        if (activity.isChangingConfigurations()) {
            return;
        }
        for (SmudgeView view : new ArrayList<>(OPEN)) {
            if (current == null || !current.started) {
                view.chosen();
            }
        }
    }

    private void takeOver() {
        SmudgeView before = current;
        if (before != null) {
            before.rest();
            before.activity.takeBack(false);
            before.keepScreenOn(false);
            before.shape(-1);
        }
        current = this;
        lost = false;
        forget();
        number = ++last;
        density = density();
        Handlers.attach(activity, resumed);
        tellAppearance();
        tellLocale();
        follow(Native.create(number, getWidth(), getHeight(), density));
        tellFontScale();
        tellInsets(getRootWindowInsets(), false);
        sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
        if (before != null) {
            before.sendAccessibilityEvent(AccessibilityEvent.TYPE_WINDOW_CONTENT_CHANGED);
        }
    }

    /** Lets go of the picture and of everything that was kept for it. */
    private void forget() {
        replay.free();
        replay = new Replay();
    }

    void started() {
        takeOverIfUnseen();
        started = true;
        show();
    }

    private void show() {
        trimming = false;
        fresh = false;
        tellInsets(getRootWindowInsets(), false);
        follow(Native.started(number));
        follow(Native.focus(number, hasWindowFocus()));
        tellLongPress();
    }

    /** Takes over from a view beside this one, because the person turned to this one. */
    void chosen() {
        if (started && current != this) {
            again();
        }
    }

    /** Starts with nothing kept on either side. */
    private void again() {
        if (started) {
            takeOver();
            follow(Native.paused(number, paused));
            show();
        }
    }

    /** Does so after a picture that was not whole. A view that has stopped does so at its start. */
    private void recover() {
        if (lost && current == this) {
            again();
        }
    }

    void paused(boolean paused) {
        this.paused = paused;
        resumed = !paused;
        if (current == this) {
            Handlers.resume(resumed);
            tellAppearance();
            tellLocale();
        }
        follow(Native.paused(number, paused));
    }

    void stopped() {
        started = false;
        moving = null;
        rest();
        follow(Native.stopped(number));
        handOver();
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
        if (reader != null) {
            reader.end();
        }
        boolean last = finishing && OPEN.isEmpty();
        if (last) {
            Handlers.deliver();
        }
        rest();
        boolean shows = current == this;
        if (shows) {
            current = null;
            activity.takeBack(false);
        }
        follow(Native.destroyed(number, last));
        if (shows) {
            Handlers.detach();
        }
        handOver();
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

    /** Ends the frames, the hurry of the display with them, and the menu. */
    private void rest() {
        menu.close();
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
     *
     * @return whether the call did what it was for, where it says so
     */
    static boolean follow(int memory) {
        return follow(memory, null);
    }

    /** Does the same, and returns whether a finger scrolls the app now. */
    static boolean pans(int memory) {
        follow(memory, HEARD);
        return (HEARD[Replay.REQUESTS] & Replay.PANS) != 0;
    }

    /**
     * Does the same, and copies the header of the call to {@code reply} first. What this carries out
     * can make calls of its own, and each of them writes the header anew.
     */
    static boolean follow(int memory, int[] reply) {
        Replay.open(memory);
        if (reply != null) {
            Replay.copyHeader(reply);
        }
        boolean answer = Replay.header(SmudgeInput.ANSWER) != 0;
        HANDLER.removeCallbacks(TURN);
        int wait = Replay.header(Replay.WAIT);
        if (wait >= 0) {
            HANDLER.postDelayed(TURN, wait);
        }
        int requests = Replay.header(Replay.REQUESTS);
        if (current != null) {
            current.answer(requests);
        }
        if ((requests & Replay.SERVICES) != 0) {
            Services.run(current);
        }
        if ((requests & Replay.BRIDGE) != 0) {
            Handlers.run();
        }
        return answer;
    }

    /** Asks for a call once the thread has done what waits already. */
    static void turnSoon() {
        HANDLER.removeCallbacks(TURN);
        HANDLER.post(TURN);
    }

    private void answer(int requests) {
        int focused = Replay.header(Replay.HOLDER);
        int element = Replay.header(Replay.STOP);
        draws = (requests & Replay.FRAME) != 0;
        if ((requests & Replay.PICTURE) != 0 && !lost) {
            Hosted.next();
            boolean whole = replay.fetch();
            Hosted.settle(this);
            if (!whole && refused) {
                throw new IllegalStateException("the pictures are not whole");
            }
            if (!whole) {
                lost = true;
                forget();
                HANDLER.post(this::recover);
            }
            refused = !whole;
            fresh = whole;
            activity.darkenIcons(requests & (Replay.DARK_ICONS | Replay.DARK_ICONS_BELOW));
            invalidate();
        }
        if (draws) {
            askForFrame();
        } else {
            cancelFrame();
            if (flowing) {
                flowing = false;
                hurryNoLonger();
            }
        }
        activity.takeBack((requests & Replay.BACK) != 0);
        if ((requests & Replay.FINISH) != 0) {
            activity.finish();
        }
        input.answer(requests);
        menu.answer(requests);
        keepScreenOn((requests & Replay.SCREEN_ON) != 0);
        setLayoutDirection(
                (requests & Replay.MIRRORED) != 0 ? LAYOUT_DIRECTION_RTL : LAYOUT_DIRECTION_LTR);
        limited = (requests & Replay.LIMITED) != 0;
        if (limited && fast) {
            hurry(false);
        }
        shape(Replay.header(Replay.ICON));
        hold(focused, element);
        if ((requests & Replay.TELL) != 0) {
            reader.tell();
        }
    }

    /** Gives the mouse pointer the look of this type of {@link PointerIcon}. */
    private void shape(int icon) {
        if (this.icon != icon) {
            this.icon = icon;
            setPointerIcon(icon < 0 ? null : PointerIcon.getSystemIcon(getContext(), icon));
        }
    }

    /**
     * Android also asks for this when nothing reads the screen, to keep what is on it. While another
     * window has the app, this is a view without content, which a tap gives the app.
     */
    @Override
    public AccessibilityNodeProvider getAccessibilityNodeProvider() {
        return reader();
    }

    /**
     * Android combines this with what other parts of the window ask for. It forgets what a view asks
     * for while it is laid out, so this waits until that is over.
     */
    private void keepScreenOn(boolean on) {
        if (awake != on) {
            awake = on;
            post(() -> setKeepScreenOn(awake));
        }
    }

    void back() {
        follow(Native.back(number));
    }

    void backMoves(float progress, int edge) {
        follow(Native.backMoves(number, progress, edge));
    }

    void backStops() {
        follow(Native.backStops(number));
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
        if (limited) {
            tellRate();
        }
        follow(Native.frame(number, time));
        if (!fast && !limited && (posted || row >= ROW)) {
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

    /** The display changes its rate at any time, and only a limit needs to know it. */
    private void tellRate() {
        Display display = getDisplay();
        if (display != null && display.getRefreshRate() != rate) {
            rate = display.getRefreshRate();
            follow(Native.refreshRate(rate));
        }
    }

    @Override
    protected void onAttachedToWindow() {
        super.onAttachedToWindow();
        getViewTreeObserver().addOnPreDrawListener(this);
    }

    @Override
    protected void onDetachedFromWindow() {
        getViewTreeObserver().removeOnPreDrawListener(this);
        super.onDetachedFromWindow();
    }

    /**
     * Makes a new picture when the last one does not fit this view. No view may come or move while
     * one draws, so this is the last moment for the hosted views to follow that picture.
     */
    @Override
    public boolean onPreDraw() {
        if (current == this && !(fresh && replay.fits(getWidth(), getHeight()))) {
            cancelFrame();
            follow(Native.frame(number, System.nanoTime()));
        }
        return true;
    }

    /** Draws the last picture again, and logs when this process does so first. */
    @Override
    protected void onDraw(Canvas canvas) {
        replay.run(this, canvas);
        if (fresh && !drew) {
            drew = true;
            long passed = SystemClock.uptimeMillis() - Process.getStartUptimeMillis();
            Log.i("smudge", "first content after " + passed + " ms");
        }
    }

    /** Settles the hosted views once nothing else runs, because a handler may be at work now. */
    static void settleSoon() {
        HANDLER.post(
                () -> {
                    if (current != null) {
                        Hosted.settle(current);
                        current.enter();
                        current.invalidate();
                    }
                });
    }

    static void tellHeight(int number, int width, int height) {
        HANDLER.post(() -> follow(Native.viewHeight(number, width, height)));
    }

    void drawHosted(Canvas canvas, View view) {
        drawChild(canvas, view, getDrawingTime());
    }

    /** Draws nothing, because {@link #onDraw} draws every child in its place. */
    @Override
    protected void dispatchDraw(Canvas canvas) {}

    /**
     * A {@code SurfaceView} says here that the window shows nothing where it is, but the app can
     * draw something above it. The hole for it is cut all the same, as long as nobody makes the
     * window opaque, which {@link Hosted} forbids.
     */
    @Override
    public boolean gatherTransparentRegion(Region region) {
        boolean opaque = super.gatherTransparentRegion(region);
        if (region != null) {
            int[] at = new int[2];
            getLocationInWindow(at);
            region.op(
                    at[0],
                    at[1],
                    at[0] + getWidth(),
                    at[1] + getHeight(),
                    Region.Op.DIFFERENCE);
        }
        return opaque;
    }

    /** Keeps touches from the hosted views that {@link HostedTouch} left to the app. */
    @Override
    public boolean onInterceptTouchEvent(MotionEvent event) {
        return Hosted.any();
    }

    @Override
    public void requestDisallowInterceptTouchEvent(boolean disallow) {
        super.requestDisallowInterceptTouchEvent(disallow);
        fingers.claim(disallow);
    }

    @Override
    public void onViewRemoved(View child) {
        super.onViewRemoved(child);
        fingers.left(child);
    }

    /** Only a finger that explores the screen goes to a hosted view, where nothing lies above it. */
    @Override
    public boolean onInterceptHoverEvent(MotionEvent event) {
        return Hosted.any()
                && !(explores(event) && Hosted.under(this, event.getX(), event.getY(), true) != null);
    }

    /** Returns what answers a screen reader, or null while none is on or the app has none. */
    SmudgeReader reader() {
        return current == this && reader != null && reader.isOn() ? reader : null;
    }

    private boolean explores(MotionEvent event) {
        return reader != null && reader.explores(event);
    }

    @Override
    protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
        resized();
    }

    @Override
    protected void onConfigurationChanged(Configuration configuration) {
        if (current == this) {
            tellFontScale();
            tellAppearance();
            tellLocale();
        }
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
        if (fingers.take(event)) {
            return true;
        }
        boolean taken = super.dispatchTouchEvent(event);
        motion.watch(event, getChildCount() > 0);
        return taken;
    }

    /**
     * A touch that turns to this window counts in the app too, which draws for this window before it
     * hears of it. It takes the keys from a view that has them, or no keyboard would come for a field
     * of the app.
     */
    @Override
    public boolean onTouchEvent(MotionEvent event) {
        if (event.getActionMasked() == MotionEvent.ACTION_DOWN) {
            requestFocus();
            turnTo();
        }
        for (int pointer = 0; pointer < event.getPointerCount(); pointer++) {
            if (motion.had(event, pointer)) {
                follow(motion.hand(number, event, pointer));
            }
        }
        follow(motion.send(number, event));
        return true;
    }

    /** Brings the app to this window and draws it, because the person uses this one now. */
    private void turnTo() {
        if (started && current != this) {
            chosen();
            follow(Native.frame(number, System.nanoTime()));
        }
    }

    @Override
    public boolean onHoverEvent(MotionEvent event) {
        if (explores(event)) {
            reader.hover(event);
        } else {
            follow(motion.send(number, event));
        }
        return true;
    }

    @Override
    public void onWindowFocusChanged(boolean focused) {
        super.onWindowFocusChanged(focused);
        follow(Native.focus(number, focused));
    }

    /** Another view of the window took the focus, so the menu is for no field any more. */
    @Override
    protected void onFocusChanged(boolean focused, int direction, Rect from) {
        super.onFocusChanged(focused, direction, from);
        if (!focused && menu.isWanted()) {
            menu.back();
        }
        if (focused && leaves != 0) {
            int on = leaves;
            leaves = 0;
            passed.clear();
            HANDLER.post(() -> tab(on));
        }
    }

    /** Keeps the hosted views out of the way of the focus. The app says when it is their turn. */
    @Override
    public void addFocusables(ArrayList<View> views, int direction, int mode) {
        views.add(this);
    }

    /** Tells the app that a hosted view took the focus, as a tap does. The app may refuse it. */
    @Override
    public void requestChildFocus(View child, View focused) {
        super.requestChildFocus(child, focused);
        int took = ((HostedFrame) child).hosted.number;
        if (took == holder) {
            return;
        }
        HANDLER.post(
                () -> {
                    if (current != this || !child.hasFocus() || took == holder) {
                        return;
                    }
                    follow(Native.holds(number, took));
                    if (took != holder) {
                        requestFocus();
                    }
                });
    }

    /** Follows the focus of the app into a hosted view and out of it. */
    private void hold(int focused, int element) {
        if (focused != holder || element != stop) {
            HostedFrame has = (HostedFrame) getFocusedChild();
            if (has != null && has.hosted.number == holder) {
                requestFocus();
            }
            holder = focused;
            stop = element;
            enters = element == 0 ? 0 : way;
            since = Hosted.picture();
        }
        enter();
    }

    /**
     * Moves the focus into the hosted view that it belongs to, once that shows. The next picture has
     * a view that was out of sight, because the app scrolls to what has the focus. Tab goes on from
     * a view that does not show then or has nothing to focus, until it is back at one of those.
     */
    private void enter() {
        HostedFrame frame = Hosted.shown(this, holder);
        boolean comes = Hosted.isDue(holder) || draws && since == Hosted.picture();
        if (enters == 0 || frame == null && holder != 0 && comes) {
            return;
        }
        int direction = enters;
        enters = 0;
        boolean entered = frame != null && frame.enter(direction);
        if (!entered && direction != FOCUS_DOWN && passed.add(stop)) {
            HANDLER.post(() -> tab(direction));
        }
    }

    /**
     * Returns the view that gets the focus from a hosted one where Tab ends there. A web page asks
     * for it like any other view, and does not say the direction again once it hands the focus on.
     */
    View leave(int direction) {
        leaves = direction;
        HANDLER.post(() -> leaves = 0);
        return this;
    }

    /** Has the app go on from the element of a hosted view. */
    private void tab(int direction) {
        if (current != this) {
            return;
        }
        int last = stop;
        int shift = KeyEvent.META_SHIFT_ON | KeyEvent.META_SHIFT_LEFT_ON;
        int state = direction == FOCUS_BACKWARD ? shift : 0;
        long now = SystemClock.uptimeMillis();
        for (int action : new int[] {KeyEvent.ACTION_DOWN, KeyEvent.ACTION_UP}) {
            KeyEvent event = new KeyEvent(now, now, action, KeyEvent.KEYCODE_TAB, 0, state);
            key(SmudgeMenu.FROM_KEYS, input.accent, event);
        }
        if (last != 0 && last == stop) {
            enters = direction;
            enter();
        }
    }

    @Override
    public boolean onCheckIsTextEditor() {
        return current == this && input.editsText();
    }

    @Override
    public InputConnection onCreateInputConnection(EditorInfo info) {
        return onCheckIsTextEditor() ? input.connect(number, info) : null;
    }

    @Override
    public boolean onKeyDown(int code, KeyEvent event) {
        passed.clear();
        return key(SmudgeMenu.FROM_KEYS, input.accent, event) || super.onKeyDown(code, event);
    }

    @Override
    public boolean onKeyUp(int code, KeyEvent event) {
        return key(SmudgeMenu.FROM_KEYS, input.accent, event) || super.onKeyUp(code, event);
    }

    /** Lets the back key close the menu before it hides the keyboard, up to version 12. */
    @Override
    public boolean onKeyPreIme(int code, KeyEvent event) {
        if (code != KeyEvent.KEYCODE_BACK || !menu.isWanted()) {
            return super.onKeyPreIme(code, event);
        }
        if (event.getAction() == KeyEvent.ACTION_UP && !event.isCanceled()) {
            menu.back();
        }
        return true;
    }

    /** Hands a key to the app, and returns whether the app has a name for it. */
    boolean key(int connection, SmudgeInput.Accent accent, KeyEvent event) {
        if (event.getKeyCode() == KeyEvent.KEYCODE_TAB) {
            way = event.isShiftPressed() ? FOCUS_BACKWARD : FOCUS_FORWARD;
        }
        boolean known = input.key(number, connection, accent, event);
        way = FOCUS_DOWN;
        return known;
    }

    /**
     * Shows a wheel and the buttons of a mouse to a hosted view only where nothing lies above it. The
     * buttons also reach the view that has the press.
     */
    @Override
    protected boolean dispatchGenericPointerEvent(MotionEvent event) {
        boolean shows =
                !Hosted.any()
                        || fingers.isBusy() && event.getActionMasked() != MotionEvent.ACTION_SCROLL
                        || Hosted.under(this, event.getX(), event.getY(), false) != null;
        return shows && super.dispatchGenericPointerEvent(event);
    }

    /** Shows the icon of a hosted view only where nothing lies above it. */
    @Override
    public PointerIcon onResolvePointerIcon(MotionEvent event, int pointer) {
        HostedFrame under = Hosted.under(this, event.getX(pointer), event.getY(pointer), false);
        PointerIcon icon = null;
        if (under != null) {
            MotionEvent copy = MotionEvent.obtain(event);
            copy.offsetLocation(-under.getLeft(), -under.getTop());
            icon = under.onResolvePointerIcon(copy, pointer);
            copy.recycle();
        }
        return icon != null ? icon : getPointerIcon();
    }

    /**
     * Takes the wheel of a mouse, wherever a finger is, and the buttons of a mouse and of a pen,
     * unless a view has the press that they belong to.
     */
    @Override
    public boolean onGenericMotionEvent(MotionEvent event) {
        int action = event.getActionMasked();
        boolean wheel =
                action == MotionEvent.ACTION_SCROLL
                        && event.isFromSource(InputDevice.SOURCE_CLASS_POINTER);
        if (!wheel
                && action != MotionEvent.ACTION_BUTTON_PRESS
                && action != MotionEvent.ACTION_BUTTON_RELEASE) {
            return super.onGenericMotionEvent(event);
        }
        if (!wheel && fingers.isBusy()) {
            return true;
        }
        if (wheel) {
            turnTo();
            ViewConfiguration sizes = ViewConfiguration.get(getContext());
            float right =
                    event.getAxisValue(MotionEvent.AXIS_HSCROLL)
                            * sizes.getScaledHorizontalScrollFactor();
            float up =
                    event.getAxisValue(MotionEvent.AXIS_VSCROLL)
                            * sizes.getScaledVerticalScrollFactor();
            follow(motion.wheel(number, event, right, -up));
        } else {
            follow(motion.send(number, event));
        }
        return true;
    }

    /** Tells the app that shows now what the settings say about its look. */
    static void appearanceChanged() {
        if (current != null) {
            current.tellAppearance();
        }
    }

    private void tellAppearance() {
        Resources resources = activity.getResources();
        int night = resources.getConfiguration().uiMode & Configuration.UI_MODE_NIGHT_MASK;
        boolean contrast =
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE
                        && activity.getSystemService(UiModeManager.class).getContrast() > 0;
        float speed =
                Settings.Global.getFloat(
                        activity.getContentResolver(), Settings.Global.ANIMATOR_DURATION_SCALE, 1);
        int accent =
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
                        ? resources.getColor(android.R.color.system_accent1_500, null)
                        : 0;
        boolean dark = night == Configuration.UI_MODE_NIGHT_YES;
        boolean solid = Build.VERSION.SDK_INT < Build.VERSION_CODES.S;
        follow(Native.appearance(dark, contrast, speed == 0, solid, accent));
    }

    /**
     * Tells the languages in the order of the person. The configuration of the activity can have
     * them in another order, after the languages that a Java library brings.
     */
    private void tellLocale() {
        String listed = null;
        int flags = activity.getApplicationInfo().flags;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                && (flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0) {
            LocaleList languages = new LocaleConfig(activity).getSupportedLocales();
            listed = languages == null ? "" : languages.toLanguageTags();
        }
        boolean hours24 = DateFormat.is24HourFormat(activity);
        String languages = LocaleList.getDefault().toLanguageTags();
        String formats = Locale.getDefault(Locale.Category.FORMAT).toLanguageTag();
        follow(Native.locale(languages, formats, hours24, listed));
    }

    /**
     * Tells what text sizes become with the size of text that the person chose. Since version 14
     * large text grows less than small text, so one factor cannot say it.
     */
    private void tellFontScale() {
        follow(
                Native.fontScale(
                        scaled(8), scaled(10), scaled(12), scaled(14), scaled(16), scaled(18),
                        scaled(20), scaled(24), scaled(30), scaled(48), scaled(64), scaled(96)));
    }

    /** Leaves a size exactly as it is when the person chose no other. */
    private float scaled(float size) {
        DisplayMetrics metrics = getResources().getDisplayMetrics();
        float wanted = TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_SP, size, metrics);
        return size * (wanted / TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, size, metrics));
    }

    @Override
    public WindowInsets onApplyWindowInsets(WindowInsets insets) {
        tellInsets(insets, moving != null);
        return insets;
    }

    /**
     * Tells what covers the view. Before version 11 the insets have one bottom edge for the bar and
     * the keyboard, and the keyboard is what goes beyond the bar. Only the window's own insets still
     * say how high the bar is, because the window takes that out for its views.
     */
    @SuppressWarnings("deprecation")
    private void tellInsets(WindowInsets insets, boolean ahead) {
        if (insets == null || current != this) {
            return;
        }
        int left = insets.getSystemWindowInsetLeft();
        int top = insets.getSystemWindowInsetTop();
        int right = insets.getSystemWindowInsetRight();
        int bar = getRootWindowInsets().getStableInsetBottom();
        int bottom = Math.min(insets.getSystemWindowInsetBottom(), bar);
        int keyboard = insets.getSystemWindowInsetBottom();
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Insets bars =
                    insets.getInsets(
                            WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout());
            left = bars.left;
            top = bars.top;
            right = bars.right;
            bottom = bars.bottom;
            keyboard = insets.getInsets(WindowInsets.Type.ime()).bottom;
        } else if (insets.getDisplayCutout() != null) {
            DisplayCutout cutout = insets.getDisplayCutout();
            left = Math.max(left, cutout.getSafeInsetLeft());
            top = Math.max(top, cutout.getSafeInsetTop());
            right = Math.max(right, cutout.getSafeInsetRight());
            bottom = Math.max(bottom, cutout.getSafeInsetBottom());
        }
        follow(Native.insets(number, left, top, right, bottom, keyboard, ahead));
    }

    /**
     * Follows the keyboard while it moves. Android tells where it will end up before it moves, and
     * then where it is at each refresh, after the frames of that refresh ran.
     */
    private final class Movement extends WindowInsetsAnimation.Callback {
        Movement() {
            super(DISPATCH_MODE_STOP);
        }

        @Override
        public void onPrepare(WindowInsetsAnimation animation) {
            if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) {
                moving = animation;
                begun = false;
                postOnAnimation(() -> postOnAnimation(() -> endUnlessBegun(animation)));
            }
        }

        @Override
        public WindowInsetsAnimation.Bounds onStart(
                WindowInsetsAnimation animation, WindowInsetsAnimation.Bounds bounds) {
            if ((animation.getTypeMask() & WindowInsets.Type.ime()) != 0) {
                moving = animation;
                begun = true;
            }
            return bounds;
        }

        /**
         * Ends a movement that was cancelled before it began, because Android 11 does not tell. One
         * that goes on begins before the first frame after its announcement is drawn.
         */
        private void endUnlessBegun(WindowInsetsAnimation animation) {
            if (!begun) {
                onEnd(animation);
            }
        }

        @Override
        public WindowInsets onProgress(WindowInsets insets, List<WindowInsetsAnimation> running) {
            tellInsets(insets, false);
            if (posted) {
                fresh = false;
                invalidate();
            }
            return insets;
        }

        @Override
        public void onEnd(WindowInsetsAnimation animation) {
            if (animation == moving) {
                moving = null;
                tellInsets(getRootWindowInsets(), false);
            }
        }
    }

    private void resized() {
        fresh &= density == density();
        density = density();
        follow(Native.resized(number, getWidth(), getHeight(), density));
    }

    @Override
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        Hosted.layout(this);
    }

    private float density() {
        return getResources().getDisplayMetrics().density;
    }
}

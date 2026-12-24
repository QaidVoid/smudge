package dev.smudge;

import android.graphics.Canvas;
import android.graphics.Rect;
import android.os.SystemClock;
import android.util.SparseArray;
import android.view.View;
import android.view.ViewGroup;

/**
 * A view that a handler makes and that stands in the layout of the app.
 *
 * <p>Its {@link HostedFrame} is a child of {@link SmudgeView}, which draws it between what the app
 * draws before and after it. Each picture says where every view is. A view that stays where it is
 * hears nothing of a new picture, and one that draws itself anew causes none.
 *
 * <p>A {@code SurfaceView} shows through a hole that it cuts into the window. So the window has to
 * stay able to be cut open: a window that is made opaque, or a parent that keeps {@code
 * requestTransparentRegion} from it, leaves the view black.
 */
final class Hosted {
    /**
     * How often a height may turn between growing and shrinking, each time within {@link #SOON}
     * milliseconds of the last. A view does so without an end when what it wants depends on what it
     * gets.
     */
    private static final int TURNS = 4;

    private static final int SOON = 500;

    /** By the numbers that Rust gave. */
    private static final SparseArray<Hosted> ALL = new SparseArray<>();

    /** Counts the pictures, to see which views the last one has. */
    private static int picture = 1;

    final int number;

    private int handler;

    /** The name that the app gave it, or null until the app has told it. */
    private String name;

    /** The view, or null until it shows first in an activity. */
    private View view;

    private HostedFrame frame;

    /** Whether this activity has none, so nobody asks the handler again. */
    private boolean missing;

    /** Whether the view threw an exception, so it has to go. */
    private boolean broken;

    private final Rect place = new Rect();

    /** Whether the picture draws it. */
    private boolean draws;

    /** Whether the picture draws it where no reader reaches it, such as behind a dialog. */
    private boolean covered;

    /** Whether the app has it in a part that it reads from right to left. */
    private boolean mirrored;

    /**
     * The width at which the app wants to know how high the view is, or zero, and what the view said
     * there in this activity, or -1.
     */
    private int asked;

    private int told = -1;

    /** Whether the view grew last, how often that turned in a row, and when it did so last. */
    private boolean grew;

    private int turns;
    private long turned;

    /** The last picture that had it in its layout. */
    private int seen;

    private Hosted(int number) {
        this.number = number;
    }

    /** Learns of a view. Its first picture can come before that. */
    static void add(int number, int handler, String name) {
        Hosted hosted = at(number);
        hosted.handler = handler;
        hosted.name = name;
        if (hosted.seen == picture) {
            SmudgeView.settleSoon();
        }
    }

    private static Hosted at(int number) {
        Hosted hosted = ALL.get(number);
        if (hosted == null) {
            hosted = new Hosted(number);
            ALL.put(number, hosted);
        }
        return hosted;
    }

    static void end(int number) {
        Hosted hosted = ALL.get(number);
        if (hosted != null) {
            hosted.letGo();
            ALL.remove(number);
        }
    }

    /** Lets every view go, because its activity goes. The next one gets new views. */
    static void leave() {
        for (int at = 0; at < ALL.size(); at++) {
            ALL.valueAt(at).letGo();
        }
    }

    static void clear() {
        leave();
        ALL.clear();
    }

    /**
     * Takes the place of a view from a picture, with its edges, how it is drawn, the width at which
     * it says how high it is, or zero, and whether it is mirrored.
     */
    static void place(
            int number,
            int left,
            int top,
            int right,
            int bottom,
            int draws,
            int width,
            boolean mirrored) {
        Hosted hosted = at(number);
        hosted.ask(width);
        hosted.place.set(left, top, right, bottom);
        hosted.draws = draws != 0;
        hosted.covered = draws == Replay.COVERED;
        hosted.mirrored = mirrored;
        hosted.seen = picture;
    }

    /**
     * Learns that the app wants to know how high a view is. No picture has to come with that, because
     * nothing on the screen is different yet.
     */
    static void ask(int number, int width) {
        Hosted hosted = at(number);
        if (hosted.seen == picture && (hosted.draws || hosted.asked == width)) {
            return;
        }
        if (hosted.seen != picture) {
            hosted.place.set(0, 0, width, 0);
            hosted.draws = false;
            hosted.seen = picture;
        }
        hosted.ask(width);
        SmudgeView.settleSoon();
    }

    private void ask(int width) {
        if (asked != width) {
            asked = width;
            told = -1;
            turns = 0;
        }
    }

    /** Puts every view where the last picture has it, and takes the others off the window. */
    static void settle(SmudgeView parent) {
        for (int at = 0; at < ALL.size(); at++) {
            Hosted hosted = ALL.valueAt(at);
            if (hosted.broken) {
                hosted.letGo();
                hosted.missing = true;
                hosted.tell(0);
            } else if (hosted.seen != picture) {
                hosted.takeOff();
            } else if (hosted.isIn(parent)) {
                hosted.show();
            } else if ((hosted.draws || hosted.asked != 0) && hosted.name != null) {
                hosted.enter(parent);
            }
        }
    }

    /** Counts the next picture, whose places follow. */
    static void next() {
        picture++;
    }

    /** Returns the number of the last picture. */
    static int picture() {
        return picture;
    }

    /** Whether the keyboard and a screen reader reach the view, once it is on the window. */
    boolean isReached() {
        return seen == picture && draws && !covered;
    }

    /**
     * Returns the view with this number if it shows in {@code parent} with no dialog above it, and
     * null otherwise.
     */
    static HostedFrame shown(SmudgeView parent, int number) {
        Hosted hosted = ALL.get(number);
        return hosted != null && hosted.isIn(parent) && hosted.isReached() ? hosted.frame : null;
    }

    /**
     * Whether the last picture shows a view that is not on the window yet, because the app has still
     * to tell its name.
     */
    static boolean isDue(int number) {
        Hosted hosted = ALL.get(number);
        return hosted != null && !hosted.missing && hosted.isReached();
    }

    private boolean isIn(SmudgeView parent) {
        return frame != null && frame.getParent() == parent;
    }

    private void enter(SmudgeView parent) {
        if (view == null) {
            view = missing ? null : Handlers.makeView(handler, name);
            missing = view == null;
            if (missing) {
                tell(0);
                return;
            }
            frame = new HostedFrame(parent.getContext(), this, view);
        }
        takeOff();
        parent.addView(frame);
        show();
    }

    /** Takes the view off the window soon, because the caller may be in the middle of a frame. */
    void fail(Exception error) {
        broken = true;
        Handlers.failed(handler, name, error);
        SmudgeView.settleSoon();
    }

    /**
     * Follows the picture. A view that has the keyboard keeps it while it is out of sight, like a
     * field of the app, and Android takes it from a view that is invisible.
     */
    private void show() {
        frame.setLayoutDirection(
                mirrored ? View.LAYOUT_DIRECTION_RTL : View.LAYOUT_DIRECTION_LTR);
        boolean asks = asked != 0 && told < 0;
        if (asks || frame.getWidth() != place.width() || frame.getHeight() != place.height()) {
            layout();
        } else {
            frame.offsetLeftAndRight(place.left - frame.getLeft());
            frame.offsetTopAndBottom(place.top - frame.getTop());
        }
        if (!isReached()) {
            strand();
        }
        frame.setImportantForAccessibility(
                isReached()
                        ? View.IMPORTANT_FOR_ACCESSIBILITY_YES
                        : View.IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS);
        boolean stays = draws || frame.hasFocus();
        frame.setVisibility(stays ? View.VISIBLE : View.INVISIBLE);
    }

    private void layout() {
        if (asked != 0 && (told < 0 || frame.isLayoutRequested())) {
            frame.measure(
                    View.MeasureSpec.makeMeasureSpec(asked, View.MeasureSpec.EXACTLY),
                    View.MeasureSpec.makeMeasureSpec(0, View.MeasureSpec.UNSPECIFIED));
            tell(frame.getMeasuredHeight());
        }
        frame.measure(
                View.MeasureSpec.makeMeasureSpec(place.width(), View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(place.height(), View.MeasureSpec.EXACTLY));
        frame.layout(place.left, place.top, place.right, place.bottom);
    }

    /**
     * Tells the app a new height, but not from inside a call to it or a layout. A view that never
     * comes to rest keeps the larger height until it has another width.
     */
    private void tell(int height) {
        if (asked == 0 || height == told) {
            return;
        }
        boolean grows = height > told;
        if (told >= 0 && grows != grew && turns < TURNS) {
            long now = SystemClock.uptimeMillis();
            turns = now - turned < SOON ? turns + 1 : 0;
            turned = now;
        }
        if (!grows && turns == TURNS) {
            Handlers.complain(handler, name, "wants another height each time it gets one");
            return;
        }
        grew = grows;
        told = height;
        SmudgeView.tellHeight(number, asked, height);
    }

    /** Lays the views of {@code parent} out again that asked for it. */
    static void layout(SmudgeView parent) {
        for (int at = 0; at < ALL.size(); at++) {
            Hosted hosted = ALL.valueAt(at);
            if (hosted.isIn(parent) && hosted.frame.isLayoutRequested()) {
                hosted.layout();
            }
        }
    }

    /** Draws a view where the picture comes to it. */
    static void draw(SmudgeView parent, Canvas canvas, int number) {
        Hosted hosted = ALL.get(number);
        if (hosted != null && hosted.draws && hosted.isIn(parent)) {
            parent.drawHosted(canvas, hosted.frame);
        }
    }

    /** Whether the app has any view. */
    static boolean any() {
        return ALL.size() > 0;
    }

    /**
     * Returns the view that shows at a place, or null where the app has something above it, also
     * something that is fading out, and where the handler hides the view.
     */
    static HostedFrame under(SmudgeView parent, float x, float y, boolean finger) {
        if (parent.getChildCount() == 0 || !any()) {
            return null;
        }
        Hosted hosted = ALL.get(Native.viewAt(parent.number, x, y, finger));
        boolean shows =
                hosted != null
                        && hosted.isIn(parent)
                        && hosted.view.isShown()
                        && hosted.view.getAlpha() > 0
                        && hosted.place.contains((int) x, (int) y);
        return shows ? hosted.frame : null;
    }

    private void takeOff() {
        if (frame != null && frame.getParent() != null) {
            vacate();
            ((ViewGroup) frame.getParent()).removeView(frame);
        }
    }

    /** Hands the focus and a screen reader back to the app, before the view leaves the window. */
    private void vacate() {
        if (frame.hasFocus()) {
            ((SmudgeView) frame.getParent()).requestFocus();
        }
        strand();
    }

    /** Hands a screen reader back to the app, before it no longer reaches the view. */
    private void strand() {
        SmudgeView parent = (SmudgeView) frame.getParent();
        if (parent.reader() != null && frame.isRead()) {
            parent.reader().leaves(number);
        }
    }

    private void letGo() {
        missing = false;
        broken = false;
        told = -1;
        turns = 0;
        if (view != null) {
            takeOff();
            frame.removeAllViews();
            View gone = view;
            view = null;
            frame = null;
            Handlers.endView(handler, name, gone);
        }
    }
}

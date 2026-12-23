package dev.smudge;

import android.graphics.Canvas;
import android.graphics.Rect;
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
    /** By the numbers that Rust gave. */
    private static final SparseArray<Hosted> ALL = new SparseArray<>();

    /** Counts the pictures, to see which views the last one has. */
    private static int picture = 1;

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

    /** The last picture that had it in its layout. */
    private int seen;

    private Hosted() {}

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
            hosted = new Hosted();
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

    /** Takes the place of a view from a picture, with its edges and whether it is drawn. */
    static void place(int number, int left, int top, int right, int bottom, boolean draws) {
        Hosted hosted = at(number);
        hosted.place.set(left, top, right, bottom);
        hosted.draws = draws;
        hosted.seen = picture;
    }

    /** Puts every view where the last picture has it, and takes the others off the window. */
    static void settle(SmudgeView parent) {
        for (int at = 0; at < ALL.size(); at++) {
            Hosted hosted = ALL.valueAt(at);
            if (hosted.broken) {
                hosted.letGo();
                hosted.missing = true;
            } else if (hosted.seen != picture) {
                hosted.takeOff();
            } else if (hosted.isIn(parent)) {
                hosted.show();
            } else if (hosted.draws && hosted.name != null && !hosted.missing) {
                hosted.enter(parent);
            }
        }
    }

    /** Counts the next picture, whose places follow. */
    static void next() {
        picture++;
    }

    private boolean isIn(SmudgeView parent) {
        return frame != null && frame.getParent() == parent;
    }

    private void enter(SmudgeView parent) {
        if (view == null) {
            view = Handlers.makeView(handler, name);
            missing = view == null;
            if (missing) {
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

    private void show() {
        if (frame.getWidth() != place.width() || frame.getHeight() != place.height()) {
            layout();
        } else {
            frame.offsetLeftAndRight(place.left - frame.getLeft());
            frame.offsetTopAndBottom(place.top - frame.getTop());
        }
        frame.setVisibility(draws ? View.VISIBLE : View.INVISIBLE);
    }

    private void layout() {
        frame.measure(
                View.MeasureSpec.makeMeasureSpec(place.width(), View.MeasureSpec.EXACTLY),
                View.MeasureSpec.makeMeasureSpec(place.height(), View.MeasureSpec.EXACTLY));
        frame.layout(place.left, place.top, place.right, place.bottom);
    }

    /** Lays the views of {@code parent} out again that asked for it. */
    static void layout(SmudgeView parent) {
        for (int at = 0; at < ALL.size(); at++) {
            Hosted hosted = ALL.valueAt(at);
            if (hosted.isIn(parent)) {
                hosted.layout();
            }
        }
    }

    /** Draws a view where the picture comes to it. */
    static void draw(SmudgeView parent, Canvas canvas, int number) {
        Hosted hosted = ALL.get(number);
        if (hosted != null && hosted.isIn(parent)) {
            parent.drawHosted(canvas, hosted.frame);
        }
    }

    /** Whether the app has any view. */
    static boolean any() {
        return ALL.size() > 0;
    }

    private void takeOff() {
        if (frame != null && frame.getParent() != null) {
            ((ViewGroup) frame.getParent()).removeView(frame);
        }
    }

    private void letGo() {
        missing = false;
        broken = false;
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

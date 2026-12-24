package dev.smudge;

import android.content.Context;
import android.graphics.Canvas;
import android.view.FocusFinder;
import android.view.KeyEvent;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewGroup;
import android.view.accessibility.AccessibilityEvent;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeProvider;
import android.widget.FrameLayout;
import android.widget.TextView;
import java.util.ArrayList;

/**
 * The place of a view that a handler made.
 *
 * <p>The app moves and hides the place and never the view, which so keeps the visibility and the
 * shift that its handler gave it. An exception from the view ends here, and the view then leaves.
 */
final class HostedFrame extends FrameLayout {
    final Hosted hosted;

    /** Whether the view threw, so nothing calls it any more. */
    private boolean broken;

    /** The view in here that a screen reader went to last. */
    private View read;

    /** The view in here that had the focus last. */
    private View held;

    HostedFrame(Context context, Hosted hosted, View view) {
        super(context);
        this.hosted = hosted;
        addView(view, new LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.MATCH_PARENT));
    }

    /** Draws the place again too. Without that a view that throws would do so around it. */
    @Override
    public void onDescendantInvalidated(View child, View target) {
        super.onDescendantInvalidated(child, target);
        invalidate();
    }

    @Override
    protected void onMeasure(int width, int height) {
        if (!broken) {
            try {
                super.onMeasure(width, height);
                return;
            } catch (Exception error) {
                fail(error);
            }
        }
        setMeasuredDimension(MeasureSpec.getSize(width), MeasureSpec.getSize(height));
    }

    @Override
    protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
        if (!broken) {
            try {
                super.onLayout(changed, left, top, right, bottom);
            } catch (Exception error) {
                fail(error);
            }
        }
    }

    @Override
    protected void dispatchDraw(Canvas canvas) {
        if (!broken) {
            int saved = canvas.save();
            try {
                super.dispatchDraw(canvas);
            } catch (Exception error) {
                fail(error);
            }
            canvas.restoreToCount(saved);
        }
    }

    @Override
    public boolean dispatchTouchEvent(MotionEvent event) {
        if (!broken) {
            try {
                return super.dispatchTouchEvent(event);
            } catch (Exception error) {
                fail(error);
            }
        }
        return false;
    }

    @Override
    public void requestChildFocus(View child, View focused) {
        held = focused;
        super.requestChildFocus(child, focused);
    }

    /**
     * Moves the focus to the first thing in the view that takes it, or to the last one for a Tab
     * that goes back. Without a Tab it goes back to what had it last. Returns whether something has
     * it.
     */
    boolean enter(int direction) {
        boolean again = direction == FOCUS_DOWN && held != null && held.isAttachedToWindow();
        if (hasFocus() || again && held.requestFocus()) {
            return true;
        }
        View first = first(direction == FOCUS_BACKWARD ? FOCUS_BACKWARD : FOCUS_FORWARD);
        return first != null && first.requestFocus(direction);
    }

    /**
     * Returns what Tab in this direction reaches first in the view, or null. The search of newer
     * versions of Android finds nothing where only one thing takes the focus.
     */
    private View first(int direction) {
        View first = FocusFinder.getInstance().findNextFocus(this, null, direction);
        if (first != null) {
            return first;
        }
        ArrayList<View> only = getFocusables(direction);
        return only.isEmpty() ? null : only.get(0);
    }

    /**
     * Keeps the focus in the view, except for Tab at its end, which goes back to the app. Android
     * would go around in the view then.
     */
    @Override
    public View focusSearch(View focused, int direction) {
        View next = FocusFinder.getInstance().findNextFocus(this, focused, direction);
        boolean tab = direction == FOCUS_FORWARD || direction == FOCUS_BACKWARD;
        if (!tab || !(getParent() instanceof SmudgeView)) {
            return next;
        }
        boolean ends = next == null || next == first(direction);
        return ends ? ((SmudgeView) getParent()).leave(direction) : next;
    }

    /** Leaves Tab to the way of the focus, also in a text that would take it as a character. */
    @Override
    public boolean dispatchKeyEvent(KeyEvent event) {
        boolean tab =
                event.getKeyCode() == KeyEvent.KEYCODE_TAB
                        && (event.hasNoModifiers() || event.hasModifiers(KeyEvent.META_SHIFT_ON));
        return !(tab && findFocus() instanceof TextView) && super.dispatchKeyEvent(event);
    }

    /** Puts the view into the node of its element for a screen reader. */
    @Override
    public void onInitializeAccessibilityNodeInfo(AccessibilityNodeInfo info) {
        super.onInitializeAccessibilityNodeInfo(info);
        if (reader() != null) {
            reader().place(info, hosted.number);
        }
    }

    /**
     * Learns where in the view a screen reader goes, to take it back there. A reader that still has
     * a node of a view behind a dialog or out of sight gets there too, and has to leave.
     */
    @Override
    public boolean requestSendAccessibilityEvent(View child, AccessibilityEvent event) {
        if (event.getEventType() == AccessibilityEvent.TYPE_VIEW_ACCESSIBILITY_FOCUSED
                && reader() != null) {
            View found = found(this);
            found = found == null ? child : found;
            if (!hosted.isReached()) {
                found.performAccessibilityAction(
                        AccessibilityNodeInfo.ACTION_CLEAR_ACCESSIBILITY_FOCUS, null);
                return false;
            }
            read = found;
            reader().visits(hosted.number);
        }
        return super.requestSendAccessibilityEvent(child, event);
    }

    /** Returns what answers a screen reader for the app, or null while nothing does. */
    private SmudgeReader reader() {
        return getParent() instanceof SmudgeView ? ((SmudgeView) getParent()).reader() : null;
    }

    /** Whether a screen reader is on something in here. */
    boolean isRead() {
        return found(this) != null;
    }

    /** Takes a screen reader back to where it was in the view. */
    void read() {
        View last = read != null && read.isAttachedToWindow() ? read : getChildAt(0);
        if (last != null) {
            last.performAccessibilityAction(
                    AccessibilityNodeInfo.ACTION_ACCESSIBILITY_FOCUS, null);
        }
    }

    /** Returns the view below {@code view}, or itself, that has the focus of a screen reader. */
    private static View found(View view) {
        AccessibilityNodeProvider nodes = view.getAccessibilityNodeProvider();
        if (view.isAccessibilityFocused()
                || nodes != null
                        && nodes.findFocus(AccessibilityNodeInfo.FOCUS_ACCESSIBILITY) != null) {
            return view;
        }
        ViewGroup group = view instanceof ViewGroup ? (ViewGroup) view : null;
        for (int at = 0; group != null && at < group.getChildCount(); at++) {
            View found = found(group.getChildAt(at));
            if (found != null) {
                return found;
            }
        }
        return null;
    }

    private void fail(Exception error) {
        broken = true;
        hosted.fail(error);
    }
}

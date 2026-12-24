package android.view;

import android.animation.StateListAnimator;
import android.content.Context;
import android.content.res.Resources;
import android.graphics.Rect;
import android.graphics.drawable.Drawable;
import android.os.Handler;

/** Measures and places itself when the test says so. */
public class View {
    public static final int VISIBLE = 0;
    public static final int INVISIBLE = 4;
    public static final int GONE = 8;
    public static final int LAYOUT_DIRECTION_LTR = 0;
    public static final int LAYOUT_DIRECTION_RTL = 1;
    public static final int TEXT_ALIGNMENT_VIEW_START = 5;

    /** The part of the screen that no bar covers. */
    public static int top = 100;

    public static int bottom = 2000;

    private static final Handler HANDLER = new Handler(null);

    /** Where the test puts the view on the screen. */
    public int y;

    public int visibility;
    public ViewGroup.LayoutParams params;

    public int layoutsAsked;
    public int direction;
    public Drawable background;
    public int minimumHeight;
    public int startPadding;
    public int endPadding;
    public int textAlignment;
    public boolean isAttached = true;

    /** Whether the app has the view on the screen, and whether its window is there. */
    private boolean isShown = true;

    private int window = VISIBLE;

    private final Context context;
    private int width;
    private int height;
    private int wantedWidth;
    private int wantedHeight;

    public View(Context context) {
        this.context = context;
    }

    public final Context getContext() {
        return context;
    }

    public final Resources getResources() {
        return new Resources();
    }

    public final boolean isShown() {
        return isShown && height != 0;
    }

    public final int getWindowVisibility() {
        return window;
    }

    public void onVisibilityAggregated(boolean isVisible) {}

    /** Takes the view off the screen, or puts it there again. */
    public final void show(boolean isShown) {
        this.isShown = isShown;
        onVisibilityAggregated(isShown());
    }

    /** Has the app go into the background, or come back. */
    public final void showWindow(boolean isVisible) {
        window = isVisible ? VISIBLE : GONE;
        onVisibilityAggregated(isVisible);
    }

    public final void setVisibility(int visibility) {
        this.visibility = visibility;
    }

    public final void setLayoutDirection(int direction) {
        this.direction = direction;
    }

    public final int getLayoutDirection() {
        return direction;
    }

    public final void setBackground(Drawable background) {
        this.background = background;
    }

    public final void setMinimumWidth(int width) {}

    public final void setMinimumHeight(int height) {
        minimumHeight = height;
    }

    public final ViewGroup.LayoutParams getLayoutParams() {
        return params;
    }

    public final void setLayoutParams(ViewGroup.LayoutParams params) {
        this.params = params;
        requestLayout();
    }

    public final void setTextAlignment(int alignment) {
        textAlignment = alignment;
    }

    public final void setPadding(int left, int top, int right, int bottom) {
        setPaddingRelative(left, top, right, bottom);
    }

    public final void setPaddingRelative(int start, int top, int end, int bottom) {
        startPadding = start;
        endPadding = end;
    }

    public final void setStateListAnimator(StateListAnimator animator) {}

    public final int getWidth() {
        return width;
    }

    public final int getHeight() {
        return height;
    }

    /** Asks the view how high it is at a width, and gives it that. */
    public final int layOut(int width) {
        onMeasure(
                MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED));
        int oldWidth = this.width;
        int oldHeight = height;
        this.width = wantedWidth;
        height = wantedHeight;
        if (oldWidth != this.width || oldHeight != height) {
            onSizeChanged(this.width, height, oldWidth, oldHeight);
        }
        if (isShown && (oldHeight == 0) != (height == 0)) {
            onVisibilityAggregated(isShown());
        }
        return height;
    }

    public final void measure(int width, int height) {
        onMeasure(width, height);
    }

    public final int getMeasuredHeight() {
        return wantedHeight;
    }

    public final void requestLayout() {
        layoutsAsked++;
    }

    public final boolean isAttachedToWindow() {
        return isAttached;
    }

    protected void onMeasure(int width, int height) {
        wantedWidth = MeasureSpec.getSize(width);
        wantedHeight = MeasureSpec.getSize(height);
    }

    protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {}

    public static int resolveSize(int wanted, int spec) {
        return MeasureSpec.getMode(spec) == MeasureSpec.UNSPECIFIED
                ? wanted
                : MeasureSpec.getSize(spec);
    }

    public final boolean postDelayed(Runnable task, long delay) {
        return HANDLER.postDelayed(task, delay);
    }

    public final boolean removeCallbacks(Runnable task) {
        HANDLER.removeCallbacks(task);
        return true;
    }

    public final void getLocationOnScreen(int[] at) {
        at[1] = y;
    }

    public final void getWindowVisibleDisplayFrame(Rect frame) {
        frame.top = top;
        frame.bottom = bottom;
    }

    public static final class MeasureSpec {
        public static final int UNSPECIFIED = 0;
        public static final int EXACTLY = 1 << 30;
        public static final int AT_MOST = 2 << 30;

        public static int makeMeasureSpec(int size, int mode) {
            return size | mode;
        }

        public static int getSize(int spec) {
            return spec & ~(3 << 30);
        }

        public static int getMode(int spec) {
            return spec & 3 << 30;
        }
    }
}

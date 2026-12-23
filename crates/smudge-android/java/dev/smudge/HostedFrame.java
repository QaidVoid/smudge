package dev.smudge;

import android.content.Context;
import android.graphics.Canvas;
import android.view.MotionEvent;
import android.view.View;
import android.widget.FrameLayout;

/**
 * The place of a view that a handler made.
 *
 * <p>The app moves and hides the place and never the view, which so keeps the visibility and the
 * shift that its handler gave it. An exception from the view ends here, and the view then leaves.
 */
final class HostedFrame extends FrameLayout {
    private final Hosted hosted;

    /** Whether the view threw, so nothing calls it any more. */
    private boolean broken;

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

    private void fail(Exception error) {
        broken = true;
        hosted.fail(error);
    }
}

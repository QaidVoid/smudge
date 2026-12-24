package android.widget;

import android.content.Context;
import android.graphics.drawable.Drawable;
import android.view.ViewGroup;

public final class LinearLayout extends ViewGroup {
    public static final int VERTICAL = 1;
    public static final int SHOW_DIVIDER_MIDDLE = 2;

    public LinearLayout(Context context) {
        super(context);
    }

    public void setOrientation(int orientation) {}

    public void setGravity(int gravity) {}

    public void setDividerDrawable(Drawable divider) {}

    public void setShowDividers(int where) {}

    public static final class LayoutParams extends ViewGroup.LayoutParams {
        public int start;
        public int end;

        public LayoutParams(int width, int height) {
            super(width, height);
        }

        public LayoutParams(int width, int height, float weight) {
            super(width, height);
        }

        public void setMarginStart(int start) {
            this.start = start;
        }

        public void setMarginEnd(int end) {
            this.end = end;
        }
    }
}

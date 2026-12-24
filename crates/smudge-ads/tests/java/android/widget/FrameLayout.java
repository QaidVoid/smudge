package android.widget;

import android.content.Context;
import android.view.View;
import java.util.ArrayList;
import java.util.List;

public class FrameLayout extends View {
    public final List<View> children = new ArrayList<>();

    public FrameLayout(Context context) {
        super(context);
    }

    public final void addView(View child, LayoutParams params) {
        children.add(child);
    }

    public final void removeView(View child) {
        children.remove(child);
    }

    public static final class LayoutParams {
        public static final int WRAP_CONTENT = -2;

        public LayoutParams(int width, int height, int gravity) {}
    }
}

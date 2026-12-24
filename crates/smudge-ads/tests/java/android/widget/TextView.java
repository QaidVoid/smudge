package android.widget;

import android.content.Context;
import android.view.View;

public class TextView extends View {
    public String text;
    public int color;
    public float size;

    public TextView(Context context) {
        super(context);
    }

    public final void setText(CharSequence text) {
        this.text = text == null ? "" : text.toString();
    }

    public final void setTextColor(int color) {
        this.color = color;
    }

    public final void setTextSize(int unit, float size) {
        this.size = size;
    }

    public final void setGravity(int gravity) {}

    public final void setAllCaps(boolean allCaps) {}

    public final void setMaxWidth(int width) {}

    public final void setMinHeight(int height) {}
}

package android.widget;

import android.content.Context;
import android.graphics.drawable.Drawable;
import android.view.View;

public final class ImageView extends View {
    public Drawable picture;

    public ImageView(Context context) {
        super(context);
    }

    public void setImageDrawable(Drawable picture) {
        this.picture = picture;
    }
}

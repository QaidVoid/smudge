package android.graphics.drawable;

public final class GradientDrawable extends Drawable {
    public int fill;
    public float radius;
    public int border;

    public void setColor(int color) {
        fill = color;
    }

    public void setCornerRadius(float radius) {
        this.radius = radius;
    }

    public void setStroke(int width, int color) {
        border = color;
    }

    public void setSize(int width, int height) {}
}

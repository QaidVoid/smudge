package dev.smudge.consumer.check;

import android.content.Context;
import android.graphics.Bitmap;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.LinearGradient;
import android.graphics.Outline;
import android.graphics.Paint;
import android.graphics.Shader;
import android.graphics.Typeface;
import android.graphics.drawable.ColorDrawable;
import android.graphics.drawable.GradientDrawable;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.ViewGroup;
import android.view.ViewOutlineProvider;
import android.widget.BaseAdapter;
import android.widget.FrameLayout;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.ListView;
import android.widget.TextView;

/** The lists of the app's module {@code scroll}, made of the views of Android alone. */
final class Plain extends BaseAdapter {
    private final Context context;
    private final boolean cards;
    private final Bitmap picture;

    private Plain(Context context, boolean cards) {
        this.context = context;
        this.cards = cards;
        picture = Bitmap.createBitmap(80, 80, Bitmap.Config.ARGB_8888);
        Paint paint = new Paint();
        paint.setShader(
                new LinearGradient(0, 0, 80, 80, Color.RED, Color.BLUE, Shader.TileMode.CLAMP));
        new Canvas(picture).drawPaint(paint);
    }

    static ListView list(Context context, boolean cards) {
        Plain rows = new Plain(context, cards);
        ListView list = new ListView(context);
        list.setAdapter(rows);
        list.setDivider(null);
        list.setSelector(new ColorDrawable(Color.TRANSPARENT));
        list.setOverScrollMode(View.OVER_SCROLL_NEVER);
        list.setVerticalScrollBarEnabled(false);
        list.setBackgroundColor(Color.WHITE);
        if (cards) {
            round(list, rows.pixels(24));
        }
        return list;
    }

    @Override
    public int getCount() {
        return cards ? 300 : 10_000;
    }

    @Override
    public Object getItem(int row) {
        return row;
    }

    @Override
    public long getItemId(int row) {
        return row;
    }

    @Override
    public View getView(int row, View old, ViewGroup parent) {
        if (!cards) {
            TextView text = old != null ? (TextView) old : text(14);
            text.setText(characters(row));
            text.setHeight(pixels(24));
            return text;
        }
        View card = old != null ? old : card();
        ((TextView) card.findViewById(android.R.id.text1)).setText("Contact " + row);
        return card;
    }

    private View card() {
        ImageView image = new ImageView(context);
        image.setImageBitmap(picture);
        round(image, pixels(20));
        TextView name = text(14);
        name.setId(android.R.id.text1);
        name.setTypeface(Typeface.DEFAULT, Typeface.BOLD);
        TextView message = text(12);
        message.setText("A message, 12:04");
        message.setAlpha(0.7f);
        LinearLayout column = new LinearLayout(context);
        column.setOrientation(LinearLayout.VERTICAL);
        column.addView(name);
        column.addView(message);
        column.setPadding(pixels(12), 0, 0, 0);

        GradientDrawable ground = new GradientDrawable();
        ground.setColor(Color.WHITE);
        ground.setCornerRadius(pixels(10));
        LinearLayout card = new LinearLayout(context);
        card.setGravity(Gravity.CENTER_VERTICAL);
        card.setPadding(pixels(10), pixels(10), pixels(10), pixels(10));
        card.setBackground(ground);
        card.setElevation(pixels(3));
        card.addView(image, pixels(40), pixels(40));
        card.addView(column);

        FrameLayout row = new FrameLayout(context);
        row.setPadding(pixels(6), pixels(6), pixels(6), pixels(6));
        row.setClipToPadding(false);
        row.addView(card, ViewGroup.LayoutParams.MATCH_PARENT, pixels(60));
        return row;
    }

    private TextView text(int size) {
        TextView text = new TextView(context);
        text.setTextSize(TypedValue.COMPLEX_UNIT_PX, pixels(size));
        text.setTextColor(Color.BLACK);
        text.setSingleLine();
        text.setEllipsize(null);
        text.setIncludeFontPadding(false);
        return text;
    }

    private static void round(View view, int radius) {
        view.setOutlineProvider(
                new ViewOutlineProvider() {
                    @Override
                    public void getOutline(View view, Outline outline) {
                        outline.setRoundRect(0, 0, view.getWidth(), view.getHeight(), radius);
                    }
                });
        view.setClipToOutline(true);
    }

    /** The text that the app's module {@code scroll} gives this row. */
    private static String characters(int row) {
        StringBuilder text = new StringBuilder().append(row).append(' ');
        text.append(character(3500 + row));
        int random = row;
        for (int count = 0; count < 19; count++) {
            random = random * 1_664_525 + 1_013_904_223;
            double share = (random >>> 8) / (double) (1 << 24);
            text.append(character((int) Math.pow(3500, share)));
        }
        return text.toString();
    }

    private static char character(int place) {
        return (char) (0x4E00 + place * 7919L % 20_000);
    }

    private int pixels(int length) {
        return Math.round(length * context.getResources().getDisplayMetrics().density);
    }
}

package dev.smudge.ads;

import android.app.Activity;
import android.content.Context;
import android.graphics.drawable.GradientDrawable;
import android.os.SystemClock;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.widget.Button;
import android.widget.ImageView;
import android.widget.LinearLayout;
import android.widget.TextView;
import com.google.android.libraries.ads.mobile.sdk.common.AdChoicesPlacement;
import com.google.android.libraries.ads.mobile.sdk.common.Image;
import com.google.android.libraries.ads.mobile.sdk.common.LoadAdError;
import com.google.android.libraries.ads.mobile.sdk.nativead.MediaContent;
import com.google.android.libraries.ads.mobile.sdk.nativead.MediaView;
import com.google.android.libraries.ads.mobile.sdk.nativead.NativeAd;
import com.google.android.libraries.ads.mobile.sdk.nativead.NativeAdLoader;
import com.google.android.libraries.ads.mobile.sdk.nativead.NativeAdLoaderCallback;
import com.google.android.libraries.ads.mobile.sdk.nativead.NativeAdRequest;
import com.google.android.libraries.ads.mobile.sdk.nativead.NativeAdView;
import java.util.Collections;

/**
 * The slot of a native ad. The parts of the ad are views of Android, which Google's library knows
 * one by one, so it hears of each tap itself. Nothing else in the ad reacts to a tap.
 *
 * <p>No text is cut, because Google says how much of each has to show at least.
 */
final class NativeSlot extends Slot {
    /** The least width and height with which Google serves a video, in logical pixels. */
    private static final int LEAST = 120;

    /** The room at the top that the label shares with the mark that Google draws in the corner. */
    private static final int HEADER = 24;

    private static final int MARK = 40;
    private static final int ICON = 40;
    private static final int BUTTON = 48;

    /** How long an ad that nobody has seen may wait, in milliseconds. */
    private static final long LONGEST = 3600000;

    private final boolean isCard;
    private Look look;

    /** The ad that has come, or null, and when that was. */
    private NativeAd loaded;

    private long since;

    /** Whether the ad has been in sight. */
    private boolean wasSeen;

    private LinearLayout page;
    private ImageView icon;
    private TextView label;
    private TextView advertiser;
    private TextView headline;
    private TextView body;
    private Button button;

    NativeSlot(Activity activity, FullScreen ads, int place, boolean isCard) {
        super(activity, ads, place, true);
        this.isCard = isCard;
    }

    @Override
    boolean fills() {
        return true;
    }

    @Override
    public void onVisibilityAggregated(boolean isVisible) {
        if (isVisible && loaded != null) {
            if (!wasSeen && SystemClock.elapsedRealtime() - since >= LONGEST) {
                empty();
            }
            wasSeen = true;
        }
        super.onVisibilityAggregated(isVisible);
    }

    @Override
    String trouble() {
        float width = getWidth() - 2 * pixels(look.padding);
        return isCard && width < pixels(LEAST)
                ? "the picture of a card needs " + LEAST + " pixels"
                : null;
    }

    @Override
    View ask(int next, String unit) {
        NativeAdView view = new NativeAdView(getContext());
        view.setLayoutDirection(getLayoutDirection());
        boolean isMirrored = getLayoutDirection() == LAYOUT_DIRECTION_RTL;
        NativeAdRequest request =
                new NativeAdRequest.Builder(
                                unit, Collections.singletonList(NativeAd.NativeAdType.NATIVE))
                        .setAdChoicesPlacement(
                                isMirrored
                                        ? AdChoicesPlacement.TOP_LEFT
                                        : AdChoicesPlacement.TOP_RIGHT)
                        .setMediaAspectRatio(NativeAd.NativeMediaAspectRatio.LANDSCAPE)
                        .build();
        NativeAdLoader.load(
                request,
                new NativeAdLoaderCallback() {
                    @Override
                    public void onNativeAdLoaded(NativeAd ad) {
                        FullScreen.THREAD.post(() -> take(next, view, ad));
                    }

                    @Override
                    public void onAdFailedToLoad(LoadAdError error) {
                        FullScreen.THREAD.post(
                                () -> {
                                    if (has(view)) {
                                        refuse(next, error.getMessage());
                                    }
                                });
                    }
                });
        return view;
    }

    /** Shows an ad that has come, unless the slot waits for another one by now. */
    private void take(int next, NativeAdView view, NativeAd ad) {
        if (!has(view)) {
            ad.destroy();
            return;
        }
        loaded = ad;
        if (!isCard && ad.getMediaContent().getHasVideoContent()) {
            refuse(
                    next,
                    "the ad has a video, which a row cannot show. At AdMob, set the media type of"
                            + " this ad unit to Image");
            return;
        }
        since = SystemClock.elapsedRealtime();
        wasSeen = isShown();
        fill(view, ad);
        came(next);
    }

    private void fill(NativeAdView view, NativeAd ad) {
        Context context = getContext();
        page = new LinearLayout(context);
        page.setOrientation(LinearLayout.VERTICAL);
        LinearLayout header = new LinearLayout(context);
        header.setGravity(Gravity.CENTER_VERTICAL);
        header.setMinimumHeight(pixels(HEADER));
        header.setPaddingRelative(0, 0, pixels(MARK), 0);
        page.addView(header, wide());

        label = new TextView(context);
        label.setGravity(Gravity.CENTER);
        header.addView(label, small());
        advertiser = text(isCard ? ad.getAdvertiser() : null);
        header.addView(advertiser, rest());
        view.setAdvertiserView(advertiser);

        MediaView media = null;
        MediaContent content = ad.getMediaContent();
        if (isCard && (content.getHasVideoContent() || content.getMainImage() != null)) {
            media = new MediaView(context);
            page.addView(media, new LinearLayout.LayoutParams(-1, mediaHeight(content)));
        }

        LinearLayout line = new LinearLayout(context);
        line.setGravity(Gravity.CENTER_VERTICAL);
        page.addView(line, wide());
        icon = new ImageView(context);
        Image picture = ad.getIcon();
        icon.setVisibility(picture == null ? GONE : VISIBLE);
        if (picture != null) {
            icon.setImageDrawable(picture.getDrawable());
        }
        line.addView(icon, new LinearLayout.LayoutParams(pixels(ICON), pixels(ICON)));
        view.setIconView(icon);
        headline = text(ad.getHeadline());
        line.addView(headline, rest());
        view.setHeadlineView(headline);

        body = text(isCard ? ad.getBody() : null);
        page.addView(body, wide());
        view.setBodyView(body);

        button = new Button(context);
        show(button, ad.getCallToAction());
        button.setAllCaps(false);
        button.setMinimumHeight(pixels(BUTTON));
        button.setMinHeight(pixels(BUTTON));
        button.setStateListAnimator(null);
        if (isCard) {
            page.addView(button, wide());
        } else {
            button.setMaxWidth(getWidth() * 2 / 5);
            line.addView(button, small());
        }
        view.setCallToActionView(button);

        view.addView(page, new LayoutParams(-1, -2, Gravity.TOP));
        style();
        view.registerNativeAd(ad, media);
    }

    /** Takes the looks of the app. The ad stays the same. */
    void look(Look look) {
        this.look = look;
        if (loaded != null) {
            style();
            requestLayout();
        }
    }

    private void style() {
        int gap = pixels(look.gap);
        int padding = pixels(look.padding);
        page.setPadding(padding, padding, padding, padding);
        page.setBackground(shape(look.surface, look.radius, look.border));
        GradientDrawable space = new GradientDrawable();
        space.setSize(gap, gap);
        page.setDividerDrawable(space);
        page.setShowDividers(LinearLayout.SHOW_DIVIDER_MIDDLE);
        margins(icon, 0, gap);
        margins(button, isCard ? 0 : gap, 0);
        label.setText(look.label);
        label.setMinimumWidth(pixels(HEADER));
        label.setMinimumHeight(pixels(18));
        label.setPadding(pixels(4), 0, pixels(4), 0);
        label.setBackground(shape(0, 4, look.muted));
        paint(label, look.muted, 0.75f);
        advertiser.setPaddingRelative(gap, 0, 0, 0);
        paint(advertiser, look.muted, 0.875f);
        paint(headline, look.text, isCard ? 1.125f : 1);
        paint(body, look.muted, 0.875f);
        button.setBackground(shape(look.accent, look.radius, 0));
        button.setPadding(padding, 0, padding, 0);
        paint(button, look.accentText, 0.875f);
    }

    /**
     * Sets the room beside a part. Dividers would do so too, but older versions of Android put those
     * of a mirrored line in the wrong places.
     */
    private static void margins(View part, int start, int end) {
        LinearLayout.LayoutParams params = (LinearLayout.LayoutParams) part.getLayoutParams();
        params.setMarginStart(start);
        params.setMarginEnd(end);
        part.setLayoutParams(params);
    }

    private void paint(TextView view, int color, float share) {
        view.setTextColor(color);
        view.setTextSize(TypedValue.COMPLEX_UNIT_PX, look.size * share * density());
    }

    private GradientDrawable shape(int fill, float radius, int border) {
        GradientDrawable shape = new GradientDrawable();
        shape.setColor(fill);
        shape.setCornerRadius(pixels(radius));
        if (border != 0) {
            shape.setStroke(pixels(1), border);
        }
        return shape;
    }

    /**
     * Makes the view of a text. One without a text takes no room. A text begins where the ad does,
     * also when its own language is written the other way.
     */
    private TextView text(String text) {
        TextView view = new TextView(getContext());
        view.setTextAlignment(TEXT_ALIGNMENT_VIEW_START);
        show(view, text);
        return view;
    }

    private static void show(TextView view, String text) {
        view.setText(text);
        view.setVisibility(text == null || text.isEmpty() ? GONE : VISIBLE);
    }

    /** A picture keeps its shape, but one that is higher than wide gets bars beside it. */
    private int mediaHeight(MediaContent media) {
        int width = getWidth() - 2 * pixels(look.padding);
        float shape = media.getAspectRatio() > 0 ? media.getAspectRatio() : 16f / 9;
        return Math.max(pixels(LEAST), (int) (width / Math.max(shape, 1)));
    }

    private static LinearLayout.LayoutParams wide() {
        return new LinearLayout.LayoutParams(-1, -2);
    }

    private static LinearLayout.LayoutParams small() {
        return new LinearLayout.LayoutParams(-2, -2);
    }

    /** What the other views in a line leave. */
    private static LinearLayout.LayoutParams rest() {
        return new LinearLayout.LayoutParams(0, -2, 1);
    }

    private float density() {
        return getResources().getDisplayMetrics().density;
    }

    private int pixels(float length) {
        return Math.round(length * density());
    }

    @Override
    void destroy(View ad) {
        ((NativeAdView) ad).destroy();
        if (loaded != null) {
            loaded.destroy();
            loaded = null;
        }
    }
}

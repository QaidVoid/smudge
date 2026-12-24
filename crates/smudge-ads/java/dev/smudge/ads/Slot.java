package dev.smudge.ads;

import android.app.Activity;
import android.graphics.Rect;
import android.os.Bundle;
import android.view.Gravity;
import android.widget.FrameLayout;
import com.google.android.libraries.ads.mobile.sdk.banner.AdSize;
import com.google.android.libraries.ads.mobile.sdk.banner.AdView;
import com.google.android.libraries.ads.mobile.sdk.banner.BannerAd;
import com.google.android.libraries.ads.mobile.sdk.banner.BannerAdRequest;
import com.google.android.libraries.ads.mobile.sdk.common.AdLoadCallback;
import com.google.android.libraries.ads.mobile.sdk.common.LoadAdError;

/**
 * Holds one banner. It is as high as the ad will be from the start, so nothing around it moves when
 * the ad comes or goes. One in a list has its height from its ad, and keeps that.
 */
final class Slot extends FrameLayout {
    /** Says that the slot has a width that it did not have before. */
    private static final int PLACED = 9;

    /** How long a width has to last after the first one, in milliseconds. */
    private static final long SETTLED = 500;

    /** The fixed sizes, by the number that Rust gives them. The first one follows the width. */
    private static final AdSize[] SIZES = {
        null,
        AdSize.BANNER,
        AdSize.LARGE_BANNER,
        AdSize.MEDIUM_RECTANGLE,
        AdSize.FULL_BANNER,
        AdSize.LEADERBOARD,
    };

    /** The edges that an ad collapses to, by the number that Rust gives them. */
    private static final String[] EDGES = {null, "top", "bottom"};

    private final FullScreen ads;
    private final int place;
    private final int size;

    /** The most that an ad in a list may be high, or zero for a banner elsewhere. */
    private final int highest;

    /** The edge that the next ad collapses to, or null for an ordinary ad. */
    private String edge;

    private final Runnable tell = this::tell;

    /** The width that Rust knows of, or zero. */
    private int told;

    /** The ad that loads or shows, and its number, or null. */
    private AdView ad;

    private int number;

    /** Whether the ad has loaded, and how high the last one was. */
    private boolean isLoaded;

    private int lastHeight;

    /** When the slot went out of sight, or zero while it shows. */
    private long left = System.nanoTime();

    /** Whether the ad can open a window above the app, which stays when the slot does not show. */
    private boolean canOpen;

    /** Whether the slot needs an ad as soon as one can show in it. */
    private boolean lacks;

    /** Whether an app open ad lies over the slot. */
    private boolean isCovered;

    Slot(Activity activity, FullScreen ads, int place, int size, int edge, int highest) {
        super(activity);
        this.ads = ads;
        this.place = place;
        this.size = size;
        this.edge = EDGES[edge];
        this.highest = highest;
    }

    private AdSize size(int width) {
        int wide = (int) (width / getResources().getDisplayMetrics().density);
        if (isInList()) {
            return AdSize.getInlineAdaptiveBannerAdSize(wide, highest);
        }
        return size == 0
                ? AdSize.getLargeAnchoredAdaptiveBannerAdSize(getContext(), wide)
                : SIZES[size];
    }

    @Override
    protected void onMeasure(int width, int height) {
        int room = MeasureSpec.getSize(width);
        int wanted = isInList() ? adHeight(room) : size(room).getHeightInPixels(getContext());
        super.onMeasure(
                MeasureSpec.makeMeasureSpec(room, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(resolveSize(wanted, height), MeasureSpec.EXACTLY));
    }

    /**
     * Returns the height of the ad in a list, and before it has loaded that of the last one. Without
     * any it is a pixel, because a view without a size counts as out of sight and gets no ad.
     */
    private int adHeight(int width) {
        if (isLoaded) {
            ad.measure(
                    MeasureSpec.makeMeasureSpec(width, MeasureSpec.AT_MOST),
                    MeasureSpec.makeMeasureSpec(0, MeasureSpec.UNSPECIFIED));
            lastHeight = ad.getMeasuredHeight();
        }
        return Math.max(lastHeight, 1);
    }

    /** A window that the person pulls to another size has many widths, and only the last counts. */
    @Override
    protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
        removeCallbacks(tell);
        if (width != 0 && (lacks || width != told)) {
            postDelayed(tell, told == 0 ? 0 : SETTLED);
        }
    }

    /** The window of an app that goes into the background hides its slots too, which changes nothing. */
    @Override
    public void onVisibilityAggregated(boolean isVisible) {
        super.onVisibilityAggregated(isVisible);
        left = isVisible ? 0 : System.nanoTime();
        if (isVisible) {
            goOn();
        } else if (getWindowVisibility() == VISIBLE) {
            shut();
        }
    }

    /** Lets go of an ad that would stay above the app. */
    private void shut() {
        if (ad != null && canOpen) {
            empty();
        }
    }

    /** Lets go of the ad until the slot shows again. */
    void empty() {
        clear();
        lacks = true;
    }

    boolean isInList() {
        return highest != 0;
    }

    boolean hasAd() {
        return ad != null;
    }

    long left() {
        return left;
    }

    private void goOn() {
        if (lacks && isShown()) {
            tell();
        }
    }

    /** Whether an ad can show here now, or in a list as soon as somebody scrolls. */
    boolean isUsable() {
        return getWidth() != 0
                && !isCovered
                && (isInList() ? isAttachedToWindow() : isShown())
                && getWindowVisibility() == VISIBLE;
    }

    private void tell() {
        lacks = !isUsable();
        if (lacks) {
            return;
        }
        removeCallbacks(tell);
        told = getWidth();
        ads.tell(PLACED, place, "");
    }

    /** Returns why no ad may show here, or null. */
    private String trouble() {
        AdSize fixed = SIZES[size];
        if (fixed != null && getWidth() + 1 < fixed.getWidthInPixels(getContext())) {
            return "a banner of " + fixed.getWidth() + " pixels does not fit there";
        }
        if (edge == null) {
            return null;
        }
        Rect screen = new Rect();
        getWindowVisibleDisplayFrame(screen);
        int[] at = new int[2];
        getLocationOnScreen(at);
        boolean touches =
                edge.equals("top") ? at[1] <= screen.top : at[1] + getHeight() >= screen.bottom;
        return touches ? null : "a collapsible banner has to touch the " + edge + " of the screen";
    }

    /** Loads an ad, now or once one can show. Returns why it does neither, or null. */
    String load(int next, String unit) {
        clear();
        lacks = !isUsable();
        if (lacks) {
            return null;
        }
        String trouble = trouble();
        if (trouble != null) {
            return trouble;
        }
        BannerAdRequest.Builder request = new BannerAdRequest.Builder(unit, size(getWidth()));
        if (edge != null) {
            Bundle extras = new Bundle();
            extras.putString("collapsible", edge);
            request.setGoogleExtrasBundle(extras);
        }
        AdView view = new AdView(getContext());
        ad = view;
        number = next;
        canOpen = edge != null;
        addView(
                view,
                new LayoutParams(
                        LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT, Gravity.CENTER));
        view.loadAd(
                request.build(),
                new AdLoadCallback<BannerAd>() {
                    @Override
                    public void onAdLoaded(BannerAd loaded) {
                        FullScreen.THREAD.post(
                                () -> {
                                    String trouble = ad == view ? trouble() : null;
                                    if (ad != view) {
                                        loaded.destroy();
                                    } else if (trouble != null) {
                                        clear();
                                        ads.tell(FullScreen.NOT_LOADED, next, trouble);
                                    } else {
                                        edge = null;
                                        isLoaded = true;
                                        requestLayout();
                                        ads.tell(FullScreen.LOADED, next, "");
                                    }
                                });
                    }

                    @Override
                    public void onAdFailedToLoad(LoadAdError error) {
                        FullScreen.THREAD.post(
                                () -> {
                                    if (ad == view) {
                                        clear();
                                        ads.tell(FullScreen.NOT_LOADED, next, error.getMessage());
                                    }
                                });
                    }
                });
        return null;
    }

    /** Hides the ad below an app open ad, or shows it again. */
    void cover(boolean isCovered) {
        this.isCovered = isCovered;
        if (isCovered) {
            shut();
        } else {
            goOn();
        }
        if (ad != null) {
            ad.setVisibility(isCovered ? INVISIBLE : VISIBLE);
        }
    }

    void drop(int old) {
        if (number == old) {
            clear();
        }
    }

    void end() {
        removeCallbacks(tell);
        clear();
    }

    private void clear() {
        if (ad != null) {
            removeView(ad);
            ad.destroy();
            ad = null;
            isLoaded = false;
        }
    }
}

package dev.smudge.ads;

import android.app.Activity;
import android.view.Gravity;
import android.view.View;
import android.widget.FrameLayout;

/**
 * Holds one ad that stands in the layout. It is as high as the ad will be from the start, so
 * nothing around it moves when the ad comes or goes. One in a list has its height from its ad, and
 * keeps that.
 */
abstract class Slot extends FrameLayout {
    /** Says that the slot has a width that it did not have before. */
    private static final int PLACED = 9;

    /** How long a width has to last after the first one, in milliseconds. */
    private static final long SETTLED = 500;

    private final FullScreen ads;
    private final int place;

    /** Whether it stands in a list. */
    final boolean isInList;

    private final Runnable tell = this::tell;

    /** The width that Rust knows of, or zero. */
    private int told;

    /** The ad that loads or shows, and its number, or null. */
    private View ad;

    private int number;

    /** Whether the ad has loaded, and how high the last one was. */
    private boolean isLoaded;

    private int lastHeight;

    /** When the slot went out of sight, or zero while it shows. */
    private long left = System.nanoTime();

    /** Whether the slot needs an ad as soon as one can show in it. */
    private boolean lacks;

    /** Whether an app open ad lies over the slot. */
    private boolean isCovered;

    Slot(Activity activity, FullScreen ads, int place, boolean isInList) {
        super(activity);
        this.ads = ads;
        this.place = place;
        this.isInList = isInList;
    }

    /** Asks for an ad and returns the view that it will show in. */
    abstract View ask(int next, String unit);

    /** Returns why no ad may show here, or null. */
    abstract String trouble();

    abstract void destroy(View ad);

    /** Returns how high an ad outside of a list will be. */
    int height(int width) {
        return 0;
    }

    /** Whether the ad is always as wide as the slot. */
    boolean fills() {
        return false;
    }

    /** Whether the ad can open a window above the app, which stays when the slot does not show. */
    boolean canOpen() {
        return false;
    }

    @Override
    protected void onMeasure(int width, int height) {
        int room = MeasureSpec.getSize(width);
        int wanted = isInList ? adHeight(room) : height(room);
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
                    MeasureSpec.makeMeasureSpec(
                            width, fills() ? MeasureSpec.EXACTLY : MeasureSpec.AT_MOST),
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
        if (ad != null && canOpen()) {
            empty();
        }
    }

    /** Lets go of the ad until the slot shows again. */
    void empty() {
        clear();
        lacks = true;
    }

    boolean has(View view) {
        return ad == view;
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
                && (isInList ? isAttachedToWindow() : isShown())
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
        ad = ask(next, unit);
        number = next;
        int width = fills() ? LayoutParams.MATCH_PARENT : LayoutParams.WRAP_CONTENT;
        addView(ad, new LayoutParams(width, LayoutParams.WRAP_CONTENT, Gravity.CENTER));
        return null;
    }

    /** The ad has come and shows. */
    void came(int next) {
        isLoaded = true;
        requestLayout();
        ads.tell(FullScreen.LOADED, next, "");
    }

    /** Lets go of the ad that was asked for last, and says why. */
    void refuse(int next, String reason) {
        clear();
        ads.tell(FullScreen.NOT_LOADED, next, reason);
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
            destroy(ad);
            ad = null;
            isLoaded = false;
        }
    }
}

package com.google.android.libraries.ads.mobile.sdk.banner;

import android.content.Context;

public final class AdSize {
    public static final AdSize BANNER = new AdSize(320, 50);
    public static final AdSize LARGE_BANNER = new AdSize(320, 100);
    public static final AdSize MEDIUM_RECTANGLE = new AdSize(300, 250);
    public static final AdSize FULL_BANNER = new AdSize(468, 60);
    public static final AdSize LEADERBOARD = new AdSize(728, 90);

    private final int width;
    private final int height;

    private AdSize(int width, int height) {
        this.width = width;
        this.height = height;
    }

    public static AdSize getLargeAnchoredAdaptiveBannerAdSize(Context context, int width) {
        return new AdSize(width, width / 5);
    }

    public static AdSize getInlineAdaptiveBannerAdSize(int width, int maxHeight) {
        return new AdSize(width, -maxHeight);
    }

    public int getWidth() {
        return width;
    }

    public int getWidthInPixels(Context context) {
        return 2 * width;
    }

    public int getHeightInPixels(Context context) {
        return 2 * height;
    }

    @Override
    public String toString() {
        return width + "x" + height;
    }
}

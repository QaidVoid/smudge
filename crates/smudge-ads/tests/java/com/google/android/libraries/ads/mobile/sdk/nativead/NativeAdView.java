package com.google.android.libraries.ads.mobile.sdk.nativead;

import android.content.Context;
import android.view.View;
import android.widget.FrameLayout;
import java.util.HashMap;
import java.util.Map;

/** Notes what the app does with it. */
public final class NativeAdView extends FrameLayout {
    /** The view of each part of the ad, by its name. */
    public final Map<String, View> parts = new HashMap<>();

    public NativeAd shown;
    public int destroyed;

    /** How high the ad is that came. */
    public int high;

    public NativeAdView(Context context) {
        super(context);
    }

    public void setHeadlineView(View view) {
        parts.put("headline", view);
    }

    public void setBodyView(View view) {
        parts.put("body", view);
    }

    public void setCallToActionView(View view) {
        parts.put("button", view);
    }

    public void setAdvertiserView(View view) {
        parts.put("advertiser", view);
    }

    public void setIconView(View view) {
        parts.put("icon", view);
    }

    public void registerNativeAd(NativeAd ad, MediaView media) {
        shown = ad;
        parts.put("media", media);
    }

    @Override
    protected void onMeasure(int width, int height) {
        super.onMeasure(width, resolveSize(high, height));
    }

    public void destroy() {
        destroyed++;
    }
}

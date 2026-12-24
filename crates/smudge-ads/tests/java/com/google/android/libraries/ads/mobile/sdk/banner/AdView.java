package com.google.android.libraries.ads.mobile.sdk.banner;

import android.content.Context;
import android.widget.FrameLayout;
import com.google.android.libraries.ads.mobile.sdk.common.AdLoadCallback;

/** Notes what the app does with it. */
public final class AdView extends FrameLayout {
    public BannerAdRequest asked;
    public AdLoadCallback<BannerAd> loading;
    public int destroyed;

    /** How high the ad is that came. */
    public int high;

    public AdView(Context context) {
        super(context);
    }

    public void loadAd(BannerAdRequest request, AdLoadCallback<BannerAd> callback) {
        asked = request;
        loading = callback;
    }

    @Override
    protected void onMeasure(int width, int height) {
        super.onMeasure(width, resolveSize(high, height));
    }

    public void destroy() {
        destroyed++;
    }
}

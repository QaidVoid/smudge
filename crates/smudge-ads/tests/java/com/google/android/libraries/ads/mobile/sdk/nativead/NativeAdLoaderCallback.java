package com.google.android.libraries.ads.mobile.sdk.nativead;

import com.google.android.libraries.ads.mobile.sdk.common.LoadAdError;

public interface NativeAdLoaderCallback {
    default void onNativeAdLoaded(NativeAd ad) {}

    default void onAdFailedToLoad(LoadAdError error) {}
}

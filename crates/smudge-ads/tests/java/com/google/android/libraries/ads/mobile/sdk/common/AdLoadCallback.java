package com.google.android.libraries.ads.mobile.sdk.common;

public interface AdLoadCallback<A> {
    default void onAdLoaded(A ad) {}

    default void onAdFailedToLoad(LoadAdError error) {}
}

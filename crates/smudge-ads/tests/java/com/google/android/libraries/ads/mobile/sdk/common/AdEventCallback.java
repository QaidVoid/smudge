package com.google.android.libraries.ads.mobile.sdk.common;

public interface AdEventCallback {
    default void onAdShowedFullScreenContent() {}

    default void onAdDismissedFullScreenContent() {}

    default void onAdFailedToShowFullScreenContent(FullScreenContentError error) {}
}

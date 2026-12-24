package com.google.android.libraries.ads.mobile.sdk.nativead;

/** Leaves every answer to the test. */
public interface NativeAdLoader {
    final class Last {
        public static String asked;
        public static NativeAdLoaderCallback loading;

        private Last() {}
    }

    static void load(NativeAdRequest request, NativeAdLoaderCallback callback) {
        Last.asked = request.text;
        Last.loading = callback;
    }
}

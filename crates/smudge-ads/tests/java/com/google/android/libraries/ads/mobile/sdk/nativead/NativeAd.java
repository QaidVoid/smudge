package com.google.android.libraries.ads.mobile.sdk.nativead;

import com.google.android.libraries.ads.mobile.sdk.common.Ad;
import com.google.android.libraries.ads.mobile.sdk.common.Image;

public interface NativeAd extends Ad {
    String getHeadline();

    String getBody();

    String getCallToAction();

    String getAdvertiser();

    Image getIcon();

    MediaContent getMediaContent();

    enum NativeAdType {
        NATIVE,
    }

    enum NativeMediaAspectRatio {
        LANDSCAPE,
    }
}

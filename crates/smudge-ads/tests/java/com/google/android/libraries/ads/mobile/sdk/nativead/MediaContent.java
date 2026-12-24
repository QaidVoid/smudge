package com.google.android.libraries.ads.mobile.sdk.nativead;

import android.graphics.drawable.Drawable;

public interface MediaContent {
    float getAspectRatio();

    boolean getHasVideoContent();

    Drawable getMainImage();
}

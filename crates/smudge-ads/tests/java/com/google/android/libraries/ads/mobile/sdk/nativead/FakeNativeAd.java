package com.google.android.libraries.ads.mobile.sdk.nativead;

import android.graphics.drawable.Drawable;
import android.graphics.drawable.GradientDrawable;
import com.google.android.libraries.ads.mobile.sdk.common.Image;

/** An ad with every part, unless the test takes some away. */
public final class FakeNativeAd implements NativeAd, MediaContent {
    public String body = "body";
    public String button = "button";
    public Image icon = new Image();
    public Drawable picture = new GradientDrawable();
    public boolean hasVideo;
    public float shape = 2;
    public int destroyed;

    @Override
    public String getHeadline() {
        return "headline";
    }

    @Override
    public String getBody() {
        return body;
    }

    @Override
    public String getCallToAction() {
        return button;
    }

    @Override
    public String getAdvertiser() {
        return "advertiser";
    }

    @Override
    public Image getIcon() {
        return icon;
    }

    @Override
    public MediaContent getMediaContent() {
        return this;
    }

    @Override
    public float getAspectRatio() {
        return shape;
    }

    @Override
    public boolean getHasVideoContent() {
        return hasVideo;
    }

    @Override
    public Drawable getMainImage() {
        return picture;
    }

    @Override
    public void destroy() {
        destroyed++;
    }
}

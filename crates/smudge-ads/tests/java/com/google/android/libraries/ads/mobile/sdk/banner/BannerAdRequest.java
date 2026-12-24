package com.google.android.libraries.ads.mobile.sdk.banner;

import android.os.Bundle;

public final class BannerAdRequest {
    /** The unit, the size, and the edge if the ad may collapse. */
    public final String text;

    private BannerAdRequest(String text) {
        this.text = text;
    }

    public static final class Builder {
        private String text;

        public Builder(String unit, AdSize size) {
            text = unit + " " + size;
        }

        public Builder setGoogleExtrasBundle(Bundle extras) {
            text += " " + extras.getString("collapsible");
            return this;
        }

        public BannerAdRequest build() {
            return new BannerAdRequest(text);
        }
    }
}

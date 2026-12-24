package com.google.android.libraries.ads.mobile.sdk.nativead;

import com.google.android.libraries.ads.mobile.sdk.common.AdChoicesPlacement;
import java.util.List;

public final class NativeAdRequest {
    /** The unit and the corner of the mark. */
    final String text;

    private NativeAdRequest(String text) {
        this.text = text;
    }

    public static final class Builder {
        private String text;

        public Builder(String unit, List<? extends NativeAd.NativeAdType> types) {
            text = unit;
        }

        public Builder setAdChoicesPlacement(AdChoicesPlacement corner) {
            text += " " + corner;
            return this;
        }

        public Builder setMediaAspectRatio(NativeAd.NativeMediaAspectRatio shape) {
            return this;
        }

        public NativeAdRequest build() {
            return new NativeAdRequest(text);
        }
    }
}

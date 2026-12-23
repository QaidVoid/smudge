package com.google.android.libraries.ads.mobile.sdk.common;

public final class AdRequest {
    public final String unit;

    private AdRequest(String unit) {
        this.unit = unit;
    }

    public static final class Builder {
        private final String unit;

        public Builder(String unit) {
            this.unit = unit;
        }

        public AdRequest build() {
            return new AdRequest(unit);
        }
    }
}

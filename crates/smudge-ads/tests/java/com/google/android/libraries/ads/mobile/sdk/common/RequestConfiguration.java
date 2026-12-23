package com.google.android.libraries.ads.mobile.sdk.common;

public class RequestConfiguration {
    public enum MaxAdContentRating {
        MAX_AD_CONTENT_RATING_UNSPECIFIED,
        MAX_AD_CONTENT_RATING_G,
        MAX_AD_CONTENT_RATING_PG,
        MAX_AD_CONTENT_RATING_T,
        MAX_AD_CONTENT_RATING_MA
    }

    public static class Builder {
        public Builder setAgeRestrictedTreatment(AgeRestrictedTreatment age) {
            return this;
        }

        public Builder setMaxAdContentRating(MaxAdContentRating rating) {
            return this;
        }

        public Builder setTestDeviceIds(java.util.List<String> devices) {
            return this;
        }

        public RequestConfiguration build() {
            return new RequestConfiguration();
        }
    }
}

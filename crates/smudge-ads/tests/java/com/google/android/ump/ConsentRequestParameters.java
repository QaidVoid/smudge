package com.google.android.ump;

public class ConsentRequestParameters {
    public static class Builder {
        public Builder setConsentDebugSettings(ConsentDebugSettings settings) {
            return this;
        }

        public ConsentRequestParameters build() {
            return new ConsentRequestParameters();
        }
    }
}

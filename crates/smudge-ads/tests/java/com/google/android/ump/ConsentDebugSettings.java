package com.google.android.ump;

public class ConsentDebugSettings {
    public @interface DebugGeography {
        int DEBUG_GEOGRAPHY_EEA = 1;
    }

    public static class Builder {
        public Builder(android.content.Context context) {}

        public Builder addTestDeviceHashedId(String device) {
            return this;
        }

        public Builder setDebugGeography(int geography) {
            return this;
        }

        public ConsentDebugSettings build() {
            return new ConsentDebugSettings();
        }
    }
}

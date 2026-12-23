package com.google.android.libraries.ads.mobile.sdk.initialization;

import com.google.android.libraries.ads.mobile.sdk.common.RequestConfiguration;

public class InitializationConfig {
    public static class Builder {
        public Builder(String app) {
            java.util.Objects.requireNonNull(app);
        }

        public Builder setRequestConfiguration(RequestConfiguration requests) {
            return this;
        }

        public InitializationConfig build() {
            return new InitializationConfig();
        }
    }
}

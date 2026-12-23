package com.google.android.libraries.ads.mobile.sdk;

import com.google.android.libraries.ads.mobile.sdk.common.RequestConfiguration;
import com.google.android.libraries.ads.mobile.sdk.initialization.InitializationConfig;

public final class MobileAds {
    public static volatile int starts;
    public static volatile Error broken;

    public static boolean isInitialized() {
        return starts > 0;
    }

    public static void setRequestConfiguration(RequestConfiguration requests) {}

    public static void initialize(android.content.Context context, InitializationConfig config) {
        if (broken != null) {
            throw broken;
        }
        starts++;
    }
}

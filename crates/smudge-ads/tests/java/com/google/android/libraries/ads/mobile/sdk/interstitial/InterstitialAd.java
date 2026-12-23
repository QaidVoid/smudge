package com.google.android.libraries.ads.mobile.sdk.interstitial;

import android.app.Activity;
import com.google.android.libraries.ads.mobile.sdk.common.Ad;
import com.google.android.libraries.ads.mobile.sdk.common.AdLoadCallback;
import com.google.android.libraries.ads.mobile.sdk.common.AdRequest;
import com.google.android.libraries.ads.mobile.sdk.common.FakeAd;

public interface InterstitialAd extends Ad {
    static void load(AdRequest request, AdLoadCallback<InterstitialAd> callback) {
        FakeAd.load("interstitial", request, callback);
    }

    void setAdEventCallback(InterstitialAdEventCallback callback);

    void show(Activity activity);
}

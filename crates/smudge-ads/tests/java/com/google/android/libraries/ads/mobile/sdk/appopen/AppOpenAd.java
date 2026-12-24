package com.google.android.libraries.ads.mobile.sdk.appopen;

import android.app.Activity;
import com.google.android.libraries.ads.mobile.sdk.common.Ad;
import com.google.android.libraries.ads.mobile.sdk.common.AdLoadCallback;
import com.google.android.libraries.ads.mobile.sdk.common.AdRequest;
import com.google.android.libraries.ads.mobile.sdk.common.FakeAd;

public interface AppOpenAd extends Ad {
    static void load(AdRequest request, AdLoadCallback<AppOpenAd> callback) {
        FakeAd.load("app open", request, callback);
    }

    void setAdEventCallback(AppOpenAdEventCallback callback);

    void show(Activity activity);
}

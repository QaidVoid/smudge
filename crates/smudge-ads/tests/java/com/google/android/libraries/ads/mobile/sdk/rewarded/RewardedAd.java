package com.google.android.libraries.ads.mobile.sdk.rewarded;

import android.app.Activity;
import com.google.android.libraries.ads.mobile.sdk.common.Ad;
import com.google.android.libraries.ads.mobile.sdk.common.AdLoadCallback;
import com.google.android.libraries.ads.mobile.sdk.common.AdRequest;
import com.google.android.libraries.ads.mobile.sdk.common.FakeAd;

public interface RewardedAd extends Ad {
    static void load(AdRequest request, AdLoadCallback<RewardedAd> callback) {
        FakeAd.load("rewarded", request, callback);
    }

    void setAdEventCallback(RewardedAdEventCallback callback);

    void setServerSideVerificationOptions(ServerSideVerificationOptions options);

    void show(Activity activity, OnUserEarnedRewardListener listener);
}

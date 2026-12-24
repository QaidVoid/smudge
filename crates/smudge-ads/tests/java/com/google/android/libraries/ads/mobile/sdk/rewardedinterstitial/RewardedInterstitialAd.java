package com.google.android.libraries.ads.mobile.sdk.rewardedinterstitial;

import android.app.Activity;
import com.google.android.libraries.ads.mobile.sdk.common.Ad;
import com.google.android.libraries.ads.mobile.sdk.common.AdLoadCallback;
import com.google.android.libraries.ads.mobile.sdk.common.AdRequest;
import com.google.android.libraries.ads.mobile.sdk.common.FakeAd;
import com.google.android.libraries.ads.mobile.sdk.rewarded.OnUserEarnedRewardListener;
import com.google.android.libraries.ads.mobile.sdk.rewarded.ServerSideVerificationOptions;

public interface RewardedInterstitialAd extends Ad {
    static void load(AdRequest request, AdLoadCallback<RewardedInterstitialAd> callback) {
        FakeAd.load("rewarded interstitial", request, callback);
    }

    void setAdEventCallback(RewardedInterstitialAdEventCallback callback);

    void setServerSideVerificationOptions(ServerSideVerificationOptions options);

    void show(Activity activity, OnUserEarnedRewardListener listener);
}

package com.google.android.libraries.ads.mobile.sdk.common;

import android.app.Activity;
import com.google.android.libraries.ads.mobile.sdk.appopen.AppOpenAd;
import com.google.android.libraries.ads.mobile.sdk.appopen.AppOpenAdEventCallback;
import com.google.android.libraries.ads.mobile.sdk.interstitial.InterstitialAd;
import com.google.android.libraries.ads.mobile.sdk.interstitial.InterstitialAdEventCallback;
import com.google.android.libraries.ads.mobile.sdk.rewarded.OnUserEarnedRewardListener;
import com.google.android.libraries.ads.mobile.sdk.rewarded.RewardedAd;
import com.google.android.libraries.ads.mobile.sdk.rewarded.RewardedAdEventCallback;
import com.google.android.libraries.ads.mobile.sdk.rewarded.ServerSideVerificationOptions;
import com.google.android.libraries.ads.mobile.sdk.rewardedinterstitial.RewardedInterstitialAd;
import com.google.android.libraries.ads.mobile.sdk.rewardedinterstitial.RewardedInterstitialAdEventCallback;
import java.util.ArrayList;
import java.util.List;

/** An ad of every format, which notes what the app does with it. */
public final class FakeAd implements InterstitialAd, RewardedAd, RewardedInterstitialAd, AppOpenAd {
    /** The units that the app asked for, with the format in front. */
    public static final List<String> ASKED = new ArrayList<>();

    /** Hears what becomes of the last load. */
    public static AdLoadCallback<FakeAd> loading;

    /** What the library throws at each load, or null. */
    public static LinkageError broken;

    public Activity shownOn;
    public AdEventCallback watcher;
    public OnUserEarnedRewardListener rewarded;
    public boolean destroyed;

    /** What the server hears if the ad shows now, and what it hears of the one that shows. */
    public ServerSideVerificationOptions options;

    public String told;

    @SuppressWarnings("unchecked")
    public static void load(String format, AdRequest request, AdLoadCallback<?> callback) {
        if (broken != null) {
            throw broken;
        }
        ASKED.add(format + " " + request.unit);
        loading = (AdLoadCallback<FakeAd>) callback;
    }

    @Override
    public void setAdEventCallback(InterstitialAdEventCallback callback) {
        watcher = callback;
    }

    @Override
    public void setAdEventCallback(AppOpenAdEventCallback callback) {
        watcher = callback;
    }

    @Override
    public void setAdEventCallback(RewardedAdEventCallback callback) {
        watcher = callback;
    }

    @Override
    public void setAdEventCallback(RewardedInterstitialAdEventCallback callback) {
        watcher = callback;
    }

    @Override
    public void setServerSideVerificationOptions(ServerSideVerificationOptions next) {
        options = next;
    }

    @Override
    public void show(Activity activity) {
        shownOn = activity;
    }

    @Override
    public void show(Activity activity, OnUserEarnedRewardListener listener) {
        shownOn = activity;
        rewarded = listener;
        told = String.valueOf(options);
    }

    @Override
    public void destroy() {
        destroyed = true;
    }
}

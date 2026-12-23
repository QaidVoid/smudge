package com.google.android.ump;

import android.app.Activity;
import android.content.Context;

/** Keeps what the app asked for, until the test answers it. */
public final class UserMessagingPlatform implements ConsentInformation {
    public static final UserMessagingPlatform GOOGLE = new UserMessagingPlatform();

    public boolean allowed;
    public OnConsentInfoUpdateSuccessListener updated;
    public OnConsentInfoUpdateFailureListener notUpdated;
    public OnConsentFormLoadSuccessListener loaded;
    public OnConsentFormLoadFailureListener notLoaded;
    public Activity shownOn;
    public ConsentForm.OnConsentFormDismissedListener dismissed;

    public static ConsentInformation getConsentInformation(Context context) {
        return GOOGLE;
    }

    public static void loadConsentForm(
            Context context,
            OnConsentFormLoadSuccessListener success,
            OnConsentFormLoadFailureListener failure) {
        GOOGLE.loaded = success;
        GOOGLE.notLoaded = failure;
    }

    /** Shows the form on the activity from the call, however long the form takes to load. */
    public static void loadAndShowConsentFormIfRequired(
            Activity activity, ConsentForm.OnConsentFormDismissedListener listener) {
        if (GOOGLE.allowed) {
            listener.onConsentFormDismissed(null);
            return;
        }
        loadConsentForm(
                activity,
                form -> form.show(activity, listener),
                listener::onConsentFormDismissed);
    }

    public static void showPrivacyOptionsForm(
            Activity activity, ConsentForm.OnConsentFormDismissedListener listener) {
        GOOGLE.form().show(activity, listener);
    }

    public ConsentForm form() {
        return (activity, listener) -> {
            shownOn = activity;
            dismissed = listener;
        };
    }

    @Override
    public void requestConsentInfoUpdate(
            Activity activity,
            ConsentRequestParameters parameters,
            OnConsentInfoUpdateSuccessListener success,
            OnConsentInfoUpdateFailureListener failure) {
        updated = success;
        notUpdated = failure;
    }

    @Override
    public boolean canRequestAds() {
        return allowed;
    }

    @Override
    public PrivacyOptionsRequirementStatus getPrivacyOptionsRequirementStatus() {
        return PrivacyOptionsRequirementStatus.REQUIRED;
    }

    public interface OnConsentFormLoadSuccessListener {
        void onConsentFormLoadSuccess(ConsentForm form);
    }

    public interface OnConsentFormLoadFailureListener {
        void onConsentFormLoadFailure(FormError error);
    }
}

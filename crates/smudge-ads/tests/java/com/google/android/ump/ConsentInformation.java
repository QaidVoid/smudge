package com.google.android.ump;

public interface ConsentInformation {
    void requestConsentInfoUpdate(
            android.app.Activity activity,
            ConsentRequestParameters parameters,
            OnConsentInfoUpdateSuccessListener success,
            OnConsentInfoUpdateFailureListener failure);

    boolean canRequestAds();

    PrivacyOptionsRequirementStatus getPrivacyOptionsRequirementStatus();

    enum PrivacyOptionsRequirementStatus {
        UNKNOWN,
        NOT_REQUIRED,
        REQUIRED
    }

    interface OnConsentInfoUpdateSuccessListener {
        void onConsentInfoUpdateSuccess();
    }

    interface OnConsentInfoUpdateFailureListener {
        void onConsentInfoUpdateFailure(FormError error);
    }
}

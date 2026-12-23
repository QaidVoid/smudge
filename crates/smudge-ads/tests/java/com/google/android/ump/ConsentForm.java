package com.google.android.ump;

public interface ConsentForm {
    void show(android.app.Activity activity, OnConsentFormDismissedListener listener);

    interface OnConsentFormDismissedListener {
        void onConsentFormDismissed(FormError error);
    }
}

package com.google.android.libraries.ads.mobile.sdk.rewarded;

public final class ServerSideVerificationOptions {
    private final String text;

    public ServerSideVerificationOptions(String person, String text) {
        this.text = person + "|" + text;
    }

    @Override
    public String toString() {
        return text;
    }
}

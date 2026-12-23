package com.google.android.ump;

public class FormError {
    private final String message;

    public FormError(int code, String message) {
        this.message = message;
    }

    public String getMessage() {
        return message;
    }
}

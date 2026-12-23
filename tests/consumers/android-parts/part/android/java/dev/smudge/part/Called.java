package dev.smudge.part;

import android.app.Activity;
import dev.smudge.SmudgeHandler;
import dev.smudge.SmudgeReply;

/** A class that the app calls by its name, which no rule of this crate keeps. */
public final class Called implements SmudgeHandler {
    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {
        reply.ok(message);
    }
}

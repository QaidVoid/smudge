package dev.smudge.echo;

import android.app.Activity;
import dev.smudge.SmudgeHandler;
import dev.smudge.SmudgeReply;

/** A handler that cannot be created, because its constructor is not public. */
public final class Hidden implements SmudgeHandler {
    private Hidden() {}

    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {}
}

package dev.smudge.echo;

import android.app.Activity;
import dev.smudge.SmudgeHandler;
import dev.smudge.SmudgeReply;
import dev.smudge.SmudgeSender;

/** A handler that throws in {@link #onCreate} after it has taken hold of the activity. */
public final class Broken implements SmudgeHandler {
    @Override
    public void onCreate(Activity activity, SmudgeSender sender) {
        Echo.SEEN.add("broken create");
        throw new IllegalStateException("a secret");
    }

    @Override
    public void onResume(Activity activity) {
        Echo.SEEN.add("broken resume");
    }

    @Override
    public void onDestroy(Activity activity) {
        Echo.SEEN.add("broken destroy");
    }

    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {
        reply.ok(message);
    }
}

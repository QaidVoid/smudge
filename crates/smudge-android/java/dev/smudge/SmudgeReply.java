package dev.smudge;

import java.util.Objects;

/**
 * Answers one call of the app. The first answer counts and later ones change nothing, as does an
 * answer after the activity is gone. All methods can be called from any thread.
 */
public final class SmudgeReply {
    private final int call;

    /** The class and the method of the call. */
    private final String name;

    SmudgeReply(int call, String name) {
        this.call = call;
        this.name = name;
    }

    /**
     * The call worked. Do not change {@code message} after this. One of more than 1 MiB makes the
     * call fail instead.
     */
    public void ok(byte[] message) {
        if (Objects.requireNonNull(message, "message").length > Handlers.LARGEST) {
            mistake("answered with more than 1 MiB");
        } else if (Handlers.claim(call)) {
            Handlers.post(() -> SmudgeView.follow(Native.replied(call, message, null)));
        }
    }

    /**
     * The call failed, for the reason in {@code text}. Null, which the message of an exception can
     * be, becomes a text that names the class and the method.
     */
    public void failed(String text) {
        String reason = text != null ? text : name + " failed without a reason";
        if (Handlers.claim(call)) {
            Handlers.post(() -> SmudgeView.follow(Native.replied(call, null, reason)));
        }
    }

    /** Fails the call because of a mistake in the handler, and says so in the log. */
    void mistake(String what) {
        if (Handlers.claim(call)) {
            String reason = name + " " + what;
            Handlers.say(reason);
            Handlers.post(() -> SmudgeView.follow(Native.replied(call, null, reason)));
        }
    }

    /**
     * A handler that let go of this without an answer can never give one. After its activity is
     * gone it owes none.
     */
    @Override
    @SuppressWarnings({"deprecation", "removal"})
    protected void finalize() {
        mistake("never answered");
    }
}

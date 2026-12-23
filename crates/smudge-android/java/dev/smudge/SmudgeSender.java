package dev.smudge;

import java.util.Objects;

/** Sends to the app without a call. All methods can be called from any thread. */
public final class SmudgeSender {
    private final int handler;

    /** The class of the handler. */
    private final String name;

    SmudgeSender(int handler, String name) {
        this.handler = handler;
        this.name = name;
    }

    /**
     * Sends a message to the user interface, which wakes for it. Do not change {@code message} after
     * this. One of more than 1 MiB is not sent, and the log says so.
     */
    public void event(byte[] message) {
        if (Objects.requireNonNull(message, "message").length > Handlers.LARGEST) {
            Handlers.say(name + " sent an event of more than 1 MiB");
            return;
        }
        Handlers.post(() -> SmudgeView.follow(Native.event(handler, message)));
    }

    /**
     * Gives a message to the thread of the app that receives {@code topic}, without waking the user
     * interface. The array can be used again after this. A message of more than 1 MiB counts as a
     * lost one, and the log says so. While nobody receives the topic, this does nothing.
     */
    public void publish(String topic, byte[] message) {
        Objects.requireNonNull(topic, "topic");
        boolean fits = Objects.requireNonNull(message, "message").length <= Handlers.LARGEST;
        if (!fits) {
            Handlers.say(name + " published more than 1 MiB under " + topic);
        }
        Native.publish(handler, topic, fits ? message : null);
    }
}

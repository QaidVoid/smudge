package dev.smudge;

import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.TimeUnit;
import java.util.function.Consumer;

public final class SmudgeSender {
    private final LinkedBlockingQueue<byte[]> events = new LinkedBlockingQueue<>();

    /** Sees each event in the moment it is sent. */
    Consumer<byte[]> watcher = message -> {};

    public void event(byte[] message) {
        watcher.accept(message);
        events.add(message);
    }

    /** Whether an event is there already. */
    boolean hasNext() {
        return !events.isEmpty();
    }

    /** The oldest event, or null when none comes. */
    byte[] next() throws InterruptedException {
        return events.poll(500, TimeUnit.MILLISECONDS);
    }
}

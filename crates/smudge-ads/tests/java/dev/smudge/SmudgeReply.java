package dev.smudge;

import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.TimeUnit;

public final class SmudgeReply {
    private final ArrayBlockingQueue<String> answers = new ArrayBlockingQueue<>(1);

    public void ok(byte[] message) {
        StringBuilder text = new StringBuilder("ok");
        for (int at = 0; at < Math.min(2, message.length); at++) {
            text.append(' ').append(message[at]);
        }
        if (message.length > 2) {
            text.append(' ').append(new String(message, 2, message.length - 2));
        }
        answers.offer(text.toString());
    }

    public void failed(String text) {
        answers.offer("failed " + text);
    }

    /** The answer that is there now, or null. */
    String now() {
        return answers.poll();
    }

    /** The answer from another thread. */
    String later() throws InterruptedException {
        return answers.poll(10, TimeUnit.SECONDS);
    }
}

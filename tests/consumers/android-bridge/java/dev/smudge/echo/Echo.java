package dev.smudge.echo;

import android.app.Activity;
import android.os.SystemClock;
import dev.smudge.SmudgeHandler;
import dev.smudge.SmudgeReply;
import dev.smudge.SmudgeSender;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.function.Supplier;

/** Answers the app in every way there is, and notes what it is told. */
public final class Echo implements SmudgeHandler {
    /** What happened, oldest first. */
    public static final List<String> SEEN = Collections.synchronizedList(new ArrayList<>());

    /** Says what the accessibility tree answers while a handler of the app runs. */
    public static Supplier<String> screen = () -> "nobody looks";

    /** When the class was used first. */
    public static final long FIRST_USE = SystemClock.uptimeMillis();

    /** How large each published picture is. */
    private static final int PICTURE = 300_000;

    private static final int TOO_LONG = 1_048_577;

    private static SmudgeSender app;
    private static SmudgeReply held;

    /** Adds {@code "new"} to {@link #SEEN}, which shows how many objects the app makes. */
    public Echo() {
        SEEN.add("new");
    }

    /** Tells the app to do something. */
    public static void tell(String command) {
        app.event(command.getBytes(StandardCharsets.UTF_8));
    }

    /** Answers the call that was held back. */
    public static void answerLate() {
        held.ok(new byte[0]);
        held = null;
    }

    /** The app calls this from a handler, without waiting for its own call to end. */
    public static String askForTheScreen() {
        return screen.get();
    }

    @Override
    public void onCreate(Activity activity, SmudgeSender sender) {
        app = sender;
        SEEN.add("create");
    }

    @Override
    public void onResume(Activity activity) {
        SEEN.add("resume");
    }

    @Override
    public void onPause(Activity activity) {
        SEEN.add("pause");
    }

    @Override
    public void onDestroy(Activity activity) {
        SEEN.add("destroy");
    }

    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {
        switch (method) {
            case "report":
                SEEN.add("report " + new String(message, StandardCharsets.UTF_8));
                reply.ok(message);
                break;
            case "echo":
                reply.ok(message);
                break;
            case "later":
                new Thread(() -> reply.ok(message)).start();
                break;
            case "order":
                Thread first = new Thread(() -> tell("cancelled"));
                first.start();
                try {
                    first.join();
                } catch (InterruptedException error) {
                    return;
                }
                reply.ok(message);
                break;
            case "throw":
                throw new IllegalStateException("a secret");
            case "hold":
                held = reply;
                break;
            case "forget":
                break;
            case "twice":
                reply.ok(message);
                reply.ok(new byte[TOO_LONG]);
                break;
            case "silent":
                reply.failed(null);
                break;
            case "nulls":
                reply.ok(new byte[refusals(reply)]);
                break;
            case "flood":
                int pictures = Integer.parseInt(new String(message, StandardCharsets.UTF_8));
                new Thread(() -> flood(pictures)).start();
                reply.ok(message);
                break;
            default:
                reply.failed("no method " + method);
        }
    }

    /** Hands null to everything that sends, and returns how much of it was refused. */
    private static int refusals(SmudgeReply reply) {
        Runnable[] sends = {
            () -> app.publish(null, new byte[0]),
            () -> app.publish("pictures", null),
            () -> app.event(null),
            () -> reply.ok(null),
        };
        int refused = 0;
        for (Runnable send : sends) {
            try {
                send.run();
            } catch (NullPointerException error) {
                refused++;
            }
        }
        return refused;
    }

    /** Publishes 60 pictures each second. */
    private static void flood(int pictures) {
        byte[] picture = new byte[PICTURE];
        long start = SystemClock.uptimeMillis();
        for (int count = 1; count <= pictures; count++) {
            app.publish("pictures", picture);
            SystemClock.sleep(Math.max(0, start + count * 1000L / 60 - SystemClock.uptimeMillis()));
        }
    }
}

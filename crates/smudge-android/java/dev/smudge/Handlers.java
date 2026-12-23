package dev.smudge;

import android.app.Activity;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.util.SparseArray;
import android.view.View;
import java.lang.reflect.InvocationTargetException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.util.ArrayDeque;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.List;
import java.util.Set;
import java.util.TreeSet;

/**
 * The handlers that the app has named, and the one activity they work with.
 *
 * <p>Everything but {@link #claim}, {@link #post} and {@link #say} runs on the UI thread. What
 * handlers send waits in one queue until no native call runs, which also keeps its order.
 */
final class Handlers {
    static final int HANDLER = 1;
    static final int CALL = 2;
    static final int REFUSED = 3;
    static final int CLOSE = 4;
    static final int VIEW = 5;
    static final int END_VIEW = 6;
    static final int MEASURE = 7;

    static final int LARGEST = 1048576;

    /** How much is carried out before the thread gets to do something else. */
    private static final int BATCH = 64;

    private static final Handler THREAD = new Handler(Looper.getMainLooper());

    /** By the numbers that Rust gave, which rise. */
    private static final SparseArray<Held> HELD = new SparseArray<>();

    /** The calls that have no answer yet. Whoever takes one out answers it. */
    private static final TreeSet<Integer> ASKED = new TreeSet<>();

    /** What handlers sent and the app has not heard. */
    private static final ArrayDeque<Runnable> SENT = new ArrayDeque<>();

    /** Whether {@link #hand} is to run. */
    private static boolean handing;

    /** The mistakes that the log has. */
    private static final Set<String> SAID = new HashSet<>();

    /** The activity that shows the app. */
    private static Activity activity;

    /** Whether that activity has the person's attention. */
    private static boolean resumed;

    /** Whether {@link #carryOut(int)} runs. */
    private static boolean running;

    private Handlers() {}

    /** Gives all handlers another activity. */
    static void attach(Activity next, boolean isResumed) {
        if (next == activity) {
            return;
        }
        detach();
        activity = next;
        resumed = isResumed;
        for (int place = 0; place < HELD.size(); place++) {
            HELD.valueAt(place).begin();
        }
    }

    /**
     * Takes the activity from all handlers, after the calls that the app has made. Those without an
     * answer are cancelled behind the answers that wait.
     */
    static void detach() {
        if (activity == null) {
            return;
        }
        carryOut(Integer.MAX_VALUE);
        Hosted.leave();
        for (int place = 0; place < HELD.size(); place++) {
            HELD.valueAt(place).end();
        }
        activity = null;
        resumed = false;
        List<Integer> open;
        synchronized (ASKED) {
            open = new ArrayList<>(ASKED);
        }
        for (int call : open) {
            if (claim(call)) {
                cancel(call);
            }
        }
    }

    /** Returns whether {@code one} is the activity that shows the app. */
    static boolean isWith(Activity one) {
        return one == activity;
    }

    /** Follows whether the activity has the person's attention. */
    static void resume(boolean isResumed) {
        resumed = isResumed;
        for (int place = 0; place < HELD.size(); place++) {
            HELD.valueAt(place).resume(isResumed);
        }
    }

    /** Carries out what the app asked for during the last native call. */
    static void run() {
        if (!running && !carryOut(BATCH)) {
            SmudgeView.turnSoon();
        }
    }

    /** Carries out up to {@code most} wishes, and returns whether none is left. */
    private static boolean carryOut(int most) {
        running = true;
        try {
            for (int count = 0; count < most; count++) {
                ByteBuffer wish = Native.bridge().order(ByteOrder.nativeOrder());
                if (!wish.hasRemaining()) {
                    return true;
                }
                carryOut(wish);
            }
            return false;
        } finally {
            running = false;
        }
    }

    private static void carryOut(ByteBuffer wish) {
        int kind = wish.getInt();
        int number = wish.getInt();
        int call = wish.getInt();
        byte[] name = new byte[wish.getInt()];
        wish.get(name);
        String text = new String(name, StandardCharsets.UTF_8);
        if (kind == HANDLER) {
            Held held = new Held(number, text);
            HELD.put(number, held);
            if (activity != null) {
                held.begin();
            }
            return;
        }
        if (kind == VIEW) {
            Hosted.add(call, number, text);
            return;
        }
        if (kind == END_VIEW) {
            Hosted.end(call);
            return;
        }
        if (kind == MEASURE) {
            Hosted.ask(call, number);
            return;
        }
        if (kind == CLOSE) {
            Hosted.clear();
            for (int place = 0; activity != null && place < HELD.size(); place++) {
                HELD.valueAt(place).end();
            }
            HELD.clear();
            synchronized (ASKED) {
                ASKED.clear();
            }
            return;
        }
        if (kind == REFUSED) {
            say(text);
            post(() -> SmudgeView.follow(Native.replied(call, null, text)));
            return;
        }
        Held held = HELD.get(number);
        if (held == null || activity == null) {
            cancel(call);
            return;
        }
        synchronized (ASKED) {
            ASKED.add(call);
        }
        SmudgeReply reply = new SmudgeReply(call, held.name + ", asked for " + text + ",");
        if (held.broken != null) {
            reply.mistake("cannot be called: " + held.broken);
        } else {
            byte[] message = new byte[wish.remaining()];
            wish.get(message);
            try {
                held.handler.onCall(activity, text, message, reply);
            } catch (Exception | LinkageError error) {
                reply.mistake(threw(error));
            }
        }
    }

    /** Returns the view that a handler makes, or null when there is none for this activity. */
    static View makeView(int number, String name) {
        Held held = HELD.get(number);
        if (held == null || activity == null) {
            return null;
        }
        String asked = held.name + ", asked for the view " + name + ", ";
        if (held.broken != null) {
            say(asked + "cannot be called: " + held.broken);
            return null;
        }
        try {
            View view = held.handler.onCreateView(activity, name);
            if (view != null && view.getParent() == null) {
                return view;
            }
            say(asked + (view == null ? "made none" : "returned one that is in use"));
        } catch (Exception | LinkageError error) {
            say(asked + threw(error));
        }
        return null;
    }

    /** Says what a view of a handler threw, without its text, which could hold anything. */
    static void failed(int number, String name, Exception error) {
        complain(number, name, "leaves the app, " + threw(error));
    }

    /** Says what is wrong with a view of a handler. */
    static void complain(int number, String name, String mistake) {
        Held held = HELD.get(number);
        if (held != null) {
            say(held.name + ", whose view " + name + " " + mistake);
        }
    }

    static void endView(int number, String name, View view) {
        Held held = HELD.get(number);
        if (held == null) {
            return;
        }
        String mistake =
                held.tell("onDestroyView", () -> held.handler.onDestroyView(activity, name, view));
        if (mistake != null) {
            say(mistake);
        }
    }

    private static void cancel(int call) {
        post(() -> SmudgeView.follow(Native.replied(call, null, null)));
    }

    /** Returns whether {@code call} still had no answer. Only then does the caller give it one. */
    static boolean claim(int call) {
        synchronized (ASKED) {
            return ASKED.remove(call);
        }
    }

    /** Runs {@code sent} on the UI thread, after what waits already and never inside a call. */
    static void post(Runnable sent) {
        synchronized (SENT) {
            SENT.add(sent);
            if (handing) {
                return;
            }
            handing = true;
        }
        THREAD.post(Handlers::hand);
    }

    private static void hand() {
        for (int count = 0; count < BATCH; count++) {
            Runnable sent;
            synchronized (SENT) {
                sent = SENT.poll();
                handing = sent != null;
            }
            if (sent == null) {
                return;
            }
            sent.run();
        }
        THREAD.post(Handlers::hand);
    }

    /** Hands over at once what waits now, because the app ends with the activity. */
    static void deliver() {
        List<Runnable> waiting;
        synchronized (SENT) {
            waiting = new ArrayList<>(SENT);
            SENT.clear();
        }
        for (Runnable sent : waiting) {
            sent.run();
        }
    }

    /** Tells the author of the app about a mistake, once for each. */
    static void say(String mistake) {
        synchronized (SAID) {
            if (!SAID.add(mistake)) {
                return;
            }
        }
        Log.e("smudge", mistake);
    }

    /** Names an exception and its place. Its text can hold what belongs to the person. */
    private static String threw(Throwable error) {
        StackTraceElement[] trace = error.getStackTrace();
        String place = trace.length > 0 ? " at " + trace[0] : "";
        return "threw " + error.getClass().getName() + place;
    }

    /** One handler of the app. */
    private static final class Held {
        private final String name;
        private final SmudgeSender sender;

        private SmudgeHandler handler;

        /** Why no call can reach the handler. */
        private String broken;

        /** Whether the handler has heard of the activity, and whether it knows that as resumed. */
        private boolean begun;

        private boolean active;

        Held(int number, String name) {
            this.name = name;
            sender = new SmudgeSender(number, name);
        }

        void begin() {
            broken = null;
            if (handler == null) {
                create();
            }
            if (broken == null) {
                begun = true;
                broken = tell("onCreate", () -> handler.onCreate(activity, sender));
            }
            if (broken != null) {
                say(broken);
                return;
            }
            resume(resumed);
        }

        void resume(boolean isResumed) {
            if (!begun || broken != null || active == isResumed) {
                return;
            }
            active = isResumed;
            String mistake =
                    isResumed
                            ? tell("onResume", () -> handler.onResume(activity))
                            : tell("onPause", () -> handler.onPause(activity));
            if (mistake != null) {
                say(mistake);
            }
        }

        void end() {
            resume(false);
            if (begun) {
                begun = false;
                String mistake = tell("onDestroy", () -> handler.onDestroy(activity));
                if (mistake != null) {
                    say(mistake);
                }
            }
        }

        /** Returns what went wrong, or null. */
        private String tell(String method, Runnable run) {
            try {
                run.run();
                return null;
            } catch (Exception | LinkageError error) {
                return name + "." + method + " " + threw(error);
            }
        }

        private void create() {
            try {
                Class<?> found = Class.forName(name);
                if (SmudgeHandler.class.isAssignableFrom(found)) {
                    handler = (SmudgeHandler) found.getConstructor().newInstance();
                } else {
                    broken = name + " does not implement dev.smudge.SmudgeHandler";
                }
            } catch (ClassNotFoundException error) {
                broken = "the app has no class " + name;
            } catch (InvocationTargetException error) {
                broken = "the constructor of " + name + " " + threw(error.getCause());
            } catch (ReflectiveOperationException error) {
                broken = name + " is no public class with a public constructor without arguments";
            } catch (LinkageError error) {
                broken = name + " cannot be loaded: " + error.getClass().getName();
            }
        }
    }
}

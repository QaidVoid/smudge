package android.os;

import java.util.ArrayList;
import java.util.Comparator;
import java.util.List;
import java.util.Queue;
import java.util.concurrent.ConcurrentLinkedQueue;

/** Keeps what was posted until the test runs it. */
public class Handler {
    public static final Queue<Runnable> SOON = new ConcurrentLinkedQueue<>();
    public static final List<Later> LATER = new ArrayList<>();

    public Handler(Looper looper) {}

    public final boolean post(Runnable task) {
        return SOON.add(task);
    }

    public final boolean postDelayed(Runnable task, long delay) {
        return LATER.add(new Later(task, SystemClock.now + delay));
    }

    public final void removeCallbacks(Runnable task) {
        LATER.removeIf(later -> later.task == task);
    }

    /** Lets time go by, and runs what is due at its time. */
    public static void pass(long millis) {
        long end = SystemClock.now + millis;
        while (true) {
            Later next = LATER.stream().min(Comparator.comparingLong(each -> each.at)).orElse(null);
            if (next == null || next.at > end) {
                SystemClock.now = end;
                return;
            }
            LATER.remove(next);
            SystemClock.now = Math.max(SystemClock.now, next.at);
            next.task.run();
        }
    }

    public static final class Later {
        private final Runnable task;
        private final long at;

        private Later(Runnable task, long at) {
            this.task = task;
            this.at = at;
        }
    }
}

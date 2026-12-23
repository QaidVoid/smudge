package dev.smudge.consumer.check;

import android.os.Build;
import android.util.Log;
import android.view.FrameMetrics;
import java.util.Arrays;
import java.util.Locale;

/** Keeps the times of every frame of a scroll in memory that does not grow with them. */
final class Frames {
    private static final int MOST = 120_000;

    /** The parts of a frame. The first four run on the UI thread, the next three on the render thread. */
    private static final String[] NAMES = {
        "input", "animation", "layout", "drawing", "sync", "commands", "swap", "GPU", "whole"
    };

    private static final int[] METRICS = {
        FrameMetrics.INPUT_HANDLING_DURATION,
        FrameMetrics.ANIMATION_DURATION,
        FrameMetrics.LAYOUT_MEASURE_DURATION,
        FrameMetrics.DRAW_DURATION,
        FrameMetrics.SYNC_DURATION,
        FrameMetrics.COMMAND_ISSUE_DURATION,
        FrameMetrics.SWAP_BUFFERS_DURATION,
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ? FrameMetrics.GPU_DURATION : -1,
        FrameMetrics.TOTAL_DURATION,
    };

    /** The refresh that each frame was made for. */
    private final long[] refreshes = new long[MOST];

    /** The times of each part. */
    private final int[][] times = new int[METRICS.length][MOST];

    private int reports;
    private int unreported;

    Frames() {
        Arrays.fill(refreshes, -1);
        for (int[] part : times) {
            Arrays.fill(part, -1);
        }
    }

    synchronized void add(FrameMetrics metrics, int lost) {
        unreported += lost;
        if (reports == MOST) {
            return;
        }
        refreshes[reports] = metrics.getMetric(FrameMetrics.INTENDED_VSYNC_TIMESTAMP);
        for (int part = 0; part < METRICS.length; part++) {
            long time = METRICS[part] < 0 ? 0 : metrics.getMetric(METRICS[part]);
            times[part][reports] = (int) Math.min(Math.max(time, 0), Integer.MAX_VALUE);
        }
        reports++;
    }

    /**
     * Logs how many refreshes came without a new frame, and the times of the frames. Some phones
     * report a frame more than once and out of order, so each counts once, by its refresh. Returns
     * how many there were.
     */
    synchronized int log(String tag, String name, float rate) {
        Integer[] order = new Integer[reports];
        Arrays.setAll(order, index -> index);
        Arrays.sort(order, (a, b) -> Long.compare(refreshes[a], refreshes[b]));
        double refresh = 1e9 / rate;
        int[][] single = new int[METRICS.length + 2][reports];
        int[] gaps = new int[6];
        int count = 0;
        long last = -1;
        for (int index : order) {
            long due = refreshes[index];
            if (last >= 0 && due - last < refresh / 2) {
                continue;
            }
            if (last >= 0) {
                int skipped = (int) Math.round((due - last) / refresh) - 1;
                gaps[Math.min(Math.max(skipped, 0), gaps.length - 1)]++;
            }
            last = due;
            for (int part = 0; part < METRICS.length; part++) {
                int time = times[part][index];
                single[part][count] = time;
                if (part < 4) {
                    single[METRICS.length][count] += time;
                } else if (part < 6) {
                    single[METRICS.length + 1][count] += time;
                }
            }
            count++;
        }
        if (count < 2) {
            return count;
        }
        long expected = Math.round((last - refreshes[order[0]]) / refresh) + 1;
        String text =
                "%s: %d frames in %d refreshes at %.1f Hz, %d (%.2f%%) without, %d reports, %d lost,"
                        + " left out in a row %s";
        double share = 100.0 * (expected - count) / expected;
        Log.i(
                tag,
                String.format(
                        Locale.ROOT,
                        text,
                        name,
                        count,
                        expected,
                        rate,
                        expected - count,
                        share,
                        reports,
                        unreported,
                        Arrays.toString(gaps)));
        line(tag, name + ", UI thread", single[METRICS.length], count);
        line(tag, name + ", render thread without the swap", single[METRICS.length + 1], count);
        for (int part = 0; part < METRICS.length; part++) {
            line(tag, name + ", " + NAMES[part], single[part], count);
        }
        return count;
    }

    private static void line(String tag, String name, int[] times, int count) {
        int[] sorted = Arrays.copyOf(times, count);
        Arrays.sort(sorted);
        if (sorted[count - 1] <= 0) {
            return;
        }
        StringBuilder line = new StringBuilder(name).append(':');
        for (int percent : new int[] {5, 25, 50, 75, 90, 95, 99}) {
            double time = sorted[(int) ((long) (count - 1) * percent / 100)] / 1e6;
            line.append(String.format(Locale.ROOT, " %d%% %.2f", percent, time));
        }
        line.append(String.format(Locale.ROOT, " most %.2f ms", sorted[count - 1] / 1e6));
        Log.i(tag, line.toString());
    }
}

package dev.smudge;

import android.os.Build;
import android.view.InputDevice;
import android.view.MotionEvent;
import java.util.ArrayList;

/** What the pointers do, in arrays that the next event uses again. */
final class Motion {
    static final int WHO = 2;
    static final int AXES = 5;
    static final int TOUCHPAD = -1;

    static final int DOWN = 1;
    static final int UP = 2;
    static final int MOVED = 3;
    static final int CANCEL = 4;
    static final int HOVER = 5;
    static final int LEAVE = 6;
    static final int HANDED = 7;
    static final int WHEEL = 8;

    /** The pointers that Rust knows to be down, as a bit for each number. */
    private int known;

    /** The pointers that went down in a view inside this one, while Rust does not know them. */
    private final ArrayList<Track> tracks = new ArrayList<>();

    private int[] who = new int[2 * WHO];
    private long[] times = new long[8];
    private float[] axes = new float[2 * 8 * AXES];

    /** Hands an event of a touch, a mouse or a pen to the app, and returns what Rust returned. */
    int send(int view, MotionEvent event) {
        int which = event.getActionIndex();
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
            case MotionEvent.ACTION_POINTER_DOWN:
                known |= bit(event, which);
                return send(view, event, DOWN, which);
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_POINTER_UP:
                known &= ~bit(event, which);
                return send(view, event, taken(event) ? CANCEL : UP, which);
            case MotionEvent.ACTION_CANCEL:
                known = 0;
                return send(view, event, CANCEL, -1);
            case MotionEvent.ACTION_HOVER_ENTER:
            case MotionEvent.ACTION_HOVER_MOVE:
                return send(view, event, HOVER, -1);
            case MotionEvent.ACTION_HOVER_EXIT:
                return send(view, event, LEAVE, -1);
            default:
                return send(view, event, MOVED, -1);
        }
    }

    /** Tells the app of a finger that goes down on a hosted view. It presses nothing in the app. */
    int enter(int view, MotionEvent event) {
        known |= bit(event, 0);
        return send(view, event, HANDED, 0);
    }

    /** Scrolls what is under the mouse this far to the right and down, in pixels. */
    int wheel(int view, MotionEvent event, float right, float down) {
        who[0] = event.getPointerId(0);
        who[1] = tool(event, 0);
        times[0] = time(event);
        fill(axes, 0, event, 0, event.getHistorySize());
        axes[2] = right;
        axes[3] = down;
        return Native.motion(view, WHEEL, 0, event.getMetaState(), 1, 1, who, times, axes);
    }

    /** Takes all pointers from the app. */
    int cancel(int view, MotionEvent event) {
        known = 0;
        return send(view, event, CANCEL, -1);
    }

    /**
     * Whether this is a finger, or a tool that Android has no name for. A mouse and a pen scroll
     * nothing as they are held down.
     */
    static boolean isFinger(MotionEvent event) {
        int tool = tool(event, 0);
        return tool != MotionEvent.TOOL_TYPE_MOUSE
                && tool != MotionEvent.TOOL_TYPE_STYLUS
                && tool != MotionEvent.TOOL_TYPE_ERASER;
    }

    /**
     * The tool of a pointer. A touchpad moves the mouse, but Android calls its tool a finger. Only a
     * swipe and a pinch of two fingers on it come as the fingers of a touch screen do, with a tool
     * of their own.
     */
    private static int tool(MotionEvent event, int pointer) {
        int tool = event.getToolType(pointer);
        if (tool != MotionEvent.TOOL_TYPE_FINGER || !event.isFromSource(InputDevice.SOURCE_MOUSE)) {
            return tool;
        }
        int kind = event.getClassification();
        return kind == MotionEvent.CLASSIFICATION_TWO_FINGER_SWIPE
                        || kind == MotionEvent.CLASSIFICATION_PINCH
                ? TOUCHPAD
                : MotionEvent.TOOL_TYPE_MOUSE;
    }

    private static int bit(MotionEvent event, int pointer) {
        return 1 << event.getPointerId(pointer);
    }

    /** Whether a view inside this one had the pointer until now. */
    boolean had(MotionEvent event, int pointer) {
        return track(event, pointer) != null;
    }

    /** Hands a pointer that a view inside gave up to the app, with the way it has made. */
    int hand(int view, MotionEvent event, int pointer) {
        Track track = track(event, pointer);
        tracks.remove(track);
        known |= bit(event, pointer);
        who[0] = track.number;
        who[1] = track.tool;
        return Native.motion(
                view, HANDED, 0, event.getButtonState(), 1, track.samples, who, track.times,
                track.axes);
    }

    private Track track(MotionEvent event, int pointer) {
        int number = event.getPointerId(pointer);
        for (int at = 0; at < tracks.size(); at++) {
            if (tracks.get(at).number == number) {
                return tracks.get(at);
            }
        }
        return null;
    }

    /** Notes where the pointers go that views inside this one have, if there are any. */
    void watch(MotionEvent event, boolean views) {
        if (!views && tracks.isEmpty()) {
            return;
        }
        int which = event.getActionIndex();
        switch (event.getActionMasked()) {
            case MotionEvent.ACTION_DOWN:
                tracks.clear();
                begin(event, which);
                break;
            case MotionEvent.ACTION_POINTER_DOWN:
                begin(event, which);
                break;
            case MotionEvent.ACTION_MOVE:
                for (int pointer = 0; pointer < event.getPointerCount(); pointer++) {
                    Track track = track(event, pointer);
                    if (track != null) {
                        track.add(event, pointer);
                    }
                }
                break;
            case MotionEvent.ACTION_POINTER_UP:
                tracks.remove(track(event, which));
                break;
            case MotionEvent.ACTION_UP:
            case MotionEvent.ACTION_CANCEL:
                tracks.clear();
                break;
            default:
                break;
        }
    }

    private void begin(MotionEvent event, int pointer) {
        if ((known & bit(event, pointer)) == 0
                && tool(event, pointer) != MotionEvent.TOOL_TYPE_MOUSE) {
            tracks.add(new Track(event, pointer));
        }
    }

    /** Where a pointer went down, and the newest moves it made since. */
    private static final class Track {
        private static final int MOST = 64;

        final int number;
        final int tool;
        final long[] times = new long[MOST];
        final float[] axes = new float[MOST * AXES];
        int samples;

        Track(MotionEvent event, int pointer) {
            number = event.getPointerId(pointer);
            tool = tool(event, pointer);
            add(event, pointer);
        }

        void add(MotionEvent event, int pointer) {
            int past = event.getHistorySize();
            for (int sample = 0; sample <= past; sample++) {
                if (samples == MOST) {
                    int kept = MOST / 2;
                    int from = MOST - kept;
                    System.arraycopy(times, from, times, 1, kept);
                    System.arraycopy(axes, from * AXES, axes, AXES, kept * AXES);
                    samples = kept + 1;
                }
                times[samples] = sample < past ? time(event, sample) : time(event);
                fill(axes, samples * AXES, event, pointer, sample);
                samples++;
            }
        }
    }

    /** Android tells since version 13 that a lifted finger was a palm. */
    private static boolean taken(MotionEvent event) {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                && (event.getFlags() & MotionEvent.FLAG_CANCELED) != 0;
    }

    private int send(int view, MotionEvent event, int action, int which) {
        int pointers = event.getPointerCount();
        int past = event.getHistorySize();
        int samples = past + 1;
        if (who.length < pointers * WHO) {
            who = new int[pointers * WHO];
        }
        if (times.length < samples) {
            times = new long[samples];
        }
        if (axes.length < samples * pointers * AXES) {
            axes = new float[samples * pointers * AXES];
        }
        for (int pointer = 0; pointer < pointers; pointer++) {
            who[pointer * WHO] = event.getPointerId(pointer);
            who[pointer * WHO + 1] = tool(event, pointer);
        }
        int at = 0;
        for (int sample = 0; sample < samples; sample++) {
            times[sample] = sample < past ? time(event, sample) : time(event);
            for (int pointer = 0; pointer < pointers; pointer++) {
                fill(axes, at, event, pointer, sample);
                at += AXES;
            }
        }
        return Native.motion(
                view, action, which, event.getButtonState(), pointers, samples, who, times, axes);
    }

    /** Writes what {@link #AXES} floats tell of a pointer in a sample, the newest one the last. */
    private static void fill(float[] axes, int at, MotionEvent event, int pointer, int sample) {
        boolean old = sample < event.getHistorySize();
        axes[at] = old ? event.getHistoricalX(pointer, sample) : event.getX(pointer);
        axes[at + 1] = old ? event.getHistoricalY(pointer, sample) : event.getY(pointer);
        axes[at + 2] = axis(event, MotionEvent.AXIS_PRESSURE, pointer, sample, old);
        axes[at + 3] = axis(event, MotionEvent.AXIS_TILT, pointer, sample, old);
        axes[at + 4] = axis(event, MotionEvent.AXIS_ORIENTATION, pointer, sample, old);
    }

    private static float axis(MotionEvent event, int axis, int pointer, int sample, boolean old) {
        return old
                ? event.getHistoricalAxisValue(axis, pointer, sample)
                : event.getAxisValue(axis, pointer);
    }

    /** The time on the clock of {@link System#nanoTime}, to the millisecond before Android 14. */
    private static long time(MotionEvent event) {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE
                ? event.getEventTimeNanos()
                : event.getEventTime() * 1_000_000;
    }

    private static long time(MotionEvent event, int sample) {
        return Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE
                ? event.getHistoricalEventTimeNanos(sample)
                : event.getHistoricalEventTime(sample) * 1_000_000;
    }
}

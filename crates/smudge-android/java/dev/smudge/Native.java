package dev.smudge;

import java.nio.ByteBuffer;

/** The methods that Rust implements. The module {@code wire} of the crate describes them. */
final class Native {
    private Native() {}

    static native int wakes(long now);

    static native int create(int view, int width, int height, float density);

    static native int started(int view);

    static native int resized(int view, int width, int height, float density);

    static native int paused(int view, boolean paused);

    static native int frame(int view, long time);

    static native int motion(int view, int action, int which, int buttons, int pointers, int samples, int[] who, long[] times, float[] axes);

    static native int longPress(int millis);

    static native int woke();

    static native int stopped(int view);

    static native int destroyed(int view, boolean finishing);

    static native int trim();

    static native ByteBuffer ints();

    static native ByteBuffer floats();

    static native ByteBuffer bitmap(int number);
}

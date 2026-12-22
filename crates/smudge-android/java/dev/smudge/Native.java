package dev.smudge;

import java.nio.ByteBuffer;

/** The methods that Rust implements. The module {@code wire} of the crate describes them. */
final class Native {
    private Native() {}

    static native int wakes();

    static native int create(int view, int width, int height, float density);

    static native int started(int view);

    static native int resized(int view, int width, int height, float density);

    static native int frame(int view);

    static native int woke();

    static native int stopped(int view);

    static native int destroyed(int view, boolean finishing);

    static native ByteBuffer ints();

    static native ByteBuffer floats();
}

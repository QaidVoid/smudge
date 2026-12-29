package dev.smudge;

import android.os.Bundle;
import android.view.View;
import android.view.accessibility.AccessibilityNodeInfo;
import java.nio.ByteBuffer;

/** The methods that Rust implements. The module {@code wire} of the crate describes them. */
final class Native {
    private Native() {}

    static native int wakes(long now);

    static native int create(int view, int width, int height, float density);

    static native boolean restore(String files, String folder, String task, byte[] record, int[] tasks);

    static native byte[] save(int view, String file);

    static native void forget(String file);

    static native int started(int view);

    static native int resized(int view, int width, int height, float density);

    static native int paused(int view, boolean paused);

    static native int insets(int view, int left, int top, int right, int bottom, int keyboard, boolean ahead);

    static native int fontScale(float of8, float of10, float of12, float of14, float of16, float of18, float of20, float of24, float of30, float of48, float of64, float of96);

    static native int appearance(boolean dark, boolean contrast, boolean reducedMotion, boolean solid, int accent);

    static native int locale(String languages, String formats, boolean hours24, String listed);

    static native int backMoves(int view, float progress, int edge);

    static native int backStops(int view);

    static native int back(int view);

    static native int frame(int view, long time);

    static native int motion(int view, int action, int which, int buttons, int pointers, int samples, int[] who, long[] times, float[] axes);

    static native int longPress(int millis);

    static native int focus(int view, boolean focused);

    static native int key(int view, int connection, int action, int code, int state, int character);

    static native int connect(int view);

    static native int edit(int connection, int what, int a, int b, int caret, String text);

    static native ByteBuffer read(int connection, int what, int a, int b);

    static native int woke();

    static native int stopped(int view);

    static native int destroyed(int view, boolean finishing);

    static native int trim();

    static native int clipboard(int view, int connection, int action, String text);

    static native void clip(boolean text);

    static native int service();

    static native ByteBuffer serviceText();

    static native int opened(boolean opened);

    static native ByteBuffer bridge();

    static native int replied(int call, byte[] message, String failure);

    static native int event(int handler, byte[] message);

    static native void publish(int handler, String topic, byte[] message);

    static native int viewAt(int view, float x, float y, boolean finger);

    static native int viewHeight(int number, int width, int pixels);

    static native int holds(int view, int number);

    static native ByteBuffer ints();

    static native ByteBuffer floats();

    static native ByteBuffer bitmap(int number);

    static native boolean systemFonts();

    static native int refreshRate(float rate);

    static native boolean reads();

    static native AccessibilityNodeInfo node(View host, int view, int id);

    static native AccessibilityNodeInfo focused(View host, int view, int kind);

    static native int act(int view, int id, int action, Bundle arguments, String text);

    static native int hover(int view, int action, float x, float y);

    static native int hosted(int view, int id);

    static native int slot(int view, int number);

    static native void visits(int view, int number);

    static native int leaves(int view, int number);

    static native int tell(View host);

    static native void unread();
}

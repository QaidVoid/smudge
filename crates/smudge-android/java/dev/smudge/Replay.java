package dev.smudge;

import android.graphics.Canvas;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.FloatBuffer;
import java.nio.IntBuffer;

/**
 * Draws the pictures that Rust encoded for one view. It creates no object while it draws.
 *
 * <p>The module {@code wire} of the crate describes the streams, and a test compares its numbers
 * with the ones here.
 */
final class Replay {
    static final int INTS = 0;
    static final int FLOATS = 1;
    static final int WIDTH = 2;
    static final int HEIGHT = 3;
    static final int REQUESTS = 4;
    static final int WAIT = 5;
    static final int HEADER = 6;

    static final int FRAME = 1;
    static final int PICTURE = 2;
    static final int FINISH = 4;

    static final int CLEAR = 1;
    static final int RECT = 2;
    static final int ROUND = 3;
    static final int CORNERS = 4;
    static final int RING = 5;
    static final int CLIP = 6;
    static final int CLIP_PART = 7;
    static final int CLIP_CORNERS = 8;
    static final int GROUP = 9;
    static final int RESTORE = 10;
    static final int RING_CUT = 11;

    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Path path = new Path();
    private final Path hole = new Path();
    private final Path cut = new Path();
    private final RectF outer = new RectF();
    private final RectF inner = new RectF();
    private final float[] outerRadii = new float[8];
    private final float[] innerRadii = new float[8];

    /** The number of the memory that the buffers point to. The views share both. */
    private static int memory;

    private static IntBuffer intBuffer;
    private static FloatBuffer floatBuffer;

    private int[] ints = new int[HEADER];
    private float[] floats = new float[0];

    /** Points the buffers to the streams, unless they do already. */
    static void open(int number) {
        if (number == memory) {
            return;
        }
        memory = number;
        intBuffer = order(Native.ints()).asIntBuffer();
        floatBuffer = order(Native.floats()).asFloatBuffer();
    }

    private static ByteBuffer order(ByteBuffer buffer) {
        return buffer.order(ByteOrder.nativeOrder());
    }

    /** Returns a number of the header that the last native call wrote. */
    static int header(int place) {
        return intBuffer.get(place);
    }

    /** Copies the picture, so it can be drawn at any time. */
    void fetch() {
        int intCount = header(INTS);
        int floatCount = header(FLOATS);
        if (ints.length < intCount) {
            ints = new int[intBuffer.capacity()];
        }
        if (floats.length < floatCount) {
            floats = new float[floatBuffer.capacity()];
        }
        intBuffer.position(0);
        intBuffer.get(ints, 0, intCount);
        floatBuffer.position(0);
        floatBuffer.get(floats, 0, floatCount);
    }

    /** Returns whether the picture was drawn for a view of this size. */
    boolean fits(int width, int height) {
        return ints[WIDTH] == width && ints[HEIGHT] == height;
    }

    void run(Canvas canvas) {
        final int[] ints = this.ints;
        final float[] floats = this.floats;
        final int end = ints[INTS];
        int at = HEADER;
        int f = 0;
        while (at < end) {
            int command = ints[at++];
            switch (command) {
                case CLEAR:
                    canvas.drawColor(ints[at++]);
                    break;
                case RECT:
                    paint.setColor(ints[at++]);
                    canvas.drawRect(floats[f], floats[f + 1], floats[f + 2], floats[f + 3], paint);
                    f += 4;
                    break;
                case ROUND:
                    paint.setColor(ints[at++]);
                    canvas.drawRoundRect(
                            floats[f],
                            floats[f + 1],
                            floats[f + 2],
                            floats[f + 3],
                            floats[f + 4],
                            floats[f + 4],
                            paint);
                    f += 5;
                    break;
                case CORNERS:
                    paint.setColor(ints[at++]);
                    corners(f);
                    canvas.drawPath(path, paint);
                    f += 8;
                    break;
                case RING:
                    paint.setColor(ints[at++]);
                    outer.set(floats[f], floats[f + 1], floats[f + 2], floats[f + 3]);
                    radii(outerRadii, f + 4, f + 4);
                    inner.set(floats[f + 8], floats[f + 9], floats[f + 10], floats[f + 11]);
                    radii(innerRadii, f + 12, f + 16);
                    canvas.drawDoubleRoundRect(outer, outerRadii, inner, innerRadii, paint);
                    f += 20;
                    break;
                case RING_CUT:
                    paint.setColor(ints[at++]);
                    ringCut(f);
                    canvas.drawPath(path, paint);
                    f += 24;
                    break;
                case CLIP:
                    canvas.save();
                    canvas.clipRect(floats[f], floats[f + 1], floats[f + 2], floats[f + 3]);
                    f += 4;
                    break;
                case CLIP_PART:
                    canvas.save();
                    path.rewind();
                    path.addRect(
                            floats[f],
                            floats[f + 1],
                            floats[f + 2],
                            floats[f + 3],
                            Path.Direction.CW);
                    canvas.clipPath(path);
                    f += 4;
                    break;
                case CLIP_CORNERS:
                    canvas.save();
                    corners(f);
                    canvas.clipPath(path);
                    f += 8;
                    break;
                case GROUP:
                    canvas.saveLayerAlpha(
                            floats[f], floats[f + 1], floats[f + 2], floats[f + 3], ints[at++]);
                    f += 4;
                    break;
                case RESTORE:
                    canvas.restore();
                    break;
                default:
                    throw new IllegalStateException("unknown command " + command);
            }
        }
    }

    /**
     * Makes the path what lies between a rounded rectangle and the part of another one that a
     * rectangle leaves of it, with their numbers at {@code from}.
     */
    private void ringCut(int from) {
        corners(from);
        inner.set(floats[from + 8], floats[from + 9], floats[from + 10], floats[from + 11]);
        radii(innerRadii, from + 12, from + 16);
        hole.rewind();
        hole.addRoundRect(inner, innerRadii, Path.Direction.CW);
        inner.set(floats[from + 20], floats[from + 21], floats[from + 22], floats[from + 23]);
        cut.rewind();
        cut.addRect(inner, Path.Direction.CW);
        hole.op(cut, Path.Op.INTERSECT);
        path.op(hole, Path.Op.DIFFERENCE);
    }

    /** Makes the path a rectangle with the four edges and the four radii at {@code from}. */
    private void corners(int from) {
        outer.set(floats[from], floats[from + 1], floats[from + 2], floats[from + 3]);
        radii(outerRadii, from + 4, from + 4);
        path.rewind();
        path.addRoundRect(outer, outerRadii, Path.Direction.CW);
    }

    /** Pairs the four horizontal radii at {@code across} with the vertical ones at {@code down}. */
    private void radii(float[] into, int across, int down) {
        for (int corner = 0; corner < 4; corner++) {
            into[2 * corner] = floats[across + corner];
            into[2 * corner + 1] = floats[down + corner];
        }
    }
}

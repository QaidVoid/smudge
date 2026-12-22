package dev.smudge;

import android.graphics.Bitmap;
import android.graphics.BitmapShader;
import android.graphics.Canvas;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RectF;
import android.graphics.Shader;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.FloatBuffer;
import java.nio.IntBuffer;
import java.util.Arrays;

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
    static final int BITMAPS = 6;
    static final int HEADER = 7;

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
    static final int GLYPHS = 12;

    static final int GLYPHS_MOST = 4096;

    static final int BITMAP = 1;
    static final int REFILL = 2;
    static final int FREE = 3;

    /** The two triangles of each glyph, as places in the list of its corners. */
    private static final short[] TRIANGLES = triangles();

    /** Any matrix that no shader has. */
    private static final Matrix MOVED = new Matrix();

    static {
        MOVED.setTranslate(-1, -1);
    }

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

    /**
     * The points of the glyphs that are drawn, and their corners in the bitmap. Android 10 reads a
     * corner at the place of its point, so both start their own array. All views draw on one
     * thread.
     */
    private static final float[] POINTS = new float[8 * GLYPHS_MOST];

    private static final float[] SOURCES = new float[8 * GLYPHS_MOST];

    private Bitmap[] bitmaps = new Bitmap[0];
    private BitmapShader[] shaders = new BitmapShader[0];

    /** Copies the pixels of a bitmap one to one. */
    private final Paint glyphs = new Paint();

    Replay() {
        glyphs.setAntiAlias(false);
        glyphs.setFilterBitmap(false);
    }

    private static short[] triangles() {
        short[] triangles = new short[6 * GLYPHS_MOST];
        for (int glyph = 0; glyph < GLYPHS_MOST; glyph++) {
            int at = 6 * glyph;
            int corner = 4 * glyph;
            triangles[at] = (short) corner;
            triangles[at + 1] = (short) (corner + 1);
            triangles[at + 2] = (short) (corner + 2);
            triangles[at + 3] = (short) (corner + 2);
            triangles[at + 4] = (short) (corner + 1);
            triangles[at + 5] = (short) (corner + 3);
        }
        return triangles;
    }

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

    /** Copies the picture and its bitmaps, so it can be drawn at any time. */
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
        bitmaps(ints[BITMAPS], intCount);
    }

    /** Applies the changes of the bitmaps, which stand between two places of the integers. */
    private void bitmaps(int from, int end) {
        int at = from;
        while (at < end) {
            int change = ints[at++];
            int number = ints[at++];
            switch (change) {
                case BITMAP:
                    if (number >= bitmaps.length) {
                        bitmaps = Arrays.copyOf(bitmaps, number + 16);
                        shaders = Arrays.copyOf(shaders, number + 16);
                    }
                    free(number);
                    bitmaps[number] =
                            Bitmap.createBitmap(
                                    ints[at],
                                    ints[at + 1],
                                    ints[at + 2] == 0
                                            ? Bitmap.Config.ALPHA_8
                                            : Bitmap.Config.ARGB_8888);
                    at += 3;
                    fill(number);
                    break;
                case REFILL:
                    fill(number);
                    break;
                case FREE:
                    free(number);
                    break;
                default:
                    throw new IllegalStateException("unknown change " + change);
            }
        }
    }

    /** Lets the pixels of all bitmaps go. The picture cannot be drawn after this. */
    void free() {
        for (int number = 0; number < bitmaps.length; number++) {
            free(number);
        }
    }

    /**
     * Lets the pixels of a bitmap go now and not when the garbage is collected. A picture that
     * Android has recorded keeps them for itself.
     */
    private void free(int number) {
        if (number < bitmaps.length && bitmaps[number] != null) {
            release(shaders[number]);
            bitmaps[number].recycle();
            bitmaps[number] = null;
            shaders[number] = null;
        }
    }

    /** Copies the pixels of a bitmap. */
    private void fill(int number) {
        Bitmap bitmap = bitmaps[number];
        bitmap.copyPixelsFromBuffer(Native.bitmap(number));
        if (shaders[number] == null) {
            shaders[number] =
                    new BitmapShader(bitmap, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP);
        } else {
            release(shaders[number]);
        }
    }

    /**
     * Drops the native half of a shader, which holds the pixels it was made with. Every change of
     * the matrix does so, and the next drawing makes a new one.
     */
    private static void release(BitmapShader shader) {
        shader.setLocalMatrix(MOVED);
        shader.setLocalMatrix(null);
    }

    /** Returns whether the picture was drawn for a view of this size. */
    boolean fits(int width, int height) {
        return ints[WIDTH] == width && ints[HEIGHT] == height;
    }

    void run(Canvas canvas) {
        final int[] ints = this.ints;
        final float[] floats = this.floats;
        final int end = ints[BITMAPS];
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
                case GLYPHS:
                    glyphs.setShader(shaders[ints[at]]);
                    glyphs.setColor(ints[at + 1]);
                    f = glyphs(canvas, f, ints[at + 2]);
                    at += 3;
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

    /** Draws glyphs and returns the place of the floats after them. */
    private int glyphs(Canvas canvas, int from, int count) {
        int length = 8 * count;
        System.arraycopy(floats, from, POINTS, 0, length);
        System.arraycopy(floats, from + length, SOURCES, 0, length);
        canvas.drawVertices(
                Canvas.VertexMode.TRIANGLES,
                length,
                POINTS,
                0,
                SOURCES,
                0,
                null,
                0,
                TRIANGLES,
                0,
                6 * count,
                glyphs);
        return from + 2 * length;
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

package dev.smudge;

import android.graphics.Bitmap;
import android.graphics.BitmapShader;
import android.graphics.BlendMode;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.ColorMatrixColorFilter;
import android.graphics.DashPathEffect;
import android.graphics.LinearGradient;
import android.graphics.Matrix;
import android.graphics.Paint;
import android.graphics.Path;
import android.graphics.RadialGradient;
import android.graphics.RecordingCanvas;
import android.graphics.RectF;
import android.graphics.RenderEffect;
import android.graphics.RenderNode;
import android.graphics.Shader;
import android.graphics.SweepGradient;
import android.os.Build;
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
    static final int COUNT = 22;
    static final int ICON = 23;
    static final int HOLDER = 24;
    static final int STOP = 25;
    static final int HEADER = 26;

    static final int FRAME = 1;
    static final int PICTURE = 2;
    static final int FINISH = 4;
    static final int BACK = 8;
    static final int SERVICES = 16;
    static final int SCREEN_ON = 32;
    static final int BRIDGE = 4096;
    static final int PANS = 16384;
    static final int LIMITED = 32768;
    static final int DARK_ICONS = 65536;
    static final int DARK_ICONS_BELOW = 131072;
    static final int TELL = 262144;
    static final int MIRRORED = 524288;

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
    static final int STRETCH = 13;
    static final int IMAGE = 14;
    static final int FILL_PATH = 15;
    static final int STROKE_PATH = 16;
    static final int HOSTED = 17;
    static final int PIECE = 18;
    static final int KEPT = 19;
    static final int MASK_PATH = 20;
    static final int TURN = 21;
    static final int FILTER = 22;
    static final int BACKDROP = 23;

    static final int GLYPHS_MOST = 4096;

    /** How many parts wait to be used again, and how many numbers each may have room for. */
    private static final int SPARE_MOST = 16;

    private static final int SPARE_NUMBERS = 8192;

    static final int BITMAP = 1;
    static final int REFILL = 2;
    static final int FREE = 3;
    static final int PATH = 4;
    static final int PATH_FREE = 5;
    static final int PLACE = 6;
    static final int COVERED = 2;
    static final int KEEP = 7;
    static final int DROP = 8;
    static final int GRADIENT = 9;

    static final int END = 0;
    static final int MOVE = 1;
    static final int LINE = 2;
    static final int QUAD = 3;
    static final int CUBIC = 4;
    static final int CLOSE = 5;

    private static final Paint.Cap[] CAPS = {Paint.Cap.BUTT, Paint.Cap.ROUND, Paint.Cap.SQUARE};
    private static final Paint.Join[] JOINS = {
        Paint.Join.MITER, Paint.Join.ROUND, Paint.Join.BEVEL
    };

    private static final Shader.TileMode[] BEYOND = {
        Shader.TileMode.CLAMP, Shader.TileMode.REPEAT, Shader.TileMode.MIRROR
    };

    /** The two triangles of each glyph, as places in the list of its corners. */
    private static final short[] TRIANGLES = triangles();

    /**
     * Whether a clip takes a pixel at its edge as a whole or not at all, as on Android 10. What a
     * clip holds then goes into a layer, and the outside of the clip is erased from it.
     */
    private static final boolean HARD_CLIPS = hardClips();

    /** The radii of a rectangle. */
    private static final float[] SQUARE = new float[8];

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

    /** The number of the last picture. */
    private int last;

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

    /**
     * The shaders of the images under the numbers that Rust gives them, the number of the bitmap of
     * each or -1, and the size that it stretches it to. A shader costs objects to change.
     */
    private BitmapShader[] imageShaders = new BitmapShader[0];

    private int[] imageBitmaps = new int[0];
    private float[] imageSizes = new float[0];

    private Path[] paths = new Path[0];
    private DashPathEffect[] dashes = new DashPathEffect[0];

    /** The gradients of paths, whose numbers no path has at the same time. */
    private Shader[] gradients = new Shader[0];

    /** The parts of the picture that later ones only place. */
    private Piece[] pieces = new Piece[0];

    /** Parts that the picture let go, without what was drawn of them, for the next new ones. */
    private final Piece[] spare = new Piece[SPARE_MOST];

    private int spares;

    /** Copies the pixels of a bitmap one to one. */
    private final Paint glyphs = new Paint();

    /** Stretches the pixels of a bitmap without soft edges. */
    private final Paint smooth = new Paint();

    private final Paint images = new Paint(Paint.ANTI_ALIAS_FLAG | Paint.FILTER_BITMAP_FLAG);
    private final Paint strokes = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint eraser = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Matrix matrix = new Matrix();

    /**
     * The clips and groups that are open where clips are hard, with two numbers for each: the place
     * of its command and that of its floats, if something has to be erased at its end, or else -1.
     */
    private int[] scopes = new int[32];

    private int open;

    /** A part of the picture with commands of its own. */
    private static final class Piece {
        final RenderNode node = new RenderNode("piece");

        /** The commands, which can be longer than they are now. */
        int[] ints = new int[0];

        float[] floats = new float[0];
        int count;
        int width;
        int height;

        Piece() {
            node.setClipToBounds(false);
            node.setForceDarkAllowed(false);
        }
    }

    /** A filter of the picture, and what Android recorded of the part that it changes. */
    private static final class Effect {
        final RenderNode node = new RenderNode("filter");
        final Paint paint = new Paint();
        private final float[] numbers = new float[13];
        private boolean made;

        /** The place of its command in the picture. */
        int at;

        Effect() {
            node.setForceDarkAllowed(false);
        }

        /** Takes the standard deviation and the twelve parts of the colors that start here. */
        void set(float[] floats, int from) {
            boolean same = made;
            for (int part = 0; part < 13; part++) {
                same &= numbers[part] == floats[from + part];
                numbers[part] = floats[from + part];
            }
            if (same) {
                return;
            }
            made = true;
            float[] colors = new float[20];
            for (int row = 0; row < 3; row++) {
                System.arraycopy(numbers, 1 + 4 * row, colors, 5 * row, 3);
                colors[5 * row + 4] = 255 * numbers[4 + 4 * row];
            }
            colors[18] = 1;
            ColorMatrixColorFilter filter = new ColorMatrixColorFilter(colors);
            paint.setColorFilter(filter);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                Blurs.set(node, numbers[0], filter);
            }
        }
    }

    /** What only Android 12 and later have. */
    private static final class Blurs {
        static void set(RenderNode node, float deviation, ColorMatrixColorFilter filter) {
            // Android makes a deviation from a radius by this rule.
            float radius = (deviation - 0.5f) / 0.57735f;
            RenderEffect effect =
                    radius > 0
                            ? RenderEffect.createColorFilterEffect(
                                    filter,
                                    RenderEffect.createBlurEffect(
                                            radius, radius, Shader.TileMode.CLAMP))
                            : RenderEffect.createColorFilterEffect(filter);
            node.setRenderEffect(effect);
        }
    }

    /** The filters of the picture that ran already, in the order of their commands. */
    private Effect[] effects = new Effect[0];

    private int effectCount;

    Replay() {
        glyphs.setAntiAlias(false);
        glyphs.setFilterBitmap(false);
        smooth.setAntiAlias(false);
        smooth.setFilterBitmap(true);
        strokes.setStyle(Paint.Style.STROKE);
        eraser.setBlendMode(BlendMode.DST_OUT);
    }

    private static boolean hardClips() {
        Bitmap pixel = Bitmap.createBitmap(1, 1, Bitmap.Config.ARGB_8888);
        Canvas canvas = new Canvas(pixel);
        Path most = new Path();
        most.addRect(0, 0, 0.75f, 1, Path.Direction.CW);
        canvas.clipPath(most);
        canvas.drawColor(Color.BLACK);
        boolean hard = Color.alpha(pixel.getPixel(0, 0)) == 255;
        pixel.recycle();
        return hard;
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

    /** Copies the header that the last native call wrote, which the next one writes anew. */
    static void copyHeader(int[] to) {
        intBuffer.position(0);
        intBuffer.get(to, 0, HEADER);
    }

    /**
     * Copies the picture with its bitmaps and paths, so it can be drawn at any time.
     *
     * @return whether it is whole. If not, nothing can be drawn with this object anymore.
     */
    boolean fetch() {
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
        last++;
        return changes(ints[BITMAPS], intCount, ints[COUNT] == last);
    }

    /**
     * Applies the changes between two places of the integers. A picture that does not follow the
     * last one can count on what never came, so only the places of its hosted views apply.
     *
     * @return whether the picture is whole
     */
    private boolean changes(int from, int end, boolean follows) {
        int at = from;
        while (at < end) {
            int change = ints[at++];
            if (!follows && change != PLACE) {
                return false;
            }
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
                case PATH:
                    at = path(number, at);
                    break;
                case PATH_FREE:
                    paths[number] = null;
                    dashes[number] = null;
                    gradients[number] = null;
                    break;
                case GRADIENT:
                    at = gradient(number, at);
                    break;
                case PLACE:
                    if (at + 7 > end) {
                        return false;
                    }
                    Hosted.place(
                            number,
                            ints[at],
                            ints[at + 1],
                            ints[at + 2],
                            ints[at + 3],
                            ints[at + 4],
                            ints[at + 5],
                            ints[at + 6] != 0);
                    at += 7;
                    break;
                case KEEP:
                    if (!keep(number, at, end)) {
                        return false;
                    }
                    at += 6;
                    break;
                case DROP:
                    drop(pieces[number]);
                    pieces[number] = null;
                    break;
                default:
                    throw new IllegalStateException("unknown change " + change);
            }
        }
        return follows;
    }

    /**
     * Copies the commands of a part, whose record is at this place. Leaves everything as it is when
     * the record or the commands are not all there.
     *
     * @return whether they are
     */
    private boolean keep(int number, int at, int end) {
        if (number < 0
                || end - at < 6
                || !holds(ints[at], ints[at + 1], ints[BITMAPS])
                || !holds(ints[at + 2], ints[at + 3], ints[FLOATS])) {
            return false;
        }
        if (number >= pieces.length) {
            pieces = Arrays.copyOf(pieces, Math.max(number + 16, 2 * pieces.length));
        }
        if (pieces[number] == null) {
            pieces[number] = spares > 0 ? spare[--spares] : new Piece();
        }
        Piece piece = pieces[number];
        piece.count = ints[at + 1];
        int floatCount = ints[at + 3];
        if (piece.ints.length < piece.count) {
            piece.ints = new int[piece.count];
        }
        if (piece.floats.length < floatCount) {
            piece.floats = new float[floatCount];
        }
        System.arraycopy(ints, ints[at], piece.ints, 0, piece.count);
        System.arraycopy(floats, ints[at + 2], piece.floats, 0, floatCount);
        piece.width = ints[at + 4];
        piece.height = ints[at + 5];
        piece.node.discardDisplayList();
        return true;
    }

    /** Frees what was drawn of a part, and lets a small one wait for the next new part. */
    private void drop(Piece piece) {
        piece.node.discardDisplayList();
        if (spares < SPARE_MOST && piece.ints.length + piece.floats.length <= SPARE_NUMBERS) {
            spare[spares++] = piece;
        }
    }

    /** Returns whether so many numbers from a place on lie before the end. */
    private static boolean holds(int from, int count, int end) {
        return from >= 0 && count >= 0 && count <= end - from;
    }

    /** Lets the pixels of all bitmaps go. The picture cannot be drawn after this. */
    void free() {
        for (Piece piece : pieces) {
            if (piece != null) {
                piece.node.discardDisplayList();
            }
        }
        for (int number = 0; number < bitmaps.length; number++) {
            free(number);
        }
    }

    private void room(int number) {
        if (number >= paths.length) {
            paths = Arrays.copyOf(paths, number + 16);
            dashes = Arrays.copyOf(dashes, number + 16);
            gradients = Arrays.copyOf(gradients, number + 16);
        }
    }

    /** Makes a gradient from the record at this place, and returns the place after it. */
    private int gradient(int number, int at) {
        room(number);
        int f = ints[at];
        int count = ints[at + 3];
        int[] colors = Arrays.copyOfRange(ints, at + 4, at + 4 + count);
        float[] offsets = Arrays.copyOfRange(floats, f + 4, f + 4 + count);
        float x = floats[f];
        float y = floats[f + 1];
        float third = floats[f + 2];
        Shader.TileMode beyond = BEYOND[ints[at + 2]];
        switch (ints[at + 1]) {
            case 1:
                gradients[number] =
                        new LinearGradient(x, y, third, floats[f + 3], colors, offsets, beyond);
                break;
            case 2:
                gradients[number] = new RadialGradient(x, y, third, colors, offsets, beyond);
                break;
            default:
                gradients[number] = new SweepGradient(x, y, colors, offsets);
                matrix.setRotate(third, x, y);
                gradients[number].setLocalMatrix(matrix);
        }
        return at + 4 + count;
    }

    /** Makes a path from the record at this place, and returns the place after it. */
    private int path(int number, int from) {
        room(number);
        int at = from;
        int f = ints[at++];
        Path path = new Path();
        path.setFillType(ints[at++] == 0 ? Path.FillType.WINDING : Path.FillType.EVEN_ODD);
        int lengths = ints[at++];
        if (lengths > 0) {
            float[] pattern = Arrays.copyOfRange(floats, f + 1, f + 1 + lengths);
            dashes[number] = new DashPathEffect(pattern, floats[f]);
            f += 1 + lengths;
        }
        while (true) {
            int segment = ints[at++];
            switch (segment) {
                case MOVE:
                    path.moveTo(floats[f], floats[f + 1]);
                    f += 2;
                    break;
                case LINE:
                    path.lineTo(floats[f], floats[f + 1]);
                    f += 2;
                    break;
                case QUAD:
                    path.quadTo(floats[f], floats[f + 1], floats[f + 2], floats[f + 3]);
                    f += 4;
                    break;
                case CUBIC:
                    path.cubicTo(
                            floats[f],
                            floats[f + 1],
                            floats[f + 2],
                            floats[f + 3],
                            floats[f + 4],
                            floats[f + 5]);
                    f += 6;
                    break;
                case CLOSE:
                    path.close();
                    break;
                case END:
                    paths[number] = path;
                    return at;
                default:
                    throw new IllegalStateException("unknown segment " + segment);
            }
        }
    }

    /**
     * Lets the pixels of a bitmap go now and not when the garbage is collected. A picture that
     * Android has recorded keeps them for itself.
     */
    private void free(int number) {
        if (number < bitmaps.length && bitmaps[number] != null) {
            release(shaders[number]);
            for (int image = 0; image < imageBitmaps.length; image++) {
                if (imageBitmaps[image] == number) {
                    release(imageShaders[image]);
                    imageBitmaps[image] = -1;
                }
            }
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

    void run(SmudgeView view, Canvas canvas) {
        open = 0;
        effectCount = 0;
        run(view, canvas, HEADER, ints[BITMAPS], 0);
    }

    /** Runs the commands between two places, whose floats start at the third one. */
    private void run(SmudgeView view, Canvas canvas, int from, int end, int floatsFrom) {
        final int[] ints = this.ints;
        final float[] floats = this.floats;
        int at = from;
        int f = floatsFrom;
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
                    scope(-1, f);
                    canvas.save();
                    canvas.clipRect(floats[f], floats[f + 1], floats[f + 2], floats[f + 3]);
                    f += 4;
                    break;
                case CLIP_PART:
                    path.rewind();
                    path.addRect(
                            floats[f],
                            floats[f + 1],
                            floats[f + 2],
                            floats[f + 3],
                            Path.Direction.CW);
                    clip(canvas, at++, f);
                    f += 4;
                    break;
                case CLIP_CORNERS:
                    corners(f);
                    clip(canvas, at++, f);
                    f += 8;
                    break;
                case GROUP:
                    scope(-1, f);
                    canvas.saveLayerAlpha(
                            floats[f], floats[f + 1], floats[f + 2], floats[f + 3], ints[at++]);
                    f += 4;
                    break;
                case TURN:
                    scope(-1, f);
                    canvas.save();
                    System.arraycopy(floats, f, SOURCES, 0, 9);
                    matrix.setValues(SOURCES);
                    canvas.concat(matrix);
                    f += 9;
                    break;
                case RESTORE:
                    erase(canvas);
                    canvas.restore();
                    break;
                case GLYPHS:
                    f = parts(canvas, glyphs, at, f);
                    at += 3;
                    break;
                case STRETCH:
                    f = parts(canvas, smooth, at, f);
                    at += 3;
                    break;
                case IMAGE:
                    image(canvas, at, f);
                    at += 3;
                    f += 8;
                    break;
                case FILL_PATH:
                case MASK_PATH:
                    paint.setColor(ints[at + 1]);
                    paint.setBlendMode(command == MASK_PATH ? BlendMode.SRC_IN : null);
                    freePath(canvas, ints[at], ints[at + 2], paint, f);
                    paint.setBlendMode(null);
                    at += 3;
                    f += 3;
                    break;
                case STROKE_PATH:
                    strokes.setColor(ints[at + 1]);
                    strokes.setStrokeCap(CAPS[ints[at + 3]]);
                    strokes.setStrokeJoin(JOINS[ints[at + 4]]);
                    strokes.setStrokeWidth(floats[f + 3]);
                    strokes.setStrokeMiter(floats[f + 4]);
                    strokes.setPathEffect(dashes[ints[at]]);
                    freePath(canvas, ints[at], ints[at + 2], strokes, f);
                    at += 5;
                    f += 5;
                    break;
                case FILTER:
                    filter(view, canvas, at, f);
                    f += 17 + ints[at + 1];
                    at += 2 + ints[at];
                    break;
                case BACKDROP:
                    backdrop(canvas, at, f);
                    f += 26;
                    break;
                case HOSTED:
                    if (view != null) {
                        Hosted.draw(view, canvas, ints[at]);
                    }
                    at++;
                    break;
                case PIECE:
                    piece(canvas, pieces[ints[at]], ints[at + 1], ints[at + 2]);
                    at += 3;
                    break;
                case KEPT:
                    f += ints[at + 1];
                    at += 2 + ints[at];
                    break;
                default:
                    throw new IllegalStateException("unknown command " + command);
            }
        }
    }

    /** Returns the filter whose command is at this place if it ran already, or null. */
    private Effect ran(int at) {
        for (int number = 0; number < effectCount; number++) {
            if (effects[number].at == at) {
                return effects[number];
            }
        }
        return null;
    }

    /** Returns the next filter, for the command at this place with its numbers at the other. */
    private Effect next(int at, int numbers) {
        if (effectCount == effects.length) {
            effects = Arrays.copyOf(effects, effectCount + 1);
            effects[effectCount] = new Effect();
        }
        Effect effect = effects[effectCount++];
        effect.at = at;
        effect.set(floats, numbers);
        return effect;
    }

    /** Draws the commands after this place filtered, whose lengths are there. */
    private void filter(SmudgeView view, Canvas canvas, int at, int f) {
        boolean blurs =
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.S && canvas.isHardwareAccelerated();
        Effect effect = blurs ? ran(at) : null;
        if (effect != null) {
            canvas.drawRenderNode(effect.node);
            return;
        }
        effect = next(at, f + 4);
        float left = floats[f];
        float top = floats[f + 1];
        float right = left + floats[f + 2];
        float bottom = top + floats[f + 3];
        int from = at + 2;
        int end = from + ints[at];
        if (!blurs) {
            canvas.saveLayer(left, top, right, bottom, effect.paint);
            canvas.translate(left, top);
            run(view, canvas, from, end, f + 17);
            canvas.restore();
            return;
        }
        RenderNode node = effect.node;
        node.setPosition((int) left, (int) top, (int) right, (int) bottom);
        RecordingCanvas recording = node.beginRecording();
        try {
            run(null, recording, from, end, f + 17);
        } finally {
            node.endRecording();
        }
        canvas.drawRenderNode(node);
    }

    /**
     * Draws what the commands before this place draw, filtered. Filters among them do not run again,
     * and hosted views are missing.
     */
    private void backdrop(Canvas canvas, int at, int f) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S || !canvas.isHardwareAccelerated()) {
            return;
        }
        Effect effect = ran(at);
        if (effect == null) {
            effect = next(at, f + 4);
            RenderNode node = effect.node;
            int left = (int) floats[f];
            int top = (int) floats[f + 1];
            node.setPosition(left, top, (int) floats[f + 2], (int) floats[f + 3]);
            RecordingCanvas recording = node.beginRecording();
            int scopesBefore = open;
            try {
                int saves = recording.save();
                recording.translate(-left, -top);
                run(null, recording, HEADER, at - 1, 0);
                while (open > scopesBefore) {
                    erase(recording);
                    recording.restore();
                }
                recording.restoreToCount(saves);
            } finally {
                node.endRecording();
                open = scopesBefore;
            }
        }
        canvas.save();
        System.arraycopy(floats, f + 17, SOURCES, 0, 9);
        matrix.setValues(SOURCES);
        canvas.concat(matrix);
        canvas.drawRenderNode(effect.node);
        canvas.restore();
    }

    /**
     * Draws a part with its upper left corner at this place. Android keeps what a hardware canvas
     * recorded of it, until the part changes or the window lets go of its memory.
     */
    private void piece(Canvas canvas, Piece piece, int left, int top) {
        if (!canvas.isHardwareAccelerated()) {
            canvas.save();
            canvas.translate(left, top);
            commands(canvas, piece);
            canvas.restore();
            return;
        }
        RenderNode node = piece.node;
        node.setPosition(left, top, left + piece.width, top + piece.height);
        if (!node.hasDisplayList()) {
            RecordingCanvas recording = node.beginRecording();
            try {
                commands(recording, piece);
            } finally {
                node.endRecording();
            }
        }
        canvas.drawRenderNode(node);
    }

    /** Runs the commands of a part, which holds no hosted view. */
    private void commands(Canvas canvas, Piece piece) {
        int[] ownInts = ints;
        float[] ownFloats = floats;
        ints = piece.ints;
        floats = piece.floats;
        run(null, canvas, 0, piece.count, 0);
        ints = ownInts;
        floats = ownFloats;
    }

    /**
     * Clips to the path, which has the four edges at {@code from}. The number at {@code at} asks for
     * a layer too, or for the whole pixels next to these edges instead.
     */
    private void clip(Canvas canvas, int at, int from) {
        if (ints[at] == 2) {
            scope(-1, from);
            canvas.save();
            canvas.clipRect(
                    Math.round(floats[from]),
                    Math.round(floats[from + 1]),
                    Math.round(floats[from + 2]),
                    Math.round(floats[from + 3]));
            return;
        }
        boolean layer = ints[at] != 0;
        if (!HARD_CLIPS) {
            canvas.save();
            canvas.clipPath(path);
            if (layer) {
                canvas.saveLayer(
                        floats[from], floats[from + 1], floats[from + 2], floats[from + 3], null);
            }
            return;
        }
        if (layer) {
            scope(-1, from);
            canvas.save();
        }
        scope(at - 1, from);
        around(from);
        canvas.saveLayer(outer, null);
    }

    /** Notes a clip or a group that starts, where clips are hard. */
    private void scope(int at, int from) {
        if (!HARD_CLIPS) {
            return;
        }
        if (2 * open == scopes.length) {
            scopes = Arrays.copyOf(scopes, 2 * scopes.length);
        }
        scopes[2 * open] = at;
        scopes[2 * open + 1] = from;
        open++;
    }

    /** Erases what lies outside the innermost clip, where clips are hard. */
    private void erase(Canvas canvas) {
        if (!HARD_CLIPS) {
            return;
        }
        open--;
        int at = scopes[2 * open];
        if (at < 0) {
            return;
        }
        int from = scopes[2 * open + 1];
        boolean round = ints[at] == CLIP_CORNERS;
        if (round) {
            radii(innerRadii, from + 4, from + 4);
        }
        inner.set(floats[from], floats[from + 1], floats[from + 2], floats[from + 3]);
        around(from);
        canvas.drawDoubleRoundRect(outer, SQUARE, inner, round ? innerRadii : SQUARE, eraser);
    }

    /** Makes the outer rectangle the whole pixels around the four edges at {@code from}. */
    private void around(int from) {
        outer.set(
                (float) Math.floor(floats[from]),
                (float) Math.floor(floats[from + 1]),
                (float) Math.ceil(floats[from + 2]),
                (float) Math.ceil(floats[from + 3]));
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

    /** Draws parts of a bitmap and returns the place of the floats after them. */
    private int parts(Canvas canvas, Paint paint, int at, int from) {
        paint.setShader(shaders[ints[at]]);
        paint.setColor(tint(canvas, ints[at + 1]));
        int count = ints[at + 2];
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
                paint);
        return from + 2 * length;
    }

    /**
     * Returns the color that a paint needs to draw a bitmap in this one. The GPU drawing of Android
     * 10 and 11 does not multiply the color with its alpha when the bitmap has alpha alone, and so
     * adds it to what lies below. A bitmap with colors of its own takes only the alpha.
     */
    private static int tint(Canvas canvas, int color) {
        int alpha = Color.alpha(color);
        if (alpha == 255
                || Build.VERSION.SDK_INT > Build.VERSION_CODES.R
                || !canvas.isHardwareAccelerated()) {
            return color;
        }
        return Color.argb(
                alpha,
                Math.round(Color.red(color) * alpha / 255f),
                Math.round(Color.green(color) * alpha / 255f),
                Math.round(Color.blue(color) * alpha / 255f));
    }

    /**
     * Stretches a bitmap over the rounded rectangle at {@code from}. The canvas moves and not the
     * shader, so an image that scrolls keeps its shader.
     */
    private void image(Canvas canvas, int at, int from) {
        float width = floats[from + 2] - floats[from];
        float height = floats[from + 3] - floats[from + 1];
        images.setShader(imageShader(ints[at + 2], ints[at], even(width), even(height)));
        images.setColor(tint(canvas, ints[at + 1]));
        canvas.save();
        canvas.translate(floats[from], floats[from + 1]);
        float radius = floats[from + 4];
        if (radius == floats[from + 5]
                && radius == floats[from + 6]
                && radius == floats[from + 7]) {
            canvas.drawRoundRect(0, 0, width, height, radius, radius, images);
        } else {
            radii(outerRadii, from + 4, from + 4);
            path.rewind();
            path.addRoundRect(0, 0, width, height, outerRadii, Path.Direction.CW);
            canvas.drawPath(path, images);
        }
        canvas.restore();
    }

    /** Returns a shader that stretches the bitmap to this size, and makes it when it is not one. */
    private BitmapShader imageShader(int shader, int number, float width, float height) {
        if (shader >= imageBitmaps.length) {
            int length = imageBitmaps.length;
            imageShaders = Arrays.copyOf(imageShaders, shader + 16);
            imageSizes = Arrays.copyOf(imageSizes, 2 * shader + 32);
            imageBitmaps = Arrays.copyOf(imageBitmaps, shader + 16);
            Arrays.fill(imageBitmaps, length, shader + 16, -1);
        }
        if (imageBitmaps[shader] == number
                && imageSizes[2 * shader] == width
                && imageSizes[2 * shader + 1] == height) {
            return imageShaders[shader];
        }
        Bitmap bitmap = bitmaps[number];
        imageBitmaps[shader] = number;
        imageSizes[2 * shader] = width;
        imageSizes[2 * shader + 1] = height;
        imageShaders[shader] =
                new BitmapShader(bitmap, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP);
        matrix.setScale(width / bitmap.getWidth(), height / bitmap.getHeight());
        imageShaders[shader].setLocalMatrix(matrix);
        return imageShaders[shader];
    }

    /** Rounds a length to a small part of a pixel, because it depends a little on its place. */
    private static float even(float length) {
        return Math.round(length * 256) / 256f;
    }

    /**
     * Draws a free path at the place and in the scale at {@code from}, in the color of the paint or
     * with a gradient, whose number is -1 when there is none.
     */
    private void freePath(Canvas canvas, int number, int gradient, Paint paint, int from) {
        if (gradient >= 0) {
            paint.setShader(gradients[gradient]);
        }
        canvas.save();
        canvas.translate(floats[from], floats[from + 1]);
        canvas.scale(floats[from + 2], floats[from + 2]);
        canvas.drawPath(paths[number], paint);
        canvas.restore();
        if (gradient >= 0) {
            paint.setShader(null);
        }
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

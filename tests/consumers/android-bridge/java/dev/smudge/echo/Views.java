package dev.smudge.echo;

import android.app.Activity;
import android.content.Context;
import android.graphics.Canvas;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import dev.smudge.SmudgeHandler;
import dev.smudge.SmudgeReply;
import dev.smudge.SmudgeSender;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** Makes the views that the app shows in its layout, and notes what becomes of them. */
public final class Views implements SmudgeHandler {
    /** What happened, oldest first. */
    public static final List<String> SEEN = Collections.synchronizedList(new ArrayList<>());

    /** How often the plain view was measured, laid out and drawn. */
    public static final int[] COUNTS = new int[3];

    /** How often the view that grows was laid out. */
    public static final int[] LATE = new int[1];

    /** How often the view that never rests got another height. */
    public static final int[] SWINGS = new int[1];

    private static final int YELLOW = 0xffd0d010;
    private static final int SWING = 0xff80e020;
    private static final int RED = 0xffd01010;
    private static final int CYAN = 0xff10c0c0;

    private static SmudgeSender app;

    /** Whether the plain view draws itself for every refresh. */
    private static boolean moves;

    private static View plain;

    /** Whether the views that throw do so while they draw. */
    private static boolean fails;

    private static View drawn;

    private static View late;

    /** How many pixels high the view that grows wants to be. */
    private static int wanted;

    /** Whether the handler makes no view that grows. */
    private static boolean refuses;

    /** Tells the app to do something. */
    public static void tell(String command) {
        app.event(command.getBytes(StandardCharsets.UTF_8));
    }

    /** Has the plain view draw itself again and again, or stops that. */
    public static void move(boolean on) {
        moves = on;
        plain.invalidate();
    }

    /** Sets the visibility of the plain view, as a handler does that has nothing to show. */
    public static void see(int visibility) {
        plain.setVisibility(visibility);
    }

    /** Has the view that throws while it draws do so now. */
    public static void fail(boolean on) {
        fails = on;
        drawn.invalidate();
    }

    /** Has the view that grows ask for another height, as an ad does once it has loaded. */
    public static void grow(int pixels) {
        wanted = pixels;
        late.requestLayout();
    }

    /** Has the handler make no view that grows any more. */
    public static void refuse(boolean on) {
        refuses = on;
    }

    @Override
    public void onCreate(Activity activity, SmudgeSender sender) {
        app = sender;
        SEEN.add("create");
    }

    @Override
    public void onDestroy(Activity activity) {
        SEEN.add("destroy");
    }

    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {
        reply.ok(message);
    }

    @Override
    public View onCreateView(Activity activity, String name) {
        SEEN.add("make " + name);
        switch (name) {
            case "plain":
                plain = new Plain(activity);
                return plain;
            case "late":
                late = refuses ? null : new Late(activity);
                return late;
            case "swing":
                return new Swing(activity);
            case "surface":
                return surface(activity);
            case "measure":
            case "layout":
            case "draw":
                View bad = new Bad(activity, name);
                drawn = name.equals("draw") ? bad : drawn;
                return bad;
            default:
                return null;
        }
    }

    @Override
    public void onDestroyView(Activity activity, String name, View view) {
        SEEN.add("end " + name + (view.getParent() == null ? "" : " in the window"));
        plain = plain == view ? null : plain;
        drawn = drawn == view ? null : drawn;
        late = late == view ? null : late;
    }

    private static View surface(Context context) {
        SurfaceView view = new SurfaceView(context);
        view.getHolder()
                .addCallback(
                        new SurfaceHolder.Callback() {
                            @Override
                            public void surfaceCreated(SurfaceHolder holder) {}

                            @Override
                            public void surfaceChanged(
                                    SurfaceHolder holder, int format, int width, int height) {
                                Canvas canvas = holder.lockCanvas();
                                canvas.drawColor(CYAN);
                                holder.unlockCanvasAndPost(canvas);
                            }

                            @Override
                            public void surfaceDestroyed(SurfaceHolder holder) {}
                        });
        return view;
    }

    /** Throws in one of the calls that Android makes. */
    private static final class Bad extends View {
        private final String where;

        Bad(Context context, String where) {
            super(context);
            this.where = where;
        }

        private void at(String here) {
            if (where.equals(here)) {
                throw new IllegalStateException("a text that the log must not have");
            }
        }

        @Override
        protected void onMeasure(int width, int height) {
            at("measure");
            super.onMeasure(width, height);
        }

        @Override
        protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
            at("layout");
        }

        @Override
        protected void onDraw(Canvas canvas) {
            canvas.save();
            if (fails) {
                at("draw");
            }
        }
    }

    private static final class Late extends View {
        Late(Context context) {
            super(context);
            setBackgroundColor(YELLOW);
        }

        @Override
        protected void onMeasure(int width, int height) {
            boolean free = MeasureSpec.getMode(height) == MeasureSpec.UNSPECIFIED;
            setMeasuredDimension(
                    MeasureSpec.getSize(width), free ? wanted : MeasureSpec.getSize(height));
        }

        @Override
        protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
            LATE[0]++;
        }
    }

    /** Wants to be low while it is high, and high while it is low. */
    private static final class Swing extends View {
        Swing(Context context) {
            super(context);
            setBackgroundColor(SWING);
        }

        @Override
        protected void onMeasure(int width, int height) {
            float density = getResources().getDisplayMetrics().density;
            int wants = Math.round((getHeight() < 60 * density ? 80 : 40) * density);
            boolean free = MeasureSpec.getMode(height) == MeasureSpec.UNSPECIFIED;
            setMeasuredDimension(
                    MeasureSpec.getSize(width), free ? wants : MeasureSpec.getSize(height));
        }

        @Override
        protected void onSizeChanged(int width, int height, int oldWidth, int oldHeight) {
            SWINGS[0]++;
            post(this::requestLayout);
        }
    }

    private static final class Plain extends View {
        Plain(Context context) {
            super(context);
        }

        @Override
        protected void onMeasure(int width, int height) {
            COUNTS[0]++;
            super.onMeasure(width, height);
        }

        @Override
        protected void onLayout(boolean changed, int left, int top, int right, int bottom) {
            COUNTS[1]++;
        }

        @Override
        protected void onDraw(Canvas canvas) {
            COUNTS[2]++;
            canvas.drawColor(RED);
            if (moves) {
                postInvalidateOnAnimation();
            }
        }
    }
}

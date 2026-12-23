package dev.smudge;

import android.app.Activity;
import android.app.UiModeManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.content.res.TypedArray;
import android.database.ContentObserver;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.fonts.Font;
import android.graphics.text.PositionedGlyphs;
import android.graphics.text.TextRunShaper;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.MessageQueue.OnFileDescriptorEventListener;
import android.os.ParcelFileDescriptor;
import android.provider.Settings;
import android.system.ErrnoException;
import android.system.Os;
import android.view.View;
import android.view.Window;
import android.view.WindowInsetsController;
import android.view.WindowManager.LayoutParams;
import android.window.BackEvent;
import android.window.OnBackAnimationCallback;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;
import java.io.File;

/** The activity of an app, which shows it in one view that covers the whole window. */
public final class SmudgeActivity extends Activity {
    /** Readable while the app has work that no call brings. Open as long as the process lives. */
    private static ParcelFileDescriptor wakes;

    private SmudgeView view;
    private SavedState saved;

    /** Whether the app takes the back action, and what Android calls for it since version 13. */
    private boolean takesBack;

    private Object callback;

    @SuppressWarnings("deprecation")
    private static final int LIGHT_BARS =
            View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR | View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR;

    /** What the last picture said about the icons in the system's bars, or -1 before one. */
    private int darkIcons = -1;

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        Permissions.created(this, state);
        FileRequests.created(this, state);
        load();
        if (state == null) {
            Notifications.opened(getIntent());
        }
        coverScreen();
        saved = new SavedState(this, state);
        view = new SmudgeView(this);
        setContentView(view);
        view.create();
        view.requestFocus();
    }

    /** Gives the window the color of the new theme, which Android leaves as it was. */
    @Override
    public void onConfigurationChanged(Configuration configuration) {
        super.onConfigurationChanged(configuration);
        Context changed = createConfigurationContext(configuration);
        changed.setTheme(getApplicationInfo().theme);
        TypedArray theme =
                changed.obtainStyledAttributes(new int[] {android.R.attr.windowBackground});
        getWindow().setBackgroundDrawable(theme.getDrawable(0));
        theme.recycle();
    }

    /** A tap on a notification comes here while the app is open. */
    @Override
    protected void onNewIntent(Intent intent) {
        super.onNewIntent(intent);
        Notifications.opened(intent);
    }

    @Override
    protected void onStart() {
        super.onStart();
        view.started();
    }

    @Override
    protected void onResume() {
        super.onResume();
        view.paused(false);
        Documents.settle(this);
    }

    /** Two windows can be on the screen at once, and the app follows the person to the other one. */
    @Override
    public void onTopResumedActivityChanged(boolean top) {
        if (top) {
            view.chosen();
        }
    }

    @Override
    protected void onPause() {
        endIfFinishing();
        view.paused(true);
        super.onPause();
    }

    @Override
    protected void onStop() {
        endIfFinishing();
        view.stopped();
        super.onStop();
    }

    @Override
    protected void onSaveInstanceState(Bundle state) {
        super.onSaveInstanceState(state);
        Permissions.save(this, state);
        FileRequests.save(this, state);
        saved.save(state, view.number);
    }

    @Override
    protected void onDestroy() {
        Permissions.destroyed(this);
        FileRequests.destroyed(this);
        endIfFinishing();
        view.end(false);
        super.onDestroy();
    }

    @Override
    protected void onActivityResult(int number, int result, Intent data) {
        super.onActivityResult(number, result, data);
        FileRequests.answered(this, number, result, data);
    }

    @Override
    public void onTrimMemory(int level) {
        super.onTrimMemory(level);
        if (level >= TRIM_MEMORY_UI_HIDDEN) {
            view.trim();
        }
    }

    @Override
    public void onRequestPermissionsResult(int number, String[] permissions, int[] answers) {
        super.onRequestPermissionsResult(number, permissions, answers);
        Permissions.answered(this, number, permissions, answers);
    }

    /**
     * Lets the app take the back action, or leaves it to Android with its own animation. Android
     * asks a callback only while it is registered.
     */
    void takeBack(boolean takes) {
        if (takes == takesBack) {
            return;
        }
        takesBack = takes;
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            return;
        }
        if (takes) {
            OnBackInvokedCallback added = view::back;
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                added = new Gesture(view);
            }
            getOnBackInvokedDispatcher()
                    .registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, added);
            callback = added;
        } else {
            getOnBackInvokedDispatcher()
                    .unregisterOnBackInvokedCallback((OnBackInvokedCallback) callback);
            callback = null;
        }
    }

    /** Makes the icons in the system's bars show on what the app draws behind each. */
    @SuppressWarnings("deprecation")
    void darkenIcons(int bars) {
        if (bars == darkIcons) {
            return;
        }
        darkIcons = bars;
        boolean top = (bars & Replay.DARK_ICONS) != 0;
        boolean bottom = (bars & Replay.DARK_ICONS_BELOW) != 0;
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            int status = WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS;
            int navigation = WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS;
            getWindow()
                    .getInsetsController()
                    .setSystemBarsAppearance(
                            (top ? status : 0) | (bottom ? navigation : 0), status | navigation);
            return;
        }
        View decor = getWindow().getDecorView();
        decor.setSystemUiVisibility(
                decor.getSystemUiVisibility() & ~LIGHT_BARS
                        | (top ? View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR : 0)
                        | (bottom ? View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR : 0));
    }

    /** Tells the app how far the back gesture has come. */
    private static final class Gesture implements OnBackAnimationCallback {
        private final SmudgeView view;

        Gesture(SmudgeView view) {
            this.view = view;
        }

        @Override
        public void onBackStarted(BackEvent event) {
            onBackProgressed(event);
        }

        @Override
        public void onBackProgressed(BackEvent event) {
            view.backMoves(event.getProgress(), event.getSwipeEdge());
        }

        @Override
        public void onBackCancelled() {
            view.backStops();
        }

        @Override
        public void onBackInvoked() {
            view.back();
        }
    }

    /** Android calls this up to version 12. */
    @Override
    @SuppressWarnings("deprecation")
    public void onBackPressed() {
        if (takesBack) {
            view.back();
        } else {
            super.onBackPressed();
        }
    }

    /** Ends the app before the next activity can open, which can be before {@link #onDestroy}. */
    private void endIfFinishing() {
        if (isFinishing()) {
            view.end(true);
            saved.forget();
        }
    }

    /** Loads the library that the manifest names, and calls it whenever it has work. */
    private void load() {
        if (wakes != null) {
            return;
        }
        try {
            ActivityInfo info =
                    getPackageManager()
                            .getActivityInfo(getComponentName(), PackageManager.GET_META_DATA);
            System.loadLibrary(info.metaData.getString("android.app.lib_name"));
        } catch (PackageManager.NameNotFoundException error) {
            throw new IllegalStateException(error);
        }
        if (Native.systemFonts()) {
            nameUpdatedEmojiFont();
        }
        int descriptor = Native.wakes(System.nanoTime());
        if (descriptor < 0) {
            throw new IllegalStateException("no other thread could wake the app");
        }
        wakes = ParcelFileDescriptor.adoptFd(descriptor);
        Reminders.started(getApplicationContext());
        getApplicationContext()
                .getContentResolver()
                .registerContentObserver(
                        Settings.Global.getUriFor(Settings.Global.ANIMATOR_DURATION_SCALE),
                        false,
                        new ContentObserver(new Handler(Looper.getMainLooper())) {
                            @Override
                            public void onChange(boolean self) {
                                SmudgeView.appearanceChanged();
                            }
                        });
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            getApplicationContext()
                    .getSystemService(UiModeManager.class)
                    .addContrastChangeListener(
                            getMainExecutor(), contrast -> SmudgeView.appearanceChanged());
        }
        Looper.getMainLooper()
                .getQueue()
                .addOnFileDescriptorEventListener(
                        wakes.getFileDescriptor(),
                        OnFileDescriptorEventListener.EVENT_INPUT,
                        (readable, events) -> {
                            SmudgeView.follow(Native.woke());
                            return OnFileDescriptorEventListener.EVENT_INPUT;
                        });
    }

    /**
     * Names the emoji font in an environment variable when Android has updated it: its face in the
     * file, a space and the path. The new file lies in a directory that apps cannot list, so this
     * asks which font Android itself uses.
     */
    private static void nameUpdatedEmojiFont() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            return;
        }
        String emoji = "\ud83d\ude00";
        int length = emoji.length();
        PositionedGlyphs glyphs =
                TextRunShaper.shapeTextRun(
                        emoji, 0, length, 0, length, 0, 0, false, new Paint());
        Font font = glyphs.glyphCount() > 0 ? glyphs.getFont(0) : null;
        File file = font != null ? font.getFile() : null;
        if (file == null || !file.getPath().startsWith("/data/fonts/")) {
            return;
        }
        try {
            Os.setenv("SMUDGE_EMOJI_FONT", font.getTtcIndex() + " " + file.getPath(), true);
        } catch (ErrnoException error) {
            throw new IllegalStateException(error);
        }
    }

    /**
     * Lets the view reach behind the system bars and the camera, and leaves the bars transparent.
     * Android 15 does so by itself and ignores most of these calls. The decor view comes first,
     * because the theme replaces what was set before it exists.
     */
    @SuppressWarnings("deprecation")
    private void coverScreen() {
        Window window = getWindow();
        View decor = window.getDecorView();
        window.addFlags(LayoutParams.FLAG_DRAWS_SYSTEM_BAR_BACKGROUNDS);
        window.setStatusBarColor(Color.TRANSPARENT);
        window.setNavigationBarColor(Color.TRANSPARENT);
        window.setStatusBarContrastEnforced(false);
        window.setNavigationBarContrastEnforced(false);
        LayoutParams attributes = window.getAttributes();
        attributes.layoutInDisplayCutoutMode =
                Build.VERSION.SDK_INT >= Build.VERSION_CODES.R
                        ? LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                        : LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
        window.setAttributes(attributes);
        decor.setSystemUiVisibility(
                decor.getSystemUiVisibility() & LIGHT_BARS
                        | View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                        | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN
                        | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION);
    }
}

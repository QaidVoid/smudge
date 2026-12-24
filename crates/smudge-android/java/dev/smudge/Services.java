package dev.smudge;

import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.Build;
import android.os.PersistableBundle;
import android.util.Log;
import android.view.HapticFeedbackConstants;
import java.nio.charset.StandardCharsets;

/** What the app asks of Android besides its window: the clipboard, links and what a finger feels. */
final class Services {
    static final int COPY = 1;
    static final int COPY_SECRET = 2;
    static final int CUT = 3;
    static final int CUT_SECRET = 4;
    static final int OPEN = 5;

    static final int WANTS_COPY = 6;
    static final int WANTS_CUT = 7;
    static final int WANTS_PASTE = 8;
    static final int HAS_COPY = 9;
    static final int READ = 10;
    static final int HAS_TEXT = 11;
    static final int WANTS_ALL = 12;
    static final int CLOSED = 13;

    static final int TICK = 14;
    static final int LONG_PRESS = 15;
    static final int CONFIRM = 16;
    static final int REJECT = 17;

    /** How much is carried out before the thread gets to do something else. */
    private static final int BATCH = 64;

    /** The clipboard, once a view exists. */
    private static ClipboardManager clipboard;

    /** Whether Rust knows that the clipboard has text. */
    private static boolean text;

    /** Whether {@link #run} runs. */
    private static boolean running;

    private Services() {}

    /**
     * Follows whether the clipboard has text. Android tells an app without the focus that there is
     * nothing, so each change of the focus asks again.
     */
    static void attach(SmudgeView view) {
        if (clipboard == null) {
            Context app = view.getContext().getApplicationContext();
            clipboard = app.getSystemService(ClipboardManager.class);
            clipboard.addPrimaryClipChangedListener(Services::look);
        }
        view.getViewTreeObserver()
                .addOnWindowFocusChangeListener(focused -> look());
    }

    /** Reads only the description. Android tells the person when an app reads the content. */
    private static void look() {
        ClipDescription description = clipboard.getPrimaryClipDescription();
        boolean found =
                description != null
                        && (description.hasMimeType(ClipDescription.MIMETYPE_TEXT_PLAIN)
                                || description.hasMimeType(ClipDescription.MIMETYPE_TEXT_HTML));
        if (found != text) {
            text = found;
            Native.clip(found);
        }
    }

    /**
     * Returns the text of each item in a line of its own, or null when there is none. What lies
     * behind an address counts as none, because another app would have to deliver it meanwhile.
     */
    private static String read() {
        StringBuilder all = null;
        try {
            ClipData clip = clipboard.getPrimaryClip();
            for (int item = 0; clip != null && item < clip.getItemCount(); item++) {
                CharSequence next = clip.getItemAt(item).getText();
                if (next != null) {
                    all = all == null ? new StringBuilder() : all.append('\n');
                    all.append(next);
                }
            }
        } catch (RuntimeException error) {
            Log.w("smudge", "the clipboard cannot be read: " + error.getClass().getName());
        }
        return all == null ? null : all.toString();
    }

    /**
     * Carries out what the app asked for during the last call. The app can copy without a view, as
     * one does that clears the clipboard when it is left, and then {@code view} is null.
     */
    static void run(SmudgeView view) {
        if (running) {
            return;
        }
        running = true;
        try {
            for (int count = 0; count < BATCH; count++) {
                int service = Native.service();
                if (service == 0) {
                    return;
                }
                if (service >= TICK) {
                    if (view != null) {
                        view.performHapticFeedback(effect(service));
                    }
                    continue;
                }
                String text = StandardCharsets.UTF_8.decode(Native.serviceText()).toString();
                if (service == OPEN) {
                    SmudgeView.follow(Native.opened(view != null && open(view.getContext(), text)));
                    continue;
                }
                if (service == READ) {
                    String pasted = view == null ? null : read();
                    if (pasted != null) {
                        SmudgeView.follow(Native.clipboard(view.number, 0, HAS_TEXT, pasted));
                    }
                    continue;
                }
                boolean copied = copy(text, service == COPY_SECRET || service == CUT_SECRET);
                if (copied && view != null) {
                    SmudgeView.follow(Native.clipboard(view.number, 0, HAS_COPY, null));
                }
            }
            SmudgeView.turnSoon();
        } finally {
            running = false;
        }
    }

    /**
     * Returns Android's name for an effect. Before Android 11 there is none for success and failure,
     * so those of a key and of a long press stand in.
     */
    private static int effect(int service) {
        boolean named = Build.VERSION.SDK_INT >= Build.VERSION_CODES.R;
        switch (service) {
            case TICK:
                return HapticFeedbackConstants.CLOCK_TICK;
            case CONFIRM:
                return named
                        ? HapticFeedbackConstants.CONFIRM
                        : HapticFeedbackConstants.VIRTUAL_KEY;
            case REJECT:
                return named ? HapticFeedbackConstants.REJECT : HapticFeedbackConstants.LONG_PRESS;
            default:
                return HapticFeedbackConstants.LONG_PRESS;
        }
    }

    /** Returns whether the clipboard took the text. */
    private static boolean copy(String text, boolean secret) {
        ClipData clip = ClipData.newPlainText(null, text);
        if (secret) {
            PersistableBundle extras = new PersistableBundle();
            extras.putBoolean(ClipDescription.EXTRA_IS_SENSITIVE, true);
            clip.getDescription().setExtras(extras);
        }
        try {
            clipboard.setPrimaryClip(clip);
            return true;
        } catch (RuntimeException error) {
            Log.w("smudge", "the clipboard takes no text: " + error.getClass().getName());
            return false;
        }
    }

    /** Opens a link in an app that takes links from others, and returns whether one took it. */
    private static boolean open(Context context, String url) {
        Uri link = Uri.parse(url).normalizeScheme();
        try {
            context.startActivity(
                    new Intent(Intent.ACTION_VIEW, link).addCategory(Intent.CATEGORY_BROWSABLE));
            return true;
        } catch (ActivityNotFoundException error) {
            return false;
        } catch (RuntimeException error) {
            Log.w("smudge", "the link does not open: " + error.getClass().getName());
            return false;
        }
    }
}

package dev.smudge;

import android.content.ActivityNotFoundException;
import android.content.ClipData;
import android.content.ClipDescription;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import android.os.PersistableBundle;
import android.util.Log;
import android.view.KeyEvent;
import java.nio.charset.StandardCharsets;

/** What the app asks of Android besides its window: the clipboard and links. */
final class Services {
    static final int COPY = 1;
    static final int COPY_SECRET = 2;
    static final int CUT = 3;
    static final int CUT_SECRET = 4;
    static final int OPEN = 5;

    static final int WANTS_COPY = 6;
    static final int WANTS_CUT = 7;
    static final int WANTS_PASTE = 8;
    static final int HAS_CUT = 9;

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
     * Follows whether the clipboard has text, and takes the keys for it. Android tells an app
     * without the focus that there is nothing, so each change of the focus asks again.
     */
    static void attach(SmudgeView view) {
        if (clipboard == null) {
            Context app = view.getContext().getApplicationContext();
            clipboard = app.getSystemService(ClipboardManager.class);
            clipboard.addPrimaryClipChangedListener(Services::look);
        }
        view.getViewTreeObserver()
                .addOnWindowFocusChangeListener(focused -> look());
        view.addOnUnhandledKeyEventListener((shown, event) -> key(view, event));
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

    /** Takes a key that copies, cuts or pastes, and returns whether it was one. */
    static boolean key(SmudgeView view, KeyEvent event) {
        boolean control = event.hasModifiers(KeyEvent.META_CTRL_ON);
        int action;
        switch (event.getKeyCode()) {
            case KeyEvent.KEYCODE_C:
                action = control ? WANTS_COPY : 0;
                break;
            case KeyEvent.KEYCODE_X:
                action = control ? WANTS_CUT : 0;
                break;
            case KeyEvent.KEYCODE_V:
                action = control ? WANTS_PASTE : 0;
                break;
            case KeyEvent.KEYCODE_COPY:
                action = WANTS_COPY;
                break;
            case KeyEvent.KEYCODE_CUT:
                action = WANTS_CUT;
                break;
            case KeyEvent.KEYCODE_PASTE:
                action = WANTS_PASTE;
                break;
            default:
                return false;
        }
        if (action != 0 && event.getAction() == KeyEvent.ACTION_DOWN) {
            edit(view, action);
        }
        return action != 0;
    }

    /** Lets the app copy, cut or paste where its focus is. Reads the clipboard for a paste only. */
    static void edit(SmudgeView view, int action) {
        String pasted = null;
        if (action == WANTS_PASTE) {
            pasted = read();
            if (pasted == null) {
                return;
            }
        }
        SmudgeView.follow(Native.clipboard(view.number, action, pasted));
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
                String text = StandardCharsets.UTF_8.decode(Native.serviceText()).toString();
                if (service == OPEN) {
                    SmudgeView.follow(Native.opened(view != null && open(view.getContext(), text)));
                    continue;
                }
                boolean cut = service == CUT || service == CUT_SECRET;
                boolean copied = copy(text, service == COPY_SECRET || service == CUT_SECRET);
                if (cut && copied && view != null) {
                    SmudgeView.follow(Native.clipboard(view.number, HAS_CUT, null));
                }
            }
            SmudgeView.turnSoon();
        } finally {
            running = false;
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

package dev.smudge;

import android.graphics.Rect;
import android.os.Build;
import android.view.ActionMode;
import android.view.HapticFeedbackConstants;
import android.view.Menu;
import android.view.MenuItem;
import android.view.View;
import android.view.ViewConfiguration;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

/**
 * The system's floating menu over the focused field. Every answer from Rust says what it holds and
 * where it stands.
 *
 * <p>It holds the four items of a text field only. The ones that other apps add for a selected text
 * would hand them that text, so they are missing.
 */
final class SmudgeMenu extends ActionMode.Callback2 {
    static final int MENU = 15;
    static final int MENU_LEFT = 16;
    static final int MENU_TOP = 17;
    static final int MENU_RIGHT = 18;
    static final int MENU_BOTTOM = 19;
    static final int MENU_TEXT_X = 20;
    static final int MENU_TEXT_Y = 21;

    static final int TICK = 8192;

    static final int MENU_CUT = 1;
    static final int MENU_COPY = 2;
    static final int MENU_PASTE = 4;
    static final int MENU_ALL = 8;

    static final int FROM_KEYS = 0;
    static final int FROM_MENU = -1;

    /** How long the text rests before the menu comes back, in milliseconds. */
    private static final long REST = 200;

    private final SmudgeView view;
    private final Rect place = new Rect();
    private final Runnable open = this::open;

    /** Where the text of the field starts, which changes while anything scrolls it. */
    private int textX;

    private int textY;

    /** The items that Rust asked for last, or zero without a menu. */
    private int items;

    /** The open menu, or null. */
    private ActionMode mode;

    /** What Android calls for the back action while the menu is wanted, since version 13. */
    private Object callback;

    SmudgeMenu(SmudgeView view) {
        this.view = view;
    }

    /**
     * Follows the last answer. A new menu waits as long as a second tap can take, because that would
     * close it again.
     */
    void answer(int requests) {
        if ((requests & TICK) != 0) {
            view.performHapticFeedback(HapticFeedbackConstants.TEXT_HANDLE_MOVE);
        }
        int items = Replay.header(MENU);
        if (items == 0) {
            if (this.items != 0) {
                close();
            }
            return;
        }
        boolean waits = this.items != 0;
        boolean other = this.items != items;
        this.items = items;
        int left = Replay.header(MENU_LEFT);
        int top = Replay.header(MENU_TOP);
        int right = Replay.header(MENU_RIGHT);
        int bottom = Replay.header(MENU_BOTTOM);
        boolean moved =
                place.left != left
                        || place.top != top
                        || place.right != right
                        || place.bottom != bottom;
        place.set(left, top, right, bottom);
        int x = Replay.header(MENU_TEXT_X);
        int y = Replay.header(MENU_TEXT_Y);
        boolean scrolled = textX != x || textY != y;
        textX = x;
        textY = y;
        if (!waits) {
            takeBack();
            view.postDelayed(open, ViewConfiguration.getDoubleTapTimeout());
        } else if (mode != null) {
            if (other) {
                mode.invalidate();
            }
            if (moved) {
                mode.invalidateContentRect();
            }
            if (scrolled) {
                mode.hide(REST);
            }
        }
    }

    /** Closes the menu and leaves the selection as it is. */
    void close() {
        items = 0;
        leaveBack();
        view.removeCallbacks(open);
        ActionMode closing = mode;
        if (closing != null) {
            mode = null;
            closing.finish();
        }
    }

    /** Whether the menu is open or about to open. */
    boolean isWanted() {
        return items != 0;
    }

    /** Takes the back action, which ends the selection and does nothing else. */
    void back() {
        SmudgeView.follow(Native.clipboard(view.number, FROM_MENU, Services.CLOSED, null));
    }

    private void open() {
        if (view.isFocused()) {
            mode = view.startActionMode(this, ActionMode.TYPE_FLOATING);
        } else {
            back();
        }
    }

    private void takeBack() {
        if (callback == null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            OnBackInvokedDispatcher dispatcher = view.findOnBackInvokedDispatcher();
            if (dispatcher != null) {
                OnBackInvokedCallback added = this::back;
                dispatcher.registerOnBackInvokedCallback(
                        OnBackInvokedDispatcher.PRIORITY_OVERLAY, added);
                callback = added;
            }
        }
    }

    private void leaveBack() {
        if (callback != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            OnBackInvokedDispatcher dispatcher = view.findOnBackInvokedDispatcher();
            if (dispatcher != null) {
                dispatcher.unregisterOnBackInvokedCallback((OnBackInvokedCallback) callback);
            }
            callback = null;
        }
    }

    @Override
    public boolean onCreateActionMode(ActionMode mode, Menu menu) {
        return onPrepareActionMode(mode, menu);
    }

    @Override
    public boolean onPrepareActionMode(ActionMode mode, Menu menu) {
        menu.clear();
        add(menu, MENU_CUT, android.R.id.cut, android.R.string.cut);
        add(menu, MENU_COPY, android.R.id.copy, android.R.string.copy);
        add(menu, MENU_PASTE, android.R.id.paste, android.R.string.paste);
        add(menu, MENU_ALL, android.R.id.selectAll, android.R.string.selectAll);
        return true;
    }

    private void add(Menu menu, int item, int id, int label) {
        if ((items & item) != 0) {
            menu.add(Menu.NONE, id, Menu.NONE, label);
        }
    }

    @Override
    public boolean onActionItemClicked(ActionMode mode, MenuItem item) {
        int id = item.getItemId();
        int action = Services.WANTS_ALL;
        if (id == android.R.id.cut) {
            action = Services.WANTS_CUT;
        } else if (id == android.R.id.copy) {
            action = Services.WANTS_COPY;
        } else if (id == android.R.id.paste) {
            action = Services.WANTS_PASTE;
        }
        SmudgeView.follow(Native.clipboard(view.number, FROM_MENU, action, null));
        return true;
    }

    @Override
    public void onGetContentRect(ActionMode mode, View view, Rect place) {
        place.set(this.place);
    }

    /** Android also ends the menu by itself, as when another view of the window opens one. */
    @Override
    public void onDestroyActionMode(ActionMode ended) {
        if (ended == mode) {
            mode = null;
            back();
        }
    }
}

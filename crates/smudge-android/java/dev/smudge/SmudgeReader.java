package dev.smudge;

import android.os.Bundle;
import android.view.InputDevice;
import android.view.MotionEvent;
import android.view.View;
import android.view.ViewParent;
import android.view.accessibility.AccessibilityManager;
import android.view.accessibility.AccessibilityNodeInfo;
import android.view.accessibility.AccessibilityNodeInfo.AccessibilityAction;
import android.view.accessibility.AccessibilityNodeProvider;

/** Answers a screen reader for what the app shows in one view, and does in it what the reader asks. */
final class SmudgeReader extends AccessibilityNodeProvider
        implements AccessibilityManager.AccessibilityStateChangeListener {
    private final SmudgeView view;
    private final AccessibilityManager manager;

    /** Whether the reader has lost its place, and nothing near it can be read yet. */
    private boolean lost;

    SmudgeReader(SmudgeView view) {
        this.view = view;
        manager = view.getContext().getSystemService(AccessibilityManager.class);
        manager.addAccessibilityStateChangeListener(this);
    }

    /** Lets go of the view, which has ended. */
    void end() {
        manager.removeAccessibilityStateChangeListener(this);
    }

    /** Returns whether something reads what is on the screen. */
    boolean isOn() {
        return manager.isEnabled();
    }

    @Override
    public void onAccessibilityStateChanged(boolean on) {
        if (!on) {
            Native.unread();
        }
    }

    @Override
    public AccessibilityNodeInfo createAccessibilityNodeInfo(int id) {
        AccessibilityNodeInfo info = Native.node(view, view.number, id);
        if (info != null && id == View.NO_ID) {
            join(info);
        } else if (info != null && Hosted.any()) {
            fill(info, Native.hosted(view.number, id));
        }
        if (info != null && lost) {
            lost = false;
            view.post(this::tell);
        }
        return info;
    }

    /** The node of the whole view is joined to what is around it. */
    private void join(AccessibilityNodeInfo info) {
        ViewParent parent = view.getParentForAccessibility();
        if (parent instanceof View) {
            info.setParent((View) parent);
        }
    }

    /**
     * Puts a hosted view into the node of its element. The reader stops at the view and not at the
     * element, which has nothing of its own to say.
     */
    private void fill(AccessibilityNodeInfo info, int number) {
        if (number == 0) {
            return;
        }
        info.setFocusable(false);
        info.removeAction(AccessibilityAction.ACTION_FOCUS);
        HostedFrame frame = Hosted.shown(view, number);
        if (frame != null) {
            info.addChild(frame);
        }
    }

    /** Names the node of the element that a hosted view stands in, once the reader knows that. */
    void place(AccessibilityNodeInfo info, int number) {
        info.setParent(view, Native.slot(view.number, number));
    }

    void visits(int number) {
        Native.visits(view.number, number);
    }

    /** Takes the reader on from a hosted view that is about to go, once no other call runs. */
    void leaves(int number) {
        view.post(() -> follow(Native.leaves(view.number, number)));
    }

    /** Raises what the reader has to hear, and takes it back to a hosted view. */
    void tell() {
        int number = Native.tell(view);
        HostedFrame frame = Hosted.shown(view, number);
        lost = number != 0 && frame == null;
        if (frame != null) {
            frame.read();
        }
    }

    /** Without an answer Android takes the node of the whole view, which is joined to the rest. */
    @Override
    public AccessibilityNodeInfo findFocus(int kind) {
        AccessibilityNodeInfo found = Native.focused(view, view.number, kind);
        boolean whole =
                found != null && found.equals(Native.node(view, view.number, View.NO_ID));
        return whole ? null : found;
    }

    @Override
    public boolean performAction(int id, int action, Bundle arguments) {
        CharSequence text =
                arguments == null
                        ? null
                        : arguments.getCharSequence(
                                AccessibilityNodeInfo.ACTION_ARGUMENT_SET_TEXT_CHARSEQUENCE);
        return follow(
                Native.act(
                        view.number, id, action, arguments, text == null ? null : text.toString()));
    }

    /**
     * Whether a finger explores the screen, which Android sends like a mouse that hovers. A real
     * mouse hovers for the app.
     */
    boolean explores(MotionEvent event) {
        return manager.isEnabled()
                && manager.isTouchExplorationEnabled()
                && !event.isFromSource(InputDevice.SOURCE_MOUSE);
    }

    /** Takes a finger that explores the screen. It leaves the app where it is on a hosted view. */
    void hover(MotionEvent event) {
        boolean away = Hosted.under(view, event.getX(), event.getY(), true) != null;
        int action = away ? MotionEvent.ACTION_HOVER_EXIT : event.getActionMasked();
        follow(Native.hover(view.number, action, event.getX(), event.getY()));
    }

    /** The memory is zero when the app runs code of its own, which nothing may interrupt. */
    private static boolean follow(int memory) {
        return memory != 0 && SmudgeView.follow(memory);
    }
}

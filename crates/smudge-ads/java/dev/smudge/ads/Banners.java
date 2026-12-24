package dev.smudge.ads;

import android.app.Activity;
import android.view.View;
import dev.smudge.SmudgeReply;
import java.util.HashMap;
import java.util.Map;

/**
 * The slots for banners and native ads that stand in the layout of the app. Rust knows a slot by
 * the number of its place, and decides when an ad loads into it. Everything here runs on the UI
 * thread.
 */
final class Banners {
    /** The most ads in lists that exist at a time. Each one has a web page of its own. */
    private static final int MOST = 5;

    private final Map<Integer, Slot> slots = new HashMap<>();
    private final FullScreen ads;

    /** Whether an app open ad shows, which Google allows only where no other ad is. */
    private boolean areCovered;

    Banners(FullScreen ads) {
        this.ads = ads;
    }

    /**
     * Makes an empty slot. Its name has the number of the place, the size, the edge that its ads
     * collapse to and the most that one in a list may be high, with a space between them. That of a
     * native ad has the number of the place and that of its layout.
     */
    View create(Activity activity, String name) {
        String[] parts = name.split(" ");
        int place = Integer.parseInt(parts[0]);
        int kind = Integer.parseInt(parts[1]);
        Slot slot =
                parts.length == 2
                        ? new NativeSlot(activity, ads, place, kind == 1)
                        : new BannerSlot(
                                activity,
                                ads,
                                place,
                                kind,
                                Integer.parseInt(parts[2]),
                                Integer.parseInt(parts[3]));
        slot.cover(areCovered);
        slots.put(place, slot);
        return slot;
    }

    /** Lets go of a slot and its ad. The place can have another one already. */
    void destroy(View view) {
        Slot slot = (Slot) view;
        slot.end();
        slots.values().remove(slot);
    }

    void load(int number, int place, String unit, SmudgeReply reply) {
        Slot slot = slots.get(place);
        String trouble = null;
        if (slot == null) {
            trouble = "its banner does not show";
        } else if (slot.isInList && slot.isUsable() && !makeRoom(slot)) {
            slot.empty();
        } else {
            trouble = slot.load(number, unit);
        }
        if (trouble == null) {
            reply.ok(new byte[] {1});
        } else {
            reply.failed(trouble);
        }
    }

    /**
     * Lets go of the ad that has been out of sight for the longest time, if there are too many with
     * one more. Returns false when all of them show.
     */
    private boolean makeRoom(Slot next) {
        int count = 0;
        Slot farthest = null;
        for (Slot slot : slots.values()) {
            if (slot == next || !slot.isInList || !slot.hasAd()) {
                continue;
            }
            count++;
            boolean isFarther = farthest == null || slot.left() < farthest.left();
            if (slot.left() != 0 && isFarther) {
                farthest = slot;
            }
        }
        if (count < MOST) {
            return true;
        }
        if (farthest != null) {
            farthest.empty();
        }
        return farthest != null;
    }

    /** Gives a native ad its looks, if it is there. */
    void look(int place, Look look) {
        if (slots.get(place) instanceof NativeSlot) {
            ((NativeSlot) slots.get(place)).look(look);
        }
    }

    /** Hides the ads or shows them again, and leaves the room that they take. */
    void cover(boolean areCovered) {
        this.areCovered = areCovered;
        for (Slot slot : slots.values()) {
            slot.cover(areCovered);
        }
    }

    void drop(int number) {
        for (Slot slot : slots.values()) {
            slot.drop(number);
        }
    }
}

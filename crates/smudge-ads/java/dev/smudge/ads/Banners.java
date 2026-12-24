package dev.smudge.ads;

import android.app.Activity;
import android.view.View;
import dev.smudge.SmudgeReply;
import java.util.HashMap;
import java.util.Map;

/**
 * The slots for banners that stand in the layout of the app. Rust knows a slot by the number of its
 * place, and decides when an ad loads into it. Everything here runs on the UI thread.
 */
final class Banners {
    private final Map<Integer, Slot> slots = new HashMap<>();
    private final FullScreen ads;

    /** Whether an app open ad shows, which Google allows only where no other ad is. */
    private boolean areCovered;

    Banners(FullScreen ads) {
        this.ads = ads;
    }

    /**
     * Makes an empty slot. Its name has the number of the place, the size and the edge that its ads
     * collapse to, with a space between them.
     */
    View create(Activity activity, String name) {
        String[] parts = name.split(" ");
        int place = Integer.parseInt(parts[0]);
        Slot slot =
                new Slot(
                        activity,
                        ads,
                        place,
                        Integer.parseInt(parts[1]),
                        Integer.parseInt(parts[2]));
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
        String trouble =
                slot == null ? "its banner does not show" : slot.load(number, unit);
        if (trouble == null) {
            reply.ok(new byte[] {1});
        } else {
            reply.failed(trouble);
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

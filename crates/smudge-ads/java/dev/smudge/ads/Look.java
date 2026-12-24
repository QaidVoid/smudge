package dev.smudge.ads;

import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;

/** How the app wants a native ad to look, with every length in logical pixels. */
final class Look {
    final int surface;
    final int text;
    final int muted;
    final int accent;
    final int accentText;
    final int border;
    final float radius;
    final float gap;
    final float padding;

    /** The size of the text of the app there, which follows the setting of the person. */
    final float size;

    /** What says that this is an ad, in the language of the app. */
    final String label;

    /** Reads the part of a message from one byte up to another. */
    Look(byte[] message, int from, int to) {
        ByteBuffer look = ByteBuffer.wrap(message, from, to - from).order(ByteOrder.LITTLE_ENDIAN);
        surface = look.getInt();
        text = look.getInt();
        muted = look.getInt();
        accent = look.getInt();
        accentText = look.getInt();
        border = look.getInt();
        radius = look.getFloat();
        gap = look.getFloat();
        padding = look.getFloat();
        size = look.getFloat();
        label = new String(message, look.position(), to - look.position(), StandardCharsets.UTF_8);
    }
}

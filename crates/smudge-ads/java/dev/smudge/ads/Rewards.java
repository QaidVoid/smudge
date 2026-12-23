package dev.smudge.ads;

import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import dev.smudge.SmudgeSender;
import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.ByteOrder;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.HashMap;
import java.util.HashSet;
import java.util.Map;
import java.util.Set;
import java.util.UUID;
import java.util.concurrent.Executor;
import java.util.concurrent.LinkedBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import java.util.regex.Pattern;

/**
 * The rewards that the app has not got yet, one in each file. A file is on the disk before Rust hears
 * of its reward, and stays until the app has it, so a reward outlives the process.
 *
 * <p>The folder is one that Android leaves out of its backup. Otherwise a reward would be paid again
 * on the next phone.
 */
final class Rewards {
    /** The event for a reward, whose message is also the text of its file. */
    private static final byte REWARD = 7;

    /** Where the number of the place is, after the event and the amount. It is 0 in a file. */
    private static final int PLACE = 5;

    /** Where the id is, and how long it is. */
    private static final int ID = 9;

    private static final int ID_LENGTH = 36;

    /** An id names a file, so it has nothing that could lead out of the folder. */
    private static final Pattern ID_TEXT = Pattern.compile("[0-9a-f-]{36}");

    /** Where the length of the unit is, before the unit, the length of the kind and the kind. */
    private static final int UNIT = ID + ID_LENGTH;

    /** How long a reward waits for a unit that the app does not name, in milliseconds. */
    private static final long LONGEST = 30L * 24 * 3600000;

    /** How long an app has after its start to name its units, in milliseconds. */
    private static final long START = 60000;

    /** Ends the name of a file that did not get its own name yet. */
    private static final String NEW = ".new";

    /** One thread, so that everything happens in order. It ends when there is nothing to do. */
    private final Executor files =
            new ThreadPoolExecutor(
                    0,
                    1,
                    1,
                    TimeUnit.SECONDS,
                    new LinkedBlockingQueue<>(),
                    task -> new Thread(task, "smudge-ads"));

    private final File folder;
    private final SmudgeSender sender;

    /** The units that the app has named. */
    private final Set<String> units = new HashSet<>();

    Rewards(File parent, SmudgeSender sender) {
        this.folder = new File(parent, "smudge-ads-rewards");
        this.sender = sender;
        new Handler(Looper.getMainLooper())
                .postDelayed(() -> files.execute(this::deleteOld), START);
    }

    /**
     * Saves a reward and then tells Rust, before it returns. Google's library calls this on a thread
     * of its own. The process can end as soon as it has returned, and the reward is safe by then.
     */
    synchronized void save(int place, String unit, String kind, int amount) {
        String id = UUID.randomUUID().toString();
        byte[] message = message(id, unit, kind, amount);
        try {
            write(id, message);
        } catch (IOException error) {
            Log.w("smudge", "a reward could not be saved, because " + error);
        }
        ByteBuffer.wrap(message).order(ByteOrder.LITTLE_ENDIAN).putInt(PLACE, place);
        sender.event(message);
    }

    /** Sends the rewards that wait for this unit. */
    void send(String unit) {
        files.execute(() -> sendAll(unit));
    }

    /** Deletes a reward that the app has got. */
    void delete(String id) {
        files.execute(() -> deleteAll(id));
    }

    private synchronized void sendAll(String unit) {
        units.add(unit);
        for (byte[] message : all().values()) {
            if (unit.equals(unit(message))) {
                sender.event(message);
            }
        }
    }

    private synchronized void deleteAll(String id) {
        new File(folder, id).delete();
        new File(folder, id + NEW).delete();
    }

    private synchronized void deleteOld() {
        long now = System.currentTimeMillis();
        for (Map.Entry<File, byte[]> each : all().entrySet()) {
            File file = each.getKey();
            String unit = unit(each.getValue());
            if (!units.contains(unit) && now - file.lastModified() >= LONGEST) {
                Log.w("smudge", "a reward is lost, because the app has no place for " + unit);
                file.delete();
            }
        }
    }

    /**
     * Reads all rewards. One whose process ended before its file got a name gets it now, and a file
     * that is no whole reward is deleted. One that cannot be read now stays for the next time.
     */
    private Map<File, byte[]> all() {
        Map<File, byte[]> all = new HashMap<>();
        File[] found = folder.listFiles();
        for (File file : found == null ? new File[0] : found) {
            byte[] message;
            try {
                message = Files.readAllBytes(file.toPath());
            } catch (IOException error) {
                Log.w("smudge", "a reward could not be read, because " + error);
                continue;
            }
            if (!isWhole(message)) {
                Log.w("smudge", "a reward is lost, because its file is damaged");
                file.delete();
                continue;
            }
            File named = new File(folder, id(message));
            all.put(file.equals(named) || file.renameTo(named) ? named : file, message);
        }
        return all;
    }

    private void write(String id, byte[] message) throws IOException {
        folder.mkdirs();
        File part = new File(folder, id + NEW);
        try (FileOutputStream output = new FileOutputStream(part)) {
            output.write(message);
            output.getFD().sync();
        }
        if (!part.renameTo(new File(folder, id))) {
            throw new IOException("the file cannot get its name");
        }
    }

    private static byte[] message(String id, String unit, String kind, int amount) {
        byte[] name = unit.getBytes(StandardCharsets.UTF_8);
        byte[] type = kind.getBytes(StandardCharsets.UTF_8);
        return ByteBuffer.allocate(UNIT + 3 + name.length + type.length)
                .order(ByteOrder.LITTLE_ENDIAN)
                .put(REWARD)
                .putInt(amount)
                .putInt(0)
                .put(id.getBytes(StandardCharsets.US_ASCII))
                .put((byte) name.length)
                .put(name)
                .putShort((short) type.length)
                .put(type)
                .array();
    }

    private static boolean isWhole(byte[] message) {
        if (message.length <= UNIT || message[0] != REWARD) {
            return false;
        }
        int kind = UNIT + 1 + (message[UNIT] & 0xff);
        if (message.length < kind + 2) {
            return false;
        }
        int length = (message[kind] & 0xff) | (message[kind + 1] & 0xff) << 8;
        return message.length == kind + 2 + length && ID_TEXT.matcher(id(message)).matches();
    }

    private static String id(byte[] message) {
        return new String(message, ID, ID_LENGTH, StandardCharsets.US_ASCII);
    }

    private static String unit(byte[] message) {
        return new String(message, UNIT + 1, message[UNIT] & 0xff, StandardCharsets.UTF_8);
    }
}

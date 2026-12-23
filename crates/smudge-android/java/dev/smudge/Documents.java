package dev.smudge;

import static dev.smudge.FileRequests.BUSY;
import static dev.smudge.FileRequests.DONE;
import static dev.smudge.FileRequests.PART_LEFT;
import static dev.smudge.FileRequests.TOO_LARGE;
import static dev.smudge.FileRequests.UNREADABLE;
import static dev.smudge.FileRequests.UNWRITTEN;

import android.app.Activity;
import android.app.ActivityManager;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.UriPermission;
import android.content.res.AssetFileDescriptor;
import android.database.Cursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.DocumentsContract.Document;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.system.StructStat;
import android.text.TextUtils;
import android.util.Log;
import java.io.BufferedInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.FileNotFoundException;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;
import java.util.Map;

/**
 * Brings files to and from the documents that the person chose, on threads of their own.
 *
 * <p>A folder that Android neither empties nor backs up has files for each request that runs.
 * {@code out-} and the number is the copy that is to be saved, and {@code to-} and the number is
 * the journal of that save. {@code in-} and the number says where a file that is being read lies.
 *
 * <pre>
 * The journal says  The document                  The next start of the app
 * nothing           is not chosen yet             leaves the copy while a screen can be open
 * chosen            is untouched, or is empty     writes the copy
 *                   says another size or date     leaves it alone and cleans up
 *                   is any of these after a day   leaves it alone and cleans up
 * writing           is untouched, or has the      writes the copy from the beginning
 *                   beginning of the copy
 *                   has all of the copy           cleans up
 *                   has anything else             leaves it alone and cleans up
 *                   cannot be reached             keeps everything for the start after it
 * written           has all of the copy           cleans up without opening it
 * </pre>
 *
 * Each state is on the disk before the step that it allows. What has begun to be written is
 * finished at any age, because half a document helps nobody. After a day the next start tries that
 * only once, and gives up when the document cannot be reached.
 *
 * <p>Each document has one writer. Two addresses can lead to one file, such as from two windows
 * that found it in different places, and Android gives no safe way to know that.
 */
final class Documents {
    /** How long a shared copy can be read, and the longest that a copy nobody asked for stays. */
    static final long DAY = 24 * 60 * 60 * 1000;

    private static final int BOTH =
            Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION;

    private static final int PIECE = 65536;

    private static final String CHOSEN = "chosen";
    private static final String WRITING = "writing";
    private static final String WRITTEN = "written";

    /** The documents of the saves that run, and nothing for a file that is being read. */
    private static final Map<Integer, Uri> RUNNING = new HashMap<>();

    /** Whether this process has looked at what earlier ones left. */
    private static boolean settled;

    /** A save whose document the person has chosen, as its journal has it. */
    private static final class Save {
        final int number;
        final Uri document;

        /** When the person chose the document, and always later than an earlier save to it. */
        long date = System.currentTimeMillis();

        /** How far it has got. */
        String state = CHOSEN;

        /** The lasting access that this save took and gives back. */
        int modes;

        /** Whether the document was open for writing, by this save or one that it replaces. */
        boolean opened;

        /** What the document said of itself before the save, or nothing. */
        String before = "";

        Save(int number, Uri document) {
            this.number = number;
            this.document = document;
        }
    }

    private Documents() {}

    static File folder(Context context) {
        return new File(context.getNoBackupFilesDir(), "smudge-files");
    }

    static File outgoing(Context context, int number) {
        return new File(folder(context), "out-" + number);
    }

    private static File note(Context context, int number) {
        return new File(folder(context), "to-" + number);
    }

    static void delete(File file) {
        if (!file.delete() && file.exists()) {
            Log.w("smudge", "a private copy stays");
        }
    }

    private static void start(Runnable work) {
        new Thread(work, "smudge-files").start();
    }

    /** Names the kind of an error only, because its text can hold what belongs to the person. */
    private static void warn(String what, Exception error) {
        Throwable cause = error.getCause() != null ? error.getCause() : error;
        Log.w("smudge", what + ": " + cause.getClass().getName());
    }

    /** Notes a save that begins, unless it runs or another one has its document. */
    private static synchronized boolean claim(int number, Uri document) {
        if (RUNNING.containsKey(number) || RUNNING.containsValue(document)) {
            return false;
        }
        RUNNING.put(number, document);
        return true;
    }

    private static synchronized void reads(int number) {
        RUNNING.put(number, null);
    }

    private static synchronized boolean isRunning(int number) {
        return RUNNING.containsKey(number);
    }

    private static synchronized void free(int number) {
        RUNNING.remove(number);
    }

    /** Whether a copy waits for the person to choose its place. */
    static synchronized boolean waits(Context context, int number) {
        return outgoing(context, number).exists()
                && !note(context, number).exists()
                && !RUNNING.containsKey(number);
    }

    /** Has {@code place} hold all of {@code text}, or leaves it as it was. */
    private static void store(Context context, int number, File place, String text)
            throws IOException {
        File next = new File(folder(context), "next-" + number);
        try (FileOutputStream out = new FileOutputStream(next)) {
            out.write(text.getBytes(StandardCharsets.UTF_8));
            out.getFD().sync();
        }
        Files.move(next.toPath(), place.toPath(), StandardCopyOption.ATOMIC_MOVE);
    }

    /** Has the journal say how far the save is, or leaves it as it was. */
    private static void note(Context context, Save save, String state) throws IOException {
        Object[] parts = {state, save.date, save.modes, save.before, save.document};
        store(context, save.number, note(context, save.number), TextUtils.join("\n", parts));
        save.state = state;
    }

    /** Returns what the journal says, or null when it is gone or has no meaning. */
    private static Save read(Context context, int number) throws IOException {
        byte[] text;
        try {
            text = Files.readAllBytes(note(context, number).toPath());
        } catch (NoSuchFileException error) {
            return null;
        }
        String[] parts = new String(text, StandardCharsets.UTF_8).split("\n", 5);
        if (parts.length < 5 || !parts[1].matches("[0-9]{1,18}") || !parts[2].matches("[0-3]")) {
            return null;
        }
        Save save = new Save(number, Uri.parse(parts[4]));
        save.state = parts[0];
        save.date = Long.parseLong(parts[1]);
        save.modes = Integer.parseInt(parts[2]);
        save.before = parts[3];
        return save;
    }

    /** Takes the access that lasts beyond the process, as far as the app does not have it yet. */
    private static int keep(Context context, Intent data) {
        ContentResolver documents = context.getContentResolver();
        int modes = data.getFlags() & BOTH;
        for (UriPermission held : documents.getPersistedUriPermissions()) {
            if (held.getUri().equals(data.getData())) {
                modes &= held.isReadPermission() ? ~Intent.FLAG_GRANT_READ_URI_PERMISSION : modes;
                modes &= held.isWritePermission() ? ~Intent.FLAG_GRANT_WRITE_URI_PERMISSION : modes;
            }
        }
        if (modes == 0 || (data.getFlags() & Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION) == 0) {
            return 0;
        }
        try {
            documents.takePersistableUriPermission(data.getData(), modes);
            return modes;
        } catch (SecurityException error) {
            warn("a save cannot be taken up again", error);
            return 0;
        }
    }

    /** Lets go of everything that a save has, and of its journal last. */
    private static void end(Context context, Save save) {
        delete(outgoing(context, save.number));
        try {
            if (save.modes != 0) {
                context.getContentResolver()
                        .releasePersistableUriPermission(save.document, save.modes);
            }
        } catch (RuntimeException error) {
            Log.d("smudge", "the access to a document has ended before");
        }
        delete(note(context, save.number));
        free(save.number);
    }

    /** Writes the copy with this number to the document that the person chose. */
    static void save(Context context, int number, Intent data) {
        Save save = new Save(number, data.getData());
        if (!claim(number, save.document)) {
            delete(outgoing(context, number));
            FileRequests.tell(number, BUSY, "");
            return;
        }
        save.modes = keep(context, data);
        start(
                () -> {
                    int result;
                    try {
                        begin(context, save);
                        result = write(context, save);
                    } catch (IOException | RuntimeException error) {
                        warn("a file is not saved", error);
                        result = left(context, save);
                    }
                    end(context, save);
                    FileRequests.tell(number, result, "");
                });
    }

    /**
     * Starts the journal, and ends earlier saves to the same document that wait to go on. The
     * journal is there before the document says what it is, because the app that has the document
     * can take its time.
     */
    private static void begin(Context context, Save save) throws IOException {
        List<Save> older = others(context, save);
        int taken = save.modes;
        for (Save other : older) {
            save.modes |= other.modes;
            save.date = Math.max(save.date, other.date + 1);
        }
        try {
            note(context, save, CHOSEN);
            save.before = about(context, save.document);
            note(context, save, CHOSEN);
        } catch (IOException | RuntimeException error) {
            save.modes = taken;
            throw error;
        }
        save.opened = !older.isEmpty();
        drop(context, older);
    }

    /** Returns the other saves to the same document. */
    private static List<Save> others(Context context, Save save) throws IOException {
        List<Save> others = new ArrayList<>();
        for (File file : files(context)) {
            int number = file.getName().startsWith("to-") ? number(file) : 0;
            Save other = number == 0 || number == save.number ? null : read(context, number);
            if (other != null && other.document.equals(save.document)) {
                others.add(other);
            }
        }
        return others;
    }

    /**
     * Whether no other save to the same document was chosen later. It then ends the others, which
     * are left when the process ended while this one began.
     */
    private static boolean isNewest(Context context, Save save) throws IOException {
        List<Save> others = others(context, save);
        for (Save other : others) {
            if (other.date > save.date) {
                save.modes &= ~other.modes;
                return false;
            }
        }
        drop(context, others);
        return true;
    }

    private static void drop(Context context, List<Save> saves) {
        for (Save save : saves) {
            delete(outgoing(context, save.number));
            delete(note(context, save.number));
        }
    }

    private static File[] files(Context context) {
        File[] files = folder(context).listFiles(File::isFile);
        return files == null ? new File[0] : files;
    }

    /** Returns the number of the request, or 0 for a file that is not from here. */
    private static int number(File file) {
        String name = file.getName();
        if (!name.matches("(out|to|in|next)-[0-9]{10}")) {
            return 0;
        }
        long number = Long.parseLong(name.substring(name.length() - 10));
        return number < FileRequests.FIRST || number > Integer.MAX_VALUE ? 0 : (int) number;
    }

    /** Returns a number that the document has, or a negative one when it does not say. */
    private static long ask(ContentResolver documents, Uri document, String column) {
        try (Cursor found = documents.query(document, new String[] {column}, null, null, null)) {
            boolean known = found != null && found.moveToFirst() && !found.isNull(0);
            return known ? found.getLong(0) : -1;
        } catch (RuntimeException error) {
            return -1;
        }
    }

    /** Returns the size and the date of a document, or nothing when it does not say both. */
    private static String about(Context context, Uri document) {
        ContentResolver documents = context.getContentResolver();
        long size = ask(documents, document, Document.COLUMN_SIZE);
        long date = ask(documents, document, Document.COLUMN_LAST_MODIFIED);
        return size < 0 || date <= 0 ? "" : size + " " + date;
    }

    /** Returns what became of the copy. */
    private static int write(Context context, Save save) {
        File copy = outgoing(context, save.number);
        try {
            note(context, save, WRITING);
            try (InputStream from = new FileInputStream(copy);
                    ParcelFileDescriptor to =
                            writable(context.getContentResolver(), save.document)) {
                save.opened = true;
                try {
                    fill(from, copy.length(), to);
                } catch (ErrnoException | IOException | RuntimeException error) {
                    to.closeWithError("the file is not whole");
                    throw new IOException(error);
                }
            }
        } catch (IOException | RuntimeException error) {
            warn("a file is not saved", error);
            return left(context, save);
        }
        try {
            note(context, save, WRITTEN);
        } catch (IOException error) {
            warn("the journal of a save stays behind", error);
        }
        return DONE;
    }

    /**
     * Returns whether a failed save leaves something at its place. Nothing tells for certain
     * whether the system has just made a document or the person had it before, so it always stays.
     */
    private static int left(Context context, Save save) {
        long size = ask(context.getContentResolver(), save.document, Document.COLUMN_SIZE);
        return !save.opened && size > 0 ? UNWRITTEN : PART_LEFT;
    }

    private static ParcelFileDescriptor writable(ContentResolver documents, Uri document)
            throws IOException {
        ParcelFileDescriptor file;
        try {
            file = documents.openFileDescriptor(document, "wt");
        } catch (FileNotFoundException
                | IllegalArgumentException
                | UnsupportedOperationException error) {
            file = documents.openFileDescriptor(document, "w");
        }
        if (file == null) {
            throw new FileNotFoundException();
        }
        return file;
    }

    /**
     * Cuts the file itself, because a provider can open it without that, and the end of what it
     * held would look like a change by somebody else. A file that a provider makes up as it goes
     * can refuse. That does no harm to a copy that covers all of it.
     */
    private static void cut(ParcelFileDescriptor file, long before, long length)
            throws ErrnoException {
        try {
            Os.ftruncate(file.getFileDescriptor(), 0);
        } catch (ErrnoException error) {
            if (before > length) {
                throw error;
            }
        }
    }

    private static void fill(InputStream from, long length, ParcelFileDescriptor to)
            throws ErrnoException, IOException {
        StructStat before = Os.fstat(to.getFileDescriptor());
        boolean isFile = OsConstants.S_ISREG(before.st_mode);
        if (isFile && before.st_size > 0) {
            cut(to, before.st_size, length);
        }
        OutputStream out = new FileOutputStream(to.getFileDescriptor());
        byte[] piece = new byte[PIECE];
        long written = 0;
        for (int count = from.read(piece); count >= 0; count = from.read(piece)) {
            out.write(piece, 0, count);
            written += count;
        }
        if (written != length) {
            throw new IOException("the copy has changed");
        }
        if (isFile) {
            sync(to);
        }
        if (to.canDetectErrors()) {
            to.checkError();
        }
    }

    /** A provider that hands out a file of its own making can have no way to do this. */
    private static void sync(ParcelFileDescriptor file) throws ErrnoException {
        try {
            Os.fsync(file.getFileDescriptor());
        } catch (ErrnoException error) {
            if (error.errno != OsConstants.EINVAL) {
                throw error;
            }
        }
    }

    /** Copies the document that the person chose to {@code into}, which appears once it is whole. */
    static void open(Context context, int number, Intent data, File into, long most) {
        Uri document = data.getData();
        reads(number);
        start(
                () -> {
                    ContentResolver documents = context.getContentResolver();
                    File part = new File(into.getParentFile(), ".smudge-" + number);
                    File note = new File(folder(context), "in-" + number);
                    int result = UNWRITTEN;
                    boolean made = false;
                    try {
                        store(context, number, note, part.getPath());
                        made = part.createNewFile();
                        result = made ? read(documents, document, part, most) : UNWRITTEN;
                        if (result == DONE) {
                            Path place = into.toPath();
                            Files.move(part.toPath(), place, StandardCopyOption.ATOMIC_MOVE);
                        }
                    } catch (IOException | RuntimeException error) {
                        warn("an opened file does not reach its place", error);
                        result = UNWRITTEN;
                    }
                    if (made) {
                        delete(part);
                    }
                    delete(note);
                    free(number);
                    FileRequests.tell(
                            number, result, result == DONE ? name(documents, document) : "");
                });
    }

    private static String name(ContentResolver documents, Uri document) {
        String[] column = {Document.COLUMN_DISPLAY_NAME};
        try (Cursor found = documents.query(document, column, null, null, null)) {
            String name = found != null && found.moveToFirst() ? found.getString(0) : null;
            return name == null ? "" : name.substring(0, Math.min(name.length(), 1024));
        } catch (RuntimeException error) {
            return "";
        }
    }

    /** Counts the bytes, because what a document says of its size can be wrong. */
    private static int read(ContentResolver documents, Uri document, File part, long most) {
        long size = ask(documents, document, Document.COLUMN_SIZE);
        if (size > most) {
            return TOO_LARGE;
        }
        try (FileOutputStream out = new FileOutputStream(part)) {
            long count = 0;
            try (AssetFileDescriptor file = documents.openAssetFileDescriptor(document, "r")) {
                if (file == null) {
                    return UNREADABLE;
                }
                InputStream from = file.createInputStream();
                byte[] piece = new byte[PIECE];
                for (int next = from.read(piece); next >= 0; next = from.read(piece)) {
                    count += next;
                    if (count > most) {
                        return TOO_LARGE;
                    }
                    if (!put(out, piece, next)) {
                        return UNWRITTEN;
                    }
                }
                ParcelFileDescriptor source = file.getParcelFileDescriptor();
                if (source.canDetectErrors()) {
                    source.checkError();
                }
            } catch (IOException | RuntimeException error) {
                warn("a chosen file cannot be read", error);
                return UNREADABLE;
            }
            out.getFD().sync();
            return size >= 0 && size != count ? UNREADABLE : DONE;
        } catch (IOException error) {
            warn("an opened file has no place", error);
            return UNWRITTEN;
        }
    }

    private static boolean put(OutputStream out, byte[] piece, int count) {
        try {
            out.write(piece, 0, count);
            return true;
        } catch (IOException error) {
            warn("an opened file has no place", error);
            return false;
        }
    }

    /**
     * Looks once at what earlier processes left. A save that was being written goes on. A copy that
     * still waits for the person can only belong to another task of the app, because this activity
     * has had its answers before it resumes. The files are listed here on the UI thread, where no
     * request of this process can begin meanwhile.
     */
    static void settle(Activity activity) {
        if (settled) {
            return;
        }
        settled = true;
        Context context = activity.getApplicationContext();
        if (!folder(context).isDirectory()) {
            return;
        }
        ActivityManager manager = context.getSystemService(ActivityManager.class);
        boolean alone = manager.getAppTasks().stream().filter(Documents::isOpen).count() < 2;
        List<File> left = new ArrayList<>();
        for (File file : files(context)) {
            int number = number(file);
            if (number != 0 && !isRunning(number) && !FileRequests.isOpen(number)) {
                left.add(file);
            }
        }
        start(
                () -> {
                    Map<Uri, List<Integer>> saves = new HashMap<>();
                    for (File file : left) {
                        settle(context, file, alone, saves);
                    }
                    for (List<Integer> same : saves.values()) {
                        start(() -> same.forEach(number -> resume(context, number)));
                    }
                    SharedFiles.clear(context);
                });
    }

    /** Whether a task has an activity. One that was finished can stay in the list without any. */
    private static boolean isOpen(ActivityManager.AppTask task) {
        try {
            return task.getTaskInfo().numActivities > 0;
        } catch (IllegalArgumentException error) {
            return false;
        }
    }

    /**
     * Cleans up one file, or adds its save to those of the same document. A file from the future is
     * from a time when the clock was wrong, and counts as new.
     */
    private static void settle(
            Context context, File file, boolean alone, Map<Uri, List<Integer>> saves) {
        int number = number(file);
        String name = file.getName();
        long now = System.currentTimeMillis();
        if (file.lastModified() > now && !file.setLastModified(now)) {
            Log.w("smudge", "a private copy keeps its date");
        }
        if (name.startsWith("to-")) {
            try {
                Save save = read(context, number);
                if (save == null) {
                    delete(outgoing(context, number));
                    delete(file);
                } else {
                    saves.computeIfAbsent(save.document, one -> new ArrayList<>()).add(number);
                }
            } catch (IOException error) {
                warn("the journal of a save cannot be read", error);
            }
        } else if (name.startsWith("next-")) {
            delete(file);
        } else if (name.startsWith("in-")) {
            try {
                byte[] path = Files.readAllBytes(file.toPath());
                File part = new File(new String(path, StandardCharsets.UTF_8));
                if (part.getName().equals(".smudge-" + number)) {
                    delete(part);
                }
                delete(file);
            } catch (IOException error) {
                warn("a part of an opened file stays", error);
            }
        } else if ((alone || isOver(file)) && waits(context, number)) {
            delete(file);
        }
    }

    /** Whether a file is older than a day, or from a time when the clock was wrong. */
    static boolean isOver(File file) {
        return Math.abs(System.currentTimeMillis() - file.lastModified()) > DAY;
    }

    /**
     * Goes on with a save whose process has ended. While its document cannot be reached, everything
     * stays for the next start, until the copy is too old. One that had not begun to write is then
     * given up in any case, because nobody expects it any more.
     */
    private static void resume(Context context, int number) {
        File copy = outgoing(context, number);
        Save save;
        try {
            save = read(context, number);
        } catch (IOException error) {
            warn("the journal of a save cannot be read", error);
            return;
        }
        if (save == null || !claim(number, save.document)) {
            return;
        }
        boolean isOver = isOver(copy);
        boolean done = save.state.equals(WRITTEN) || !copy.exists();
        done |= isOver && save.state.equals(CHOSEN);
        try {
            done |= !isNewest(context, save);
            done = done || isWhole(context, save, copy) || write(context, save) == DONE;
        } catch (IOException | RuntimeException error) {
            warn("a save that was interrupted has to wait", error);
        }
        if (done || isOver) {
            end(context, save);
        } else {
            free(number);
        }
    }

    /**
     * Whether nothing is left to write. That is so when the document has every byte, and also when
     * somebody has changed it since. Before the save opened it, another size or date shows that,
     * but the service behind a new and empty document can correct its date. After that, anything
     * but the beginning of the copy shows it.
     */
    private static boolean isWhole(Context context, Save save, File copy) throws IOException {
        String now = about(context, save.document);
        boolean isKnown = !now.isEmpty() && !save.before.isEmpty();
        if (isKnown && now.equals(save.before)) {
            return false;
        }
        if (save.state.equals(CHOSEN)) {
            boolean isOther = isKnown && !now.startsWith("0 ");
            if (isOther) {
                Log.w("smudge", "a save that was interrupted is not begun");
            }
            return isOther;
        }
        ContentResolver documents = context.getContentResolver();
        try (InputStream found = new BufferedInputStream(documents.openInputStream(save.document));
                InputStream whole = new BufferedInputStream(new FileInputStream(copy))) {
            for (int one = found.read(); one >= 0; one = found.read()) {
                if (one != whole.read()) {
                    Log.w("smudge", "a save that was interrupted is not finished");
                    return true;
                }
            }
            return whole.read() < 0;
        }
    }
}

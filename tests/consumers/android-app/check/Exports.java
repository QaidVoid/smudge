package dev.smudge.consumer.check;

import android.app.Activity;
import android.app.Instrumentation;
import android.content.ClipData;
import android.content.ContentResolver;
import android.content.Context;
import android.content.Intent;
import android.content.UriPermission;
import android.content.pm.PackageInfo;
import android.content.pm.PackageManager;
import android.content.pm.ProviderInfo;
import android.database.Cursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.ParcelFileDescriptor;
import android.os.SystemClock;
import android.system.ErrnoException;
import android.system.Os;
import android.system.OsConstants;
import android.util.Log;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.io.RandomAccessFile;
import java.lang.reflect.Field;
import java.lang.reflect.Method;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Comparator;
import java.util.List;
import java.util.function.BooleanSupplier;
import java.util.stream.Stream;

/**
 * Has the app save, share and open files, with the documents of {@link Shelf} and this class in the
 * place of the system's screens. {@code killed.sh} uses the real ones, and {@link Ended} ends the
 * process while a file is written.
 */
public class Exports extends Instrumentation {
    private static final String TAG = "smudge-check";
    private static final String ECHO = "dev.smudge.echo.Echo";
    private static final String AUTHORITY = "dev.smudge.consumer.smudge.files";
    private static final String PART_LEFT = "Failed(Unwritten { part_left: true })";
    private static final String NOTHING_LEFT = "Failed(Unwritten { part_left: false })";
    private static final String UNREADABLE = "Failed(Unreadable)";

    /** The date of a journal that an earlier process has left. */
    static final String DATE = "1700000000000";

    private static final int LARGE = 20;
    private static final int LONGEST_TEXT = 64 * 1024;

    Activity activity;
    List<String> seen;
    Method tell;
    private String failure;
    File copies;

    /** What the next screen gives back, or null when the person goes back. */
    volatile Uri choice;

    /** The access that comes with it. */
    private volatile int rights;

    /** Whether {@link Picker} opens, so that the app waits meanwhile. */
    private volatile boolean waits;

    /** Whether the system's own screens open. */
    private volatile boolean passes;

    /** Whether the next journal has no place. */
    private volatile boolean blocks;

    /** The number of the last save. */
    private volatile int last;

    /** The last intent that the app started. */
    volatile Intent asked;

    @Override
    public void onCreate(Bundle arguments) {
        super.onCreate(arguments);
        start();
    }

    @Override
    public void onStart() {
        super.onStart();
        Bundle result = new Bundle();
        try {
            Os.setenv("SMUDGE_SCENE", "bridge", true);
            copies = new File(getTargetContext().getNoBackupFilesDir(), "smudge-files");
            check();
        } catch (Exception error) {
            Log.e(TAG, "stopped", error);
            failure = "stopped by " + error;
        }
        result.putString("result", failure == null ? "PASSED" : "FAILED: " + failure);
        finish(failure == null ? Activity.RESULT_OK : Activity.RESULT_CANCELED, result);
    }

    void check() throws Exception {
        for (File file : files(copies)) {
            holds(file.delete(), "an earlier run left " + file.getName());
        }
        open();
        manifest();
        saves();
        replaces();
        cuts();
        breaks();
        takesLong();
        overlaps();
        many();
        keepsAccess();
        blocks();
        opens();
        shares();
        staysAway();
        waits();
        loses();
        returns();
        resumes();
        stalls();
    }

    @SuppressWarnings("unchecked")
    void open() throws Exception {
        addMonitor(new Screens());
        activity = startActivitySync(launch());
        Class<?> echo = getTargetContext().getClassLoader().loadClass(ECHO);
        seen = (List<String>) echo.getField("SEEN").get(null);
        tell = echo.getMethod("tell", String.class);
        await("the handler", () -> seen.contains("resume"));
        await("the app", () -> activity.hasWindowFocus());
    }

    /** Answers for the system's screens, once the app has made its private copy. */
    private final class Screens extends ActivityMonitor {
        @Override
        public ActivityResult onStartActivity(Intent intent) {
            if (intent.getAction() == null || intent.hasCategory(Intent.CATEGORY_LAUNCHER)) {
                return null;
            }
            asked = new Intent(intent);
            if (intent.getAction().equals(Intent.ACTION_CREATE_DOCUMENT)) {
                isPrivate();
            }
            if (passes) {
                return null;
            }
            if (waits) {
                intent.setClassName(getContext(), Picker.class.getName());
                intent.putExtra(Picker.CHOICE, choice.toString());
                return null;
            }
            boolean chosen = choice != null;
            return new ActivityResult(
                    chosen ? Activity.RESULT_OK : Activity.RESULT_CANCELED,
                    chosen ? new Intent().setData(choice).addFlags(rights) : null);
        }
    }

    /** Looks at the rights of each private file. One can go away while this looks. */
    private void isPrivate() {
        String[] names = copies.list();
        holds(names != null && names.length > 0, "a copy is there before the screen opens");
        for (File file : files(copies)) {
            if (file.getName().startsWith("out-") && !file.getName().equals("out-1500000001")) {
                last = Integer.parseInt(file.getName().substring(4));
            }
            try {
                int mode = Os.stat(file.getPath()).st_mode & 0777;
                holds((mode & 077) == 0, "the app's own rights: " + Integer.toOctalString(mode));
            } catch (ErrnoException error) {
                boolean isGone = error.errno == OsConstants.ENOENT;
                holds(isGone, "a copy without rights: " + error);
            }
        }
        holds(!blocks || new File(copies, "next-" + last).mkdir(), "a journal has its place");
    }

    private void manifest() throws Exception {
        PackageInfo info =
                getTargetContext()
                        .getPackageManager()
                        .getPackageInfo(
                                getTargetContext().getPackageName(),
                                PackageManager.GET_PERMISSIONS | PackageManager.GET_PROVIDERS);
        String permissions = Arrays.toString(info.requestedPermissions);
        holds(
                !permissions.contains("STORAGE") && !permissions.contains("MEDIA"),
                "no permission for storage: " + permissions);
        ProviderInfo provider = null;
        for (ProviderInfo each : info.providers) {
            provider = each.authority.equals(AUTHORITY) ? each : provider;
        }
        holds(provider != null && !provider.exported, "other apps cannot call the provider");
        holds(provider != null && provider.grantUriPermissions, "it can grant one address");
    }

    /** Puts a document on the shelf, which is as new as one that the system has just made. */
    Uri put(String kind, String content) {
        return put(kind, content, System.currentTimeMillis() + 60000);
    }

    Uri put(String kind, String content, long time) {
        return put(kind, "a.csv", content, time);
    }

    Uri put(String kind, String name, String content, long time) {
        Uri document = Shelf.ADDRESS.buildUpon().appendPath(kind).appendPath(name).build();
        Bundle extras = new Bundle();
        extras.putByteArray("content", content.getBytes(StandardCharsets.UTF_8));
        extras.putLong("time", time);
        documents().call(Shelf.ADDRESS, "put", document.toString(), extras);
        return document;
    }

    ContentResolver documents() {
        return getTargetContext().getContentResolver();
    }

    /** Returns what a document holds, or null when it is gone. */
    String get(Uri document) {
        Bundle found = documents().call(Shelf.ADDRESS, "get", document.toString(), null);
        byte[] content = found.getByteArray("content");
        return content == null ? null : new String(content, StandardCharsets.UTF_8);
    }

    long length(Uri document) {
        return documents().call(Shelf.ADDRESS, "get", document.toString(), null).getLong("length");
    }

    static String letters(int length) {
        StringBuilder text = new StringBuilder(length);
        for (int place = 0; place < length; place++) {
            text.append((char) ('a' + place % 23));
        }
        return text.toString();
    }

    private void saves() throws Exception {
        choice = put("whole", "");
        answers("Saved", "save 100000 my table.csv", "a new document");
        holds(letters(100000).equals(get(choice)), "it has every byte");
        holds("text/csv".equals(asked.getType()), "the system hears the type");
        String title = asked.getStringExtra(Intent.EXTRA_TITLE);
        holds("my table.csv".equals(title), "the system hears the name: " + title);
        nothingStays();

        choice = null;
        answers("Cancelled", "save 10 a.csv", "going back");
        nothingStays();

        choice = put("silent", "");
        answers("Saved", "save 0 a.csv", "an empty file for a document that says nothing");
        answers("Saved", "save 10 a.csv", "a document that says nothing of itself");
        holds(letters(10).equals(get(choice)), "it has every byte");
        answers(UNREADABLE, "save_file /nowhere/a a.csv", "a file that is not there");
        nothingStays();

        choice = put("proxy", "");
        answers("Saved", "save 100000 a.csv", "a document that cannot be synced");
        await("the last bytes", () -> letters(100000).equals(get(choice)));
        nothingStays();
    }

    /** Replaces a long file by a short one where the provider cuts the file, does not, or fails. */
    private void replaces() throws Exception {
        for (String kind : new String[] {"whole", "keeps", "strict"}) {
            choice = put(kind, letters(5000));
            answers("Saved", "save 10 a.csv", "a shorter file, " + kind);
            String found = get(choice);
            holds(letters(10).equals(found), "nothing of the old end stays: " + found.length());
        }
    }

    /** Looks at a document of before when its first byte is about to be written. */
    private void cuts() throws Exception {
        File file = new File(getTargetContext().getFilesDir(), "full");
        Files.write(file.toPath(), new byte[10]);
        long[] before = {-1};
        InputStream from =
                new ByteArrayInputStream(new byte[10]) {
                    @Override
                    public int read(byte[] piece) throws IOException {
                        before[0] = before[0] < 0 ? file.length() : before[0];
                        return super.read(piece);
                    }
                };
        Method fill =
                documentsOfTheApp()
                        .getDeclaredMethod(
                                "fill", InputStream.class, long.class, ParcelFileDescriptor.class);
        fill.setAccessible(true);
        int writes = ParcelFileDescriptor.MODE_WRITE_ONLY;
        try (ParcelFileDescriptor to = ParcelFileDescriptor.open(file, writes)) {
            fill.invoke(null, from, 10L, to);
        }
        holds(before[0] == 0, "what it held is gone before the first byte: " + before[0]);
        holds(file.length() == 10 && file.delete(), "it is whole");

        choice = put("stiff", "old");
        answers("Saved", "save 10 a.csv", "a file that cannot be cut, and a copy that covers it");
        await("the last bytes", () -> letters(10).equals(get(choice)));
        choice = put("stiff", letters(20));
        answers(PART_LEFT, "save 10 a.csv", "a file that cannot be cut, and a shorter copy");
        holds(letters(20).equals(get(choice)), "it is as it was");
        nothingStays();
    }

    private Class<?> documentsOfTheApp() throws ClassNotFoundException {
        return activity.getClassLoader().loadClass("dev.smudge.Documents");
    }

    private void breaks() throws Exception {
        for (long time : new long[] {System.currentTimeMillis() + 60000, 1000000}) {
            for (String before : new String[] {"", "old"}) {
                choice = put("breaks", before, time);
                String what = "a document from " + time + " with " + before.length() + " bytes";
                answers(PART_LEFT, "save 5000000 a.csv", what + " that breaks halfway");
                holds(get(choice) != null, "it is still there");
            }
        }

        choice = put("shut", "old");
        answers(NOTHING_LEFT, "save 10 a.csv", "an old document that cannot be written");
        holds("old".equals(get(choice)), "it is as it was");
        choice = put("shut", "");
        answers(PART_LEFT, "save 10 a.csv", "an empty document that cannot be written");
        holds("".equals(get(choice)), "it is still there");
        nothingStays();
    }

    /** Gives a second answer to a save that is being written, and saves to its document again. */
    private void overlaps() throws Exception {
        File own = new File(getTargetContext().getCacheDir(), "own");
        Files.write(own.toPath(), new byte[LARGE << 20]);
        choice = put("slow", "");
        seen.clear();
        tell.invoke(null, "save_file " + own + " a.csv");
        await("the first bytes", () -> length(choice) > 0);
        int number = 0;
        for (File file : files(copies)) {
            number = Integer.parseInt(file.getName().replaceAll("[^0-9]", ""));
        }
        Method answered =
                activity.getClassLoader()
                        .loadClass("dev.smudge.FileRequests")
                        .getDeclaredMethod(
                                "answered", Activity.class, int.class, int.class, Intent.class);
        answered.setAccessible(true);
        for (Intent answer : new Intent[] {null, new Intent().setData(choice)}) {
            Object[] again = {activity, number, answer == null ? 0 : Activity.RESULT_OK, answer};
            runOnMainSync(
                    () -> {
                        try {
                            answered.invoke(null, again);
                        } catch (ReflectiveOperationException error) {
                            holds(false, "a second answer: " + error);
                        }
                    });
        }
        tell.invoke(null, "save 10 b.csv");
        await("both", () -> reports() == 2);
        SystemClock.sleep(500);
        String wanted = "report Failed(Busy)";
        holds(seen.indexOf(wanted) < seen.indexOf("report Saved"), "a second save: " + seen);
        holds(reports() == 2 && seen.contains(wanted), "each has one answer");
        await("the last bytes", () -> length(choice) == LARGE << 20);
        holds(own.delete(), "the first is whole");
        nothingStays();
    }

    /** Begins saves to different documents while others are written and end. */
    private void many() throws Exception {
        int count = 60;
        seen.clear();
        for (int save = 0; save < count; save++) {
            choice = put("slow", save + ".csv", "", 1000000);
            tell.invoke(null, "save " + (2000000 + save * 9973) + " a.csv");
            await("the first bytes", () -> length(choice) > 0);
        }
        await("every answer", () -> reports() == count);
        long failed = seen.stream().filter(line -> line.startsWith("report Failed")).count();
        holds(failed == 0, "of " + count + " saves at once so many fail: " + failed);
        nothingStays();
        Method read = documentsOfTheApp().getDeclaredMethod("read", Context.class, int.class);
        read.setAccessible(true);
        Object found = read.invoke(null, getTargetContext(), 1500000000);
        holds(found == null, "a journal that has just gone stops no other save");
    }

    /** Saves to a document that the app can already read for good, and to one that it cannot. */
    private void keepsAccess() throws Exception {
        ContentResolver documents = documents();
        int both =
                Intent.FLAG_GRANT_READ_URI_PERMISSION
                        | Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                        | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION;
        choice = put("whole", "");
        for (boolean before : new boolean[] {false, true}) {
            getContext().grantUriPermission(getTargetContext().getPackageName(), choice, both);
            if (before) {
                documents.takePersistableUriPermission(
                        choice, Intent.FLAG_GRANT_READ_URI_PERMISSION);
            }
            rights = both;
            answers("Saved", "save 10 a.csv", "a document with lasting access");
            rights = 0;
            List<UriPermission> held = documents.getPersistedUriPermissions();
            holds(held.size() == (before ? 1 : 0), "what the app had, it still has: " + held);
            holds(!before || !held.get(0).isWritePermission(), "and nothing more");
        }
        documents.releasePersistableUriPermission(choice, Intent.FLAG_GRANT_READ_URI_PERMISSION);
    }

    /** Replaces an interrupted save by one whose journal has no place. */
    private void blocks() throws Exception {
        ContentResolver documents = documents();
        int write = Intent.FLAG_GRANT_WRITE_URI_PERMISSION;
        int both =
                Intent.FLAG_GRANT_READ_URI_PERMISSION
                        | write
                        | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION;
        choice = put("whole", "blocked.csv", "old", 1000000);
        getContext().grantUriPermission(getTargetContext().getPackageName(), choice, both);
        documents.takePersistableUriPermission(choice, write);
        leave("out-1500000001", "older");
        leave("to-1500000001", journal("chosen", choice).replace("\n0\n", "\n" + write + "\n"));
        blocks = true;
        rights = both;
        answers(NOTHING_LEFT, "save 10 a.csv", "a save whose journal has no place");
        rights = 0;
        blocks = false;
        holds("old".equals(get(choice)), "its document is as it was");
        List<UriPermission> held = documents.getPersistedUriPermissions();
        holds(
                held.size() == 1
                        && held.get(0).isWritePermission()
                        && !held.get(0).isReadPermission(),
                "the save before it keeps its access, and only that: " + held);
        holds(new File(copies, "next-" + last).delete(), "a place again");
        settle();
        nothingStays();
        holds("older".equals(get(choice)), "the save before it goes on");
        holds(documents.getPersistedUriPermissions().isEmpty(), "and gives its access back");
    }

    /** Has the app ask while it is in the background, and lose its activity during the copy. */
    private void staysAway() throws Exception {
        Activity before = activity;
        runOnMainSync(() -> before.moveTaskToBack(true));
        await("the background", () -> !before.getWindow().getDecorView().isShown());
        asked = null;
        answers("Unavailable", "share 10 a.csv", "a share from the background");
        answers("Unavailable", "share_text a b", "a text from the background");
        holds(asked == null, "no screen is asked for");

        File own = new File(getTargetContext().getCacheDir(), "own");
        try (RandomAccessFile file = new RandomAccessFile(own, "rw")) {
            file.setLength(200L << 20);
        }
        seen.clear();
        tell.invoke(null, "save_file " + own + " a.csv");
        await("the copy", () -> files(copies).length > 0);
        runOnMainSync(before::releaseInstance);
        await("the end of the activity", before::isDestroyed);
        long copied = files(copies)[0].length();
        holds(copied < own.length(), "it comes during the copy, after " + copied + " bytes");
        await("the end of the copy", () -> files(copies).length == 0);
        holds(asked == null, "no screen is asked for");
        ActivityMonitor next = addMonitor(before.getClass().getName(), null, false);
        getTargetContext().startActivity(launch().addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        activity = waitForMonitorWithTimeout(next, 20000);
        removeMonitor(next);
        await("the app", () -> activity.hasWindowFocus());
        choice = put("whole", "");
        answers("Saved", "save 10 a.csv", "the next request is not busy");
        holds(own.delete(), "the file of the app is its own");
    }

    /** Saves to a provider that is slow, and looks for a pause of the thread that draws. */
    private void takesLong() throws Exception {
        File own = new File(getTargetContext().getCacheDir(), "own");
        Files.write(own.toPath(), new byte[LARGE << 20]);
        choice = put("slow", "");
        seen.clear();
        long[] last = {SystemClock.uptimeMillis(), 0, 0};
        Handler screen = new Handler(Looper.getMainLooper());
        Runnable tick =
                new Runnable() {
                    @Override
                    public void run() {
                        long now = SystemClock.uptimeMillis();
                        last[1] = Math.max(last[1], now - last[0]);
                        last[0] = now;
                        last[2]++;
                        screen.postDelayed(this, 4);
                    }
                };
        screen.post(tick);
        waitForIdleSync();
        long start = SystemClock.uptimeMillis();
        tell.invoke(null, "save_file " + own + " a.csv");
        String found = report();
        long took = SystemClock.uptimeMillis() - start;
        runOnMainSync(tick);
        screen.removeCallbacks(tick);
        holds(found.equals("Saved"), "20 MB: " + found);
        await("the last bytes", () -> length(choice) == LARGE << 20);
        holds(
                took > 1500 && last[1] < took / 4 && last[2] > 20,
                "a pause of at most " + last[1] + " ms while it took " + took + " ms");
        holds(own.delete(), "the file of the app is its own");
    }

    private void opens() throws Exception {
        File into = new File(getTargetContext().getFilesDir(), "opened");
        Files.write(into.toPath(), "before".getBytes(StandardCharsets.UTF_8));
        String open = "open 200000 " + into;
        choice = null;
        answers("Cancelled", "save 10 a.csv", "a save that tells its number");
        File other = new File(into.getParentFile(), ".smudge-" + (last + 1));
        Files.write(other.toPath(), "other".getBytes(StandardCharsets.UTF_8));
        choice = put("whole", letters(200001));
        answers(NOTHING_LEFT, open, "a part whose name is taken");
        holds("other".equals(read(other)) && other.delete(), "the file that has it stays");
        choice = null;
        answers("Cancelled", open, "going back from a choice");
        String types = Arrays.toString(asked.getStringArrayExtra(Intent.EXTRA_MIME_TYPES));
        holds(types.equals("[text/csv, text/plain]"), "the system hears the types: " + types);
        choice = put("breaks", letters(200000));
        answers(UNREADABLE, open, "a document that breaks halfway");
        choice = put("lies", letters(10));
        answers(UNREADABLE, open, "a document of another size");
        choice = put("shut", letters(10));
        answers(UNREADABLE, open, "a document that cannot be read");
        choice = put("less", letters(200001));
        answers("Failed(TooLarge)", open, "one byte too much, which says it is one byte long");
        choice = Uri.fromFile(new File(getTargetContext().getFilesDir(), "opened"));
        answers(UNREADABLE, open, "a file without a provider");
        answers(NOTHING_LEFT, "save 10 a.csv", "a place without a provider");
        for (String kind : new String[] {"whole", "silent"}) {
            choice = put(kind, letters(200001));
            answers("Failed(TooLarge)", open, "one byte too much, " + kind);
        }
        choice = put("whole", letters(10));
        answers(NOTHING_LEFT, "open 10 /nowhere/a", "a path that is not there");
        holds("before".equals(read(into)), "the file from before is as it was");
        String[] parts = into.getParentFile().list((folder, name) -> name.startsWith(".smudge-"));
        holds(parts.length == 0, "no part of a copy stays: " + parts.length);
        nothingStays();

        choice = put("stranger", letters(200000));
        answers("Opened { name: \"....x\" }", open, "a name that is a path");
        holds(letters(200000).equals(read(into)), "the copy has every byte");
        holds(!new File(getTargetContext().getDataDir(), "../x").exists(), "no other file");
        nothingStays();
        holds(into.delete(), "the copy is at its path");
    }

    private static String read(File file) throws IOException {
        return new String(Files.readAllBytes(file.toPath()), StandardCharsets.UTF_8);
    }

    @SuppressWarnings("deprecation")
    private void shares() throws Exception {
        asked = null;
        seen.clear();
        tell.invoke(null, "share 5000 my table.csv");
        await("the chooser", () -> asked != null);
        holds(Intent.ACTION_CHOOSER.equals(asked.getAction()), "the person chooses the app");
        Intent send = asked.getParcelableExtra(Intent.EXTRA_INTENT);
        Uri address = send.getParcelableExtra(Intent.EXTRA_STREAM);
        ClipData clip = send.getClipData();
        holds(address.getAuthority().equals(AUTHORITY), "an address of the provider: " + address);
        holds(clip != null && address.equals(clip.getItemAt(0).getUri()), "the grant names it");
        int rights = Intent.FLAG_GRANT_READ_URI_PERMISSION
                | Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
                | Intent.FLAG_GRANT_PREFIX_URI_PERMISSION;
        int granted = send.getFlags() & rights;
        holds(granted == Intent.FLAG_GRANT_READ_URI_PERMISSION, "it can only be read: " + granted);
        try (InputStream content = documents().openInputStream(address)) {
            holds(letters(5000).equals(all(content)), "it has every byte");
        }
        try (Cursor about = documents().query(address, null, null, null, null)) {
            about.moveToFirst();
            String told = about.getString(0) + " " + about.getLong(1);
            holds(told.equals("my table.csv 5000"), "what it says of itself: " + told);
        }
        holds("text/csv".equals(documents().getType(address)), "its type is the one of the app");
        choice = address;
        answers(UNREADABLE, "open 10000 " + new File(copies, "own"), "a copy of its own");
        answers(NOTHING_LEFT, "save 10 a.csv", "a place of its own");
        for (String mode : new String[] {"w", "rw", "wt"}) {
            refused(address, mode);
        }
        paths(address);
        holds("SecurityException".equals(other(address, "r")), "another app gets nothing");
        int right = Intent.FLAG_GRANT_READ_URI_PERMISSION;
        String reader = getContext().getPackageName();
        getTargetContext().grantUriPermission(reader, address, right);
        holds("5000".equals(other(address, "r")), "with the grant it gets every byte");
        holds("SecurityException".equals(other(address, "w")), "and cannot write");
        getTargetContext().revokeUriPermission(reader, address, right);

        File all = new File(getTargetContext().getCacheDir(), "smudge-files");
        File folder = new File(all, address.getPathSegments().get(0));
        links(folder, address);
        InputStream reading = documents().openInputStream(address);
        holds(reading.read() == 'a', "the other app has begun to read");
        holds(folder.setLastModified(System.currentTimeMillis() - 25 * 3600000L), "a day later");
        refused(address, "r");
        settle();
        await("the end of the copy", () -> !folder.exists());
        holds(letters(5000).substring(1).equals(all(reading)), "it still reads all of it");
        reading.close();
        String[] left = folder.getParentFile().list();
        holds(left != null && left.length == 0, "nothing else of it stays");

        asked = null;
        passes = true;
        seen.clear();
        tell.invoke(null, "share_text it " + letters(LONGEST_TEXT));
        await("the chooser for a text", () -> asked != null);
        send = asked.getParcelableExtra(Intent.EXTRA_INTENT);
        holds(letters(LONGEST_TEXT).equals(send.getStringExtra(Intent.EXTRA_TEXT)), "the text");
        await("the system's own chooser", () -> !activity.hasWindowFocus());
        for (int time = 0; time < 60 && !activity.hasWindowFocus(); time++) {
            SystemClock.sleep(1000);
            if (isBehind()) {
                shell("input keyevent KEYCODE_BACK");
            }
        }
        holds(activity.hasWindowFocus(), "the way back");
        passes = false;
        holds(reports() == 0, "nothing is reported: " + seen);
        answers("TooLarge", "share_text it " + letters(LONGEST_TEXT + 1), "a text that is too long");
    }

    /** Puts links beside the shared copy, which lead to a private file and its folder. */
    private void links(File folder, Uri address) throws Exception {
        File secret = new File(getTargetContext().getFilesDir(), "secret");
        Files.write(secret.toPath(), "secret".getBytes(StandardCharsets.UTF_8));
        File link = new File(folder, "link");
        Files.createSymbolicLink(link.toPath(), secret.toPath());
        String key = letters(23).replaceAll("[g-w]", "0") + "012345678";
        File other = new File(folder.getParentFile(), key);
        Files.createSymbolicLink(other.toPath(), secret.getParentFile().toPath());
        String base = "content://" + AUTHORITY + "/";
        refused(Uri.parse(base + folder.getName() + "/link"), "r");
        refused(Uri.parse(base + key + "/secret"), "r");
        holds(secret.setLastModified(1000000) && link.delete(), "an old file");
        holds(secret.getParentFile().setLastModified(1000000), "in an old folder");
        settle();
        await("the end of the link", () -> !Files.isSymbolicLink(other.toPath()));
        holds(secret.delete(), "what it led to is still there");
    }

    /** Asks for files next to the one that is shared, in each way that an address can say it. */
    private void paths(Uri address) throws Exception {
        File secret = new File(getTargetContext().getFilesDir(), "secret");
        Files.write(secret.toPath(), "secret".getBytes(StandardCharsets.UTF_8));
        File waiting = new File(getTargetContext().getCacheDir(), "out-7");
        Files.write(waiting.toPath(), "secret".getBytes(StandardCharsets.UTF_8));
        String key = address.getPathSegments().get(0);
        String base = "content://" + AUTHORITY + "/";
        for (String path :
                new String[] {
                    "",
                    key,
                    key + "/",
                    key + "/other",
                    key + "/my%20table.csv/x",
                    key + "/..",
                    key + "/../../out-7",
                    key + "/..%2F..%2Fout-7",
                    key + "/..%2F..%2F..%2Ffiles%2Fsecret",
                    "..%2Fsmudge-files%2F" + key + "/my%20table.csv",
                    "../out-7",
                    "..%2F/out-7",
                    "%2E%2E/out-7",
                    "/" + secret,
                    Uri.encode(secret.getPath()),
                    "x/" + Uri.encode(secret.getPath()),
                }) {
            refused(Uri.parse(base + path), "r");
        }
        holds(secret.delete() && waiting.delete(), "the files next to it are as they were");
    }

    /** Has the process of {@link Shelf} open an address, and returns what came of it. */
    private String other(Uri address, String mode) {
        Bundle extras = new Bundle();
        extras.putString("mode", mode);
        return documents()
                .call(Shelf.ADDRESS, "visit", address.toString(), extras)
                .getString("result");
    }

    private void refused(Uri address, String mode) {
        try {
            documents().openFileDescriptor(address, mode).close();
            holds(false, "opened with " + mode + ": " + address);
        } catch (IOException | RuntimeException error) {
            holds(true, "refused with " + mode + ": " + address);
        }
    }

    /** Has the activity made anew while a screen is open, and asks a second time meanwhile. */
    private void waits() throws Exception {
        File into = new File(getTargetContext().getFilesDir(), "opened");
        for (boolean chooses : new boolean[] {true, false}) {
            for (String command : new String[] {"save 1000 a.csv", "open 1000 " + into}) {
                boolean saves = command.startsWith("save");
                String what = command + (chooses ? ", chosen" : ", cancelled");
                choice = put("whole", saves ? "" : letters(1000));
                waits = true;
                seen.clear();
                tell.invoke(null, command);
                await("the picker", () -> seen.contains("pause"));
                SystemClock.sleep(1000);
                Activity before = activity;
                ActivityMonitor next = addMonitor(before.getClass().getName(), null, false);
                runOnMainSync(before::recreate);
                SystemClock.sleep(1000);
                answers("Failed(Busy)", "save 10 b.csv", "a second request, " + what);
                seen.clear();
                shell(chooses ? "input tap 200 400" : "input keyevent KEYCODE_BACK");
                activity = waitForMonitorWithTimeout(next, 20000);
                removeMonitor(next);
                holds(activity != null && activity != before, "the activity is a new one");
                await("the answer", () -> reports() > 0);
                SystemClock.sleep(500);
                String done = saves ? "Saved" : "Opened { name: \"a.csv\" }";
                String wanted = "report " + (chooses ? done : "Cancelled");
                holds(seen.contains(wanted) && reports() == 1, what + ": " + seen);
                holds(
                        !chooses || letters(1000).equals(saves ? get(choice) : read(into)),
                        "every byte is there");
                await("the app", () -> activity.hasWindowFocus());
                nothingStays();
            }
        }
        waits = false;
        holds(into.delete(), "the copy is at its path");
    }

    /** Has the cache or the copy itself go away while the person chooses. */
    private void loses() throws Exception {
        for (String lost : new String[] {"the cache", "the copy", "the copy, and goes back"}) {
            Uri document = put("whole", "old");
            choice = document;
            waits = true;
            seen.clear();
            tell.invoke(null, "save 1000 a.csv");
            await("the picker", () -> seen.contains("pause"));
            SystemClock.sleep(1000);
            boolean isCache = lost.equals("the cache");
            File cache = getTargetContext().getCacheDir();
            try (Stream<Path> found = Files.walk((isCache ? cache : copies).toPath())) {
                found.sorted(Comparator.reverseOrder()).map(Path::toFile).forEach(File::delete);
            }
            boolean chooses = !lost.endsWith("back");
            shell(chooses ? "input tap 200 400" : "input keyevent KEYCODE_BACK");
            String found = report();
            String wanted = isCache ? "Saved" : chooses ? NOTHING_LEFT : "Cancelled";
            holds(wanted.equals(found), "Android takes " + lost + ": " + found);
            holds((isCache ? letters(1000) : "old").equals(get(document)), "the document fits");
            await("the app", () -> activity.hasWindowFocus());
            waits = false;
            choice = null;
            answers("Cancelled", "save 10 a.csv", "the next request is not busy");
            nothingStays();
        }
    }

    /** Has Android take the activity whose picker is open, while a second window asks as well. */
    private void returns() throws Exception {
        Uri first = put("whole", "");
        choice = first;
        waits = true;
        seen.clear();
        tell.invoke(null, "save 1000 a.csv");
        await("the picker", () -> seen.contains("pause"));
        SystemClock.sleep(1000);
        Activity before = activity;
        int flags = Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_MULTIPLE_TASK;
        activity = startActivitySync(launch().setFlags(flags));
        await("the second window", () -> activity.hasWindowFocus());
        answers("Failed(Busy)", "save 10 b.csv", "a request while the first window waits");
        runOnMainSync(before::releaseInstance);
        await("the end of the first activity", before::isDestroyed);
        waits = false;
        choice = null;
        seen.clear();
        tell.invoke(null, "open 1000 /nowhere/a");
        await("both answers", () -> reports() == 2);
        holds(seen.toString().split("report Cancelled", -1).length == 3, "both: " + seen);
        holds(files(copies).length == 1, "the copy for the first picker stays");
        ActivityMonitor next = addMonitor(before.getClass().getName(), null, false);
        runOnMainSync(activity::finish);
        await("the end of the second", activity::isDestroyed);
        getTargetContext().startActivity(launch().addFlags(Intent.FLAG_ACTIVITY_NEW_TASK));
        SystemClock.sleep(2000);
        shell("input tap 200 400");
        activity = waitForMonitorWithTimeout(next, 20000);
        removeMonitor(next);
        holds(activity != null, "the first window is back");
        nothingStays();
        holds(letters(1000).equals(get(first)), "its file is saved");
        await("the app", () -> activity.hasWindowFocus());
    }

    private Intent launch() {
        String name = getTargetContext().getPackageName();
        return getTargetContext().getPackageManager().getLaunchIntentForPackage(name);
    }

    private long reports() {
        long count = 0;
        for (Object line : seen.toArray()) {
            count += line.toString().startsWith("report ") ? 1 : 0;
        }
        return count;
    }

    /** Leaves what an earlier process would, and has the app look at it as at its start. */
    private void resumes() throws Exception {
        String whole = letters(5000);
        Uri changed = put("keeps", "2" + whole.substring(0, 3000));
        Uri longer = put("whole", whole + "more");
        leave("out-1500000001", whole);
        leave("to-1500000001", journal("writing", changed));
        leave("out-1500000002", whole);
        leave("to-1500000002", journal("writing", longer));
        Uri written = put("whole", "written.csv", whole.substring(0, 2000), 1000000);
        leave("out-1500000007", whole);
        leave("to-1500000007", journal("written", written));
        leave("out-1500000003", whole);
        leave("to-1500000003", "no journal");
        leave("out-1500000004", whole);
        leave("next-1500000005", whole);
        File part = new File(getTargetContext().getFilesDir(), ".smudge-1500000006");
        Files.write(part.toPath(), new byte[10]);
        leave("in-1500000006", part.getPath());
        File drafts = new File(getTargetContext().getFilesDir(), "drafts");
        Files.write(drafts.toPath(), new byte[10]);
        leave("in-1500000008", drafts.getPath());
        long now = System.currentTimeMillis();
        Uri edited = chosen(11, "edited", 2000000, "3 1000000", now - 3600000);
        Uri same = chosen(12, "old", 1000000, "3 1000000", now - 3600000);
        Uri corrected = chosen(13, "", 2000000, "0 1000000", now - 3600000);
        Uri early = chosen(14, "", 1000000, "0 1000000", now + 30 * 86400000L);
        Uri over = chosen(15, "old", 1000000, "3 1000000", now - 25 * 3600000);
        long week = now - 7 * 86400000L;
        Uri half = put("whole", "half.csv", "cho", 2000000);
        interrupted(16, "writing", half, "0 1000000", week);
        Uri away = put("shut", "away.csv", "cho", 2000000);
        interrupted(17, "writing", away, "0 1000000", week);
        String[] others = {"report", "report-123", "out-12", "to-a", "out-0000000001"};
        for (String name : others) {
            leave(name, "of the app itself");
        }
        settle();
        await("the files of before", () -> files(copies).length == others.length && !part.exists());
        for (String name : others) {
            holds(new File(copies, name).delete(), "it leaves alone " + name);
        }
        holds(get(changed).startsWith("2abc"), "a document that has changed stays");
        holds((whole + "more").equals(get(longer)), "a document that has more stays");
        holds(get(written).length() == 2000, "a document that was written is not opened again");
        holds(drafts.delete(), "a file that is no part stays");
        holds("edited".equals(get(edited)), "a document that has changed before the write stays");
        holds("chosen".equals(get(same)), "one that has not changed is written");
        holds("chosen".equals(get(corrected)), "and an empty one whose date has changed");
        holds("chosen".equals(get(early)), "and one from before the clock was set back");
        holds("old".equals(get(over)), "and none after more than a day");
        holds("chosen".equals(get(half)), "half a document is finished after a week");
        holds("cho".equals(get(away)), "and given up when it cannot be reached");
    }

    /** Leaves a save that has not begun, whose document said {@code before} of itself. */
    private Uri chosen(int number, String content, long time, String before, long left)
            throws Exception {
        Uri document = put("whole", "chosen" + number + ".csv", content, time);
        interrupted(number, "chosen", document, before, left);
        return document;
    }

    private void interrupted(int number, String state, Uri document, String before, long left)
            throws Exception {
        String journal = journal(state, document).replace("\n0\n\n", "\n0\n" + before + "\n");
        for (String kind : new String[] {"out", "to"}) {
            String name = kind + "-15000000" + number;
            leave(name, kind.equals("out") ? "chosen" : journal);
            holds(new File(copies, name).setLastModified(left), "left at " + left);
        }
    }

    /** Leaves saves of which one half goes to an app that does not answer. */
    private void stalls() throws Exception {
        List<Uri> held = new ArrayList<>();
        List<Uri> free = new ArrayList<>();
        for (int number = 1500000020; number < 1500000028; number++) {
            boolean isHeld = number % 2 == 0;
            Uri document = put(isHeld ? "held" : "whole", number + ".csv", "", 1000000);
            (isHeld ? held : free).add(document);
            leave("out-" + number, "content");
            leave("to-" + number, journal("chosen", document));
        }
        hold("open");
        settle();
        await("the others", () -> free.stream().allMatch(one -> "content".equals(get(one))));
        holds(held.stream().allMatch(one -> "".equals(get(one))), "they wait for nobody");
        hold("");
        nothingStays();
        holds(held.stream().allMatch(one -> "content".equals(get(one))), "the rest follows");
    }

    /** Has the documents of the kind {@code held} stop there. */
    void hold(String where) {
        documents().call(Shelf.ADDRESS, "hold", where, null);
    }

    static String journal(String state, Uri document) {
        return state + "\n" + DATE + "\n0\n\n" + document;
    }

    /** Has the app look at what is there as at its start. */
    private void settle() throws Exception {
        Class<?> documents = documentsOfTheApp();
        Field settled = documents.getDeclaredField("settled");
        settled.setAccessible(true);
        settled.setBoolean(null, false);
        Method settle = documents.getDeclaredMethod("settle", Activity.class);
        settle.setAccessible(true);
        settle.invoke(null, activity);
    }

    void leave(String name, String content) throws IOException {
        File file = new File(copies, name);
        Files.createDirectories(file.getParentFile().toPath());
        Files.write(file.toPath(), content.getBytes(StandardCharsets.UTF_8));
        holds(file.setLastModified(System.currentTimeMillis() - 3600000), "from before: " + name);
    }

    static File[] files(File folder) {
        File[] files = folder.listFiles(File::isFile);
        return files == null ? new File[0] : files;
    }

    void nothingStays() {
        long end = SystemClock.uptimeMillis() + 5000;
        while (files(copies).length > 0 && SystemClock.uptimeMillis() < end) {
            SystemClock.sleep(50);
        }
        holds(files(copies).length == 0, "no private copy stays: " + files(copies).length);
    }

    private static String all(InputStream in) throws IOException {
        StringBuilder text = new StringBuilder();
        byte[] piece = new byte[65536];
        for (int count = in.read(piece); count >= 0; count = in.read(piece)) {
            text.append(new String(piece, 0, count, StandardCharsets.UTF_8));
        }
        return text.toString();
    }

    /** Whether another app has the focus. While a screen opens, no window can have it. */
    private boolean isBehind() throws IOException {
        String windows = shell("dumpsys window");
        int start = windows.lastIndexOf("mCurrentFocus=");
        String focus = start < 0 ? "null" : windows.substring(start).split("\n", 2)[0];
        String own = getTargetContext().getPackageName() + "/";
        return focus.contains("/") && !focus.contains(" " + own);
    }

    /** Runs a command to its end, and returns its output. */
    private String shell(String command) throws IOException {
        ParcelFileDescriptor out = getUiAutomation().executeShellCommand(command);
        try (InputStream in = new FileInputStream(out.getFileDescriptor())) {
            return all(in);
        } finally {
            out.close();
        }
    }

    String report() {
        await("a report", () -> reports() > 0);
        for (Object line : seen.toArray()) {
            if (line.toString().startsWith("report ")) {
                return line.toString().replaceFirst("report ", "");
            }
        }
        return "";
    }

    void answers(String wanted, String command, String what) throws Exception {
        seen.clear();
        tell.invoke(null, command);
        String found = report();
        SystemClock.sleep(100);
        holds(wanted.equals(found) && reports() == 1, what + ": " + found);
    }

    static void await(String what, BooleanSupplier reached) {
        long end = SystemClock.uptimeMillis() + 20000;
        while (!reached.getAsBoolean()) {
            if (SystemClock.uptimeMillis() > end) {
                throw new IllegalStateException("waiting for " + what);
            }
            SystemClock.sleep(20);
        }
    }

    void holds(boolean holds, String what) {
        Log.i(TAG, (holds ? "ok " : "FAILED ") + what);
        if (!holds && failure == null) {
            failure = what;
        }
    }
}

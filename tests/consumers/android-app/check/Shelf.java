package dev.smudge.consumer.check;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.Bundle;
import android.os.Handler;
import android.os.HandlerThread;
import android.os.ParcelFileDescriptor;
import android.os.ProxyFileDescriptorCallback;
import android.os.SystemClock;
import android.os.storage.StorageManager;
import android.provider.DocumentsContract.Document;
import android.system.ErrnoException;
import android.system.OsConstants;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.io.RandomAccessFile;
import java.nio.file.Files;
import java.util.List;

/**
 * Documents for {@link Exports}, in a process of their own. The first part of an address says how
 * its documents behave, and the second one names the file that has the content.
 */
public final class Shelf extends ContentProvider {
    static final Uri ADDRESS = Uri.parse("content://dev.smudge.consumer.check.shelf");

    /** The name of a document that says nothing else of itself. */
    static final String MUTE = "mute.csv";

    /** How many bytes a document of the kind {@code breaks} passes on before it fails. */
    static final int HALF = 100000;

    /**
     * Where a document of the kind {@code held} stops, or nothing: {@code asked} before it says
     * anything of itself, {@code open} before it opens,
     * {@code half} after half of the bytes, {@code last} after all of them, and {@code away} when
     * nothing can be reached.
     */
    private volatile String hold = "";

    /** Whether a document has stopped there. */
    private volatile boolean reached;

    /** How often a document of the kind {@code held} was opened for writing. */
    private volatile int writes;

    @Override
    public boolean onCreate() {
        return true;
    }

    /** Waits until something else is held, which the check says once the process has ended. */
    private void stop() {
        String point = hold;
        reached = true;
        long end = SystemClock.uptimeMillis() + 60000;
        while (hold.equals(point) && SystemClock.uptimeMillis() < end) {
            SystemClock.sleep(20);
        }
    }

    private ParcelFileDescriptor held(File file, boolean writes) throws FileNotFoundException {
        if (hold.equals("away")) {
            throw new FileNotFoundException("no connection");
        }
        if (writes) {
            this.writes++;
            if (hold.equals("open")) {
                stop();
                throw new FileNotFoundException("too late");
            }
            if (hold.equals("half")) {
                return takes(file, "half");
            }
            if (hold.equals("last")) {
                return proxy(file, true);
            }
        }
        int cuts = ParcelFileDescriptor.MODE_WRITE_ONLY | ParcelFileDescriptor.MODE_TRUNCATE;
        return ParcelFileDescriptor.open(
                file, writes ? cuts : ParcelFileDescriptor.MODE_READ_ONLY);
    }

    /**
     * Returns a file whose bytes this process takes, and which says that it cannot be synced. What
     * the document held goes away first, or stays.
     */
    private ParcelFileDescriptor proxy(File file, boolean cuts) throws FileNotFoundException {
        HandlerThread thread = new HandlerThread("proxy");
        thread.start();
        try {
            RandomAccessFile to = new RandomAccessFile(file, "rw");
            if (cuts) {
                to.setLength(0);
            }
            ProxyFileDescriptorCallback callback =
                    new ProxyFileDescriptorCallback() {
                        @Override
                        public long onGetSize() throws ErrnoException {
                            return file.length();
                        }

                        @Override
                        public int onWrite(long offset, int size, byte[] data)
                                throws ErrnoException {
                            try {
                                to.seek(offset);
                                to.write(data, 0, size);
                                return size;
                            } catch (IOException error) {
                                throw new ErrnoException("onWrite", OsConstants.EIO);
                            }
                        }

                        @Override
                        public void onFsync() throws ErrnoException {
                            if (hold.equals("last")) {
                                stop();
                            }
                            super.onFsync();
                        }

                        @Override
                        public void onRelease() {
                            thread.quitSafely();
                        }
                    };
            return getContext()
                    .getSystemService(StorageManager.class)
                    .openProxyFileDescriptor(
                            ParcelFileDescriptor.MODE_WRITE_ONLY,
                            callback,
                            new Handler(thread.getLooper()));
        } catch (IOException error) {
            throw new FileNotFoundException(error.toString());
        }
    }

    private static String kind(Uri address) {
        return address.getPathSegments().get(0);
    }

    private File file(Uri address) {
        List<String> parts = address.getPathSegments();
        return new File(getContext().getFilesDir(), parts.get(0) + "-" + parts.get(1));
    }

    @Override
    public ParcelFileDescriptor openFile(Uri address, String mode) throws FileNotFoundException {
        String kind = kind(address);
        File file = file(address);
        boolean writes = mode.startsWith("w");
        if (kind.equals("strict") && mode.equals("wt")) {
            throw new IllegalArgumentException("no such mode");
        }
        if (kind.equals("shut")) {
            throw new FileNotFoundException("not now");
        }
        if (kind.equals("held")) {
            return held(file, writes);
        }
        if ((kind.equals("proxy") || kind.equals("stiff")) && writes) {
            return proxy(file, kind.equals("proxy"));
        }
        if (kind.equals("breaks") || kind.equals("slow")) {
            return writes ? takes(file, kind) : gives(file);
        }
        int cuts = kind.equals("whole") ? ParcelFileDescriptor.MODE_TRUNCATE : 0;
        return ParcelFileDescriptor.open(
                file,
                writes
                        ? ParcelFileDescriptor.MODE_WRITE_ONLY | cuts
                        : ParcelFileDescriptor.MODE_READ_ONLY);
    }

    /** Returns a socket whose bytes go to {@code file}, all of them slowly or half of them. */
    private ParcelFileDescriptor takes(File file, String kind) throws FileNotFoundException {
        try {
            ParcelFileDescriptor[] ends = ParcelFileDescriptor.createReliableSocketPair();
            new Thread(() -> take(ends[0], file, kind)).start();
            return ends[1];
        } catch (IOException error) {
            throw new FileNotFoundException(error.toString());
        }
    }

    private void take(ParcelFileDescriptor from, File file, String kind) {
        try (OutputStream to = Files.newOutputStream(file.toPath())) {
            InputStream in = new ParcelFileDescriptor.AutoCloseInputStream(from);
            byte[] piece = new byte[65536];
            int all = 0;
            for (int count = in.read(piece); count >= 0; count = in.read(piece)) {
                to.write(piece, 0, count);
                all += count;
                if (kind.equals("slow")) {
                    Thread.sleep(5);
                } else if (all > HALF && kind.equals("half")) {
                    to.flush();
                    stop();
                    return;
                } else if (all > HALF) {
                    from.closeWithError("the disk is full");
                    return;
                }
            }
        } catch (IOException | InterruptedException error) {
            throw new IllegalStateException(error);
        }
    }

    /** Returns a socket that gives half of {@code file} and then an error. */
    private static ParcelFileDescriptor gives(File file) throws FileNotFoundException {
        try {
            byte[] all = Files.readAllBytes(file.toPath());
            ParcelFileDescriptor[] ends = ParcelFileDescriptor.createReliableSocketPair();
            new Thread(() -> give(ends[0], all)).start();
            return ends[1];
        } catch (IOException error) {
            throw new FileNotFoundException(error.toString());
        }
    }

    private static void give(ParcelFileDescriptor to, byte[] all) {
        try {
            OutputStream out = new ParcelFileDescriptor.AutoCloseOutputStream(to);
            out.write(all, 0, HALF);
            out.flush();
            to.closeWithError("the disk is gone");
        } catch (IOException error) {
            throw new IllegalStateException(error);
        }
    }

    @Override
    public Cursor query(
            Uri address, String[] columns, String selection, String[] values, String order) {
        File file = file(address);
        MatrixCursor found = new MatrixCursor(columns);
        String kind = kind(address);
        if (kind.equals("held") && hold.equals("asked")) {
            stop();
        }
        if (!file.exists() || (kind.equals("held") && hold.equals("away"))) {
            return found;
        }
        MatrixCursor.RowBuilder row = found.newRow();
        for (String column : columns) {
            if (column.equals(Document.COLUMN_DISPLAY_NAME)) {
                row.add(kind.equals("stranger") ? "../../x" : address.getLastPathSegment());
            } else if (kind.equals("silent") || address.getLastPathSegment().equals(MUTE)) {
                row.add(null);
            } else if (kind.equals("less") && column.equals(Document.COLUMN_SIZE)) {
                row.add(1);
            } else if (column.equals(Document.COLUMN_SIZE)) {
                row.add(file.length() + (kind.equals("lies") ? 1 : 0));
            } else {
                row.add(file.lastModified());
            }
        }
        return found;
    }

    /** Has the check put, get and look at a document, and Android delete one. */
    @Override
    @SuppressWarnings("deprecation")
    public Bundle call(String method, String name, Bundle extras) {
        Bundle answer = new Bundle();
        try {
            if (method.equals("android:deleteDocument")) {
                Uri address = extras.getParcelable("uri");
                Files.delete(file(address).toPath());
                return answer;
            }
            if (method.equals("hold")) {
                writes = 0;
                reached = false;
                hold = name;
                return answer;
            }
            if (method.equals("held")) {
                answer.putBoolean("reached", reached);
                answer.putInt("writes", writes);
                return answer;
            }
            if (method.equals("visit")) {
                answer.putString("result", visit(Uri.parse(name), extras.getString("mode")));
                return answer;
            }
            File file = file(Uri.parse(name));
            if (method.equals("put")) {
                Files.write(file.toPath(), extras.getByteArray("content"));
                boolean made = file.setLastModified(extras.getLong("time"));
                answer.putBoolean("made", made);
            } else {
                answer.putLong("length", file.exists() ? file.length() : -1);
                if (file.exists() && file.length() < 500000) {
                    answer.putByteArray("content", Files.readAllBytes(file.toPath()));
                }
            }
        } catch (IOException error) {
            throw new IllegalStateException(error);
        }
        return answer;
    }

    /** Opens a document of another app, and returns its length or the kind of the error. */
    private String visit(Uri address, String mode) {
        try (ParcelFileDescriptor file =
                getContext().getContentResolver().openFileDescriptor(address, mode)) {
            return String.valueOf(file.getStatSize());
        } catch (IOException | RuntimeException error) {
            return error.getClass().getSimpleName();
        }
    }

    @Override
    public String getType(Uri address) {
        return "text/csv";
    }

    @Override
    public Uri insert(Uri address, ContentValues values) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int update(Uri address, ContentValues values, String selection, String[] arguments) {
        throw new UnsupportedOperationException();
    }

    @Override
    public int delete(Uri address, String selection, String[] arguments) {
        throw new UnsupportedOperationException();
    }
}

package dev.smudge;

import android.content.ContentProvider;
import android.content.ContentValues;
import android.content.Context;
import android.database.Cursor;
import android.database.MatrixCursor;
import android.net.Uri;
import android.os.ParcelFileDescriptor;
import android.provider.OpenableColumns;
import java.io.File;
import java.io.FileNotFoundException;
import java.io.IOException;
import java.math.BigInteger;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.LinkOption;
import java.security.SecureRandom;
import java.util.List;
import java.util.Locale;

/**
 * Lets the app that the person shared a file with read the copy of it. No other app can call this,
 * and there is nothing here but the copies of one day, each in a folder with a random name.
 */
public final class SharedFiles extends ContentProvider {
    /** Android creates the one object of a process. */
    public SharedFiles() {}

    private static File folder(Context context) {
        return new File(context.getCacheDir(), "smudge-files");
    }

    /** Takes over {@code copy} under {@code name}, and returns its address. */
    static Uri add(Context context, File copy, String name, String type) {
        byte[] random = new byte[16];
        new SecureRandom().nextBytes(random);
        String key = String.format(Locale.ROOT, "%032x", new BigInteger(1, random));
        File folder = new File(folder(context), key);
        try {
            Files.createDirectories(folder.toPath());
            Files.write(type(folder).toPath(), type.getBytes(StandardCharsets.UTF_8));
            Files.move(copy.toPath(), folder.toPath().resolve(name));
        } catch (IOException error) {
            throw new IllegalStateException("no place in the cache", error);
        }
        return new Uri.Builder()
                .scheme("content")
                .authority(context.getPackageName() + ".smudge.files")
                .appendPath(key)
                .appendPath(name)
                .build();
    }

    /** Returns the file beside a folder that holds the type of its copy. */
    private static File type(File folder) {
        return new File(folder.getPath() + ".type");
    }

    /** Whether {@code file} is a folder itself and no link to one. */
    private static boolean isFolder(File file) {
        return Files.isDirectory(file.toPath(), LinkOption.NOFOLLOW_LINKS);
    }

    /** Deletes the copies that nobody can read any more, and no file that a link leads to. */
    static void clear(Context context) {
        File[] folders = folder(context).listFiles();
        for (File folder : folders == null ? new File[0] : folders) {
            if (!Documents.isOver(folder)) {
                continue;
            }
            File[] files = isFolder(folder) ? folder.listFiles() : null;
            for (File file : files == null ? new File[0] : files) {
                Documents.delete(file);
            }
            Documents.delete(folder);
            Documents.delete(type(folder));
        }
    }

    /** Looks for the name among the files that are there, so no address ever becomes a path. */
    private File find(Uri address) throws FileNotFoundException {
        List<String> parts = address.getPathSegments();
        if (parts.size() == 2 && parts.get(0).matches("[0-9a-f]{32}")) {
            File folder = new File(folder(getContext()), parts.get(0));
            boolean isShared = isFolder(folder) && !Documents.isOver(folder);
            File[] files = isShared ? folder.listFiles() : null;
            for (File file : files == null ? new File[0] : files) {
                boolean isCopy = Files.isRegularFile(file.toPath(), LinkOption.NOFOLLOW_LINKS);
                if (isCopy && file.getName().equals(parts.get(1))) {
                    return file;
                }
            }
        }
        throw new FileNotFoundException("nothing is shared here, or no longer");
    }

    @Override
    public boolean onCreate() {
        return true;
    }

    @Override
    public ParcelFileDescriptor openFile(Uri address, String mode) throws FileNotFoundException {
        if (!mode.equals("r")) {
            throw new SecurityException("a shared file can only be read");
        }
        return ParcelFileDescriptor.open(find(address), ParcelFileDescriptor.MODE_READ_ONLY);
    }

    @Override
    public Cursor query(
            Uri address, String[] columns, String selection, String[] values, String order) {
        String[] all = {OpenableColumns.DISPLAY_NAME, OpenableColumns.SIZE};
        MatrixCursor found = new MatrixCursor(columns == null ? all : columns, 1);
        try {
            File file = find(address);
            found.newRow()
                    .add(OpenableColumns.DISPLAY_NAME, file.getName())
                    .add(OpenableColumns.SIZE, file.length());
        } catch (FileNotFoundException error) {
            return found;
        }
        return found;
    }

    /** Android lets every app ask this. */
    @Override
    public String getType(Uri address) {
        try {
            byte[] type = Files.readAllBytes(type(find(address).getParentFile()).toPath());
            return new String(type, StandardCharsets.UTF_8);
        } catch (IOException error) {
            return "application/octet-stream";
        }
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

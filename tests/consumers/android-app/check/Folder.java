package dev.smudge.consumer.check;

import android.content.Context;
import android.os.Build;
import java.io.File;
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;

/** The directory through which a check and the app talk. The app follows it while it exists. */
final class Folder {
    private final File folder;

    Folder(Context app) {
        folder = new File(app.getFilesDir(), "pixels");
    }

    /** Makes the directory, without what an earlier check left in it. */
    void open() throws IOException {
        close();
        Files.createDirectories(folder.toPath());
    }

    void close() throws IOException {
        File[] files = folder.listFiles();
        if (files != null) {
            for (File file : files) {
                Files.delete(file.toPath());
            }
            Files.delete(folder.toPath());
        }
    }

    void write(String name, byte[] bytes) throws IOException {
        File part = new File(folder, name + ".part");
        Files.write(part.toPath(), bytes);
        if (!part.renameTo(new File(folder, name))) {
            throw new IOException("cannot write " + name);
        }
    }

    /** Asks the app for something on a surface of this size, and waits for its answer. */
    String ask(String what, int width, int height, float density, boolean jagged) throws Exception {
        String size = " " + width + " " + height + " " + density + (jagged ? " jagged" : " soft");
        size += Build.VERSION.SDK_INT >= Build.VERSION_CODES.S ? " blurs" : "";
        write("ask", (what + size).getBytes(StandardCharsets.UTF_8));
        return read("ready");
    }

    boolean has(String name) {
        return new File(folder, name).exists();
    }

    /** Waits for a file of the app, and returns its text. */
    String read(String name) throws Exception {
        return new String(take(name), StandardCharsets.UTF_8);
    }

    /** Waits for a file of the app, and returns what it holds. */
    byte[] take(String name) throws Exception {
        File file = new File(folder, name);
        Screen.await("the app's " + name, file::exists);
        byte[] bytes = Files.readAllBytes(file.toPath());
        Files.delete(file.toPath());
        return bytes;
    }
}

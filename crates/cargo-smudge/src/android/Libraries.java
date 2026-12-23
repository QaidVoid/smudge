import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.security.GeneralSecurityException;
import java.security.MessageDigest;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.HashSet;
import java.util.HexFormat;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.regex.Pattern;
import java.util.zip.ZipEntry;
import java.util.zip.ZipInputStream;

/**
 * Unpacks the Java libraries of a list, and downloads the ones that the machine does not have yet.
 *
 * <p>Takes the list, the folder that keeps the downloads, the folder to unpack into, and the most
 * bytes that one library may hold then. Each line of the list has the SHA-256 of a file, its
 * address, its size and the path of its folder, with tabs between them. No byte of a file is kept, unpacked or looked into before its hash is right.
 */
final class Libraries {
    private static final int PATIENCE = 60_000;

    /** What an app does not need: notes for a compiler, an editor or a packer. */
    private static final Set<String> LEFT_OUT =
            Set.of(
                    "R.txt",
                    "annotations.zip",
                    "inspector.jar",
                    "lint.jar",
                    "public.txt");

    /** What a library may keep in META-INF: notes for tools, its version, and its services. */
    private static final Pattern NOTES =
            Pattern.compile(
                    "META-INF/([^/]+\\.(MF|kotlin_module|version)|services/[^/]+"
                            + "|(com\\.android\\.tools|maven|proguard|versions)/.+"
                            + "|com/android/build/gradle/aar-metadata\\.properties)");

    /** What only an app has, and what this command does not pack. */
    private static final Pattern FOREIGN =
            Pattern.compile(
                    "(assets|jni|lib|res)/.*|AndroidManifest\\.xml|resources\\.(arsc|pb)"
                            + "|.*\\.(aar|apk|dex|jar|so)",
                    Pattern.CASE_INSENSITIVE);

    private static final Pattern LICENSE =
            Pattern.compile(
                    "(.*/)?(COPYING|LICEN[CS]E|NOTICE)([-._][^/]*)?", Pattern.CASE_INSENSITIVE);

    /** The files beside the classes of all libraries, each with the address it comes from. */
    private static final Map<String, String> DATA = new HashMap<>();

    /** Where the files of one library go. */
    private final Path folder;

    private final List<String> classes = new ArrayList<>();
    private final Set<String> licenses = new HashSet<>();
    private final StringBuilder license = new StringBuilder();
    private final int most;
    private int left;

    private Libraries(Path folder, int most) {
        this.folder = folder;
        this.most = most;
        left = most;
    }

    public static void main(String[] args) throws Exception {
        int most = Integer.parseInt(args[3]);
        try {
            for (String line : Files.readAllLines(Path.of(args[0]))) {
                String[] parts = line.split("\t");
                String address = parts[1];
                byte[] bytes =
                        load(parts[0], address, Integer.parseInt(parts[2]), Path.of(args[1]));
                try {
                    new Libraries(Path.of(args[2], parts[3]), most).unpack(address, bytes);
                } catch (IOException error) {
                    throw new IOException(address + ": " + reason(error), error);
                }
            }
        } catch (IOException error) {
            System.err.println(error.getMessage());
            System.exit(1);
        }
    }

    /** The message of an error that Java makes is often only the name of a file. */
    private static String reason(IOException error) {
        return error.getClass() == IOException.class ? error.getMessage() : error.toString();
    }

    /** Returns the contents of a library, from the folder that keeps them or from its address. */
    private static byte[] load(String hash, String address, int size, Path cache)
            throws IOException, GeneralSecurityException {
        Path kept = cache.resolve(hash).resolve(address.substring(address.lastIndexOf('/') + 1));
        if (Files.exists(kept)) {
            byte[] bytes;
            try (InputStream in = Files.newInputStream(kept)) {
                bytes = in.readNBytes(size + 1);
            } catch (IOException error) {
                throw new IOException(kept + " could not be read: " + reason(error), error);
            }
            try {
                return check(bytes, hash, size);
            } catch (IOException error) {
                String text = "%s: %s. Remove it, and the next build downloads it again";
                throw new IOException(String.format(text, kept, error.getMessage()), error);
            }
        }
        byte[] bytes;
        try {
            bytes = download(address, size);
        } catch (IOException error) {
            String text =
                    "%s could not be downloaded: %s. One build with a network is enough for all"
                            + " later ones on this machine";
            throw new IOException(String.format(text, address, reason(error)), error);
        }
        try {
            check(bytes, hash, size);
        } catch (IOException error) {
            throw new IOException(address + ": " + error.getMessage(), error);
        }
        try {
            Files.createDirectories(kept.getParent());
            Path part = Files.createTempFile(kept.getParent(), "download", null);
            try {
                Files.write(part, bytes);
                Files.move(part, kept, StandardCopyOption.ATOMIC_MOVE);
            } finally {
                Files.deleteIfExists(part);
            }
        } catch (IOException error) {
            throw new IOException(kept + " could not be written: " + reason(error), error);
        }
        return bytes;
    }

    /** Reads at most one byte more than a file should have. */
    private static byte[] download(String address, int size) throws IOException {
        HttpURLConnection request =
                (HttpURLConnection) URI.create(address).toURL().openConnection();
        request.setInstanceFollowRedirects(false);
        request.setConnectTimeout(PATIENCE);
        request.setReadTimeout(PATIENCE);
        request.setRequestProperty("User-Agent", "Java");
        int status = request.getResponseCode();
        if (status != HttpURLConnection.HTTP_OK) {
            throw new IOException("the server answered with the status " + status);
        }
        try (InputStream in = request.getInputStream()) {
            return in.readNBytes(size + 1);
        }
    }

    private static byte[] check(byte[] bytes, String wanted, int size)
            throws IOException, GeneralSecurityException {
        if (bytes.length > size) {
            throw new IOException("the file is longer than the " + size + " bytes of the list");
        }
        byte[] hash = MessageDigest.getInstance("SHA-256").digest(bytes);
        String found = HexFormat.of().formatHex(hash);
        if (!found.equals(wanted)) {
            String text = "the file has the SHA-256 %s, and the list wants %s";
            throw new IOException(String.format(text, found, wanted));
        }
        return bytes;
    }

    private void unpack(String address, byte[] bytes) throws IOException {
        Files.createDirectories(folder);
        if (address.endsWith(".aar")) {
            archive(address, bytes);
            for (String file : List.of("AndroidManifest.xml", "classes.jar")) {
                if (!Files.exists(folder.resolve(file))) {
                    throw new IOException("it has no " + file);
                }
            }
        } else {
            classes(address, bytes);
        }
        Files.write(folder.resolve("classes.txt"), classes);
        Files.writeString(folder.resolve("licenses.txt"), license);
    }

    /** Unpacks what an app needs of a library for Android. */
    private void archive(String address, byte[] bytes) throws IOException {
        Set<String> names = new HashSet<>();
        try (ZipInputStream in = new ZipInputStream(new ByteArrayInputStream(bytes))) {
            for (ZipEntry entry = in.getNextEntry(); entry != null; entry = in.getNextEntry()) {
                String name = checked(entry, names);
                if (entry.isDirectory()) {
                    continue;
                }
                byte[] content = read(in);
                if (name.equals("classes.jar")) {
                    classes(address, content);
                } else if (name.equals("AndroidManifest.xml")
                        || name.equals("proguard.txt")
                        || name.equals("third_party_licenses.json")
                        || name.equals("third_party_licenses.txt")
                        || name.startsWith("res/")) {
                    Path path = folder.resolve(name);
                    Files.createDirectories(path.getParent());
                    Files.write(path, content);
                } else if (LICENSE.matcher(name).matches()) {
                    addLicense(content);
                } else if (!LEFT_OUT.contains(name)
                        && !name.startsWith("aidl/")
                        && !NOTES.matcher(name).matches()) {
                    throw new IOException("it holds " + name + ", which this command cannot pack");
                }
            }
        }
    }

    /** Keeps the classes in one file, and notes their names. R8 packs the files beside them. */
    private void classes(String address, byte[] bytes) throws IOException {
        Set<String> names = new HashSet<>();
        try (ZipInputStream in = new ZipInputStream(new ByteArrayInputStream(bytes))) {
            for (ZipEntry entry = in.getNextEntry(); entry != null; entry = in.getNextEntry()) {
                String name = checked(entry, names);
                byte[] content = read(in);
                if (entry.isDirectory()) {
                    continue;
                }
                boolean isNote = NOTES.matcher(name).matches();
                boolean isLicense = LICENSE.matcher(name).matches();
                if (isLicense && !name.endsWith(".class")) {
                    addLicense(content);
                }
                if (FOREIGN.matcher(name).matches()
                        || (name.startsWith("META-INF/") && !isNote && !isLicense)) {
                    throw new IOException("it holds " + name + ", which this command cannot pack");
                } else if (name.endsWith(".class")) {
                    classes.add(name);
                } else if (!name.startsWith("META-INF/") || name.startsWith("META-INF/services/")) {
                    String first = DATA.putIfAbsent(name.toLowerCase(Locale.ROOT), address);
                    if (first != null) {
                        throw new IOException("it holds " + name + ", which " + first + " has too");
                    }
                }
            }
        }
        Files.write(folder.resolve("classes.jar"), bytes);
    }

    /** Refuses a name that leads out of the folder, or that a file has already on some systems. */
    private static String checked(ZipEntry entry, Set<String> names) throws IOException {
        String name = entry.getName();
        String path = entry.isDirectory() ? name.substring(0, name.length() - 1) : name;
        for (String part : path.split("/", -1)) {
            if (part.isEmpty() || part.equals(".") || part.equals("..")) {
                throw new IOException("it holds the path " + name + ", which leads elsewhere");
            }
        }
        if (name.contains("\\") || name.contains(":")) {
            throw new IOException("it holds the path " + name + ", which leads elsewhere");
        }
        if (!names.add(name.toLowerCase(Locale.ROOT))) {
            throw new IOException("it holds " + name + " twice");
        }
        return name;
    }

    private byte[] read(InputStream in) throws IOException {
        byte[] content = in.readNBytes(left + 1);
        left -= content.length;
        if (left < 0) {
            throw new IOException("it is larger than " + most + " bytes when it is unpacked");
        }
        return content;
    }

    private void addLicense(byte[] content) {
        String text = new String(content, StandardCharsets.UTF_8).strip();
        if (licenses.add(text)) {
            license.append(text).append("\n\n");
        }
    }
}

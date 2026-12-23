package dev.smudge;

import android.app.Activity;
import android.content.ClipData;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ProviderInfo;
import android.net.Uri;
import android.os.Bundle;
import android.util.Log;
import android.util.SparseArray;
import java.io.File;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;

/**
 * Opens the system's screens that save, open and share a file, and takes their answers. It is public
 * only so that the bridge can create it.
 *
 * <p>Everything here runs on the UI thread, and {@link Documents} does the reading and writing.
 */
public final class FileRequests implements SmudgeHandler {
    static final int DONE = 1;
    static final int CANCELLED = 2;
    static final int BUSY = 3;
    static final int TOO_LARGE = 4;
    static final int UNREADABLE = 5;
    static final int UNWRITTEN = 6;
    static final int PART_LEFT = 7;

    /** The smallest number of a request. */
    static final int FIRST = 1 << 30;

    private static final String STATE = "dev.smudge.files";

    /** The one of the app that runs, or that ran last. */
    private static volatile FileRequests current;

    /** The requests that wait for the person, or are about to. */
    private static final SparseArray<Request> OPEN = new SparseArray<>();

    private volatile SmudgeSender app;

    private static final class Request {
        /** Where Android gives the answer, or null while no activity has the request. */
        Activity asker;

        /** Whether the system's screen has been opened. */
        boolean shown;

        /** Where an opened file goes, and how many bytes it may have. */
        File into;

        long most;

        Request(Activity asker) {
            this.asker = asker;
        }
    }

    /** The bridge creates the one object of an app. */
    public FileRequests() {
        current = this;
    }

    @Override
    public void onCreate(Activity activity, SmudgeSender sender) {
        app = sender;
    }

    /** Answers last, so that an exception on the way ends the request. */
    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {
        int number = ByteBuffer.wrap(message).getInt();
        String answer = "";
        switch (method) {
            case "begin":
                answer = begin(activity, number);
                break;
            case "save":
                save(activity, number, text(message, 4).split("\n", 2));
                break;
            case "open":
                open(activity, number, message);
                break;
            case "share":
                share(activity, number, text(message, 4).split("\n", 2));
                break;
            case "share_text":
                Intent send = new Intent(Intent.ACTION_SEND).setType("text/plain");
                choose(activity, send.putExtra(Intent.EXTRA_TEXT, text(message, 4)), number);
                break;
            default:
                OPEN.remove(number);
        }
        reply.ok(answer.getBytes(StandardCharsets.UTF_8));
    }

    private static String text(byte[] message, int from) {
        return new String(message, from, message.length - from, StandardCharsets.UTF_8);
    }

    /**
     * Returns the folder for the copy, or nothing while another request waits for the person.
     *
     * <p>An activity that Android took to get its memory back can still return with an answer. Its
     * request ends here for the app, and the copy stays so that a file can be saved even then. A
     * request that had not opened its screen ends here as well, because the app has given it up.
     */
    private static String begin(Activity activity, int number) {
        for (int place = OPEN.size() - 1; place >= 0; place--) {
            Activity asker = OPEN.valueAt(place).asker;
            int other = OPEN.keyAt(place);
            if (asker == null) {
                OPEN.remove(other);
                tell(other, CANCELLED, "");
            } else if (asker.isFinishing()) {
                cancel(asker, other);
            } else {
                return "";
            }
        }
        File folder = Documents.folder(activity);
        if (!folder.isDirectory() && !folder.mkdirs()) {
            throw new IllegalStateException("no folder for the copies");
        }
        OPEN.put(number, new Request(activity));
        return folder.getPath();
    }

    /** Whether a request of this process waits for the person. */
    static boolean isOpen(int number) {
        return OPEN.get(number) != null;
    }

    /** Returns the request with this number, which waits in {@code activity} from now on. */
    private static Request request(Activity activity, int number) {
        Request request = OPEN.get(number);
        if (request == null) {
            throw new IllegalStateException("the request has ended");
        }
        request.asker = activity;
        return request;
    }

    private static void save(Activity activity, int number, String[] typeAndName) {
        request(activity, number).shown = true;
        activity.startActivityForResult(
                new Intent(Intent.ACTION_CREATE_DOCUMENT)
                        .addCategory(Intent.CATEGORY_OPENABLE)
                        .setTypeAndNormalize(typeAndName[0])
                        .putExtra(Intent.EXTRA_TITLE, typeAndName[1]),
                number);
    }

    private static void open(Activity activity, int number, byte[] message) {
        String[] typesAndPath = text(message, 12).split("\n", 2);
        String[] types = typesAndPath[0].split("\t");
        for (int place = 0; place < types.length; place++) {
            types[place] = Intent.normalizeMimeType(types[place]);
        }
        Request request = request(activity, number);
        request.most = ByteBuffer.wrap(message).getLong(4);
        request.into = new File(typesAndPath[1]);
        boolean one = types.length == 1 && !types[0].isEmpty();
        Intent pick =
                new Intent(Intent.ACTION_OPEN_DOCUMENT)
                        .addCategory(Intent.CATEGORY_OPENABLE)
                        .setType(one ? types[0] : "*/*");
        if (types.length > 1) {
            pick.putExtra(Intent.EXTRA_MIME_TYPES, types);
        }
        request.shown = true;
        activity.startActivityForResult(pick, number);
    }

    /** Lets the app that the person chooses read this one address, and nothing else. */
    private static void share(Activity activity, int number, String[] typeAndName) {
        request(activity, number);
        File copy = Documents.outgoing(activity, number);
        isInFront(activity);
        String type = Intent.normalizeMimeType(typeAndName[0]);
        Uri address = SharedFiles.add(activity, copy, typeAndName[1], type);
        Intent send = new Intent(Intent.ACTION_SEND).setType(type);
        send.putExtra(Intent.EXTRA_STREAM, address);
        send.setClipData(ClipData.newRawUri(null, address));
        send.addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION);
        choose(activity, send, number);
    }

    /** Fails for an app in the background, for which Android would open nothing and not say so. */
    private static void isInFront(Activity activity) {
        if (!activity.getWindow().getDecorView().isShown()) {
            throw new IllegalStateException("the app is not in front");
        }
    }

    private static void choose(Activity activity, Intent send, int number) {
        isInFront(activity);
        activity.startActivity(Intent.createChooser(send, null));
        OPEN.remove(number);
        tell(number, DONE, "");
    }

    /** Lets go of a request and of its copy. */
    private static void cancel(Context context, int number) {
        OPEN.remove(number);
        Documents.delete(Documents.outgoing(context, number));
        tell(number, CANCELLED, "");
    }

    /**
     * Hands the requests of an activity over to the one that Android makes in its place. The app
     * itself brings one that has not opened its screen, or has given it up meanwhile.
     */
    static void created(Activity activity, Bundle state) {
        int[] numbers = state == null ? null : state.getIntArray(STATE);
        for (int place = 0; numbers != null && place < numbers.length; place++) {
            Request request = OPEN.get(numbers[place]);
            if (request != null && request.shown) {
                request.asker = activity;
            }
        }
    }

    /** Notes which requests wait in {@code activity}. A zero stands for one of another activity. */
    static void save(Activity activity, Bundle state) {
        int[] numbers = new int[OPEN.size()];
        for (int place = 0; place < numbers.length; place++) {
            boolean own = OPEN.valueAt(place).asker == activity;
            numbers[place] = own ? OPEN.keyAt(place) : 0;
        }
        state.putIntArray(STATE, numbers);
    }

    /** Ends the requests of an activity that is over, because Android gives it no answer. */
    static void destroyed(Activity activity) {
        for (int place = OPEN.size() - 1; place >= 0; place--) {
            Request request = OPEN.valueAt(place);
            if (request.asker == activity && activity.isFinishing()) {
                cancel(activity, OPEN.keyAt(place));
            } else if (request.asker == activity) {
                request.asker = null;
            }
        }
    }

    /**
     * Takes the first answer of the system's screen, which always ends a request of this process.
     * In one that did not make the request, a copy under its number shows that it is a save, and
     * nobody waits for anything else.
     */
    static void answered(Activity activity, int number, int result, Intent data) {
        if (number < FIRST) {
            return;
        }
        Context context = activity.getApplicationContext();
        Request request = OPEN.get(number);
        boolean opens = request != null && request.into != null;
        boolean isWaiting = request != null || Documents.waits(context, number);
        if (!isWaiting || (request != null && request.asker != activity)) {
            Log.w("smudge", "an answer is left alone, because its request has ended");
            return;
        }
        Uri document = result == Activity.RESULT_OK && data != null ? data.getData() : null;
        if (document == null) {
            cancel(context, number);
            return;
        }
        OPEN.remove(number);
        if (!isForeign(context, document)) {
            Log.w("smudge", "a chosen file belongs to the app itself");
            Documents.delete(Documents.outgoing(context, number));
            tell(number, opens ? UNREADABLE : UNWRITTEN, "");
        } else if (opens) {
            Documents.open(context, number, data, request.into, request.most);
        } else {
            Documents.save(context, number, data);
        }
    }

    /** Whether another app holds the document. One of this app would lead to its private files. */
    private static boolean isForeign(Context context, Uri document) {
        String authority = document.getAuthority();
        if (!"content".equals(document.getScheme()) || authority == null) {
            return false;
        }
        String name = authority.substring(authority.lastIndexOf('@') + 1);
        ProviderInfo owner = context.getPackageManager().resolveContentProvider(name, 0);
        return owner == null || !owner.packageName.equals(context.getPackageName());
    }

    /** Can be called from any thread. */
    static void tell(int number, int kind, String name) {
        FileRequests requests = current;
        if (requests != null && requests.app != null) {
            byte[] text = name.getBytes(StandardCharsets.UTF_8);
            ByteBuffer event = ByteBuffer.allocate(5 + text.length);
            requests.app.event(event.putInt(number).put((byte) kind).put(text).array());
        }
    }
}

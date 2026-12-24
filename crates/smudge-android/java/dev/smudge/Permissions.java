package dev.smudge;

import android.Manifest;
import android.app.Activity;
import android.app.NotificationManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.provider.Settings;
import android.util.Log;
import java.io.File;
import java.io.IOException;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.util.Arrays;

/**
 * Asks the person for permissions. Rust decides when to ask and what an answer means, and this says
 * what Android knows. It is public only so that the bridge can create it.
 *
 * <p>Rust asks for one permission at a time and waits for its end. That is the answer of Android, an
 * exception, or the end of the activity that asked.
 */
public final class Permissions implements SmudgeHandler {
    static final int LOOKED = 0;
    static final int ANSWERED = 1;
    static final int ENDED = 2;

    static final int GRANTED = 1;
    static final int DECLARED = 2;
    static final int POLICY = 4;
    static final int EXPLAIN = 8;
    static final int SETTINGS = 16;
    static final int STAYS = 32;
    static final int NOTED = 64;

    /** The start of the names of the files that say what the person refused. */
    private static final String NOTE = "dev.smudge.refused.";

    private static final String CODE = "dev.smudge.permission";

    /** The one of the app that runs, or that ran last. */
    private static Permissions current;

    /** The last request code, far from the small ones that other code of the app picks. */
    private static int code = 0x5d000000;

    private SmudgeSender app;

    /** The number of the request that is with Android, or zero, and what it is about. */
    private int asking;

    private String wanted;

    /** Where the dialog came from, or null while Android makes that activity anew. */
    private Activity asker;

    /** The bridge creates the one object of an app. */
    public Permissions() {
        current = this;
    }

    /**
     * Ends a request whose activity Android has destroyed when the app moves to another window, which
     * can be there without a new activity. Nothing says that the first one ever comes back.
     */
    @Override
    public void onCreate(Activity activity, SmudgeSender sender) {
        app = sender;
        if (asking != 0 && asker == null) {
            end(activity, ENDED);
        }
    }

    /** Replies last, so an exception fails the call and ends the request. */
    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {
        int number = ByteBuffer.wrap(message).getInt();
        String names = new String(message, 4, message.length - 4, StandardCharsets.UTF_8);
        if (method.equals("settings")) {
            Uri page = Uri.fromParts("package", activity.getPackageName(), null);
            activity.startActivity(
                    new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, page));
        } else if (method.equals("look")) {
            send(activity, number, LOOKED, names);
        } else {
            asking = number;
            wanted = names;
            asker = activity;
            code++;
            activity.requestPermissions(together(names), code);
        }
        reply.ok(new byte[0]);
    }

    /** Takes the answer of Android, which is empty when it could not ask. */
    static void answered(Activity activity, int answered, String[] names, int[] answers) {
        Permissions open = open();
        if (open == null
                || answered != code
                || (names.length > 0 && !names[0].equals(split(open.wanted)[0]))) {
            return;
        }
        open.end(activity, answers.length > 0 ? ANSWERED : ENDED);
    }

    /** Lets the next object of this activity find the request that it made. */
    static void save(Activity activity, Bundle state) {
        Permissions open = open();
        if (open != null && open.asker == activity) {
            state.putInt(CODE, code);
        }
    }

    /** Ends a request whose activity is gone, unless this one takes its place. */
    static void created(Activity activity, Bundle state) {
        Permissions open = open();
        if (open == null || open.asker != null) {
            return;
        }
        if (state != null && state.getInt(CODE) == code) {
            open.asker = activity;
        } else {
            open.end(activity, ENDED);
        }
    }

    /**
     * Android tells an activity that finished no answer. One that it makes anew right now waits for
     * its successor. That one can come much later when Android only wants the memory back, so this
     * waits for it only while no other window has the app.
     */
    static void destroyed(Activity activity) {
        Permissions open = open();
        if (open == null || open.asker != activity) {
            return;
        }
        boolean waits = activity.isChangingConfigurations() || Handlers.isWith(activity);
        if (activity.isFinishing() || !waits) {
            open.end(activity, ENDED);
        } else {
            open.asker = null;
        }
    }

    private static Permissions open() {
        return current != null && current.asking != 0 ? current : null;
    }

    private void end(Activity activity, int kind) {
        int number = asking;
        asking = 0;
        asker = null;
        send(activity, number, kind, wanted);
    }

    private void send(Activity activity, int number, int kind, String names) {
        byte[] text = names.getBytes(StandardCharsets.UTF_8);
        int facts = facts(activity, split(names), number != 0 && kind == LOOKED);
        ByteBuffer message = ByteBuffer.allocate(6 + text.length);
        message.putInt(number).put((byte) kind).put((byte) facts).put(text);
        app.event(message.array());
    }

    private static String[] split(String names) {
        return names.split("\0", -1);
    }

    /** Android ignores a request for the exact place alone. */
    private static String[] together(String names) {
        return names.equals(Manifest.permission.ACCESS_FINE_LOCATION)
                ? new String[] {names, Manifest.permission.ACCESS_COARSE_LOCATION}
                : split(names);
    }

    /**
     * Collects what Android knows. The first of the names has to be in the manifest, and one that is
     * granted is enough.
     */
    private static int facts(Activity activity, String[] names, boolean asks) {
        String name = names[0];
        PackageManager packages = activity.getPackageManager();
        if (!declares(activity, name)) {
            lacks(activity, name, asks);
            return 0;
        }
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU
                && name.equals(Manifest.permission.POST_NOTIFICATIONS)) {
            NotificationManager notes = activity.getSystemService(NotificationManager.class);
            return DECLARED | (notes.areNotificationsEnabled() ? GRANTED : SETTINGS);
        }
        int facts = DECLARED;
        for (String each : names) {
            if (activity.checkSelfPermission(each) == PackageManager.PERMISSION_GRANTED) {
                facts |= GRANTED;
            }
        }
        if (packages.isPermissionRevokedByPolicy(name, activity.getPackageName())) {
            facts |= POLICY;
        }
        if (activity.shouldShowRequestPermissionRationale(name)) {
            facts |= EXPLAIN;
        }
        if (noted(activity, name, facts)) {
            facts |= NOTED;
        }
        return Build.VERSION.SDK_INT < Build.VERSION_CODES.R ? facts | STAYS : facts;
    }

    /**
     * Returns whether the person has refused a permission since the app had it last, and keeps that
     * for the next start. Android tells it only until the denial that is the last one. A note that
     * cannot be written or read counts as none.
     */
    private static boolean noted(Activity activity, String name, int facts) {
        File note = new File(activity.getNoBackupFilesDir(), NOTE + name);
        if ((facts & GRANTED) != 0) {
            note.delete();
        } else if ((facts & EXPLAIN) != 0) {
            try {
                note.createNewFile();
            } catch (IOException | SecurityException error) {
                return false;
            }
        }
        return note.exists();
    }

    /** Returns whether the manifest has a permission. */
    static boolean declares(Context context, String name) {
        try {
            String[] all =
                    context.getPackageManager()
                            .getPackageInfo(
                                    context.getPackageName(), PackageManager.GET_PERMISSIONS)
                            .requestedPermissions;
            return all != null && Arrays.asList(all).contains(name);
        } catch (PackageManager.NameNotFoundException error) {
            throw new IllegalStateException(error);
        }
    }

    /** Says what the app lacks. A debug build says it again at each request. */
    private static void lacks(Activity activity, String name, boolean asks) {
        String mistake =
                "the app cannot ask for "
                        + name
                        + ", because its manifest lacks it. Its Cargo.toml needs, below"
                        + " [package.metadata.smudge.android], the line permissions = [\""
                        + name
                        + "\"]";
        int flags = activity.getApplicationInfo().flags;
        if (asks && (flags & ApplicationInfo.FLAG_DEBUGGABLE) != 0) {
            Log.e("smudge", mistake);
        } else {
            Handlers.say(mistake);
        }
    }
}

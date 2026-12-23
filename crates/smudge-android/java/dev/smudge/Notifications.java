package dev.smudge;

import android.app.Activity;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.content.Context;
import android.content.Intent;
import android.content.pm.ApplicationInfo;
import android.content.pm.PackageManager;
import android.os.Bundle;
import android.util.Log;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.time.LocalTime;
import java.util.ArrayDeque;
import java.util.Arrays;

/**
 * Posts the notifications of the app and hears of the taps on them. It is public only so that the
 * bridge can create it.
 */
public final class Notifications implements SmudgeHandler {
    static final int POSTED = 0;
    static final int NOT_ALLOWED = 1;
    static final int CHANNEL_OFF = 2;
    static final int UNKNOWN_CHANNEL = 3;
    static final int UNDECLARED = 4;

    /** The action of the intent that a tap sends. Its identifier is the one of the notification. */
    private static final String TAPPED = "dev.smudge.notification.TAPPED";

    /** The entry of the manifest that names the icon. */
    private static final String ICON = "dev.smudge.notification_icon";

    /** The channel of notifications that name none. */
    private static final String OWN_CHANNEL = "dev.smudge.notifications";

    private static final int[] IMPORTANCES = {
        NotificationManager.IMPORTANCE_LOW,
        NotificationManager.IMPORTANCE_DEFAULT,
        NotificationManager.IMPORTANCE_HIGH
    };

    /** The taps that came before the app that runs had this. */
    private static final ArrayDeque<String> TAPS = new ArrayDeque<>();

    /** The sender of the app that runs, while it has an activity. */
    private static SmudgeSender app;

    @Override
    public void onCreate(Activity activity, SmudgeSender sender) {
        app = sender;
        while (!TAPS.isEmpty()) {
            tell(TAPS.remove());
        }
    }

    @Override
    public void onDestroy(Activity activity) {
        app = null;
    }

    @Override
    public void onCall(Activity activity, String method, byte[] message, SmudgeReply reply) {
        ByteBuffer rest = ByteBuffer.wrap(message);
        Context context = activity.getApplicationContext();
        int answer = POSTED;
        switch (method) {
            case "channels":
                while (rest.hasRemaining()) {
                    int importance = IMPORTANCES[rest.get()];
                    String channel = text(rest);
                    String name = text(rest);
                    if (channel.isEmpty() || name.isEmpty()) {
                        Log.e("smudge", "the channel '" + channel + "' needs an id and a name");
                        continue;
                    }
                    manager(context)
                            .createNotificationChannel(
                                    new NotificationChannel(channel, name, importance));
                }
                break;
            case "send":
                Note sent = Note.read(rest);
                answer = obstacle(context, sent);
                if (answer == POSTED) {
                    post(context, sent);
                }
                break;
            case "schedule":
                LocalTime time = LocalTime.of(rest.get(), rest.get());
                byte[] said = Arrays.copyOfRange(message, rest.position(), message.length);
                Note note = Note.read(rest);
                answer = Reminders.isDeclared(context) ? obstacle(context, note) : UNDECLARED;
                if (answer != UNDECLARED
                        && answer != UNKNOWN_CHANNEL
                        && !Reminders.schedule(context, said, time)) {
                    reply.failed("the phone could not store the schedule");
                    return;
                }
                break;
            case "cancel":
                String id = new String(message, StandardCharsets.UTF_8);
                Reminders.cancel(context, id);
                manager(context).cancel(id, 0);
                break;
            default:
                break;
        }
        reply.ok(new byte[] {(byte) answer});
    }

    /**
     * Notes the tap that opened an activity, if it was one. The list of recent apps opens an
     * activity again with the intent of an old tap.
     */
    static void opened(Intent intent) {
        if (intent == null
                || !TAPPED.equals(intent.getAction())
                || (intent.getFlags() & Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY) != 0) {
            return;
        }
        String id = intent.getIdentifier();
        if (id == null) {
            return;
        }
        if (app == null) {
            TAPS.add(id);
        } else {
            tell(id);
        }
    }

    private static void tell(String id) {
        app.event(id.getBytes(StandardCharsets.UTF_8));
    }

    /** Returns why the person would not see a notification, or {@link #POSTED}. */
    static int obstacle(Context context, Note note) {
        if (!Permissions.declares(context, android.Manifest.permission.POST_NOTIFICATIONS)) {
            return UNDECLARED;
        }
        NotificationManager manager = manager(context);
        if (note.channel != null && manager.getNotificationChannel(note.channel) == null) {
            return UNKNOWN_CHANNEL;
        }
        if (!manager.areNotificationsEnabled()) {
            return NOT_ALLOWED;
        }
        NotificationChannel channel = manager.getNotificationChannel(channel(context, note));
        return channel.getImportance() == NotificationManager.IMPORTANCE_NONE
                ? CHANNEL_OFF
                : POSTED;
    }

    /** Returns the channel of a notification, which exists then if the app declared it. */
    private static String channel(Context context, Note note) {
        if (note.channel != null) {
            return note.channel;
        }
        CharSequence name = context.getApplicationInfo().loadLabel(context.getPackageManager());
        manager(context)
                .createNotificationChannel(
                        new NotificationChannel(
                                OWN_CHANNEL, name, NotificationManager.IMPORTANCE_DEFAULT));
        return OWN_CHANNEL;
    }

    /** Posts a notification, in the place of one with the same id. */
    static void post(Context context, Note note) {
        Intent open =
                new Intent(TAPPED)
                        .setClass(context, SmudgeActivity.class)
                        .setIdentifier(note.id)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TOP);
        PendingIntent tap =
                PendingIntent.getActivity(context, 0, open, PendingIntent.FLAG_IMMUTABLE);
        android.app.Notification.Builder built =
                new android.app.Notification.Builder(context, channel(context, note))
                        .setSmallIcon(icon(context))
                        .setContentTitle(note.title)
                        .setContentIntent(tap)
                        .setAutoCancel(true);
        if (!note.body.isEmpty()) {
            built.setContentText(note.body)
                    .setStyle(new android.app.Notification.BigTextStyle().bigText(note.body));
        }
        manager(context).notify(note.id, 0, built.build());
    }

    /** Returns the icon that the manifest names, or the one of the app, or one of Android. */
    private static int icon(Context context) {
        try {
            ApplicationInfo info =
                    context.getPackageManager()
                            .getApplicationInfo(
                                    context.getPackageName(), PackageManager.GET_META_DATA);
            Bundle named = info.metaData;
            int icon = named == null ? 0 : named.getInt(ICON);
            icon = icon == 0 ? info.icon : icon;
            return icon == 0 ? android.R.drawable.ic_popup_reminder : icon;
        } catch (PackageManager.NameNotFoundException error) {
            throw new IllegalStateException(error);
        }
    }

    private static NotificationManager manager(Context context) {
        return context.getSystemService(NotificationManager.class);
    }

    private static String text(ByteBuffer message) {
        byte[] text = new byte[message.getInt()];
        message.get(text);
        return new String(text, StandardCharsets.UTF_8);
    }

    /** What a notification says. */
    static final class Note {
        final String id;

        /** The channel that the app chose, or null. */
        final String channel;

        final String title;
        final String body;

        Note(String id, String channel, String title, String body) {
            this.id = id;
            this.channel = channel;
            this.title = title;
            this.body = body;
        }

        static Note read(ByteBuffer message) {
            boolean named = message.get() != 0;
            String id = text(message);
            String channel = text(message);
            return new Note(id, named ? channel : null, text(message), text(message));
        }
    }
}

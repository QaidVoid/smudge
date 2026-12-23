package dev.smudge;

import android.app.AlarmManager;
import android.app.PendingIntent;
import android.content.BroadcastReceiver;
import android.content.ComponentName;
import android.content.Context;
import android.content.Intent;
import android.content.SharedPreferences;
import android.content.pm.PackageManager;
import android.os.Build;
import java.nio.ByteBuffer;
import java.time.Instant;
import java.time.LocalDate;
import java.time.LocalTime;
import java.time.ZoneId;
import java.util.ArrayList;
import java.util.Base64;
import java.util.List;

/**
 * Posts the scheduled notifications. Android calls it for the one alarm that the app has, and when
 * it has lost that alarm or when the clock has changed. This runs without the native library, and
 * the manifest enables it only while there is a schedule.
 */
public final class Reminders extends BroadcastReceiver {
    /** Holds each schedule under the id of its notification. */
    private static final String STORE = "dev.smudge.reminders";

    @Override
    public void onReceive(Context context, Intent intent) {
        settle(context, Instant.now(), ZoneId.systemDefault());
    }

    /** Returns whether the manifest has this receiver. */
    static boolean isDeclared(Context context) {
        try {
            context.getPackageManager()
                    .getReceiverInfo(
                            new ComponentName(context, Reminders.class),
                            PackageManager.MATCH_DISABLED_COMPONENTS);
            return true;
        } catch (PackageManager.NameNotFoundException error) {
            return false;
        }
    }

    /**
     * Schedules the notification that {@code said} describes, in the place of the one with its id.
     * Returns whether the phone could store it. If not, the one before it goes on.
     */
    static boolean schedule(Context context, byte[] said, LocalTime time) {
        Instant now = Instant.now();
        ZoneId zone = ZoneId.systemDefault();
        String id = Notifications.Note.read(ByteBuffer.wrap(said)).id;
        String before = store(context).getString(id, null);
        Reminder old = Reminder.read(before);
        Daily daily =
                old != null && old.daily.time.equals(time)
                        ? old.daily
                        : Daily.after(now, zone, time);
        String wanted = new Reminder(said, daily).write();
        if (!store(context).edit().putString(id, wanted).commit()) {
            store(context).edit().putString(id, before).commit();
            return false;
        }
        settle(context, now, zone);
        return true;
    }

    static void cancel(Context context, String id) {
        if (store(context).contains(id)) {
            store(context).edit().remove(id).commit();
            if (isDeclared(context)) {
                settle(context, Instant.now(), ZoneId.systemDefault());
            }
        }
    }

    /** Goes on with what an earlier process scheduled, which a forced stop can have ended. */
    static void started(Context context) {
        if (!store(context).getAll().isEmpty() && isDeclared(context)) {
            settle(context, Instant.now(), ZoneId.systemDefault());
        }
    }

    /**
     * Posts what is due and sets the alarm for what comes next. The alarm is first, so an end of
     * the process in between costs this day and none after it. The days are stored before anything
     * is posted, and nothing is posted without that, because the next start would post it again.
     */
    static void settle(Context context, Instant now, ZoneId zone) {
        SharedPreferences store = store(context);
        SharedPreferences.Editor edit = store.edit();
        List<Notifications.Note> due = new ArrayList<>();
        Instant next = null;
        for (String id : store.getAll().keySet()) {
            Reminder reminder = Reminder.read(store.getString(id, null));
            if (reminder == null) {
                edit.remove(id);
                continue;
            }
            if (reminder.daily.isDue(now, zone)) {
                due.add(reminder.note);
            }
            edit.putString(id, reminder.write());
            Instant time = reminder.daily.next(now, zone);
            next = next == null || time.isBefore(next) ? time : next;
        }
        wake(context, next);
        if (!edit.commit()) {
            return;
        }
        for (Notifications.Note note : due) {
            if (Notifications.obstacle(context, note) == Notifications.POSTED) {
                Notifications.post(context, note);
            }
        }
    }

    /**
     * Sets the one alarm to {@code next}, or takes it away when that is null. Before version 12
     * Android holds back an alarm that is not exact for three quarters of the time until then, and
     * an exact one needs no permission there.
     */
    private static void wake(Context context, Instant next) {
        AlarmManager alarms = context.getSystemService(AlarmManager.class);
        PendingIntent alarm =
                PendingIntent.getBroadcast(
                        context,
                        0,
                        new Intent(context, Reminders.class),
                        PendingIntent.FLAG_IMMUTABLE);
        if (next == null) {
            alarms.cancel(alarm);
        } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, next.toEpochMilli(), alarm);
        } else {
            alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, next.toEpochMilli(), alarm);
        }
        if (isEnabled(context) != (next != null)) {
            context.getPackageManager()
                    .setComponentEnabledSetting(
                            new ComponentName(context, Reminders.class),
                            next == null
                                    ? PackageManager.COMPONENT_ENABLED_STATE_DEFAULT
                                    : PackageManager.COMPONENT_ENABLED_STATE_ENABLED,
                            PackageManager.DONT_KILL_APP);
        }
    }

    private static boolean isEnabled(Context context) {
        return context.getPackageManager()
                        .getComponentEnabledSetting(new ComponentName(context, Reminders.class))
                == PackageManager.COMPONENT_ENABLED_STATE_ENABLED;
    }

    private static SharedPreferences store(Context context) {
        return context.getSharedPreferences(STORE, Context.MODE_PRIVATE);
    }

    /** A notification and its time. */
    private static final class Reminder {
        final byte[] said;
        final Notifications.Note note;
        final Daily daily;

        Reminder(byte[] said, Daily daily) {
            this.said = said;
            this.note = Notifications.Note.read(ByteBuffer.wrap(said));
            this.daily = daily;
        }

        /** Returns the schedule that {@link #write} stored, or null when there is none. */
        static Reminder read(String stored) {
            if (stored == null) {
                return null;
            }
            try {
                String[] parts = stored.split(" ");
                LocalDate settled = LocalDate.parse(parts[1]);
                LocalDate posted = LocalDate.parse(parts[2]);
                return new Reminder(
                        Base64.getDecoder().decode(parts[3]),
                        new Daily(LocalTime.parse(parts[0]), settled, posted));
            } catch (RuntimeException error) {
                return null;
            }
        }

        String write() {
            String said = Base64.getEncoder().encodeToString(this.said);
            return daily.time + " " + daily.settled + " " + daily.posted + " " + said;
        }
    }
}

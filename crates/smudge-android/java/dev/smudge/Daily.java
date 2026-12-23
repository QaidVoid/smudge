package dev.smudge;

import java.time.Duration;
import java.time.Instant;
import java.time.LocalDate;
import java.time.LocalDateTime;
import java.time.LocalTime;
import java.time.ZoneId;
import java.time.zone.ZoneOffsetTransition;

/**
 * A time of the day, the last day that is settled, and the day of the last notification. A day is
 * settled when its notification was posted, and when it is too late for it.
 */
final class Daily {
    /** How late a notification may come, whatever held it up. */
    static final Duration LATEST = Duration.ofHours(3);

    final LocalTime time;

    /** The last settled day, as the person's calendar had it. */
    LocalDate settled;

    /** The day of the last notification, which a clock that jumps back and on again meets twice. */
    LocalDate posted;

    Daily(LocalTime time, LocalDate settled, LocalDate posted) {
        this.time = time;
        this.settled = settled;
        this.posted = posted;
    }

    /** Begins with the next such time after {@code now}. */
    static Daily after(Instant now, ZoneId zone, LocalTime time) {
        Daily daily = new Daily(time, LocalDate.MIN, LocalDate.MIN);
        daily.settled = daily.last(now, zone);
        return daily;
    }

    /** Settles the days up to {@code now}, and returns whether to post a notification. */
    boolean isDue(Instant now, ZoneId zone) {
        LocalDate last = last(now, zone);
        if (settled.isAfter(now.atZone(zone).toLocalDate().plusDays(1))) {
            settled = last;
        }
        if (!last.isAfter(settled)) {
            return false;
        }
        settled = last;
        if (last.equals(posted) || Duration.between(on(last, zone), now).compareTo(LATEST) > 0) {
            return false;
        }
        posted = last;
        return true;
    }

    /** Returns the time of the first day after {@code now} that is not settled. */
    Instant next(Instant now, ZoneId zone) {
        LocalDate day = settled.plusDays(1);
        LocalDate yesterday = now.atZone(zone).toLocalDate().minusDays(1);
        if (day.isBefore(yesterday)) {
            day = yesterday;
        }
        while (true) {
            Instant at = on(day, zone);
            if (at != null && at.isAfter(now)) {
                return at;
            }
            day = day.plusDays(1);
        }
    }

    /** Returns the last day whose time has come. */
    private LocalDate last(Instant now, ZoneId zone) {
        LocalDate day = now.atZone(zone).toLocalDate();
        while (true) {
            Instant at = on(day, zone);
            if (at != null && !at.isAfter(now)) {
                return day;
            }
            day = day.minusDays(1);
        }
    }

    /**
     * Returns when the time comes on a day. That is the first of two, the moment the clock goes on
     * when it leaves the time out, and null when it leaves out the rest of the day.
     */
    private Instant on(LocalDate day, ZoneId zone) {
        LocalDateTime local = day.atTime(time);
        ZoneOffsetTransition change = zone.getRules().getTransition(local);
        if (change == null || change.isOverlap()) {
            return local.atZone(zone).toInstant();
        }
        return change.getDateTimeAfter().toLocalDate().equals(day) ? change.getInstant() : null;
    }
}

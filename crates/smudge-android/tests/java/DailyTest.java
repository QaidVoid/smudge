package dev.smudge;

import java.time.Duration;
import java.time.Instant;
import java.time.LocalDate;
import java.time.LocalDateTime;
import java.time.LocalTime;
import java.time.ZoneId;
import java.util.ArrayList;
import java.util.List;

/** Runs {@link Daily} with a clock and an alarm of its own. */
final class DailyTest {
    private static final ZoneId BERLIN = ZoneId.of("Europe/Berlin");
    private static final ZoneId NEW_YORK = ZoneId.of("America/New_York");
    private static final ZoneId TOKYO = ZoneId.of("Asia/Tokyo");

    /** A phone with one schedule. */
    private static final class Phone {
        Instant now;
        ZoneId zone;
        Daily daily;
        Instant alarm;

        /** The local time of each notification. */
        final List<String> posted = new ArrayList<>();

        Phone(ZoneId zone, String now, String time) {
            this.zone = zone;
            this.now = LocalDateTime.parse(now).atZone(zone).toInstant();
            daily = Daily.after(this.now, zone, LocalTime.parse(time));
            settle();
        }

        void settle() {
            if (daily.isDue(now, zone)) {
                posted.add(now.atZone(zone).toLocalDateTime().toString());
            }
            alarm = daily.next(now, zone);
            check(alarm.isAfter(now), "the alarm lies ahead", alarm);
        }

        /** Lets the clock run to a local time, with each alarm late by {@code late}. */
        void until(String local, Duration late) {
            Instant end = LocalDateTime.parse(local).atZone(zone).toInstant();
            while (!alarm.plus(late).isAfter(end)) {
                now = alarm.plus(late);
                settle();
            }
            now = end;
        }

        void until(String local) {
            until(local, Duration.ZERO);
        }

        /** Changes the clock or the zone, which Android tells the app. */
        void sets(ZoneId zone, String local) {
            this.zone = zone;
            now = LocalDateTime.parse(local).atZone(zone).toInstant();
            settle();
        }

        void travels(ZoneId zone) {
            this.zone = zone;
            settle();
        }
    }

    /** Runs every check of the calendar and prints {@code DAYS_OK}. */
    public static void main(String[] arguments) {
        aYearHasOneEachDay();
        aTimeThatIsLeftOutComesWhenTheClockGoesOn();
        aTimeThatComesTwiceCountsOnce();
        aJourneyKeepsTheLocalTime();
        aLateOneComesWithinThreeHours();
        aClockThatIsSetBackRepeatsNothing();
        aClockThatWasFarAheadStopsNothing();
        aClockThatJumpsBackAndOnAgainRepeatsNothing();
        aClockThatWasAMonthAheadSilencesNothing();
        aNewScheduleBeginsWithTheNextTime();
        System.out.println("DAYS_OK");
    }

    private static void aYearHasOneEachDay() {
        for (String zone :
                new String[] {
                    "Europe/Berlin", "America/New_York", "Australia/Lord_Howe", "Asia/Kathmandu"
                }) {
            for (String time : new String[] {"00:00", "02:15", "09:00", "23:59"}) {
                Phone phone = new Phone(ZoneId.of(zone), "2026-12-31T23:59:30", time);
                phone.until("2027-12-31T23:59:30");
                LocalDate day = LocalDate.of(2027, 1, 1);
                check(phone.posted.size() == 365, zone + " " + time, phone.posted.size());
                for (String posted : phone.posted) {
                    LocalDateTime at = LocalDateTime.parse(posted);
                    check(at.toLocalDate().equals(day), "one on " + day, posted);
                    boolean moved = !at.toLocalTime().equals(LocalTime.parse(time));
                    check(!moved || time.equals("02:15"), "at " + time, posted);
                    day = day.plusDays(1);
                }
            }
        }
    }

    private static void aTimeThatIsLeftOutComesWhenTheClockGoesOn() {
        Phone phone = new Phone(BERLIN, "2027-03-27T12:00", "02:30");
        phone.until("2027-03-29T12:00");
        same(phone.posted, "2027-03-28T03:00", "2027-03-29T02:30");
        phone = new Phone(BERLIN, "2027-03-27T12:00", "09:00");
        Instant before = phone.now;
        phone.until("2027-03-28T09:00");
        same(phone.posted, "2027-03-28T09:00");
        check(Duration.between(before, phone.now).toHours() == 20, "a day of 23 hours", phone.now);
    }

    private static void aTimeThatComesTwiceCountsOnce() {
        Phone phone = new Phone(BERLIN, "2027-10-30T12:00", "02:30");
        Instant first = Instant.parse("2027-10-31T00:30:00Z");
        check(phone.alarm.equals(first), "the first of the two", phone.alarm);
        phone.until("2027-11-01T12:00");
        same(phone.posted, "2027-10-31T02:30", "2027-11-01T02:30");
        phone = new Phone(BERLIN, "2027-10-30T12:00", "09:00");
        Instant before = phone.now;
        phone.until("2027-10-31T09:00");
        same(phone.posted, "2027-10-31T09:00");
        check(Duration.between(before, phone.now).toHours() == 22, "a day of 25 hours", phone.now);
    }

    private static void aJourneyKeepsTheLocalTime() {
        Phone west = new Phone(BERLIN, "2027-05-01T12:00", "09:00");
        west.until("2027-05-02T11:00");
        west.travels(NEW_YORK);
        west.until("2027-05-04T12:00");
        same(west.posted, "2027-05-02T09:00", "2027-05-03T09:00", "2027-05-04T09:00");
        Phone east = new Phone(BERLIN, "2027-05-01T12:00", "20:00");
        east.until("2027-05-01T21:00");
        east.travels(TOKYO);
        east.until("2027-05-03T12:00");
        same(east.posted, "2027-05-01T20:00", "2027-05-02T20:00");
        Phone month = new Phone(BERLIN, "2027-03-10T12:00", "09:00");
        month.until("2027-03-20T12:00");
        month.travels(NEW_YORK);
        month.until("2027-04-09T12:00");
        check(month.posted.size() == 30, "one on each of thirty days", month.posted);
        for (String posted : month.posted) {
            check(posted.endsWith("T09:00"), "at nine where the person is", posted);
        }
    }

    private static void aLateOneComesWithinThreeHours() {
        for (int minutes : new int[] {1, 59, 179, 180}) {
            Phone phone = new Phone(BERLIN, "2027-05-01T12:00", "23:00");
            phone.until("2027-05-04T12:00", Duration.ofMinutes(minutes));
            check(phone.posted.size() == 3, "late by " + minutes, phone.posted);
        }
        Phone phone = new Phone(BERLIN, "2027-05-01T12:00", "23:00");
        phone.until("2027-05-04T12:00", Duration.ofMinutes(181));
        same(phone.posted);
        phone.until("2027-05-04T23:30");
        same(phone.posted, "2027-05-04T23:00");
    }

    private static void aClockThatIsSetBackRepeatsNothing() {
        Phone phone = new Phone(BERLIN, "2027-05-01T12:00", "09:00");
        phone.until("2027-05-02T09:30");
        phone.sets(BERLIN, "2027-05-02T08:00");
        phone.until("2027-05-02T23:00");
        phone.sets(BERLIN, "2027-05-01T23:00");
        phone.until("2027-05-03T10:00");
        same(phone.posted, "2027-05-02T09:00", "2027-05-03T09:00");
    }

    private static void aClockThatWasFarAheadStopsNothing() {
        Phone phone = new Phone(BERLIN, "2027-05-01T12:00", "09:00");
        phone.sets(BERLIN, "2031-01-01T09:00");
        phone.sets(BERLIN, "2027-05-01T13:00");
        phone.until("2027-05-02T10:00");
        same(phone.posted, "2031-01-01T09:00", "2027-05-02T09:00");
    }

    private static void aClockThatJumpsBackAndOnAgainRepeatsNothing() {
        for (String back :
                new String[] {"2027-05-01T09:31", "2027-04-30T09:31", "2026-01-01T00:00"}) {
            Phone phone = new Phone(BERLIN, "2027-05-01T12:00", "09:00");
            phone.until("2027-05-02T09:30");
            phone.sets(BERLIN, back);
            phone.sets(BERLIN, "2027-05-02T09:32");
            phone.until("2027-05-03T12:00");
            same(phone.posted, "2027-05-02T09:00", "2027-05-03T09:00");
        }
    }

    private static void aClockThatWasAMonthAheadSilencesNothing() {
        Phone phone = new Phone(BERLIN, "2027-05-01T12:00", "09:00");
        phone.sets(BERLIN, "2027-06-02T09:00");
        phone.sets(BERLIN, "2027-05-01T13:00");
        phone.until("2027-06-03T12:00");
        check(phone.posted.size() == 34, "each day of the month, and one ahead", phone.posted);
    }

    private static void aNewScheduleBeginsWithTheNextTime() {
        Phone late = new Phone(BERLIN, "2027-05-01T10:00", "09:00");
        same(late.posted);
        late.until("2027-05-02T10:00");
        same(late.posted, "2027-05-02T09:00");
        Phone today = new Phone(BERLIN, "2027-05-01T10:00", "20:00");
        today.until("2027-05-01T23:00");
        same(today.posted, "2027-05-01T20:00");
    }

    private static void same(List<String> posted, String... wanted) {
        check(posted.equals(List.of(wanted)), "posted " + List.of(wanted), posted);
    }

    private static void check(boolean holds, String what, Object found) {
        if (!holds) {
            throw new AssertionError(what + ", but found " + found);
        }
    }
}

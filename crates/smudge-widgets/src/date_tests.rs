use super::*;

fn date(year: i32, month: u32, day: u32) -> Date {
    Date::new(year, month, day).expect("a date")
}

#[test]
fn every_day_goes_to_its_number_and_back_in_order() {
    let first = date(1, 1, 1);
    assert_eq!(first.add_days(-1), None);
    let (mut now, mut weekday) = (first, first.weekday() as i64);
    assert_eq!(first.weekday(), Weekday::Monday);
    while let Some(next) = now.add_days(1) {
        assert!(next > now);
        assert_eq!(next.unix_days(), now.unix_days() + 1);
        weekday = (weekday + 1) % 7;
        assert_eq!(next.weekday() as i64, weekday);
        now = next;
    }
    assert_eq!(now, date(9999, 12, 31));
    assert_eq!(date(1970, 1, 1).unix_days(), 0);
    assert_eq!(date(2000, 3, 1).unix_days(), 11_017);
    assert_eq!(Date::from_unix_days(i64::MAX), None);
}

#[test]
fn months_keep_the_day_where_they_have_it() {
    assert_eq!(date(2024, 1, 31).add_months(1), Some(date(2024, 2, 29)));
    assert_eq!(date(2026, 12, 9).add_months(1), Some(date(2027, 1, 9)));
    assert_eq!(date(2026, 1, 9).add_months(-13), Some(date(2024, 12, 9)));
    assert_eq!(date(9999, 12, 1).add_months(1), None);
    assert_eq!(date(1, 1, 1).add_months(-1), None);
    assert_eq!(date(1, 1, 1).add_months(i32::MAX), None);
}

#[test]
fn a_typed_date_is_read_in_the_order_it_is_written() {
    let mut locale = CalendarLocale::default();
    let day = date(2026, 3, 9);
    for (pattern, written) in [
        ("{yyyy}-{mm}-{dd}", "2026-03-09"),
        ("{dd}.{mm}.{yyyy}", "09.03.2026"),
        ("{mm}/{dd}/{yyyy}", "03/09/2026"),
    ] {
        locale.short_date = pattern.into();
        assert_eq!(locale.write(pattern, day), written);
        assert_eq!(locale.read_date(written), Some(day));
        assert_eq!(locale.read_date("2026-3-9"), Some(day), "a year first");
    }
    assert_eq!(locale.read_date("3 9 2026"), Some(day));
    for wrong in ["", "3/9", "3/9/26", "13/1/2026", "1/2/3/2026", "x"] {
        assert_eq!(locale.read_date(wrong), None, "{wrong}");
    }
}

#[test]
fn a_typed_time_is_read_with_either_clock() {
    let mut locale = CalendarLocale::default();
    let time = |hour, minute| Time::new(hour, minute);
    for (text, wanted) in [
        ("9", time(9, 0)),
        ("0930", time(9, 30)),
        ("930", time(9, 30)),
        ("21.05", time(21, 5)),
        ("9:30 pm", time(21, 30)),
        ("12a", time(0, 0)),
        ("12 PM", time(12, 0)),
        ("13 pm", None),
        ("24:00", None),
        ("9:60", None),
        ("", None),
    ] {
        assert_eq!(locale.read_time(text), wanted, "{text}");
    }
    locale.hour_cycle = HourCycle::Hours12;
    locale.am = "π.μ.".into();
    locale.pm = "μ.μ.".into();
    for hour in 0..24 {
        let time = Time::new(hour, 5).expect("a time");
        assert_eq!(locale.read_time(&locale.write_time(time)), Some(time));
    }
    assert_eq!(
        locale.write_time(Time::new(0, 5).expect("a time")),
        "12:05 π.μ."
    );
}

#[test]
fn dates_and_times_in_other_digits_are_written_and_read() {
    let mut locale = CalendarLocale {
        zero: '\u{660}',
        short_date: "{dd}/{mm}/{yyyy}".into(),
        ..CalendarLocale::default()
    };
    let day = date(2026, 3, 9);
    assert_eq!(locale.write(&locale.short_date, day), "٠٩/٠٣/٢٠٢٦");
    assert_eq!(locale.read_date("٠٩/٠٣/٢٠٢٦"), Some(day));
    assert_eq!(locale.read_date("9/3/2026"), Some(day));
    let time = Time::new(15, 5).expect("a time");
    assert_eq!(locale.write_time(time), "١٥:٠٥");
    assert_eq!(locale.read_time("١٥:٠٥"), Some(time));
    locale.zero = '\u{10ffff}';
    assert_eq!(locale.write_time(time).chars().count(), 5);
}

#[test]
fn a_month_beside_a_day_can_have_another_name() {
    let mut locale = CalendarLocale::default();
    let mut months = locale.months.clone();
    months[2] = "Marta".into();
    locale.months_in_date = Some(months);
    let day = date(2026, 3, 9);
    assert_eq!(locale.write("{day} {month}", day), "9 Marta");
    assert_eq!(locale.write("{month} {year}", day), "March 2026");
}

#[test]
fn a_time_is_written_by_its_pattern() {
    let locale = CalendarLocale {
        hour_cycle: HourCycle::Hours12,
        time: Some("{half} {hour}.{mm}".into()),
        ..CalendarLocale::default()
    };
    let time = Time::new(15, 5).expect("a time");
    assert_eq!(locale.write_time(time), "PM 3.05");
}

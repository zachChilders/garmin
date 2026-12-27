//! Calendar and time-of-day math for the watch face (P4-8).
//!
//! UNVERIFIED ON HARDWARE. This is pure arithmetic on a Unix-seconds count. It does
//! not read the RTC. The RTC epoch and the time-zone offset are not known for this
//! watch: they come from the caller (see `app::Rtc`) and from settings, not from here.

/// Seconds in one civil day.
pub const SECS_PER_DAY: i64 = 86_400;

/// Hour, minute and second within one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeOfDay {
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// Proleptic Gregorian calendar date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Date {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

/// Day of the week. Sunday is 0, as in C `tm_wday`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weekday {
    Sunday = 0,
    Monday = 1,
    Tuesday = 2,
    Wednesday = 3,
    Thursday = 4,
    Friday = 5,
    Saturday = 6,
}

/// Local date, time and weekday for one instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub date: Date,
    pub time: TimeOfDay,
    pub weekday: Weekday,
}

/// Splits a Unix-seconds count, shifted by `offset_s`, into local date, time and weekday.
///
/// Any `i64` is accepted. Instants before 1970 are correct (Euclidean division). The
/// shift saturates rather than overflowing. Returns `None` when the year does not fit
/// in `i32`, which only happens for values far outside any real clock.
pub fn split(unix_s: i64, offset_s: i32) -> Option<Local> {
    let local = unix_s.saturating_add(i64::from(offset_s));
    let days = local.div_euclid(SECS_PER_DAY);
    let secs = local.rem_euclid(SECS_PER_DAY);
    let date = civil_from_days(days)?;
    let time = TimeOfDay {
        hour: (secs / 3600) as u8,
        minute: ((secs % 3600) / 60) as u8,
        second: (secs % 60) as u8,
    };
    Some(Local {
        date,
        time,
        weekday: weekday_from_days(days),
    })
}

/// Date for a day count from 1970-01-01. Howard Hinnant's `civil_from_days`.
/// Returns `None` if the year does not fit in `i32`.
pub fn civil_from_days(days: i64) -> Option<Date> {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    // The year is checked while it is still 64-bit, so nothing is truncated.
    Some(Date {
        year: i32::try_from(year).ok()?,
        month: month as u8,
        day: day as u8,
    })
}

/// Weekday for a day count from 1970-01-01, which was a Thursday.
pub fn weekday_from_days(days: i64) -> Weekday {
    match (days + 4).rem_euclid(7) {
        0 => Weekday::Sunday,
        1 => Weekday::Monday,
        2 => Weekday::Tuesday,
        3 => Weekday::Wednesday,
        4 => Weekday::Thursday,
        5 => Weekday::Friday,
        _ => Weekday::Saturday,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn date(year: i32, month: u8, day: u8) -> Date {
        Date { year, month, day }
    }

    // Expected values from Python's datetime (UTC), not from this module.
    #[test]
    fn epoch_is_a_thursday() {
        let l = split(0, 0).unwrap();
        assert_eq!(l.date, date(1970, 1, 1));
        assert_eq!(l.weekday, Weekday::Thursday);
        assert_eq!(
            l.time,
            TimeOfDay {
                hour: 0,
                minute: 0,
                second: 0
            }
        );
    }

    #[test]
    fn leap_day_2000() {
        let l = split(951_782_400, 0).unwrap();
        assert_eq!(l.date, date(2000, 2, 29));
        assert_eq!(l.weekday, Weekday::Tuesday);
        assert_eq!(split(951_868_800, 0).unwrap().date, date(2000, 3, 1));
    }

    #[test]
    fn new_year_2026_is_a_thursday() {
        let l = split(1_767_225_600, 0).unwrap();
        assert_eq!(l.date, date(2026, 1, 1));
        assert_eq!(l.weekday, Weekday::Thursday);
    }

    #[test]
    fn end_of_2026_with_time() {
        let l = split(1_798_729_509, 0).unwrap();
        assert_eq!(l.date, date(2026, 12, 31));
        assert_eq!(l.weekday, Weekday::Thursday);
        assert_eq!(
            l.time,
            TimeOfDay {
                hour: 15,
                minute: 5,
                second: 9
            }
        );
    }

    #[test]
    fn last_second_of_2099() {
        let l = split(4_102_444_799, 0).unwrap();
        assert_eq!(l.date, date(2099, 12, 31));
        assert_eq!(
            l.time,
            TimeOfDay {
                hour: 23,
                minute: 59,
                second: 59
            }
        );
    }

    #[test]
    fn offset_moves_across_midnight() {
        // 1970-01-01 23:00 UTC is 1970-01-02 00:00 at UTC+1.
        let l = split(82_800, 3600).unwrap();
        assert_eq!(l.date, date(1970, 1, 2));
        assert_eq!(l.time.hour, 0);
        assert_eq!(l.weekday, Weekday::Friday);
    }

    #[test]
    fn instants_before_1970_are_handled() {
        // 1969-12-31 23:59:59 UTC.
        let l = split(-1, 0).unwrap();
        assert_eq!(l.date, date(1969, 12, 31));
        assert_eq!(l.weekday, Weekday::Wednesday);
        assert_eq!(
            l.time,
            TimeOfDay {
                hour: 23,
                minute: 59,
                second: 59
            }
        );
    }

    #[test]
    fn the_last_representable_day_in_the_year_9999() {
        // 9999-12-31 23:59:59 UTC.
        let l = split(253_402_300_799, 0).unwrap();
        assert_eq!(l.date, date(9999, 12, 31));
        assert_eq!(l.time.second, 59);
    }

    #[test]
    fn extreme_inputs_do_not_panic() {
        // The shift saturates, and a year that does not fit i32 gives None.
        assert_eq!(split(i64::MAX, 0), None);
        assert_eq!(split(i64::MIN, 0), None);
        assert_eq!(split(i64::MAX, i32::MAX), None);
        assert_eq!(split(i64::MIN, i32::MIN), None);
        assert_eq!(split(i64::MIN, i32::MAX), None);
    }
}

//! Convert stored Unix times to the calendar used for display and grouping.

use jiff::{civil::DateTime, tz::TimeZone, SignedDuration, Timestamp};

pub(crate) fn at_second(seconds: i64, zone: &TimeZone) -> Option<DateTime> {
    at_millis(seconds.checked_mul(1_000)?, zone)
}

pub(crate) fn at_millis(ms: i64, zone: &TimeZone) -> Option<DateTime> {
    if let Ok(instant) = Timestamp::from_millisecond(ms) {
        return Some(zone.to_datetime(instant));
    }

    // Jiff reserves 26 hours at either end of the calendar for UTC offsets.
    // A stored date can still fit in the requested zone (e.g. Dec 31, 9999
    // in UTC). Apply the nearest known offset and check the civil range.
    let edge = ms.clamp(
        Timestamp::MIN.as_millisecond(),
        Timestamp::MAX.as_millisecond(),
    );
    let anchor = Timestamp::from_millisecond(edge).ok()?;
    zone.to_datetime(anchor)
        .checked_add(SignedDuration::from_millis(ms - edge))
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::date;

    #[test]
    fn stored_times_keep_their_units_and_the_last_utc_day() {
        let utc = &TimeZone::UTC;
        assert_eq!(
            at_millis(-1, utc),
            Some(date(1969, 12, 31).at(23, 59, 59, 999_000_000))
        );
        assert_eq!(
            at_second(253_402_300_799, utc),
            Some(date(9999, 12, 31).at(23, 59, 59, 0))
        );
        for invalid in [i64::MIN, i64::MAX] {
            assert_eq!(at_second(invalid, utc), None);
            assert_eq!(at_millis(invalid, utc), None);
        }
    }

    #[test]
    fn the_offset_belongs_to_the_event_even_across_a_half_hour_clock_change() {
        let zone = TimeZone::get("Australia/Lord_Howe").unwrap();
        let before: Timestamp = "2026-10-03T15:29:00Z".parse().unwrap();
        let after: Timestamp = "2026-10-03T15:30:00Z".parse().unwrap();
        let day = date(2026, 10, 4);
        assert_eq!(
            at_second(before.as_second(), &zone),
            Some(day.at(1, 59, 0, 0))
        );
        assert_eq!(
            at_second(after.as_second(), &zone),
            Some(day.at(2, 30, 0, 0))
        );
    }
}

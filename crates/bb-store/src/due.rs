//! When a cleanup is due.

use crate::{Every, Settings};
use jiff::{Timestamp, ToSpan, ZonedDateTime, civil::Weekday, tz::TimeZone};

/// The last moment a cleanup was due, up to now.
pub fn last_due(every: Every, hour: u8, now: u64, zone: &TimeZone) -> Option<u64> {
    due(every, hour, now, zone, false)
}

/// The next moment a cleanup is due, after now.
pub fn next_due(every: Every, hour: u8, now: u64, zone: &TimeZone) -> Option<u64> {
    due(every, hour, now, zone, true)
}

fn due(every: Every, hour: u8, now: u64, zone: &TimeZone, next: bool) -> Option<u64> {
    let now = Timestamp::from_second(i64::try_from(now).ok()?).ok()?;
    let today = now.to_zoned_datetime(zone.clone()).date();
    let is_day = |date: jiff::civil::Date| match every {
        Every::Off => false,
        Every::Day => true,
        Every::Week => date.weekday() == Weekday::Sunday,
        Every::Month => date.weekday() == Weekday::Sunday && date.saturating_add(7.days()).month() != date.month(),
    };
    // The last Sundays of two months are at most five weeks apart.
    (0..=36)
        .filter_map(|days| if next { today.checked_add(days.days()) } else { today.checked_sub(days.days()) }.ok())
        .filter(|date| is_day(*date))
        // An hour that does not exist that day, because the clocks changed, moves to the next one.
        .filter_map(|date| date.at(hour.min(23) as i8, 0, 0, 0).to_zoned_datetime(zone.clone()).ok())
        .map(|z: ZonedDateTime| z.timestamp())
        .find(|t| if next { *t > now } else { *t <= now })
        .and_then(|t| u64::try_from(t.as_second()).ok())
}

/// The next cleanup that will happen, given the one that someone chose to skip.
pub fn next_cleanup(settings: &Settings, skipped: Option<u64>, now: u64, zone: &TimeZone) -> Option<u64> {
    let next = next_due(settings.clean, settings.hour, now, zone)?;
    if skipped == Some(next) { next_due(settings.clean, settings.hour, next, zone) } else { Some(next) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 86_400;

    fn at(text: &str) -> u64 {
        text.parse::<ZonedDateTime>().unwrap().timestamp().as_second() as u64
    }

    #[test]
    fn due_times() {
        let zone = TimeZone::get("America/New_York").unwrap();
        // 2026-12-29 is a Tuesday.
        let now = at("2026-12-29T08:00[America/New_York]");
        for (every, last, next) in [
            (Every::Day, "2026-12-28T09:00[America/New_York]", "2026-12-29T09:00[America/New_York]"),
            (Every::Week, "2026-12-27T09:00[America/New_York]", "2027-01-03T09:00[America/New_York]"),
            (Every::Month, "2026-12-27T09:00[America/New_York]", "2027-01-31T09:00[America/New_York]"),
        ] {
            assert_eq!(last_due(every, 9, now, &zone), Some(at(last)), "{every:?}");
            assert_eq!(next_due(every, 9, now, &zone), Some(at(next)), "{every:?}");
        }
        assert_eq!(last_due(Every::Off, 9, now, &zone), None);
        // On 14 March 2027 there is no 2 o'clock.
        let spring = at("2027-03-14T12:00[America/New_York]");
        assert_eq!(last_due(Every::Day, 2, spring, &zone), Some(at("2027-03-14T03:00[America/New_York]")));
        for day in 0..800 {
            let now = now + day * DAY + 1234;
            for every in [Every::Day, Every::Week, Every::Month] {
                assert!(last_due(every, 2, now, &zone).unwrap() <= now && next_due(every, 2, now, &zone).unwrap() > now);
            }
        }
    }

    #[test]
    fn one_cleanup_can_be_skipped() {
        let zone = TimeZone::get("UTC").unwrap();
        let settings = Settings { clean: Every::Week, hour: 9, ..Settings::default() };
        let now = 1_798_500_000;
        let next = next_cleanup(&settings, None, now, &zone).unwrap();
        assert_eq!(next_cleanup(&settings, Some(next), now, &zone), Some(next + 7 * DAY));
        // One that was skipped long ago says nothing about the next.
        assert_eq!(next_cleanup(&settings, Some(next - 7 * DAY), now, &zone), Some(next));
    }
}

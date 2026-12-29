//! Decides what to do next. It only thinks: everything it knows is passed in, so a test can run it
//! through a whole month in a moment.

use bb_platform::Machine;
use bb_store::{Alert, AlertKind, Every, Settings};
use jiff::{Timestamp, ToSpan, ZonedDateTime, civil::Weekday, tz::TimeZone};

pub const HOUR: u64 = 60 * 60;
pub const DAY: u64 = 24 * HOUR;
const GB: u64 = 1_000_000_000;
/// Nobody has touched the computer for this long, so nobody is waiting for it.
const AWAY: u64 = 5 * 60;
/// Offer to clean when this much has built up.
const BUILT_UP: u64 = 10 * GB;
/// Warn when this much went in an hour.
const DROPPED: u64 = 20 * GB;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Do {
    Scan,
    /// The scheduled cleanup.
    Clean,
    /// Clean the safest things until enough is free.
    MakeRoom,
    /// Delete things whose time on hold is over.
    EndHolds,
    Tell(AlertKind),
}

/// Everything that matters for the decision.
#[derive(Clone, Debug)]
pub struct Known {
    pub now: u64,
    pub free: u64,
    pub total: u64,
    pub machine: Machine,
    pub settings: Settings,
    /// When someone last changed the schedule.
    pub settings_changed: Option<u64>,
    /// When the last scan ended and how long it took, in milliseconds.
    pub scan: Option<(u64, u64)>,
    /// When each of these last finished.
    pub cleaned: Option<u64>,
    /// When each of these was last started, whether or not it worked.
    pub tried_scan: Option<u64>,
    pub tried_clean: Option<u64>,
    pub tried_room: Option<u64>,
    pub tried_holds: Option<u64>,
    pub hold_is_over: bool,
    /// What one click could free, from the last scan.
    pub sure: u64,
    /// The most that was free in the last hour, and since the last warning about low space.
    pub most_in_hour: u64,
    pub most_since_low: u64,
    /// Notifications of the last 90 days, oldest first.
    pub alerts: Vec<Alert>,
}

/// Below this, the disk counts as almost full.
pub fn low_limit(total: u64) -> u64 {
    (total / 10).min(25 * GB)
}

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

impl Known {
    /// Seconds since something. A time in the future means the clock was changed, so it is ignored.
    fn since(&self, time: Option<u64>) -> u64 {
        match time {
            Some(t) if t <= self.now + HOUR => self.now.saturating_sub(t),
            _ => u64::MAX,
        }
    }

    /// Nobody would notice some work now.
    fn quiet(&self) -> bool {
        self.machine.plugged_in && !self.machine.busy && self.machine.idle.is_none_or(|s| s >= AWAY)
    }

    /// Someone is there to read a notification.
    fn someone_is_here(&self) -> bool {
        self.machine.idle.is_none_or(|s| s < AWAY)
    }

    fn is_low(&self) -> bool {
        self.free < low_limit(self.total)
    }
}

pub fn decide(k: &Known, zone: &TimeZone) -> Option<Do> {
    if let Some(kind) = tell(k) {
        return Some(Do::Tell(kind));
    }
    let s = &k.settings;
    if k.hold_is_over && !k.machine.busy && k.since(k.tried_holds) >= 6 * HOUR {
        return Some(Do::EndHolds);
    }
    if let Some(due) = last_due(s.clean, s.hour, k.now, zone) {
        let done = k.cleaned.is_some_and(|t| t >= due && t <= k.now + HOUR);
        // Choosing "weekly" on a Monday must not clean at once for the Sunday before.
        let chosen_after = k.settings_changed.is_some_and(|t| t > due);
        // It waits for a quiet moment, but not for ever.
        let good = k.quiet() || (k.now - due > DAY && !k.machine.busy);
        if !done && !chosen_after && good && k.since(k.tried_clean) >= HOUR {
            return Some(Do::Clean);
        }
    }
    if s.keep_free.is_some_and(|goal| k.free < goal) && k.sure > 0 && !k.machine.busy && k.since(k.tried_room) >= 6 * HOUR {
        return Some(Do::MakeRoom);
    }
    scan_is_due(k).then_some(Do::Scan)
}

/// Every hour, but never more than 1% of the time, and once a day on battery.
fn scan_is_due(k: &Known) -> bool {
    let took = k.scan.map_or(0, |(_, ms)| ms / 1000);
    let pause = if k.machine.plugged_in || k.is_low() { HOUR } else { DAY }.max(took * 100);
    let age = k.since(k.scan.map(|(time, _)| time));
    age >= pause && k.since(k.tried_scan) >= HOUR / 2 && (!k.machine.busy || age >= DAY)
}

/// Whether to say something. At most one notification a day, unless space is low.
fn tell(k: &Known) -> Option<AlertKind> {
    let s = &k.settings;
    let told: Vec<&Alert> = k.alerts.iter().filter(|a| a.kind != AlertKind::Asked).collect();
    let last = |kind| told.iter().rev().find(|a| a.kind == kind);
    let quiet_for = |time: Option<&&Alert>, seconds| k.since(time.map(|a| a.time)) >= seconds;

    // The offer has to be fresh, so there must have been a scan.
    let looked = k.since(k.scan.map(|(time, _)| time)) < DAY;
    if s.warn_low && k.is_low() && looked {
        let before = last(AlertKind::Low);
        let was_fine = k.most_since_low > low_limit(k.total) / 4 * 5;
        if quiet_for(before, DAY) || (was_fine && quiet_for(before, HOUR)) {
            return Some(AlertKind::Low);
        }
        return None;
    }
    if !k.someone_is_here() || !quiet_for(told.last(), DAY) || !looked {
        return None;
    }
    if s.warn_dropping && k.most_in_hour.saturating_sub(k.free) >= DROPPED {
        return Some(AlertKind::Dropping);
    }
    // With a schedule it goes by itself, so there is no need to ask.
    if s.warn_built_up && s.clean == Every::Off && k.sure >= BUILT_UP && quiet_for(last(AlertKind::BuiltUp), 7 * DAY) {
        let asked: Vec<_> = told.iter().rev().filter(|a| a.kind == AlertKind::BuiltUp).take(2).collect();
        let unwanted = asked.len() == 2 && asked.iter().all(|a| a.answer.as_deref() != Some("clean") && a.answer.as_deref() != Some("look"));
        if !unwanted || asked.first().is_some_and(|a| k.sure >= a.offered.saturating_mul(2)) {
            return Some(AlertKind::BuiltUp);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> u64 {
        text.parse::<ZonedDateTime>().unwrap().timestamp().as_second() as u64
    }

    fn known(now: u64) -> Known {
        Known {
            now,
            free: 200 * GB,
            total: 500 * GB,
            machine: Machine { plugged_in: true, busy: false, idle: Some(HOUR) },
            settings: Settings::default(),
            settings_changed: None,
            scan: Some((now, 40_000)),
            cleaned: None,
            tried_scan: None,
            tried_clean: None,
            tried_room: None,
            tried_holds: None,
            hold_is_over: false,
            sure: 0,
            most_in_hour: 200 * GB,
            most_since_low: 200 * GB,
            alerts: vec![],
        }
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
    fn a_new_schedule_does_not_clean_for_the_past() {
        let now = at("2026-12-29T12:00[UTC]");
        let settings = Settings { clean: Every::Week, ..Settings::default() };
        let mut k = Known { settings, settings_changed: Some(now - 60), ..known(now) };
        assert_eq!(decide(&k, &TimeZone::UTC), None);
        k.settings_changed = Some(now - 7 * DAY);
        assert_eq!(decide(&k, &TimeZone::UTC), Some(Do::Clean));
        k.machine.busy = true;
        assert_eq!(decide(&k, &TimeZone::UTC), None);
    }

    #[test]
    fn a_wrong_clock_does_not_stop_everything() {
        let now = at("2026-12-29T12:00[UTC]");
        let k = Known { scan: Some((now + 900 * DAY, 1000)), tried_scan: Some(now + 900 * DAY), ..known(now) };
        assert_eq!(decide(&k, &TimeZone::UTC), Some(Do::Scan));
    }

    /// One simulated month on a laptop that sleeps at night, runs builds, and is often on battery.
    struct Month {
        scans: Vec<u64>,
        cleans: Vec<u64>,
        rooms: Vec<u64>,
        told: Vec<Alert>,
    }

    fn month(settings: Settings, answer: Option<&str>, start_free: u64, per_day: u64, asleep: impl Fn(u64) -> bool) -> Month {
        let start = at("2026-12-01T00:00[UTC]");
        let mut m = Month { scans: vec![], cleans: vec![], rooms: vec![], told: vec![] };
        let (mut free, mut grown) = (start_free, 0);
        let mut free_log: Vec<(u64, u64)> = vec![];
        let mut most_since_low = free;
        for minute in 0..31 * 24 * 60 {
            let now = start + minute * 60;
            if asleep(minute) {
                continue;
            }
            let hour = minute / 60 % 24;
            if (9..19).contains(&hour) {
                let step = per_day / 600;
                free = free.saturating_sub(step);
                grown += step;
            }
            free_log.push((now, free));
            most_since_low = most_since_low.max(free);
            let most = |since: u64| free_log.iter().rev().take_while(|(t, _)| *t >= since).map(|(_, f)| *f).max().unwrap_or(free);
            let k = Known {
                free,
                machine: Machine {
                    plugged_in: hour % 8 < 5,
                    busy: minute % 50 < 10 && (9..19).contains(&hour),
                    idle: Some(if (12..13).contains(&hour) || hour > 20 { HOUR } else { 3 }),
                },
                settings: settings.clone(),
                scan: m.scans.last().map(|t| (*t, 40_000)),
                tried_scan: m.scans.last().copied(),
                cleaned: m.cleans.last().copied(),
                tried_clean: m.cleans.last().copied(),
                tried_room: m.rooms.last().copied(),
                sure: if m.scans.is_empty() { 0 } else { grown },
                most_in_hour: most(now - HOUR),
                most_since_low,
                alerts: m.told.clone(),
                settings_changed: Some(start - 1),
                ..known(now)
            };
            match decide(&k, &TimeZone::UTC) {
                Some(Do::Scan) => m.scans.push(now),
                Some(Do::Clean) => {
                    m.cleans.push(now);
                    free += grown;
                    grown = 0;
                }
                Some(Do::MakeRoom) => {
                    m.rooms.push(now);
                    free += grown;
                    grown = 0;
                }
                Some(Do::Tell(kind)) => {
                    m.told.push(Alert { id: 0, time: now, kind, offered: grown, answer: answer.map(Into::into) });
                    if kind == AlertKind::Low {
                        most_since_low = free;
                    }
                }
                Some(Do::EndHolds) => panic!("nothing is on hold"),
                None => {}
            }
        }
        m
    }

    fn night(minute: u64) -> bool {
        minute / 60 % 24 < 7
    }

    fn a_day_apart(alerts: &[Alert]) -> bool {
        alerts.windows(2).all(|w| w[1].time - w[0].time >= DAY)
    }

    #[test]
    fn a_month_without_a_schedule_stays_polite() {
        let m = month(Settings::default(), Some("dismiss"), 400 * GB, 2 * GB, night);
        assert!(m.cleans.is_empty() && m.rooms.is_empty(), "nothing is cleaned until someone chooses it");
        assert!(a_day_apart(&m.told) && m.told.iter().all(|a| a.kind == AlertKind::BuiltUp));
        // 10 GB, a week later, then only when there is twice as much.
        assert_eq!(m.told.len(), 3, "{:?}", m.told);
        assert!(m.told[2].offered >= m.told[1].offered * 2);
        let per_day = m.scans.len() / 31;
        assert!((4..=17).contains(&per_day), "{per_day} scans a day");
        assert!(m.scans.windows(2).all(|w| w[1] - w[0] >= 4000), "scans take at most 1% of the time");
    }

    #[test]
    fn a_missed_cleanup_runs_once_and_later() {
        let daily = Settings { clean: Every::Day, ..Settings::default() };
        let m = month(daily.clone(), None, 400 * GB, 2 * GB, night);
        assert!((29..=31).contains(&m.cleans.len()), "{}", m.cleans.len());
        assert!(m.told.is_empty(), "{:?}", m.told);
        // Switched off for ten days: one cleanup afterwards, not ten.
        let off = |minute: u64| night(minute) || (10..20).contains(&(minute / 1440));
        let m = month(daily, None, 400 * GB, 2 * GB, off);
        assert!((19..=21).contains(&m.cleans.len()), "{}", m.cleans.len());
        let weekly = month(Settings { clean: Every::Week, ..Settings::default() }, None, 400 * GB, 2 * GB, off);
        assert_eq!(weekly.cleans.len(), 3, "four Sundays, but it was off for two of them, and they share one cleanup");
    }

    #[test]
    fn low_space_is_said_once_and_a_goal_is_kept() {
        let m = month(Settings::default(), None, 60 * GB, 2 * GB, night);
        let low: Vec<_> = m.told.iter().filter(|a| a.kind == AlertKind::Low).cloned().collect();
        assert!(!low.is_empty() && a_day_apart(&low), "{low:?}");
        let m = month(Settings { keep_free: Some(40 * GB), ..Settings::default() }, None, 60 * GB, 2 * GB, night);
        assert!((2..=4).contains(&m.rooms.len()), "{:?}", m.rooms);
        assert!(m.told.iter().all(|a| a.kind != AlertKind::Low));
        assert!(m.cleans.is_empty());
    }

    #[test]
    fn a_sudden_drop_is_noticed() {
        let now = at("2026-12-29T12:00[UTC]");
        let mut k = Known { free: 170 * GB, machine: Machine { idle: Some(1), ..known(now).machine }, ..known(now) };
        assert_eq!(decide(&k, &TimeZone::UTC), Some(Do::Tell(AlertKind::Dropping)));
        k.settings.warn_dropping = false;
        assert_eq!(decide(&k, &TimeZone::UTC), None);
    }
}

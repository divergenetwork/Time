//! Times, zones, durations and schedules: what every tool reads and
//! states a time as.
//!
//! The rules:
//!
//! 1. **A zone is named as the IANA database names it**: `UTC`,
//!    `America/Chicago`. Where none is named, it is `UTC`.
//! 2. **A time is read from text**: RFC 3339, as `2026-12-24T09:00:00-06:00`,
//!    which names its own offset; or words, as `next Tuesday 9am` or
//!    `in 3 hours`, read in a zone and from the moment of the call.
//! 3. **A time is stated in RFC 3339**, to the second: in UTC with `Z`,
//!    or in a zone with its offset.
//! 4. **A schedule is a cron expression** of five fields, or six with
//!    seconds first, read in a zone, so that `0 9 * * 1-5` is nine in
//!    the morning there, summer time or not. It fires at most once a
//!    [`GAP`].

use chrono::{DateTime, SecondsFormat, Utc};
use chrono_tz::Tz;
use croner::Cron;
use croner::parser::{CronParser, Seconds};

/// The least time between two firings of a schedule: rule 4.
pub const GAP: i64 = 60;

/// How many firings are looked at to know a schedule keeps to [`GAP`].
const LOOKED: usize = 50;

/// The zone named `name`, or `UTC` where none is: rule 1.
pub fn zone(name: Option<&str>) -> Result<Tz, String> {
    match name {
        None => Ok(Tz::UTC),
        Some(name) => name.trim().parse::<Tz>().map_err(|_| format!("{name:?} is no time zone: name one as the IANA database does, as `America/Chicago` or `UTC`")),
    }
}

/// `at` in UTC: rule 3.
pub fn utc(at: DateTime<Utc>) -> String {
    at.to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// `at` in `zone`, with its offset: rule 3.
pub fn local(at: DateTime<Utc>, zone: Tz) -> String {
    at.with_timezone(&zone).to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// The time `text` says, its words read in `zone` from `now`: rule 2.
pub fn instant(text: &str, zone: Tz, now: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
    let text = text.trim();
    if let Ok(at) = DateTime::parse_from_rfc3339(text) {
        return Ok(at.with_timezone(&Utc));
    }
    interim::parse_date_string(text, now.with_timezone(&zone), interim::Dialect::Us)
        .map(|at| at.with_timezone(&Utc))
        .map_err(|error| format!("{text:?} is no time this tool reads: write RFC 3339, as `2026-12-24T09:00:00-06:00`, or words, as `next Tuesday 9am` or `in 3 hours` ({error})"))
}

/// `seconds`, in words: `3 days, 4 hours and 5 seconds`. Its sign is
/// not said.
pub fn words(seconds: i64) -> String {
    let mut left = seconds.unsigned_abs();
    let mut parts = Vec::new();
    for (size, unit) in [(86_400, "day"), (3_600, "hour"), (60, "minute"), (1, "second")] {
        let many = left / size;
        left %= size;
        if many > 0 {
            parts.push(format!("{many} {unit}{}", if many == 1 { "" } else { "s" }));
        }
    }
    match parts.len() {
        0 => "0 seconds".to_string(),
        1 => parts.remove(0),
        _ => {
            let last = parts.pop().unwrap_or_default();
            format!("{} and {last}", parts.join(", "))
        }
    }
}

/// The schedule `expression` says, checked to fire at most once a
/// [`GAP`]: rule 4.
pub fn schedule(expression: &str, zone: Tz, now: DateTime<Utc>) -> Result<Cron, String> {
    let cron = CronParser::builder()
        .seconds(Seconds::Optional)
        .build()
        .parse(expression.trim())
        .map_err(|error| format!("{expression:?} is no cron expression this tool reads: five fields, minute hour day month weekday, or six with seconds first ({error})"))?;
    let firings = after(&cron, zone, now, LOOKED);
    if firings.is_empty() {
        return Err(format!("{expression:?} never fires from now on"));
    }
    if firings.windows(2).any(|pair| (pair[1] - pair[0]).num_seconds() < GAP) {
        return Err(format!("{expression:?} fires more than once a minute, and a schedule fires at most once a minute"));
    }
    Ok(cron)
}

/// The next firing of `cron`, read in `zone`, after `from`.
pub fn next(cron: &Cron, zone: Tz, from: DateTime<Utc>) -> Option<DateTime<Utc>> {
    cron.find_next_occurrence(&from.with_timezone(&zone), false).ok().map(|at| at.with_timezone(&Utc))
}

/// The last firing of `cron`, read in `zone`, before `from`, or at it
/// where `inclusive`.
fn previous(cron: &Cron, zone: Tz, from: DateTime<Utc>, inclusive: bool) -> Option<DateTime<Utc>> {
    cron.find_previous_occurrence(&from.with_timezone(&zone), inclusive).ok().map(|at| at.with_timezone(&Utc))
}

/// The first `count` firings after `from`.
fn after(cron: &Cron, zone: Tz, from: DateTime<Utc>, count: usize) -> Vec<DateTime<Utc>> {
    let mut firings = Vec::new();
    let mut at = from;
    while firings.len() < count {
        let Some(next) = next(cron, zone, at) else { break };
        firings.push(next);
        at = next;
    }
    firings
}

/// A window of firings, and whether there are more on each side of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub firings: Vec<DateTime<Utc>>,
    pub more_before: bool,
    pub more_after: bool,
}

/// The firings of `cron` strictly between `after` and `before`, either
/// absent: the first `count` after `after`, or after `now` where neither
/// is given; with `before` alone, the last `count` before it.
pub fn window(cron: &Cron, zone: Tz, after: Option<DateTime<Utc>>, before: Option<DateTime<Utc>>, count: usize, now: DateTime<Utc>) -> Window {
    if let (Some(before), None) = (before, after) {
        let mut firings = Vec::new();
        let mut at = before;
        while firings.len() <= count {
            let Some(earlier) = previous(cron, zone, at, false) else { break };
            firings.push(earlier);
            at = earlier;
        }
        let more_before = firings.len() > count;
        firings.truncate(count);
        firings.reverse();
        let more_after = next(cron, zone, before - chrono::Duration::seconds(1)).is_some();
        return Window { firings, more_before, more_after };
    }
    let start = after.unwrap_or(now);
    let mut firings = self::after(cron, zone, start, count + 1);
    if let Some(before) = before {
        firings.retain(|at| *at < before);
    }
    let more_after = firings.len() > count || before.is_some_and(|before| firings.len() <= count && next(cron, zone, firings.last().copied().unwrap_or(start)).is_some_and(|at| at >= before));
    firings.truncate(count);
    let more_before = previous(cron, zone, start, true).is_some();
    Window { firings, more_before, more_after }
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone as _;

    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).expect("a time").with_timezone(&Utc)
    }

    #[test]
    fn a_zone_is_the_iana_databases() {
        assert_eq!(zone(None), Ok(Tz::UTC));
        assert_eq!(zone(Some("America/Chicago")), Ok(Tz::America__Chicago));
        assert!(zone(Some("Mars/Olympus")).expect_err("no zone").contains("IANA"));
    }

    #[test]
    fn a_time_is_read_from_rfc_3339_or_words() {
        let now = at("2026-12-23T15:00:00Z");
        assert_eq!(instant("2026-12-24T09:00:00-06:00", Tz::UTC, now), Ok(at("2026-12-24T15:00:00Z")));
        assert_eq!(instant("in 3 hours", Tz::UTC, now), Ok(at("2026-12-23T18:00:00Z")));
        // Words are read in the zone named: nine in the morning in Chicago is three in the afternoon in UTC.
        assert_eq!(instant("tomorrow 9am", Tz::America__Chicago, now), Ok(at("2026-12-24T15:00:00Z")));
        assert!(instant("whenever", Tz::UTC, now).is_err());
    }

    #[test]
    fn a_time_is_stated_to_the_second() {
        let when = Utc.with_ymd_and_hms(2026, 12, 24, 15, 0, 0).single().expect("a time");
        assert_eq!(utc(when), "2026-12-24T15:00:00Z");
        assert_eq!(local(when, Tz::America__Chicago), "2026-12-24T09:00:00-06:00");
    }

    #[test]
    fn a_duration_is_said_in_words() {
        assert_eq!(words(0), "0 seconds");
        assert_eq!(words(1), "1 second");
        assert_eq!(words(3 * 86_400 + 4 * 3_600 + 5), "3 days, 4 hours and 5 seconds");
        assert_eq!(words(-90), "1 minute and 30 seconds");
    }

    #[test]
    fn a_schedule_fires_at_most_once_a_minute() {
        let now = at("2026-12-23T15:00:00Z");
        assert!(schedule("0 9 * * 1-5", Tz::UTC, now).is_ok());
        assert!(schedule("*/30 * * * * *", Tz::UTC, now).expect_err("too often").contains("more than once a minute"));
        assert!(schedule("not a schedule", Tz::UTC, now).is_err());
    }

    #[test]
    fn a_schedule_is_read_in_its_zone() {
        let now = at("2026-12-23T15:00:00Z");
        let cron = schedule("0 9 * * *", Tz::America__Chicago, now).expect("a schedule");
        assert_eq!(next(&cron, Tz::America__Chicago, now), Some(at("2026-12-24T15:00:00Z")));
    }

    #[test]
    fn a_window_of_firings_reads_forward_and_back() {
        let now = at("2026-12-23T15:00:00Z");
        let hourly = schedule("0 * * * *", Tz::UTC, now).expect("a schedule");
        let forward = window(&hourly, Tz::UTC, None, None, 3, now);
        assert_eq!(forward.firings, vec![at("2026-12-23T16:00:00Z"), at("2026-12-23T17:00:00Z"), at("2026-12-23T18:00:00Z")]);
        assert!(forward.more_after && forward.more_before);
        let bounded = window(&hourly, Tz::UTC, Some(now), Some(at("2026-12-23T18:00:00Z")), 10, now);
        assert_eq!(bounded.firings.len(), 2);
        assert!(bounded.more_after, "18:00 itself is past the window");
        let back = window(&hourly, Tz::UTC, None, Some(now), 2, now);
        assert_eq!(back.firings, vec![at("2026-12-23T13:00:00Z"), at("2026-12-23T14:00:00Z")]);
        assert!(back.more_before && back.more_after);
    }
}

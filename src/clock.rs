//! Times, zones, durations and schedules: what every tool reads and
//! states a time as.
//!
//! The rules:
//!
//! 1. **A zone is named as the IANA database names it**: `UTC`,
//!    `America/Chicago`. Where none is named, it is `UTC`.
//! 2. **A time is read from text, in one of three forms**: ISO 8601 with
//!    its offset, as `2026-12-24T09:00:00-06:00`; ISO 8601 with none, as
//!    `2026-12-24T09:00:00`, read in a zone; or a duration from now, in
//!    ISO 8601, as `PT15M`, or as Prometheus writes one, as `15m`.
//!    - A duration's units are weeks, days, hours, minutes and seconds,
//!      whole, the largest first, each at most once. The two ways of
//!      writing one mean the same.
//!    - Weeks and days are the calendar's, in the zone: a day from now is
//!      this time tomorrow there, summer time or not. The rest is exact.
//!    - A time with no offset that the zone's clocks skip, or have twice,
//!      is refused. One a duration's days come to is not: a skipped one is
//!      as much later as the clocks skip, and of two it is the first.
//! 3. **A time is stated in ISO 8601**, to the second: in UTC with `Z`,
//!    or in a zone with its offset. A duration is stated in ISO 8601 too.
//! 4. **A schedule is a cron expression** of five fields, or six with
//!    seconds first, read in a zone, so that `0 9 * * 1-5` is nine in
//!    the morning there, summer time or not. It fires at most once a
//!    [`GAP`].

use chrono::{DateTime, Datelike, Days, Duration, LocalResult, NaiveDateTime, Offset, SecondsFormat, TimeZone, Utc};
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

/// The forms a time is read in, as an agent is told them: rule 2.
pub const FORMS: &str = "ISO 8601 with an offset, `2026-12-24T09:00:00-06:00`; ISO 8601 without one, `2026-12-24T09:00:00`, read in the zone; or a duration from now, in ISO 8601, `PT15M`, `PT1H30M`, `P2D`, or in Prometheus's form, `15m`, `1h30m`, `2d`, of whole weeks, days, hours, minutes and seconds, the largest first";

/// A duration: whole calendar days, then an exact time.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Span {
    days: u64,
    seconds: u64,
}

/// The duration `text` writes in either form, or `None`: rule 2.
fn span(text: &str) -> Option<Span> {
    match text.strip_prefix('P') {
        None => units(text, &[('w', true, 7), ('d', true, 1), ('h', false, 3_600), ('m', false, 60), ('s', false, 1)]),
        Some(iso) => {
            let (date, time) = match iso.split_once('T') {
                Some((date, time)) => (date, Some(time)),
                None => (iso, None),
            };
            let none = Span { days: 0, seconds: 0 };
            // `P2D`, `PT15M` and `P2DT15M` are durations; `P` and `P2DT` are not.
            let date = if date.is_empty() && time.is_some() { none } else { units(date, &[('W', true, 7), ('D', true, 1)])? };
            let time = time.map_or(Some(none), |time| units(time, &[('H', false, 3_600), ('M', false, 60), ('S', false, 1)]))?;
            Some(Span { days: date.days, seconds: time.seconds })
        }
    }
}

/// One or more whole numbers, each with its unit, in the order of `known`
/// and each unit at most once. A unit is its letter, whether it is of days,
/// and how many days or seconds it is.
fn units(mut text: &str, mut known: &[(char, bool, u64)]) -> Option<Span> {
    let mut span = Span { days: 0, seconds: 0 };
    if text.is_empty() {
        return None;
    }
    while !text.is_empty() {
        let end = text.find(|c: char| !c.is_ascii_digit())?;
        let number: u64 = text[..end].parse().ok()?;
        let letter = text[end..].chars().next()?;
        let at = known.iter().position(|(unit, _, _)| *unit == letter)?;
        let (_, days, size) = known[at];
        let total = if days { &mut span.days } else { &mut span.seconds };
        *total = total.checked_add(number.checked_mul(size)?)?;
        known = &known[at + 1..];
        text = &text[end + letter.len_utf8()..];
    }
    Some(span)
}

/// `span` after `at`, its days counted in `zone`; `None` where that is
/// past what a time can be: rule 2.
fn add(at: DateTime<Utc>, span: Span, zone: Tz) -> Option<DateTime<Utc>> {
    let day = if span.days == 0 {
        at
    } else {
        let there = at.with_timezone(&zone).naive_local().checked_add_days(Days::new(span.days))?;
        match zone.from_local_datetime(&there) {
            LocalResult::Single(at) | LocalResult::Ambiguous(at, _) => at.with_timezone(&Utc),
            // Skipped: read with the offset the zone had before it skipped.
            LocalResult::None => {
                let before = there.checked_sub_signed(Duration::hours(26))?;
                let offset = zone.offset_from_utc_datetime(&before).fix();
                there.checked_sub_offset(offset)?.and_utc()
            }
        }
    };
    day.checked_add_signed(Duration::try_seconds(i64::try_from(span.seconds).ok()?)?)
}

/// The time `text` says, read in `zone` and from `now`: rule 2.
pub fn instant(text: &str, zone: Tz, now: DateTime<Utc>) -> Result<DateTime<Utc>, String> {
    let text = text.trim();
    let late = || format!("{text:?} is past the year 9999, the last this tool reads");
    let at = if let Some(span) = span(text) {
        add(now, span, zone).ok_or_else(late)?
    } else {
        // ISO 8601 may leave the seconds out: `2026-12-24T09:00`.
        let mut whole = text.to_string();
        if text.is_ascii() && text.len() >= 16 && text.as_bytes()[13] == b':' && text.as_bytes().get(16) != Some(&b':') {
            whole.insert_str(16, ":00");
        }
        if let Ok(at) = DateTime::parse_from_rfc3339(&whole) {
            at.with_timezone(&Utc)
        } else {
            let there = NaiveDateTime::parse_from_str(&whole, "%Y-%m-%dT%H:%M:%S%.f").map_err(|_| format!("{text:?} is no time this tool reads. Write one as {FORMS}"))?;
            match zone.from_local_datetime(&there) {
                LocalResult::Single(at) => at.with_timezone(&Utc),
                LocalResult::Ambiguous(first, second) => {
                    return Err(format!("{text:?} comes twice in {zone}, where the clocks go back: write it with its offset, {} or {}", first.to_rfc3339_opts(SecondsFormat::Secs, true), second.to_rfc3339_opts(SecondsFormat::Secs, true)));
                }
                LocalResult::None => return Err(format!("{text:?} is no time in {zone}, where the clocks go forward past it: write another, or one with its offset")),
            }
        }
    };
    if at.year() > 9999 { Err(late()) } else { Ok(at) }
}

/// How long it is between two times, whichever is first, in ISO 8601, as
/// `P3DT4H5S`: its days counted in `zone`, so that it added to the earlier
/// there is the later: rules 2 and 3.
pub fn duration(from: DateTime<Utc>, to: DateTime<Utc>, zone: Tz) -> String {
    let (from, to) = (from.min(to), from.max(to));
    let date = |at: DateTime<Utc>| at.with_timezone(&zone).date_naive();
    let mut days = u64::try_from((date(to) - date(from)).num_days()).unwrap_or(0);
    let mut start = from;
    while days > 0 {
        match add(from, Span { days, seconds: 0 }, zone) {
            Some(at) if at <= to => {
                start = at;
                break;
            }
            _ => days -= 1,
        }
    }
    let mut left = (to - start).num_seconds();
    let mut time = String::new();
    for (size, unit) in [(3_600, 'H'), (60, 'M'), (1, 'S')] {
        if left / size > 0 {
            time.push_str(&format!("{}{unit}", left / size));
        }
        left %= size;
    }
    match (days, time.is_empty()) {
        (0, true) => "PT0S".to_string(),
        (0, false) => format!("PT{time}"),
        (days, true) => format!("P{days}D"),
        (days, false) => format!("P{days}DT{time}"),
    }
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

#[cfg(test)]
mod tests {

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
    fn a_time_is_read_from_iso_8601() {
        let now = at("2026-12-23T15:00:00Z");
        let chicago = Tz::America__Chicago;
        for text in ["2026-12-24T09:00:00-06:00", "2026-12-24T09:00-06:00", "2026-12-24T15:00:00Z", "2026-12-24T09:00:00", "2026-12-24T09:00"] {
            assert_eq!(instant(text, chicago, now), Ok(at("2026-12-24T15:00:00Z")), "{text}");
        }
        assert_eq!(instant("2026-12-24T09:00:00", Tz::UTC, now), Ok(at("2026-12-24T09:00:00Z")));
        for text in ["", "whenever", "in 3 hours", "3 hours", "tomorrow 9am", "2026-12-24", "09:00", "2026-13-01T00:00:00"] {
            assert!(instant(text, chicago, now).expect_err(text).contains("PT15M"), "{text}");
        }
    }

    #[test]
    fn a_duration_is_read_in_either_form() {
        let now = at("2026-12-23T15:00:00Z");
        for (iso, prometheus, then) in [
            ("PT15M", "15m", "2026-12-23T15:15:00Z"),
            ("PT1H30M", "1h30m", "2026-12-23T16:30:00Z"),
            ("PT90S", "90s", "2026-12-23T15:01:30Z"),
            ("P2D", "2d", "2026-12-25T15:00:00Z"),
            ("P1W", "1w", "2026-12-30T15:00:00Z"),
            ("P1DT12H", "1d12h", "2026-12-25T03:00:00Z"),
            ("PT0S", "0s", "2026-12-23T15:00:00Z"),
        ] {
            assert_eq!(instant(iso, Tz::UTC, now), Ok(at(then)), "{iso}");
            assert_eq!(instant(prometheus, Tz::UTC, now), Ok(at(then)), "{prometheus}");
        }
        // Months, years and milliseconds; no unit, no number, a fraction, a sign; out of order, twice; the wrong case.
        for text in ["P1M", "P1Y", "1y", "5ms", "15", "m", "P", "PT", "P1DT", "PT1.5H", "1.5h", "-1h", "-PT1H", "30m1h", "PT30M1H", "1h1h", "15M", "pt15m", "1h 30m", "P1H"] {
            assert!(instant(text, Tz::UTC, now).is_err(), "{text}");
        }
        for text in ["99999999999999999999h", "9999999999999999w", "9000000w", "P9999999999D"] {
            assert!(instant(text, Tz::UTC, now).is_err(), "{text}");
        }
    }

    #[test]
    fn a_day_is_the_calendars_where_the_clocks_change() {
        let chicago = Tz::America__Chicago;
        // The clocks go forward on 2026-03-08, from two to three, and back on 2026-11-01, from two to one.
        let eve = at("2026-03-07T15:00:00Z");
        assert_eq!(instant("1d", chicago, eve), Ok(at("2026-03-08T14:00:00Z")));
        assert_eq!(instant("24h", chicago, eve), Ok(at("2026-03-08T15:00:00Z")));
        // Half past two is skipped, and is half past three; half past one comes twice, and is the first.
        assert_eq!(instant("P1D", chicago, at("2026-03-07T08:30:00Z")), Ok(at("2026-03-08T08:30:00Z")));
        assert_eq!(instant("P1D", chicago, at("2026-10-31T06:30:00Z")), Ok(at("2026-11-01T06:30:00Z")));
        assert!(instant("2026-03-08T02:30:00", chicago, eve).expect_err("skipped").contains("forward"));
        let twice = instant("2026-11-01T01:30:00", chicago, eve).expect_err("twice");
        assert!(twice.contains("2026-11-01T01:30:00-05:00") && twice.contains("2026-11-01T01:30:00-06:00"), "{twice}");
    }

    #[test]
    fn a_duration_is_stated_as_it_is_read() {
        let from = at("2026-12-20T15:00:00Z");
        for (to, said) in [("2026-12-23T19:00:05Z", "P3DT4H5S"), ("2026-12-20T15:00:00Z", "PT0S"), ("2026-12-20T16:30:00Z", "PT1H30M"), ("2026-12-22T15:00:00Z", "P2D")] {
            assert_eq!(duration(from, at(to), Tz::UTC), said);
            assert_eq!(duration(at(to), from, Tz::UTC), said);
        }
        let chicago = Tz::America__Chicago;
        for (from, to) in [("2026-03-07T15:00:00Z", "2026-03-08T14:00:00Z"), ("2026-03-07T08:30:00Z", "2026-03-10T01:00:00Z"), ("2026-10-31T06:30:00Z", "2026-11-01T07:15:00Z"), ("2026-01-01T00:00:00Z", "2026-12-31T23:59:59Z")] {
            assert_eq!(instant(&duration(at(from), at(to), chicago), chicago, at(from)), Ok(at(to)), "{from} {to}");
        }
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
}

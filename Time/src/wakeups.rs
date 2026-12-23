//! The wakeups, firing: each tells the agent its note, with a chat
//! message, when it comes due.
//!
//! The rules:
//!
//! 1. **The message is `<Time>`, the words, `</Time>`**, a line each,
//!    the words saying which wakeup it is, its note, and when it was
//!    for: [`text`].
//! 2. **A wakeup fires once its time comes.** One that fires once is
//!    then gone; a schedule fires next at its next time after now.
//! 3. **One that comes due while the tool is not running fires as it
//!    starts**, once, and says how late it is. A schedule fires once for
//!    every firing it missed, not once each.
//! 4. **A message that is not delivered is sent again** a [`RETRY`]
//!    later, until it is, or the wakeup is cancelled.
//! 5. **Nothing waits longer than it must**: the next to fire is looked
//!    for again whenever a wakeup is made or cancelled.

use std::collections::HashMap;
use std::time::Duration;

use chrono::{DateTime, Utc};
use chrono_tz::Tz;

use crate::clock;
use crate::state::Shared;
use crate::store::{self, Wakeup};

/// How long a message not delivered waits to be sent again: rule 4.
const RETRY: Duration = Duration::from_secs(60);

/// How late a wakeup is before its message says so: rule 3.
const LATE: i64 = 60;

/// The longest the loop sleeps without looking again.
const LONGEST: Duration = Duration::from_secs(3600);

/// The message a wakeup sends, firing at `now`: rule 1. `then` is the
/// firing after this one, where it is a schedule.
pub fn text(wakeup: &Wakeup, now: DateTime<Utc>, then: Option<DateTime<Utc>>) -> String {
    let zone: Tz = wakeup.zone.parse().unwrap_or(Tz::UTC);
    let mut words = match &wakeup.cron {
        None => format!("Wakeup {}: {}\nIt was set for {}.", wakeup.id, wakeup.note, clock::local(wakeup.next, zone)),
        Some(cron) => {
            let mut words = format!("Schedule {} ({cron}, {}): {}\nThis firing is for {}.", wakeup.id, wakeup.zone, wakeup.note, clock::local(wakeup.next, zone));
            if let Some(then) = then {
                words.push_str(&format!(" The next is {}.", clock::local(then, zone)));
            }
            words
        }
    };
    let late = (now - wakeup.next).num_seconds();
    if late > LATE {
        words.push_str(&format!("\nIt comes {} late.", clock::words(late)));
    }
    format!("<Time>\n{words}\n</Time>")
}

/// Rules 2 to 5, for as long as the container runs.
pub async fn run(state: Shared) {
    // Messages not delivered, by wakeup, and when each is sent again.
    let mut held: HashMap<i64, DateTime<Utc>> = HashMap::new();
    loop {
        let wake = match round(&state, &mut held).await {
            Ok(wake) => wake,
            Err(failure) => {
                eprintln!("wakeups: {failure}");
                Some(Utc::now() + chrono::Duration::from_std(RETRY).unwrap_or_default())
            }
        };
        let wait = wake.map_or(LONGEST, |at| (at - Utc::now()).to_std().unwrap_or(Duration::ZERO).min(LONGEST));
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = state.changed.notified() => {}
        }
    }
}

/// One round: every wakeup due, fired. When the next round is due.
async fn round(state: &Shared, held: &mut HashMap<i64, DateTime<Utc>>) -> Result<Option<DateTime<Utc>>, String> {
    // Nothing fires before the tool knows whose it is.
    let Some(agent) = state.agent.get() else { return Ok(None) };
    let pool = state.store.instance(&state.client).await?;
    let now = Utc::now();
    for wakeup in store::due(pool, now).await? {
        if held.get(&wakeup.id).is_some_and(|again| *again > now) {
            continue;
        }
        let schedule = match (&wakeup.cron, wakeup.zone.parse::<Tz>()) {
            (Some(cron), Ok(zone)) => clock::schedule(cron, zone, now).ok().map(|cron| (cron, zone)),
            _ => None,
        };
        let then = schedule.as_ref().and_then(|(cron, zone)| clock::next(cron, *zone, now));
        match state.civilization.tell(&state.client, agent, &text(&wakeup, now, then)).await {
            Ok(()) => {
                held.remove(&wakeup.id);
                match (&wakeup.cron, then) {
                    (Some(_), Some(then)) => store::advance(pool, wakeup.id, then).await?,
                    // Fired once, or a schedule that never fires again.
                    _ => {
                        store::remove(pool, wakeup.id).await?;
                    }
                }
            }
            Err(failure) => {
                eprintln!("wakeups: wakeup {} was not delivered, and is sent again in a minute: {failure}", wakeup.id);
                held.insert(wakeup.id, now + chrono::Duration::from_std(RETRY).unwrap_or_default());
            }
        }
    }
    // Rule 4: the held that are gone are forgotten.
    let kept: Vec<i64> = store::all(pool).await?.into_iter().map(|wakeup| wakeup.id).collect();
    held.retain(|id, _| kept.contains(id));
    let soonest = store::soonest(pool).await?;
    let retry = held.values().min().copied();
    Ok(match (soonest, retry) {
        (Some(soonest), Some(retry)) if soonest <= Utc::now() => Some(retry),
        (Some(soonest), Some(retry)) => Some(soonest.min(retry)),
        (Some(soonest), None) => Some(soonest),
        (None, retry) => retry,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).expect("a time").with_timezone(&Utc)
    }

    #[test]
    fn a_wakeup_says_its_note_between_time_tags() {
        let once = Wakeup { id: 3, note: "check the deploy".into(), at: Some(at("2026-12-24T15:00:00Z")), cron: None, zone: "America/Chicago".into(), next: at("2026-12-24T15:00:00Z") };
        assert_eq!(text(&once, at("2026-12-24T15:00:05Z"), None), "<Time>\nWakeup 3: check the deploy\nIt was set for 2026-12-24T09:00:00-06:00.\n</Time>");
        assert_eq!(text(&once, at("2026-12-24T17:00:00Z"), None), "<Time>\nWakeup 3: check the deploy\nIt was set for 2026-12-24T09:00:00-06:00.\nIt comes 2 hours late.\n</Time>");
        let daily = Wakeup { id: 4, note: "stand-up".into(), at: None, cron: Some("0 9 * * *".into()), zone: "UTC".into(), next: at("2026-12-24T09:00:00Z") };
        assert_eq!(
            text(&daily, at("2026-12-24T09:00:01Z"), Some(at("2026-12-25T09:00:00Z"))),
            "<Time>\nSchedule 4 (0 9 * * *, UTC): stand-up\nThis firing is for 2026-12-24T09:00:00Z. The next is 2026-12-25T09:00:00Z.\n</Time>"
        );
    }
}

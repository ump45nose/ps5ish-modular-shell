use super::{existing, invalid, Catalog};
use crate::{
    error::CoreError,
    ids::{GameId, SessionId},
    ports::RunningInterval,
    time::{LocalDateTime, UtcMillis},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Import only Steam's known total and latest timestamp; session buckets remain Console-owned.
pub fn merge_steam_baseline(
    catalog: &mut Catalog,
    records: &BTreeMap<String, crate::scanners::SteamPlaytime>,
) {
    for (app_id, record) in records {
        let id = GameId(format!("steam:{app_id}"));
        if !catalog
            .facts
            .get(&id)
            .is_some_and(|fact| fact.platform == crate::ports::Platform::Steam)
        {
            continue;
        }
        let entry = catalog.overrides.entry(id).or_default();
        if let Some(seconds) = record.seconds {
            entry.total_seconds = entry.total_seconds.max(seconds);
        }
        if let Some(last) = record.last_played_at {
            entry.last_played_at = Some(entry.last_played_at.map_or(last, |v| v.max(last)));
        }
    }
}

/// Host supplies local calendar boundaries so DST and time-zone changes use actual elapsed time.
pub trait LocalCalendar {
    fn local_at(&self, instant: UtcMillis) -> Result<LocalDateTime, CoreError>;
    /// Earliest instant strictly after `instant` when the local hour/month may change.
    fn next_hour_boundary(&self, instant: UtcMillis) -> Result<UtcMillis, CoreError>;
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MonthBucket {
    pub year: i32,
    pub month: u8,
    pub seconds: Option<u64>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaytimeArchive {
    pub total_seconds: u64,
    pub history_start: Option<UtcMillis>,
    pub months: Vec<MonthBucket>,
    pub hours: Vec<Option<u64>>,
}
fn month_index(d: LocalDateTime) -> Result<i64, CoreError> {
    if !(1..=12).contains(&d.month) || d.hour > 23 {
        return Err(invalid("Invalid local calendar value"));
    }
    Ok(i64::from(d.year) * 12 + i64::from(d.month) - 1)
}
fn month_key(index: i64) -> String {
    format!(
        "{:04}-{:02}",
        index.div_euclid(12),
        index.rem_euclid(12) + 1
    )
}
fn add(map: &mut BTreeMap<String, u64>, key: String, seconds: u64) -> Result<(), CoreError> {
    let v = map.entry(key).or_default();
    *v = v
        .checked_add(seconds)
        .ok_or_else(|| invalid("Playtime overflow"))?;
    Ok(())
}
/// Single-active-session completion is idempotent using its most recently settled ID.
pub fn settle_session(
    catalog: &mut Catalog,
    game_id: &GameId,
    session_id: &SessionId,
    intervals: &[RunningInterval],
    calendar: &dyn LocalCalendar,
) -> Result<(), CoreError> {
    let original = existing(catalog, game_id)?.clone();
    if original.last_settled_session.as_ref() == Some(session_id) {
        return Ok(());
    }
    if session_id.0.is_empty() {
        return Err(invalid("Invalid session ID"));
    }
    let mut sorted = intervals.to_vec();
    sorted.sort_by_key(|i| i.start);
    if sorted.iter().any(|i| i.end <= i.start) || sorted.windows(2).any(|w| w[0].end > w[1].start) {
        return Err(invalid("Invalid running intervals"));
    }
    let mut next = original;
    for interval in sorted {
        let mut cursor = interval.start;
        while cursor < interval.end {
            let date = calendar.local_at(cursor)?;
            let month = month_index(date)?;
            let boundary = calendar.next_hour_boundary(cursor)?;
            if boundary <= cursor {
                return Err(invalid("Invalid local calendar boundary"));
            }
            let stop = boundary.min(interval.end);
            let elapsed = |v: i64| -> Result<u64, CoreError> {
                let n = i128::from(v) - i128::from(interval.start);
                u64::try_from(n / 1000).map_err(|_| invalid("Invalid running interval"))
            };
            let seconds = elapsed(stop)? - elapsed(cursor)?;
            if seconds > 0 {
                next.total_seconds = next
                    .total_seconds
                    .checked_add(seconds)
                    .ok_or_else(|| invalid("Playtime overflow"))?;
                add(&mut next.monthly_seconds, month_key(month), seconds)?;
                let hour = next.hourly_seconds.entry(date.hour).or_default();
                *hour = hour
                    .checked_add(seconds)
                    .ok_or_else(|| invalid("Playtime overflow"))?;
            }
            cursor = stop;
        }
        next.history_start = Some(
            next.history_start
                .map_or(interval.start, |v| v.min(interval.start)),
        );
        next.last_played_at = Some(
            next.last_played_at
                .map_or(interval.end, |v| v.max(interval.end)),
        );
    }
    if let Some(last) = next.last_played_at {
        let current = month_index(calendar.local_at(last)?)?;
        let first = month_key(current - 11);
        let last = month_key(current);
        next.monthly_seconds
            .retain(|key, _| key >= &first && key <= &last);
    }
    next.last_settled_session = Some(session_id.clone());
    *existing(catalog, game_id)? = next;
    Ok(())
}
pub fn archive(
    catalog: &Catalog,
    game_id: &GameId,
    now: UtcMillis,
    calendar: &dyn LocalCalendar,
) -> Result<PlaytimeArchive, CoreError> {
    if !catalog.facts.contains_key(game_id) {
        return Err(super::missing("Game not found"));
    }
    let default = Default::default();
    let value = catalog.overrides.get(game_id).unwrap_or(&default);
    let current = month_index(calendar.local_at(now)?)?;
    let months = (0..12)
        .rev()
        .map(|offset| {
            let index = current - offset;
            MonthBucket {
                year: index.div_euclid(12) as i32,
                month: (index.rem_euclid(12) + 1) as u8,
                seconds: value.monthly_seconds.get(&month_key(index)).copied(),
            }
        })
        .collect();
    let hours = (0..24)
        .map(|hour| value.hourly_seconds.get(&hour).copied())
        .collect();
    Ok(PlaytimeArchive {
        total_seconds: value.total_seconds,
        history_start: value.history_start,
        months,
        hours,
    })
}

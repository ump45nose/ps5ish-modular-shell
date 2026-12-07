//! Windows adapters for the shell's platform ports.

pub mod capture;
pub mod display_audio;
pub mod dpapi;
pub mod etw_fps;
pub mod fs;
pub mod gamepad;
pub mod gpu_telemetry;
pub mod installed_apps;
pub mod perf;
pub mod platform;
pub mod platform_accounts;
pub mod plugins;
pub mod power;
pub mod process;
pub mod registry;
pub mod session;
pub mod steam_http;
pub mod storage;
pub mod webview_suspend;
pub mod window;

use chrono::{Datelike, Local, TimeZone, Timelike};
use shell_core::{
    catalog::playtime::LocalCalendar,
    error::{CoreError, ErrorCode},
    time::{Clock, LocalDateTime, MonotonicMillis, UtcMillis},
};
use std::time::Instant;

fn invalid_time() -> CoreError {
    CoreError::new(
        ErrorCode::InvalidArgument,
        "Timestamp outside local calendar range",
        false,
    )
}

fn local_value(date: chrono::DateTime<Local>) -> LocalDateTime {
    LocalDateTime {
        year: date.year(),
        month: date.month() as u8,
        day: date.day() as u8,
        hour: date.hour() as u8,
        minute: date.minute() as u8,
        second: date.second() as u8,
    }
}

fn sample_local(instant: UtcMillis) -> Result<(LocalDateTime, i32), CoreError> {
    let date = Local
        .timestamp_millis_opt(instant)
        .single()
        .ok_or_else(invalid_time)?;
    Ok((local_value(date), date.offset().local_minus_utc()))
}

fn next_boundary(
    instant: UtcMillis,
    sample: impl Fn(UtcMillis) -> Result<(LocalDateTime, i32), CoreError>,
) -> Result<UtcMillis, CoreError> {
    let (local, offset) = sample(instant)?;
    let until_hour = i64::from(60 - local.minute) * 60_000
        - i64::from(local.second) * 1_000
        - instant.rem_euclid(1_000);
    let boundary = instant.checked_add(until_hour).ok_or_else(invalid_time)?;
    if sample(boundary)?.1 == offset {
        return Ok(boundary);
    }
    // A DST transition can occur before the next nominal hour (including half-hour shifts).
    let (mut low, mut high) = (instant + 1, boundary);
    while low < high {
        let mid = low + (high - low) / 2;
        if sample(mid)?.1 == offset {
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    Ok(low)
}

#[derive(Default)]
pub struct WinLocalCalendar;
impl LocalCalendar for WinLocalCalendar {
    fn local_at(&self, instant: UtcMillis) -> Result<LocalDateTime, CoreError> {
        sample_local(instant).map(|(local, _)| local)
    }
    fn next_hour_boundary(&self, instant: UtcMillis) -> Result<UtcMillis, CoreError> {
        next_boundary(instant, sample_local)
    }
}

pub struct WinClock {
    started: Instant,
}
impl Default for WinClock {
    fn default() -> Self {
        Self {
            started: Instant::now(),
        }
    }
}
impl Clock for WinClock {
    fn utc_now(&self) -> UtcMillis {
        chrono::Utc::now().timestamp_millis()
    }
    fn local_now(&self) -> LocalDateTime {
        local_value(Local::now())
    }
    fn monotonic_now(&self) -> MonotonicMillis {
        self.started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64
    }
}

#[cfg(test)]
mod calendar_tests {
    use super::*;
    use chrono::Utc;

    #[test]
    fn finds_clock_change_before_next_nominal_hour() {
        let sample = |instant: i64| {
            let offset = if instant < 1_800_000 { 0 } else { 1_800 };
            let date = Utc
                .timestamp_millis_opt(instant + i64::from(offset) * 1_000)
                .single()
                .unwrap();
            Ok((
                LocalDateTime {
                    year: date.year(),
                    month: date.month() as u8,
                    day: date.day() as u8,
                    hour: date.hour() as u8,
                    minute: date.minute() as u8,
                    second: date.second() as u8,
                },
                offset,
            ))
        };
        assert_eq!(next_boundary(100, sample).unwrap(), 1_800_000);
    }

    #[test]
    fn local_boundaries_are_strictly_after_timestamp() {
        let calendar = WinLocalCalendar;
        for instant in [-1, 0, 1, chrono::Utc::now().timestamp_millis()] {
            let boundary = calendar.next_hour_boundary(instant).unwrap();
            assert!(boundary > instant && boundary - instant <= 3_600_000);
        }
    }
}
pub mod network;

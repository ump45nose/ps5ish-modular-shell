use serde::{Deserialize, Serialize};

/// Unix UTC milliseconds; distinct from monotonic ticks and local calendar values.
pub type UtcMillis = i64;
pub type MonotonicMillis = u64;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalDateTime {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}
pub trait Clock: Send + Sync {
    fn utc_now(&self) -> UtcMillis;
    fn local_now(&self) -> LocalDateTime;
    fn monotonic_now(&self) -> MonotonicMillis;
}

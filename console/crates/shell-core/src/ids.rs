use serde::{Deserialize, Serialize};
use std::fmt;

macro_rules! opaque_id {
    ($($name:ident),+) => {$ (
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);
        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.0.fmt(f) }
        }
    )+};
}
opaque_id!(GameId, SessionId, CollectionId, CaptureId, NoticeId);

// Native identities are deliberately not serializable to IPC.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ProcessToken {
    pub pid: u32,
    pub created_at: i64,
}
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct GameWindowToken {
    pub handle: usize,
    pub process: ProcessToken,
}

use std::fmt;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::JobError;

/// Durable queue a job payload routes to. Every dispatch hop and every
/// workers-side consumer matches on the variant, so adding one is a compile
/// error at each routing site instead of an unroutable string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Queue {
    Notifications,
    Emails,
    Repair,
}

impl Queue {
    /// Wire name. Frozen: it is persisted in spooled entries and crosses the
    /// internal gRPC boundary, so a rename strands in-flight work.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Notifications => "notifications",
            Self::Emails => "emails",
            Self::Repair => "repair",
        }
    }

    /// Parses a wire name; `None` when the peer names a queue this build does
    /// not serve.
    #[must_use]
    pub fn from_wire(name: &str) -> Option<Self> {
        match name {
            "notifications" => Some(Self::Notifications),
            "emails" => Some(Self::Emails),
            "repair" => Some(Self::Repair),
            _ => None,
        }
    }
}

impl fmt::Display for Queue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Durable background-job sink. Bytes in, bytes out like [`EventPublisher`](super::event_publisher::EventPublisher);
/// `application` serialises the payload, the apalis-backed adapter persists it for a worker to consume.
#[async_trait]
pub trait JobQueue: Send + Sync {
    async fn enqueue(&self, queue: Queue, payload: &[u8]) -> Result<(), JobError>;
}

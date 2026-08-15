//! Replays job dispatches the server spooled while both the gRPC and direct
//! apalis hops were unavailable, pushing each into the matching local apalis
//! storage. Same head-prefix drain/ack shape as the chat drainer. Entries that
//! cannot decode move to a dead-letter spool rather than being dropped.

use std::{sync::Arc, time::Duration};

use apalis::prelude::Storage;
use apalis_redis::RedisStorage;
use tokio::time;

use application::resilience::SpooledJob;
use domain::ports::{
    job_queue::Queue,
    spool::{Spool, SpoolId},
};
use infrastructure::jobs::{EmailEnvelope, Envelope, NotificationEnvelope, RepairEnvelope};

const BATCH: usize = 64;
const IDLE: Duration = Duration::from_secs(5);

/// Pushes one envelope into its apalis storage; callers map the native error
/// at their own boundary.
pub(crate) async fn push<E: Envelope>(
    mut storage: RedisStorage<E>,
    envelope: E,
) -> Result<(), <RedisStorage<E> as Storage>::Error> {
    storage.push(envelope).await.map(|_| ())
}

#[derive(Clone)]
pub struct JobSpoolDrainer {
    spool: Arc<dyn Spool>,
    /// Holds entries that can never replay, so a poison payload neither wedges
    /// the head of the backlog nor disappears.
    dead_letter: Arc<dyn Spool>,
    notifications: RedisStorage<NotificationEnvelope>,
    emails: RedisStorage<EmailEnvelope>,
    repairs: RedisStorage<RepairEnvelope>,
}

impl JobSpoolDrainer {
    pub fn new(
        spool: Arc<dyn Spool>,
        dead_letter: Arc<dyn Spool>,
        notifications: RedisStorage<NotificationEnvelope>,
        emails: RedisStorage<EmailEnvelope>,
        repairs: RedisStorage<RepairEnvelope>,
    ) -> Self {
        Self {
            spool,
            dead_letter,
            notifications,
            emails,
            repairs,
        }
    }

    /// Parks one unreplayable entry in the dead-letter spool. `false` leaves it
    /// in place, so a dead-letter outage cannot lose it.
    async fn park(&self, payload: &[u8]) -> bool {
        if let Err(e) = self.dead_letter.push(payload).await {
            tracing::warn!(error = %e, "dead-letter push failed; entry stays spooled");
            return false;
        }
        true
    }

    /// Pushes one spooled job into its queue's storage. `true` when the entry is
    /// settled, `false` on a retryable failure.
    async fn replay(&self, job: SpooledJob) -> bool {
        let result = match job.queue {
            Queue::Notifications => {
                push(
                    self.notifications.clone(),
                    NotificationEnvelope::new(job.payload, job.traceparent),
                )
                .await
            }
            Queue::Emails => {
                push(
                    self.emails.clone(),
                    EmailEnvelope::new(job.payload, job.traceparent),
                )
                .await
            }
            Queue::Repair => {
                push(
                    self.repairs.clone(),
                    RepairEnvelope::new(job.payload, job.traceparent),
                )
                .await
            }
        };
        if let Err(e) = result {
            tracing::warn!(queue = %job.queue, error = %e, "job spool replay push failed");
            return false;
        }
        true
    }

    /// Drain-replay-ack loop. Runs forever; spawn under `supervise`.
    pub async fn run(self) {
        loop {
            let entries = match self.spool.peek(BATCH).await {
                Ok(entries) => entries,
                Err(e) => {
                    tracing::warn!(error = %e, "job spool drain failed");
                    time::sleep(IDLE).await;
                    continue;
                }
            };
            if entries.is_empty() {
                time::sleep(IDLE).await;
                continue;
            }

            // stop at first push failure: rest stays spooled, ordering preserved
            let mut acked: Vec<SpoolId> = Vec::new();
            let mut failed = false;
            for entry in &entries {
                let settled = match serde_json::from_slice::<SpooledJob>(&entry.payload) {
                    Ok(job) => self.replay(job).await,
                    // Corrupt, or a queue this build does not serve.
                    Err(e) => {
                        tracing::error!(error = %e, "dead-lettering undecodable job spool entry");
                        self.park(&entry.payload).await
                    }
                };
                if !settled {
                    failed = true;
                    break;
                }
                acked.push(entry.id);
            }

            let replayed = acked.len();
            if !acked.is_empty()
                && let Err(e) = self.spool.ack(&acked).await
            {
                tracing::warn!(error = %e, "job spool ack failed");
            }
            if replayed > 0 {
                tracing::info!(replayed, "replayed spooled job dispatches");
            }
            if failed || replayed < entries.len() {
                time::sleep(IDLE).await;
            }
        }
    }
}

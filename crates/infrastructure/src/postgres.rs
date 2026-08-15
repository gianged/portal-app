//! Postgres adapters for the relational entities plus the audit outbox.
//!
//! Every versioned entity's save is a version-guarded upsert: zero rows
//! affected means someone else wrote first, and the method returns
//! `RepositoryError::Stale` for the caller's retry. Audited writes commit their
//! outbox rows inside the same transaction as the entity row.
//!
//! The `sqlx::query!` macros type-check against a committed `.sqlx` cache, so
//! changing SQL requires re-running `cargo make sqlx-prepare`.

pub(crate) mod enums;
pub(crate) mod mappers;
pub(crate) mod outbox;
mod pool;
mod repository;

pub use pool::{PoolError, build_pool};
pub use repository::{
    PgAuditRepo, PgChatAttachmentRepo, PgCommentRepo, PgDailyReportRepo, PgDayOffRepo, PgFlexRepo,
    PgGroupRepo, PgHolidayRepo, PgLeaveBalanceRepo, PgNotificationRepo, PgOutboxRepo,
    PgOvertimeRepo, PgPolicyRepo, PgProjectRepo, PgReportingRepo, PgRequestRepo,
    PgServiceAccountRepo, PgTicketRepo, PgUserRepo,
};

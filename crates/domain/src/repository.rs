//! Data-access ports, one trait per aggregate, re-exported flat so call sites
//! read `use domain::repository::UserRepository`. Implemented in
//! `infrastructure`; every method returns [`RepositoryError`](crate::error::RepositoryError).
//!
//! Writes that must be audited take an `outbox: &[OutboxRecord]` argument and
//! commit it in the same transaction as the entity row.

mod audit;
mod chat;
mod chat_attachment;
mod comment;
mod daily_report;
mod day_off;
mod flex_hours;
mod group;
mod holiday;
mod leave_balance;
mod notification;
mod outbox;
mod overtime;
mod policy;
mod project;
mod report;
mod request;
mod service_account;
mod ticket;
mod user;

pub use audit::AuditRepository;
pub use chat::{AnnouncementRepository, ChannelRepository, MessageRepository};
pub use chat_attachment::ChatAttachmentRepository;
pub use comment::CommentRepository;
pub use daily_report::DailyReportRepository;
pub use day_off::DayOffRepository;
pub use flex_hours::FlexHoursRepository;
pub use group::GroupRepository;
pub use holiday::HolidayRepository;
pub use leave_balance::LeaveBalanceRepository;
pub use notification::NotificationRepository;
pub use outbox::{OutboxRecord, OutboxRepository};
pub use overtime::OvertimeRepository;
pub use policy::PolicyRepository;
pub use project::ProjectRepository;
pub use report::{ReportArchiveRepository, ReportStatsRepository};
pub use request::RequestRepository;
pub use service_account::ServiceAccountRepository;
pub use ticket::TicketRepository;
pub use user::UserRepository;

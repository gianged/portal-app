//! One service per area, re-exported flat. Four groups:
//!
//! - core entities: user, group, project, request, ticket
//! - collaboration: chat, announcement, comment, notification
//! - attendance: daily_report, day_off, overtime, flex_hours, leave_balance,
//!   holiday, policy
//! - system context (no actor to gate, driven by a worker or the read plane):
//!   `AuditProjector`, `NotificationFanout`, `MaintenanceService`,
//!   `ReadPlaneService`, `ExtReadService`
//!
//! Actor-facing methods take the caller's `UserId` first and gate it through
//! `Permissions` before touching a repository; the system-context ones do not.

mod announcement;
mod audit;
mod chat;
mod comment;
mod daily_report;
mod day_off;
mod ext_read;
mod flex_hours;
mod group;
mod holiday;
mod leave_balance;
mod maintenance;
mod notification;
mod overtime;
mod policy;
mod project;
mod read_plane;
mod report;
mod request;
mod service_account;
mod ticket;
mod user;

pub use announcement::AnnouncementService;
pub use audit::{AuditProjector, AuditService};
pub use chat::{ChannelOverview, ChatIngest, ChatIngestConfig, ChatService};
pub use comment::CommentService;
pub use daily_report::DailyReportService;
pub use day_off::DayOffService;
pub use ext_read::ExtReadService;
pub use flex_hours::FlexHoursService;
pub use group::GroupService;
pub use holiday::HolidayService;
pub use leave_balance::LeaveBalanceService;
pub use maintenance::MaintenanceService;
pub use notification::{EmailNotifier, NotificationFanout, NotificationService};
pub use overtime::OvertimeService;
pub use policy::{PolicyProvider, PolicyService};
pub use project::ProjectService;
pub use read_plane::{Page, ReadPlaneService};
pub use report::{
    GeneratedReport, ReportArchivist, ReportAssembler, ReportService, StaffArchiveOutcome,
};
pub use request::RequestService;
pub use service_account::{CreatedServiceAccount, ServiceAccountService};
pub use ticket::TicketService;
pub use user::UserService;

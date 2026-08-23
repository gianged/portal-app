//! Use cases: the layer that orchestrates domain rules over the ports, and the
//! only place a business decision is made. Depends on `domain` and nothing else
//! in the workspace, so every service is testable against in-memory fakes.
//!
//! The module map:
//!
//! - [`service`] one type per area; each gates the actor, applies the domain
//!   transition, persists it, and emits the resulting event.
//! - [`commands`] the input structs those methods take, so a signature does not
//!   grow a dozen positional arguments.
//! - [`permissions`] the authz gate ([`Permissions`]) and the tuple writer
//!   ([`AccessProvisioner`]) that mirrors a state change into the org graph.
//! - [`events`] [`DomainEvent`] plus the bus that broadcasts and enqueues it.
//! - [`cache`] which projections are cached and which events drop them.
//! - [`repair`] post-commit obligations that failed inline, queued for a worker
//!   to reconcile.
//! - [`resilience`] the retry, backoff, circuit-breaker, spool, and supervision
//!   primitives every adapter call is wrapped in.
//! - [`error`] the boundary [`Error`] the composition roots translate.

// Lets the `macros` derives emit `::application::...` paths inside this crate.
extern crate self as application;

pub mod bootstrap;
pub mod cache;
pub mod commands;
pub mod error;
pub mod events;
pub mod permissions;
pub mod repair;
pub mod resilience;
pub mod service;

pub use cache::{CacheInvalidation, CacheLayer, Cacheable};
pub use error::{Error, Result};
pub use events::{DomainEvent, EventBus};
pub use permissions::{AccessProvisioner, Permissions};
pub use repair::{Created, Repair, RepairJob, RepairService};
pub use service::{
    AnnouncementService, AuditProjector, AuditService, ChannelOverview, ChatService,
    CommentService, CreatedServiceAccount, DailyReportService, DayOffService, EmailNotifier,
    ExtReadService, FlexHoursService, GeneratedReport, GroupService, HolidayService,
    LeaveBalanceService, MaintenanceService, NotificationFanout, NotificationService,
    OvertimeService, PolicyProvider, PolicyService, ProjectService, ReportArchivist,
    ReportAssembler, ReportService, RequestService, ServiceAccountService, StaffArchiveOutcome,
    TicketService, UserService,
};

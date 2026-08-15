//! Reporting, split by responsibility.
//!
//! [`ReportAssembler`] turns raw aggregate rows into the report structs,
//! [`ReportArchivist`] renders those structs to PDF and records the artifact,
//! and [`ReportService`] is the authorized facade the routes and workers call.

mod archivist;
mod assembler;
mod calendar;
mod facade;

pub use archivist::{GeneratedReport, ReportArchivist, StaffArchiveOutcome};
pub use assembler::ReportAssembler;
pub use facade::ReportService;

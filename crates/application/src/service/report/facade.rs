//! Authorized front door to reporting: gates the actor, then hands off to the
//! assembler or the archivist.

use std::sync::Arc;

use domain::{
    ids::UserId,
    model::{MonthlyReportData, Report, StaffMonthlyReport, YearlyReportData},
    repository::UserRepository,
};

use super::{
    archivist::{GeneratedReport, ReportArchivist, StaffArchiveOutcome},
    assembler::ReportAssembler,
    calendar,
};
use crate::{
    error::{Error, Result},
    permissions::Permissions,
};

/// Thin authorized facade over [`ReportAssembler`] and [`ReportArchivist`].
///
/// The actor-taking read/generate methods gate authorization internally
/// (Director/HR, or self / leader / admin for `staff_monthly`). The worker
/// entries (`generate_and_store_*`, `archive_*`) and the `*_unscoped` reads
/// behind the token-gated read plane run in system context with no actor.
pub struct ReportService {
    assembler: Arc<ReportAssembler>,
    archivist: Arc<ReportArchivist>,
    users: Arc<dyn UserRepository>,
    perms: Arc<Permissions>,
}

impl ReportService {
    #[must_use]
    pub fn new(
        assembler: Arc<ReportAssembler>,
        archivist: Arc<ReportArchivist>,
        users: Arc<dyn UserRepository>,
        perms: Arc<Permissions>,
    ) -> Self {
        Self {
            assembler,
            archivist,
            users,
            perms,
        }
    }

    /// System-level entry for the token-gated read plane; no actor gate.
    ///
    /// # Errors
    /// Returns `Validation` for an invalid month, or a repository error.
    #[tracing::instrument(skip_all)]
    pub(crate) async fn monthly_stats_unscoped(
        &self,
        year: i32,
        month: u8,
    ) -> Result<MonthlyReportData> {
        self.assembler
            .assemble_monthly(calendar::month_period(year, month)?)
            .await
    }

    /// Aggregated monthly statistics for the dashboard. Director/HR only.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not Director/HR, `Validation` for an
    /// invalid month, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor))]
    pub async fn monthly_stats(
        &self,
        actor: UserId,
        year: i32,
        month: u8,
    ) -> Result<MonthlyReportData> {
        self.perms.require_admin(actor).await?;
        self.monthly_stats_unscoped(year, month).await
    }

    /// System-level entry for the token-gated read plane; no actor gate.
    ///
    /// # Errors
    /// Returns `Validation` for an invalid year, or a repository error.
    #[tracing::instrument(skip_all)]
    pub(crate) async fn yearly_stats_unscoped(&self, year: i32) -> Result<YearlyReportData> {
        self.assembler.assemble_yearly(year).await
    }

    /// Aggregated yearly growth for the dashboard. Director/HR only.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not Director/HR, `Validation` for an
    /// invalid year, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor))]
    pub async fn yearly_stats(&self, actor: UserId, year: i32) -> Result<YearlyReportData> {
        self.perms.require_admin(actor).await?;
        self.yearly_stats_unscoped(year).await
    }

    /// A single staff member's monthly report. The actor may view their own report,
    /// a report for a member of a group they lead, or (as HR/Director) anyone's.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor may not view the subject's report,
    /// `Validation` for an invalid month, or a repository / service error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, subject = ?subject, year, month))]
    pub async fn staff_monthly(
        &self,
        actor: UserId,
        subject: UserId,
        year: i32,
        month: u8,
    ) -> Result<StaffMonthlyReport> {
        if actor != subject {
            match self.perms.require_leader_of_member(actor, subject).await {
                Ok(()) => {}
                Err(Error::Forbidden) => self.perms.require_admin(actor).await?,
                Err(e) => return Err(e),
            }
        }

        self.assembler
            .assemble_staff_monthly(subject, calendar::month_period(year, month)?)
            .await
    }

    /// Generates (or returns the existing) monthly PDF, storing the artifact
    /// credited to the actor. Director/HR only; the scheduler goes through
    /// [`Self::generate_and_store_monthly`] instead.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not Director/HR, `Validation` for an
    /// invalid month, or a repository, storage, or render error.
    #[tracing::instrument(skip_all, fields(actor = ?actor))]
    pub async fn generate_monthly(&self, actor: UserId, year: i32, month: u8) -> Result<Report> {
        self.perms.require_admin(actor).await?;
        let period = calendar::month_period(year, month)?;
        Ok(self
            .archivist
            .store_monthly(period, Some(actor))
            .await?
            .report)
    }

    /// Generates (or returns the existing) yearly PDF, storing the artifact
    /// credited to the actor. Director/HR only.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not Director/HR, `Validation` for an
    /// invalid year, or a repository, storage, or render error.
    #[tracing::instrument(skip_all, fields(actor = ?actor))]
    pub async fn generate_yearly(&self, actor: UserId, year: i32) -> Result<Report> {
        self.perms.require_admin(actor).await?;
        let period = calendar::year_period(year)?;
        Ok(self
            .archivist
            .store_yearly(period, year, Some(actor))
            .await?
            .report)
    }

    /// Worker entry: idempotently generate and store the company monthly report.
    /// The returned `created` flag lets the scheduler email only on first creation.
    ///
    /// # Errors
    /// Returns `Validation` for an invalid month, or a repository, storage, or
    /// render error.
    #[tracing::instrument(skip_all)]
    pub async fn generate_and_store_monthly(
        &self,
        year: i32,
        month: u8,
    ) -> Result<GeneratedReport> {
        let period = calendar::month_period(year, month)?;
        self.archivist.store_monthly(period, None).await
    }

    /// Worker entry: idempotently render and archive one staff member's monthly
    /// PDF. Returns `true` when this call created the artifact.
    ///
    /// # Errors
    /// Returns `NotFound` for an unknown subject, `Validation` for an invalid
    /// month, or a repository, storage, or render error.
    #[tracing::instrument(skip_all, fields(subject = ?subject, year, month))]
    pub async fn generate_and_store_staff_monthly(
        &self,
        subject: UserId,
        year: i32,
        month: u8,
    ) -> Result<bool> {
        let user = self
            .users
            .find_by_id(subject)
            .await?
            .ok_or(Error::NotFound("user"))?;
        self.archivist
            .store_staff_monthly(&user, calendar::month_period(year, month)?)
            .await
    }

    /// Worker entry: archive the monthly PDF for every active user. Idempotent;
    /// a per-user failure is logged and counted, never sinks the sweep.
    ///
    /// # Errors
    /// Returns `Validation` for an invalid month, or a repository error from the
    /// user listing itself.
    #[tracing::instrument(skip_all, fields(year, month))]
    pub async fn archive_staff_monthly_reports(
        &self,
        year: i32,
        month: u8,
    ) -> Result<StaffArchiveOutcome> {
        self.archivist
            .archive_staff_monthly_reports(calendar::month_period(year, month)?)
            .await
    }

    /// Lists archived company/group reports, newest first. Director/HR only.
    /// Staff-scoped artifacts are excluded; they are private to the subject's
    /// report path.
    ///
    /// # Errors
    /// Returns `Forbidden` if the actor is not Director/HR, or a repository error.
    #[tracing::instrument(skip_all, fields(actor = ?actor, limit = ?limit))]
    pub async fn list_reports(&self, actor: UserId, limit: u32) -> Result<Vec<Report>> {
        self.perms.require_admin(actor).await?;
        self.archivist.list(limit).await
    }

    /// Director/HR recipients for the scheduled report mail.
    ///
    /// # Errors
    /// Returns a repository error.
    #[tracing::instrument(skip_all)]
    pub async fn list_admin_recipients(&self) -> Result<Vec<(String, UserId)>> {
        let users = self.users.list_with_system_role().await?;
        Ok(users.into_iter().map(|u| (u.email, u.id)).collect())
    }
}

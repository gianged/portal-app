//! Artifact half of reporting: render a [`ReportAssembler`] payload to PDF,
//! put the bytes in file storage, and record the metadata row.

use std::sync::Arc;

use domain::{
    error::RenderError,
    ids::{ReportId, UserId},
    model::{Period, Report, ReportKind, ReportScope, User},
    ports::{file_storage::FileStorage, report_renderer::ReportRenderer},
    repository::{ReportArchiveRepository, UserRepository},
};
use time::OffsetDateTime;
use tokio::task;
use uuid::Uuid;

use super::assembler::ReportAssembler;
use crate::error::{Error, Result};

const CONTENT_TYPE: &str = "application/pdf";

/// Outcome of a store-and-generate call: the metadata, the PDF bytes, and whether
/// this call actually created the artifact (vs returning an existing one).
pub struct GeneratedReport {
    pub report: Report,
    pub bytes: Vec<u8>,
    pub created: bool,
}

/// Tally of a per-staff archival sweep; one bucket per active user processed.
#[derive(Debug, Clone, Copy, Default)]
pub struct StaffArchiveOutcome {
    pub created: u32,
    pub skipped: u32,
    pub failed: u32,
}

/// Scope and attribution of a stored report: company-wide (optionally credited
/// to the requesting actor) or private to one staff member.
enum Attribution {
    Company { generated_by: Option<UserId> },
    Staff(UserId),
}

/// Renders and archives report PDFs. Every store is idempotent per period: an
/// artifact already on file is returned or skipped, never rebuilt. Runs in
/// system context; the actor gate lives in [`ReportService`](super::ReportService).
pub struct ReportArchivist {
    archive: Arc<dyn ReportArchiveRepository>,
    renderer: Arc<dyn ReportRenderer>,
    storage: Arc<dyn FileStorage>,
    // paged by the per-staff sweep
    users: Arc<dyn UserRepository>,
    assembler: Arc<ReportAssembler>,
}

impl ReportArchivist {
    #[must_use]
    pub fn new(
        archive: Arc<dyn ReportArchiveRepository>,
        renderer: Arc<dyn ReportRenderer>,
        storage: Arc<dyn FileStorage>,
        users: Arc<dyn UserRepository>,
        assembler: Arc<ReportAssembler>,
    ) -> Self {
        Self {
            archive,
            renderer,
            storage,
            users,
            assembler,
        }
    }

    /// Stores the PDF bytes and inserts the archive row.
    async fn persist(
        &self,
        period: Period,
        kind: ReportKind,
        attribution: Attribution,
        storage_key: String,
        bytes: Vec<u8>,
    ) -> Result<Report> {
        let size_bytes = bytes.len() as u64;
        self.storage.put(&storage_key, CONTENT_TYPE, bytes).await?;
        let (scope, subject, generated_by) = match attribution {
            Attribution::Company { generated_by } => (ReportScope::Company, None, generated_by),
            Attribution::Staff(subject) => (ReportScope::Staff, Some(subject), None),
        };
        let report = Report {
            id: ReportId(Uuid::now_v7()),
            kind,
            scope,
            group_id: None,
            subject_user_id: subject,
            period_start: period.start,
            period_end: period.end,
            storage_key,
            content_type: CONTENT_TYPE.to_owned(),
            size_bytes,
            generated_by,
            generated_at: OffsetDateTime::now_utc(),
        };
        self.archive.insert(&report).await?;
        Ok(report)
    }

    /// Idempotently renders and archives the company monthly PDF, crediting
    /// `generated_by` when an actor asked for it.
    ///
    /// # Errors
    /// Returns a repository, storage, or render error.
    pub async fn store_monthly(
        &self,
        period: Period,
        generated_by: Option<UserId>,
    ) -> Result<GeneratedReport> {
        if let Some(report) = self
            .archive
            .find_by_period(ReportKind::Monthly, period.start)
            .await?
        {
            let bytes = self.storage.get(&report.storage_key).await?;
            return Ok(GeneratedReport {
                report,
                bytes,
                created: false,
            });
        }
        let data = self.assembler.assemble_monthly(period).await?;
        let renderer = self.renderer.clone();
        let bytes = task::spawn_blocking(move || renderer.render_monthly(&data))
            .await
            .map_err(|e| Error::Render(RenderError::Backend(e.to_string())))??;
        let (y, m) = (period.start.year(), u8::from(period.start.month()));
        let storage_key = format!("reports/monthly/{y:04}-{m:02}/company.pdf");
        let report = self
            .persist(
                period,
                ReportKind::Monthly,
                Attribution::Company { generated_by },
                storage_key,
                bytes.clone(),
            )
            .await?;
        Ok(GeneratedReport {
            report,
            bytes,
            created: true,
        })
    }

    /// Idempotently renders and archives one staff member's monthly PDF; `true`
    /// when this call created the artifact, `false` when it already existed.
    ///
    /// # Errors
    /// Returns a repository, storage, or render error.
    pub async fn store_staff_monthly(&self, subject: &User, period: Period) -> Result<bool> {
        if self
            .archive
            .find_by_period_for_subject(ReportKind::Monthly, period.start, subject.id)
            .await?
            .is_some()
        {
            return Ok(false);
        }
        let data = self
            .assembler
            .assemble_staff_monthly(subject.id, period)
            .await?;
        let renderer = self.renderer.clone();
        let name = subject.full_name.clone();
        let bytes = task::spawn_blocking(move || renderer.render_staff_monthly(&name, &data))
            .await
            .map_err(|e| Error::Render(RenderError::Backend(e.to_string())))??;
        let (y, m) = (period.start.year(), u8::from(period.start.month()));
        let storage_key = format!("reports/monthly/{y:04}-{m:02}/staff/{}.pdf", subject.id.0);
        self.persist(
            period,
            ReportKind::Monthly,
            Attribution::Staff(subject.id),
            storage_key,
            bytes,
        )
        .await?;
        Ok(true)
    }

    /// Idempotently renders and archives the company yearly PDF, crediting
    /// `generated_by` when an actor asked for it.
    ///
    /// # Errors
    /// Returns a repository, storage, or render error.
    pub async fn store_yearly(
        &self,
        period: Period,
        year: i32,
        generated_by: Option<UserId>,
    ) -> Result<GeneratedReport> {
        if let Some(report) = self
            .archive
            .find_by_period(ReportKind::Yearly, period.start)
            .await?
        {
            let bytes = self.storage.get(&report.storage_key).await?;
            return Ok(GeneratedReport {
                report,
                bytes,
                created: false,
            });
        }
        let data = self.assembler.assemble_yearly(year).await?;
        let renderer = self.renderer.clone();
        let bytes = task::spawn_blocking(move || renderer.render_yearly(&data))
            .await
            .map_err(|e| Error::Render(RenderError::Backend(e.to_string())))??;
        let storage_key = format!("reports/yearly/{year:04}/company.pdf");
        let report = self
            .persist(
                period,
                ReportKind::Yearly,
                Attribution::Company { generated_by },
                storage_key,
                bytes.clone(),
            )
            .await?;
        Ok(GeneratedReport {
            report,
            bytes,
            created: true,
        })
    }

    /// Archives the monthly PDF for every active user. Idempotent; a per-user
    /// failure is logged and counted, never sinks the sweep.
    ///
    /// # Errors
    /// Returns a repository error from the user listing itself.
    pub async fn archive_staff_monthly_reports(
        &self,
        period: Period,
    ) -> Result<StaffArchiveOutcome> {
        const PAGE: u32 = 200;
        let mut outcome = StaffArchiveOutcome::default();
        let mut offset = 0_u32;
        loop {
            let page = self.users.list_active(PAGE, offset, None).await?;
            let page_len = page.len();
            for user in page {
                match self.store_staff_monthly(&user, period).await {
                    Ok(true) => outcome.created += 1,
                    Ok(false) => outcome.skipped += 1,
                    Err(e) => {
                        outcome.failed += 1;
                        tracing::error!(error = %e, subject = ?user.id, "staff report archival failed");
                    }
                }
            }
            if page_len < PAGE as usize {
                break;
            }
            offset += PAGE;
        }
        Ok(outcome)
    }

    /// Archived company/group reports, newest first. Staff-scoped artifacts are
    /// excluded; they are private to the subject's report path.
    ///
    /// # Errors
    /// Returns a repository error.
    pub async fn list(&self, limit: u32) -> Result<Vec<Report>> {
        Ok(self.archive.list(limit).await?)
    }
}

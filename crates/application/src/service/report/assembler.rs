//! Aggregation half of reporting: raw rows from the stats repository joined
//! with the leave/flex services into the report structs.

use std::{collections::HashMap, sync::Arc};

use domain::{
    ids::UserId,
    model::{
        GroupReportRow, GrowthPoint, GrowthSeries, MonthlyReportData, Period, StaffMonthlyReport,
        StaffSummary, YearlyReportData, YearlyTotals,
    },
    repository::ReportStatsRepository,
};

use super::calendar;
use crate::{
    error::{Error, Result},
    service::{FlexHoursService, LeaveBalanceService},
};

/// A project counts as "stuck" if on hold, or active with no update in this many days.
const STUCK_DAYS: i32 = 14;

/// Round and clamp a percentage value into the 0-100 range.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn pct(v: f64) -> u8 {
    v.clamp(0.0, 100.0).round() as u8
}

/// Builds report data from the aggregate queries. No authorization gate of its
/// own: callers either check the actor first or run in system context.
pub struct ReportAssembler {
    stats: Arc<dyn ReportStatsRepository>,
    // per-staff report: work pct + flex reconciliation
    leave: Arc<LeaveBalanceService>,
    flex: Arc<FlexHoursService>,
}

impl ReportAssembler {
    #[must_use]
    pub fn new(
        stats: Arc<dyn ReportStatsRepository>,
        leave: Arc<LeaveBalanceService>,
        flex: Arc<FlexHoursService>,
    ) -> Self {
        Self { stats, leave, flex }
    }

    /// Assembles one user's monthly report.
    ///
    /// # Errors
    /// Returns `Validation` for an unrepresentable period, or a repository /
    /// service error.
    pub async fn assemble_staff_monthly(
        &self,
        subject: UserId,
        period: Period,
    ) -> Result<StaffMonthlyReport> {
        let year = period.start.year();
        let month = u8::from(period.start.month());
        // Balance as of the last day of the report month.
        let asof = period
            .end
            .date()
            .previous_day()
            .ok_or_else(|| Error::Validation("invalid report period".into()))?;

        let stats = self.stats.staff_monthly_stats(subject, period).await?;
        let work_percentage = pct(self.leave.work_percentage(subject, year, month).await?);
        let flex_month_delta = self.flex.month_delta(subject, year, month).await?;
        let balance_remaining = self.leave.available(subject, asof).await?;

        Ok(StaffMonthlyReport {
            user_id: subject,
            period,
            stats,
            flex_month_delta,
            work_percentage,
            balance_remaining,
        })
    }

    /// Assembles the company-wide monthly report: one row per group plus the
    /// ticket and staff summaries.
    ///
    /// # Errors
    /// Returns a repository error.
    pub async fn assemble_monthly(&self, period: Period) -> Result<MonthlyReportData> {
        let projects = self
            .stats
            .project_stats_by_group(period, STUCK_DAYS)
            .await?;
        let requests = self.stats.request_stats_by_group(period).await?;
        let staff = self.stats.staff_stats_by_group(period).await?;
        let tickets = self.stats.ticket_stats(period).await?;
        let company = self.stats.company_staff_stats(period).await?;

        let req_by_group: HashMap<_, _> = requests.iter().map(|r| (r.group_id, r)).collect();
        let staff_by_group: HashMap<_, _> = staff.iter().map(|s| (s.group_id, s)).collect();

        let mut groups = Vec::with_capacity(projects.len());
        let mut per_group = Vec::with_capacity(projects.len());
        for p in &projects {
            let r = req_by_group.get(&p.group_id).copied();
            let headcount = staff_by_group.get(&p.group_id).map_or(0, |s| s.headcount);
            let requests_total = r.map_or(0, |r| r.total);
            let requests_completed = r.map_or(0, |r| r.completed);
            let requests_open = r.map_or(0, |r| r.open);
            let request_completion_pct = if requests_total > 0 {
                pct(f64::from(requests_completed) / f64::from(requests_total) * 100.0)
            } else {
                0
            };
            groups.push(GroupReportRow {
                group_id: p.group_id,
                group_name: p.group_name.clone(),
                group_kind: p.group_kind,
                projects_total: p.total,
                projects_completed: p.completed,
                projects_active: p.active,
                projects_on_hold: p.on_hold,
                projects_planning: p.planning,
                projects_cancelled: p.cancelled,
                projects_stuck: p.stuck,
                avg_project_progress: p.avg_progress,
                requests_total,
                requests_completed,
                requests_open,
                request_completion_pct,
                headcount,
            });
            per_group.push((p.group_id, p.group_name.clone(), headcount));
        }

        let staff_summary = StaffSummary {
            company_headcount: company.active_users,
            new_joiners: company.new_active_users,
            deactivations: company.deactivated_users,
            per_group,
        };

        Ok(MonthlyReportData {
            period,
            groups,
            tickets,
            staff: staff_summary,
        })
    }

    /// Assembles the yearly growth series and its running totals.
    ///
    /// # Errors
    /// Returns `Validation` for an unrepresentable year, or a repository error.
    pub async fn assemble_yearly(&self, year: i32) -> Result<YearlyReportData> {
        let buckets = self.stats.monthly_growth(year).await?;
        let company = self
            .stats
            .company_staff_stats(calendar::year_period(year)?)
            .await?;

        let mut growth = GrowthSeries {
            headcount: Vec::new(),
            new_joiners: Vec::new(),
            tickets_created: Vec::new(),
            projects_completed: Vec::new(),
            requests_completed: Vec::new(),
        };
        let (mut new_hires, mut departures) = (0_u32, 0_u32);
        let (mut tickets_created, mut projects_completed, mut requests_completed) =
            (0_u32, 0_u32, 0_u32);
        let mut net = 0_i32;
        for b in &buckets {
            let point = |value: i64| GrowthPoint {
                year: b.year,
                month: b.month,
                value,
            };
            growth
                .headcount
                .push(point(i64::from(b.headcount_delta_cum)));
            growth.new_joiners.push(point(i64::from(b.new_joiners)));
            growth
                .tickets_created
                .push(point(i64::from(b.tickets_created)));
            growth
                .projects_completed
                .push(point(i64::from(b.projects_completed)));
            growth
                .requests_completed
                .push(point(i64::from(b.requests_completed)));
            new_hires += b.new_joiners;
            departures += b.deactivations;
            tickets_created += b.tickets_created;
            projects_completed += b.projects_completed;
            requests_completed += b.requests_completed;
            net = b.headcount_delta_cum;
        }

        Ok(YearlyReportData {
            year,
            growth,
            totals: YearlyTotals {
                company_headcount: company.active_users,
                net_headcount_change: net,
                new_hires,
                departures,
                tickets_created,
                projects_completed,
                requests_completed,
            },
        })
    }
}

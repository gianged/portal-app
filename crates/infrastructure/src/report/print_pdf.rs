use time::{Month, OffsetDateTime};

use domain::{
    error::RenderError,
    model::{
        GroupReportRow, MonthlyReportData, StaffMonthlyReport, StaffSummary, TicketStats,
        YearlyReportData,
    },
    ports::report_renderer::ReportRenderer,
};

use super::{
    canvas::{self, CONTENT_W, Canvas, MARGIN},
    labels::{self, MONTHS},
};

// Monthly per-group table column x-offsets (mm from left edge).
const COL_GROUP: f64 = MARGIN;
const COL_PROJ: f64 = MARGIN + 52.0;
const COL_PROG: f64 = MARGIN + 78.0;
const COL_STUCK: f64 = MARGIN + 96.0;
const COL_REQ: f64 = MARGIN + 116.0;
const COL_STAFF: f64 = MARGIN + 150.0;

fn group_table_header(c: &mut Canvas) {
    c.ensure(8.0);
    c.text(COL_GROUP, c.y, 8.0, canvas::muted(), "Group");
    c.text(COL_PROJ, c.y, 8.0, canvas::muted(), "Projects");
    c.text(COL_PROG, c.y, 8.0, canvas::muted(), "Avg %");
    c.text(COL_STUCK, c.y, 8.0, canvas::muted(), "Stuck");
    c.text(COL_REQ, c.y, 8.0, canvas::muted(), "Requests");
    c.text(COL_STAFF, c.y, 8.0, canvas::muted(), "Staff");
    c.advance(2.0);
    c.polyline(
        &[(MARGIN, c.y + 0.5), (MARGIN + CONTENT_W, c.y + 0.5)],
        canvas::hairline(),
        0.4,
    );
    c.advance(5.0);
}

fn group_table(c: &mut Canvas, groups: &[GroupReportRow]) {
    group_table_header(c);
    for g in groups {
        if c.ensure(6.5) {
            group_table_header(c);
        }
        c.text(
            COL_GROUP,
            c.y,
            8.5,
            canvas::ink(),
            &canvas::truncate(&g.group_name, 26),
        );
        c.text(
            COL_PROJ,
            c.y,
            8.5,
            canvas::ink(),
            &format!("{}/{}", g.projects_completed, g.projects_total),
        );
        c.text(
            COL_PROG,
            c.y,
            8.5,
            canvas::ink(),
            &format!("{}%", g.avg_project_progress),
        );
        let stuck_color = if g.projects_stuck > 0 {
            canvas::danger()
        } else {
            canvas::muted()
        };
        c.text(
            COL_STUCK,
            c.y,
            8.5,
            stuck_color,
            &g.projects_stuck.to_string(),
        );
        c.text(
            COL_REQ,
            c.y,
            8.5,
            canvas::ink(),
            &format!(
                "{}/{} ({}%)",
                g.requests_completed, g.requests_total, g.request_completion_pct
            ),
        );
        c.text(COL_STAFF, c.y, 8.5, canvas::ink(), &g.headcount.to_string());
        c.advance(6.5);
    }
}

fn tickets_section(c: &mut Canvas, t: &TicketStats) {
    c.subheading("IT Tickets");
    c.caption(&format!(
        "Created in period: {}    Resolved in period: {}{}",
        t.created_in_period,
        t.resolved_in_period,
        t.avg_resolve_hours
            .map(|h| format!("    Avg resolve: {h:.1}h"))
            .unwrap_or_default()
    ));
    let by_cat: Vec<(String, f64)> = t
        .by_category
        .iter()
        .map(|(cat, n)| {
            (
                labels::ticket_category_label(*cat).to_owned(),
                f64::from(*n),
            )
        })
        .collect();
    c.bar_chart(&by_cat, &canvas::accent(), CONTENT_W, 38.0);

    let status_line = t
        .by_status
        .iter()
        .map(|(s, n)| format!("{}: {n}", labels::ticket_status_label(*s)))
        .collect::<Vec<_>>()
        .join("    ");
    c.caption(&status_line);
}

fn staff_section(c: &mut Canvas, s: &StaffSummary) {
    c.subheading("Staff");
    c.caption(&format!(
        "Company headcount: {}    New joiners: {}    Deactivations: {}",
        s.company_headcount, s.new_joiners, s.deactivations
    ));
}

fn period_label(start: OffsetDateTime) -> (i32, Month) {
    (start.year(), start.month())
}

/// printpdf renderer for the company reports.
pub struct PrintPdfReportRenderer;

impl PrintPdfReportRenderer {
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

impl Default for PrintPdfReportRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl ReportRenderer for PrintPdfReportRenderer {
    fn render_monthly(&self, data: &MonthlyReportData) -> Result<Vec<u8>, RenderError> {
        let mut c = Canvas::new();
        let (y, m) = period_label(data.period.start);
        c.heading(&format!("Monthly Report — {} {y}", labels::month_name(m)));
        c.caption("Company-wide activity across all groups");
        c.advance(2.0);

        c.subheading("Groups");
        group_table(&mut c, &data.groups);

        tickets_section(&mut c, &data.tickets);
        staff_section(&mut c, &data.staff);

        Ok(c.finish("Monthly Report"))
    }

    #[allow(clippy::cast_precision_loss)]
    fn render_yearly(&self, data: &YearlyReportData) -> Result<Vec<u8>, RenderError> {
        let mut c = Canvas::new();
        c.heading(&format!("Yearly Report — {}", data.year));
        c.caption("Year-over-year growth across the company");
        c.advance(2.0);

        let t = &data.totals;
        c.subheading("Headline");
        c.caption(&format!(
            "Headcount: {}  (net {:+})    New hires: {}    Departures: {}",
            t.company_headcount, t.net_headcount_change, t.new_hires, t.departures
        ));
        c.caption(&format!(
            "Tickets: {}    Projects completed: {}    Requests completed: {}",
            t.tickets_created, t.projects_completed, t.requests_completed
        ));

        let labels: Vec<String> = MONTHS
            .iter()
            .map(|m| labels::month_abbr(*m).to_owned())
            .collect();
        let headcount: Vec<f64> = data
            .growth
            .headcount
            .iter()
            .map(|p| p.value as f64)
            .collect();
        let tickets: Vec<f64> = data
            .growth
            .tickets_created
            .iter()
            .map(|p| p.value as f64)
            .collect();

        c.subheading("Headcount growth (cumulative net)");
        c.line_chart(
            &[("Headcount", headcount, canvas::accent())],
            &labels,
            CONTENT_W,
            42.0,
        );

        c.subheading("Activity over the year");
        let projects: Vec<f64> = data
            .growth
            .projects_completed
            .iter()
            .map(|p| p.value as f64)
            .collect();
        let requests: Vec<f64> = data
            .growth
            .requests_completed
            .iter()
            .map(|p| p.value as f64)
            .collect();
        c.line_chart(
            &[
                ("Tickets", tickets, canvas::warning()),
                ("Projects done", projects, canvas::success()),
                ("Requests done", requests, canvas::accent()),
            ],
            &labels,
            CONTENT_W,
            42.0,
        );

        Ok(c.finish("Yearly Report"))
    }

    fn render_staff_monthly(
        &self,
        subject_name: &str,
        data: &StaffMonthlyReport,
    ) -> Result<Vec<u8>, RenderError> {
        let mut c = Canvas::new();
        let (y, m) = period_label(data.period.start);
        c.heading(&format!("Staff Report — {} {y}", labels::month_name(m)));
        c.caption(&format!(
            "{} — monthly attendance and workload",
            canvas::truncate(subject_name, 60)
        ));
        c.advance(2.0);

        c.subheading("Attendance");
        c.caption(&format!(
            "Days reported: {}    Work percentage: {}%    Overtime: {:.1}h",
            data.stats.days_reported, data.work_percentage, data.stats.overtime_hours
        ));
        c.caption(&format!(
            "Hours — request work: {:.1}    Learning: {:.1}    Other: {:.1}",
            data.stats.hours_request_work, data.stats.hours_learning, data.stats.hours_other
        ));

        c.subheading("Leave");
        if data.stats.leave_days_by_kind.is_empty() {
            c.caption("No leave taken this month");
        } else {
            let by_kind = data
                .stats
                .leave_days_by_kind
                .iter()
                .map(|(kind, days)| format!("{}: {days:.1}", labels::leave_kind_label(*kind)))
                .collect::<Vec<_>>()
                .join("    ");
            c.caption(&by_kind);
        }
        c.caption(&format!(
            "Balance remaining: {:.1}    Expiring soon: {:.1}",
            data.balance_remaining, data.stats.balance_expiring_soon
        ));

        c.subheading("Flexible hours");
        c.caption(&format!(
            "Flex days: {}    Month delta: {:+.1}h",
            data.stats.flex_days, data.flex_month_delta
        ));

        c.subheading("Requests");
        c.caption(&format!(
            "Completed: {}    Open: {}    Avg progress: {}%",
            data.stats.requests_completed,
            data.stats.requests_open,
            data.stats.avg_request_progress
        ));

        Ok(c.finish("Staff Monthly Report"))
    }
}

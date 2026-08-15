//! Display labels for calendar months and report enum variants.

use time::Month;

use domain::model::{DayOffKind, TicketCategory, TicketStatus};

pub(super) const MONTHS: [Month; 12] = [
    Month::January,
    Month::February,
    Month::March,
    Month::April,
    Month::May,
    Month::June,
    Month::July,
    Month::August,
    Month::September,
    Month::October,
    Month::November,
    Month::December,
];

pub(super) fn month_name(m: Month) -> &'static str {
    match m {
        Month::January => "January",
        Month::February => "February",
        Month::March => "March",
        Month::April => "April",
        Month::May => "May",
        Month::June => "June",
        Month::July => "July",
        Month::August => "August",
        Month::September => "September",
        Month::October => "October",
        Month::November => "November",
        Month::December => "December",
    }
}

pub(super) fn month_abbr(m: Month) -> &'static str {
    match m {
        Month::January => "Jan",
        Month::February => "Feb",
        Month::March => "Mar",
        Month::April => "Apr",
        Month::May => "May",
        Month::June => "Jun",
        Month::July => "Jul",
        Month::August => "Aug",
        Month::September => "Sep",
        Month::October => "Oct",
        Month::November => "Nov",
        Month::December => "Dec",
    }
}

pub(super) fn ticket_status_label(s: TicketStatus) -> &'static str {
    match s {
        TicketStatus::Open => "Open",
        TicketStatus::Triaged => "Triaged",
        TicketStatus::Assigned => "Assigned",
        TicketStatus::InProgress => "In progress",
        TicketStatus::Resolved => "Resolved",
        TicketStatus::Closed => "Closed",
        TicketStatus::Reopened => "Reopened",
    }
}

pub(super) fn ticket_category_label(c: TicketCategory) -> &'static str {
    match c {
        TicketCategory::Hardware => "Hardware",
        TicketCategory::Software => "Software",
        TicketCategory::Access => "Access",
        TicketCategory::Other => "Other",
    }
}

pub(super) fn leave_kind_label(k: DayOffKind) -> &'static str {
    match k {
        DayOffKind::AnnualLeave => "Annual leave",
        DayOffKind::SickLeave => "Sick leave",
        DayOffKind::UnpaidLeave => "Unpaid leave",
        DayOffKind::Remote => "Remote",
        DayOffKind::Other => "Other",
    }
}

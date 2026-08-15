//! Day-off UI: a request form + "my time off" list (with cancel), and approval
//! queues for leaders (any kind) and HR (annual leave). The server is the real
//! authorization gate.

use leptos::prelude::*;

use shared::dto::day_off::{
    CreateDayOffRequest, DayOffDto, DayOffKind, DayOffStatus, DecideDayOffRequest,
};
use shared::dto::leave_balance::LeaveBalanceDto;
use shared::validation::day_off;

use crate::api::error::FrontendError;
use crate::features::approvals::{ApprovalQueues, HrQueue, LeaderQueue};
use crate::features::day_off::api;
use crate::features::leave::api as leave_api;
use crate::features::ui;
use crate::primitives::button::{Button, ButtonSize, ButtonVariant};
use crate::primitives::card::Card;
use crate::primitives::checkbox::Checkbox;
use crate::primitives::input::{FieldError, FieldLabel, Input};
use crate::primitives::select::Select;
use crate::primitives::stack::{Gap, Stack};
use crate::state::toast::ToastState;
use crate::theme::{self, space};
use crate::util::date;
use crate::util::load::{self, Loadable};
use crate::util::mutate::{Invalidate, mutate, mutate_reporting};

/// Date span and working-day count, the half both row lines share.
fn span_line(day_off: &DayOffDto) -> String {
    let span = if day_off.start_date == day_off.end_date {
        date::to_iso(day_off.start_date)
    } else {
        format!(
            "{} → {}",
            date::to_iso(day_off.start_date),
            date::to_iso(day_off.end_date)
        )
    };
    format!("{} · {} day(s)", span, day_off.days)
}

// --- request + my list ---

#[component]
pub fn TimeOff() -> impl IntoView {
    let toast = use_context::<ToastState>().expect("ToastState context");

    let kind = RwSignal::new(DayOffKind::AnnualLeave.as_str().to_string());
    let start = RwSignal::new(date::today_iso());
    let end = RwSignal::new(date::today_iso());
    let start_half = RwSignal::new(false);
    let end_half = RwSignal::new(false);
    let reason = RwSignal::new(String::new());
    let err = RwSignal::new(None::<String>);
    let saving = RwSignal::new(false);

    let mine: Loadable<Vec<DayOffDto>> = Loadable::new();
    let tick = Invalidate::new();
    Effect::new(move |_| {
        let _ = tick.get();
        let (from, to) = date::attendance_window();
        load::load(mine, async move { api::list_mine(&from, &to).await });
    });

    // Available balance, surfaced when requesting annual leave.
    let balance: Loadable<LeaveBalanceDto> = Loadable::new();
    Effect::new(move |_| load::load(balance, leave_api::my_balance()));

    let submit = Callback::new(move |_| {
        let (Some(start_date), Some(end_date)) = (
            date::from_iso(&start.get_untracked()),
            date::from_iso(&end.get_untracked()),
        ) else {
            err.set(Some("Pick valid start and end dates".into()));
            return;
        };
        let req = CreateDayOffRequest {
            kind: DayOffKind::from_wire(&kind.get_untracked()).unwrap_or(DayOffKind::Other),
            start_date,
            end_date,
            start_half: start_half.get_untracked(),
            end_half: end_half.get_untracked(),
            reason: reason.get_untracked(),
        };
        if let Err(e) = day_off::validate_day_off(&req) {
            err.set(Some(e.to_string()));
            return;
        }
        mutate_reporting(
            saving,
            toast,
            err,
            async move { api::create(&req).await },
            move |_| {
                toast.success("Leave requested");
                reason.set(String::new());
                tick.bump();
            },
        );
    });

    let on_changed = Callback::new(move |()| tick.bump());

    let grid = theme::class(format!(
        "display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: {g};",
        g = space::D4,
    ));
    let muted = ui::muted_class();

    view! {
        <Stack gap=Gap::Lg>
            <Card>
                <Stack gap=Gap::Md>
                    <div class=grid.clone()>
                        <div>
                            <FieldLabel for_id="do-kind">"Type"</FieldLabel>
                            <Select value=kind on_change=Callback::new(move |v| kind.set(v))>
                                {DayOffKind::ALL.into_iter().map(|k| view! {
                                    <option value=k.as_str()>{k.label()}</option>
                                }).collect_view()}
                            </Select>
                        </div>
                        <div>
                            {move || {
                                let annual = kind.get() == DayOffKind::AnnualLeave.as_str();
                                let muted = muted.clone();
                                annual.then(|| match balance.get() {
                                    Some(Ok(b)) => view! {
                                        <FieldLabel for_id="do-bal">"Available balance"</FieldLabel>
                                        <div class=muted.clone()>{format!("{} day(s)", b.available)}</div>
                                    }.into_any(),
                                    _ => ().into_any(),
                                })
                            }}
                        </div>
                    </div>
                    <div class=grid.clone()>
                        <div>
                            <FieldLabel for_id="do-start">"Start date"</FieldLabel>
                            <Input value=start on_input=Callback::new(move |v| start.set(v)) type_="date" />
                            <Checkbox checked=start_half on_change=Callback::new(move |v| start_half.set(v)) label="Half day (start)" />
                        </div>
                        <div>
                            <FieldLabel for_id="do-end">"End date"</FieldLabel>
                            <Input value=end on_input=Callback::new(move |v| end.set(v)) type_="date" />
                            <Checkbox checked=end_half on_change=Callback::new(move |v| end_half.set(v)) label="Half day (end)" />
                        </div>
                    </div>
                    <div>
                        <FieldLabel for_id="do-reason">"Reason"</FieldLabel>
                        <Input value=reason on_input=Callback::new(move |v| reason.set(v)) placeholder="Optional" />
                    </div>
                    {move || err.get().map(|m| view! { <FieldError message=m /> })}
                    <div>
                        <Button variant=ButtonVariant::Primary on_click=submit disabled=saving>
                            {move || if saving.get() { "Requesting…" } else { "Request leave" }}
                        </Button>
                    </div>
                </Stack>
            </Card>

            <Stack gap=Gap::Sm>
                {ui::eyebrow_title("My time off")}
                {move || match mine.get() {
                    None => load::note("Loading…"),
                    Some(Err(e)) => load::load_error(&e),
                    Some(Ok(list)) if list.is_empty() => load::note("No leave requests."),
                    Some(Ok(list)) => view! {
                        <Stack gap=Gap::Sm>
                            {list.into_iter().map(|d| view! {
                                <MyRow day_off=d on_changed=on_changed />
                            }).collect_view()}
                        </Stack>
                    }.into_any(),
                }}
            </Stack>
        </Stack>
    }
}

#[component]
fn MyRow(day_off: DayOffDto, on_changed: Callback<()>) -> impl IntoView {
    let toast = use_context::<ToastState>().expect("ToastState context");
    let busy = RwSignal::new(false);
    let id = day_off.id;
    let cancellable = matches!(
        day_off.status,
        DayOffStatus::Pending | DayOffStatus::LeaderApproved
    );

    let cancel = move |_| {
        mutate(busy, toast, api::cancel(id), move |_| {
            toast.success("Cancelled");
            on_changed.run(());
        });
    };

    let row = theme::class(format!(
        "display: flex; align-items: center; justify-content: space-between; gap: {g};",
        g = space::D3,
    ));
    let muted = ui::muted_class();
    let strong = ui::strong_class();
    let line = span_line(&day_off);

    view! {
        <Card>
            <div class=row>
                <div>
                    <span class=strong>{day_off.kind.label()}</span>
                    <span class=muted.clone()>{format!("  ·  {line}")}</span>
                    <span class=muted>{format!("  ·  {}", day_off.status.label())}</span>
                </div>
                {cancellable.then(|| view! {
                    <Button variant=ButtonVariant::Ghost size=ButtonSize::Sm
                        on_click=Callback::new(cancel) disabled=busy>
                        "Cancel"
                    </Button>
                })}
            </div>
        </Card>
    }
}

// --- approval queues ---

async fn leader_decide(
    day_off: DayOffDto,
    approve: bool,
    note: String,
) -> Result<DayOffDto, FrontendError> {
    api::leader_decision(day_off.id, &DecideDayOffRequest { approve, note }).await
}

async fn hr_decide(
    day_off: DayOffDto,
    approve: bool,
    note: String,
) -> Result<DayOffDto, FrontendError> {
    api::hr_decision(day_off.id, &DecideDayOffRequest { approve, note }).await
}

/// Requester, kind, span and reason, the line a queue row is judged on.
fn decide_summary(day_off: DayOffDto) -> AnyView {
    let muted = ui::muted_class();
    let strong = ui::strong_class();
    let reason = day_off.reason.clone();

    view! {
        <div>
            <span class=strong>{day_off.requester.full_name.clone()}</span>
            <span class=muted.clone()>{format!("  ·  {}", day_off.kind.label())}</span>
            <span class=muted.clone()>{format!("  ·  {}", span_line(&day_off))}</span>
        </div>
        {(!reason.is_empty()).then(|| view! { <div class=muted.clone()>{reason}</div> })}
    }
    .into_any()
}

#[component]
pub fn Approvals() -> impl IntoView {
    view! {
        <ApprovalQueues
            leader=|| view! {
                <LeaderQueue
                    field_id="do-grp"
                    prompt="Pick a group to review its pending leave."
                    fetch=api::leader_queue
                    summary=decide_summary
                    decide=leader_decide
                />
            }
            hr=|| view! {
                <HrQueue
                    title="HR queue (annual leave)"
                    fetch=api::hr_queue
                    summary=decide_summary
                    decide=hr_decide
                />
            }
        />
    }
}

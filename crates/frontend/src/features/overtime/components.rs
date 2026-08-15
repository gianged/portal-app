//! Overtime UI: a request form (showing the monthly cap from policy) + "my
//! overtime" list (with cancel), and approval queues for leaders and HR. The
//! server is the real authorization and cap gate.

use leptos::prelude::*;

use shared::dto::overtime::{
    CreateOvertimeRequest, DecideOvertimeRequest, OvertimeDto, OvertimeStatus,
};
use shared::dto::policy::PolicyDto;
use shared::validation::overtime;

use crate::api::error::FrontendError;
use crate::features::approvals::{ApprovalQueues, HrQueue, LeaderQueue};
use crate::features::overtime::api;
use crate::features::policy::api as policy_api;
use crate::features::ui;
use crate::primitives::button::{Button, ButtonSize, ButtonVariant};
use crate::primitives::card::Card;
use crate::primitives::input::{FieldError, FieldLabel, Input};
use crate::primitives::stack::{Gap, Stack};
use crate::state::toast::ToastState;
use crate::theme::{self, space};
use crate::util::date;
use crate::util::load::{self, Loadable};
use crate::util::mutate::{Invalidate, mutate, mutate_reporting};

/// Work date and hours, the half both row lines share.
fn work_line(overtime: &OvertimeDto) -> String {
    format!(
        "{} · {} hour(s)",
        date::to_iso(overtime.work_date),
        overtime.hours
    )
}

// --- request + my list ---

#[component]
pub fn Overtime() -> impl IntoView {
    let toast = use_context::<ToastState>().expect("ToastState context");

    let work_date = RwSignal::new(date::today_iso());
    let hours = RwSignal::new("1".to_string());
    let reason = RwSignal::new(String::new());
    let err = RwSignal::new(None::<String>);
    let saving = RwSignal::new(false);

    let mine: Loadable<Vec<OvertimeDto>> = Loadable::new();
    let tick = Invalidate::new();
    Effect::new(move |_| {
        let _ = tick.get();
        let (from, to) = date::attendance_window();
        load::load(mine, async move { api::list_mine(&from, &to).await });
    });

    // Monthly legal cap, surfaced from the attendance policy.
    let policy: Loadable<PolicyDto> = Loadable::new();
    Effect::new(move |_| load::load(policy, policy_api::get_policy()));

    let submit = Callback::new(move |_| {
        let Ok(parsed) = hours.get_untracked().trim().parse::<f64>() else {
            err.set(Some("Hours must be a number".into()));
            return;
        };
        let Some(wd) = date::from_iso(&work_date.get_untracked()) else {
            err.set(Some("Pick a valid work date".into()));
            return;
        };
        let req = CreateOvertimeRequest {
            work_date: wd,
            hours: parsed,
            reason: reason.get_untracked(),
        };
        if let Err(e) = overtime::validate_overtime(&req) {
            err.set(Some(e.to_string()));
            return;
        }
        mutate_reporting(
            saving,
            toast,
            err,
            async move { api::create(&req).await },
            move |_| {
                toast.success("Overtime requested");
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
                    {move || {
                        let muted = muted.clone();
                        match policy.get() {
                            Some(Ok(p)) => view! {
                                <div class=muted.clone()>
                                    {format!("Monthly overtime cap: {} hours", p.overtime_max_hours_per_month)}
                                </div>
                            }.into_any(),
                            _ => ().into_any(),
                        }
                    }}
                    <div class=grid.clone()>
                        <div>
                            <FieldLabel for_id="ot-date">"Work date"</FieldLabel>
                            <Input value=work_date on_input=Callback::new(move |v| work_date.set(v)) type_="date" />
                        </div>
                        <div>
                            <FieldLabel for_id="ot-hours">"Hours"</FieldLabel>
                            <Input value=hours on_input=Callback::new(move |v| hours.set(v)) type_="number" />
                        </div>
                    </div>
                    <div>
                        <FieldLabel for_id="ot-reason">"Reason"</FieldLabel>
                        <Input value=reason on_input=Callback::new(move |v| reason.set(v)) placeholder="Optional" />
                    </div>
                    {move || err.get().map(|m| view! { <FieldError message=m /> })}
                    <div>
                        <Button variant=ButtonVariant::Primary on_click=submit disabled=saving>
                            {move || if saving.get() { "Requesting…" } else { "Request overtime" }}
                        </Button>
                    </div>
                </Stack>
            </Card>

            <Stack gap=Gap::Sm>
                {ui::eyebrow_title("My overtime")}
                {move || match mine.get() {
                    None => load::note("Loading…"),
                    Some(Err(e)) => load::load_error(&e),
                    Some(Ok(list)) if list.is_empty() => load::note("No overtime requests."),
                    Some(Ok(list)) => view! {
                        <Stack gap=Gap::Sm>
                            {list.into_iter().map(|o| view! {
                                <MyRow overtime=o on_changed=on_changed />
                            }).collect_view()}
                        </Stack>
                    }.into_any(),
                }}
            </Stack>
        </Stack>
    }
}

#[component]
fn MyRow(overtime: OvertimeDto, on_changed: Callback<()>) -> impl IntoView {
    let toast = use_context::<ToastState>().expect("ToastState context");
    let busy = RwSignal::new(false);
    let id = overtime.id;
    let cancellable = matches!(
        overtime.status,
        OvertimeStatus::Pending | OvertimeStatus::LeaderApproved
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
    let line = work_line(&overtime);

    view! {
        <Card>
            <div class=row>
                <div>
                    <span class=strong>{line}</span>
                    <span class=muted>{format!("  ·  {}", overtime.status.label())}</span>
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
    overtime: OvertimeDto,
    approve: bool,
    note: String,
) -> Result<OvertimeDto, FrontendError> {
    api::leader_decision(overtime.id, &DecideOvertimeRequest { approve, note }).await
}

async fn hr_decide(
    overtime: OvertimeDto,
    approve: bool,
    note: String,
) -> Result<OvertimeDto, FrontendError> {
    api::hr_decision(overtime.id, &DecideOvertimeRequest { approve, note }).await
}

/// Requester, work date, hours and reason, the line a queue row is judged on.
fn decide_summary(overtime: OvertimeDto) -> AnyView {
    let muted = ui::muted_class();
    let strong = ui::strong_class();
    let reason = overtime.reason.clone();

    view! {
        <div>
            <span class=strong>{overtime.requester.full_name.clone()}</span>
            <span class=muted.clone()>{format!("  ·  {}", work_line(&overtime))}</span>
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
                    field_id="ot-grp"
                    prompt="Pick a group to review its pending overtime."
                    fetch=api::leader_queue
                    summary=decide_summary
                    decide=leader_decide
                />
            }
            hr=|| view! {
                <HrQueue
                    title="HR queue"
                    fetch=api::hr_queue
                    summary=decide_summary
                    decide=hr_decide
                />
            }
        />
    }
}

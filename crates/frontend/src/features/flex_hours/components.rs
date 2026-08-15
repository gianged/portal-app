//! Flexible-hours UI: a per-day segment editor (live daily total vs the band,
//! core-hours coverage hint, running monthly delta + remaining quota) plus a "my
//! flexible hours" list (with cancel) and a leader approval queue. The server is
//! the real authorization, shape, and cap gate.

use leptos::prelude::*;
use web_sys::js_sys::Date;

use shared::dto::flex_hours::{
    DecideFlexRequest, FlexHoursDto, FlexMonthDeltaDto, FlexSegmentInput, FlexStatus,
    RequestFlexRequest,
};
use shared::dto::policy::PolicyDto;
use shared::validation::flex_hours;
use shared::validation::policy;

use crate::api::error::FrontendError;
use crate::features::approvals::{ApprovalQueues, LeaderQueue};
use crate::features::flex_hours::api;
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

// --- date + time helpers ---

/// Current `(year, month)` from the browser clock.
fn current_year_month() -> (i32, u8) {
    let d = Date::new_0();
    (
        d.get_full_year().cast_signed(),
        u8::try_from(d.get_month() + 1).unwrap_or(1),
    )
}

fn in_month(date: time::Date, year: i32, month: u8) -> bool {
    date.year() == year && u8::from(date.month()) == month
}

/// Minutes-since-midnight of a `"HH:MM"` string, or `None` if malformed.
fn hhmm_min(s: &str) -> Option<u16> {
    let (h, m) = policy::parse_hhmm(s)?;
    Some(u16::from(h) * 60 + u16::from(m))
}

fn segs_summary(f: &FlexHoursDto) -> String {
    f.segments
        .iter()
        .map(|s| format!("{}-{}", s.start, s.end))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Work date, daily total and blocks, the half both row lines share.
fn day_line(f: &FlexHoursDto) -> String {
    format!(
        "{} · {:.2}h · {}",
        date::to_iso(f.work_date),
        f.daily_hours,
        segs_summary(f)
    )
}

/// One editable work block; signals are stable so editing keeps input focus.
#[derive(Clone, Copy)]
struct SegRow {
    key: usize,
    start: RwSignal<String>,
    end: RwSignal<String>,
}

fn make_row(key: usize, start: &str, end: &str) -> SegRow {
    SegRow {
        key,
        start: RwSignal::new(start.to_string()),
        end: RwSignal::new(end.to_string()),
    }
}

// --- request + my list ---

/// Whether the editor's blocks continuously cover the policy core window.
fn covers_core(rows: &[SegRow], policy: &PolicyDto) -> bool {
    let (Some(core_start), Some(core_end)) = (
        hhmm_min(&policy.flex_core_start),
        hhmm_min(&policy.flex_core_end),
    ) else {
        return false;
    };
    let mut blocks: Vec<(u16, u16)> = rows
        .iter()
        .filter_map(|r| {
            let s = hhmm_min(&r.start.get())?;
            let e = hhmm_min(&r.end.get())?;
            (e > s).then_some((s, e))
        })
        .collect();
    blocks.sort_by_key(|(s, _)| *s);
    let mut covered = core_start;
    for (s, e) in &blocks {
        if *s <= covered {
            if *e > covered {
                covered = *e;
            }
        } else {
            break;
        }
        if covered >= core_end {
            break;
        }
    }
    covered >= core_end
}

#[component]
fn MyRow(flex: FlexHoursDto, on_changed: Callback<()>) -> impl IntoView {
    let toast = use_context::<ToastState>().expect("ToastState context");
    let busy = RwSignal::new(false);
    let id = flex.id;
    let cancellable = matches!(flex.status, FlexStatus::Pending);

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
    let line = day_line(&flex);

    view! {
        <Card>
            <div class=row>
                <div>
                    <span class=strong>{line}</span>
                    <span class=muted>{format!("  ·  {}", flex.status.label())}</span>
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

#[component]
pub fn FlexHours() -> impl IntoView {
    let toast = use_context::<ToastState>().expect("ToastState context");

    let work_date = RwSignal::new(date::today_iso());
    let rows = RwSignal::new(vec![make_row(0, "08:00", "17:00")]);
    let next_key = RwSignal::new(1usize);
    let err = RwSignal::new(None::<String>);
    let saving = RwSignal::new(false);

    let mine: Loadable<Vec<FlexHoursDto>> = Loadable::new();
    let tick = Invalidate::new();
    Effect::new(move |_| {
        let _ = tick.get();
        let (from, to) = date::attendance_window();
        load::load(mine, async move { api::list_mine(&from, &to).await });
    });

    // Policy supplies the segment cap, core window and daily band for the hints.
    let policy: Loadable<PolicyDto> = Loadable::new();
    Effect::new(move |_| load::load(policy, policy_api::get_policy()));

    // Running monthly settlement delta for the current month.
    let delta: Loadable<FlexMonthDeltaDto> = Loadable::new();
    Effect::new(move |_| {
        let _ = tick.get();
        let (year, month) = current_year_month();
        load::load(delta, async move { api::month_delta(year, month).await });
    });

    let add_block = move |_| {
        let max = policy
            .get_untracked()
            .and_then(Result::ok)
            .map_or(2, |p| usize::from(p.flex_max_segments));
        rows.update(|v| {
            if v.len() < max {
                let k = next_key.get_untracked();
                next_key.set(k + 1);
                v.push(make_row(k, "13:00", "17:00"));
            }
        });
    };

    let submit = Callback::new(move |_| {
        let segments: Vec<FlexSegmentInput> = rows
            .get_untracked()
            .iter()
            .map(|r| FlexSegmentInput {
                start: r.start.get_untracked(),
                end: r.end.get_untracked(),
            })
            .collect();
        let Some(wd) = date::from_iso(&work_date.get_untracked()) else {
            err.set(Some("Pick a valid work date".into()));
            return;
        };
        let req = RequestFlexRequest {
            work_date: wd,
            segments,
        };
        // Client check against the loaded policy, if available.
        if let Some(Ok(p)) = policy.get_untracked()
            && let Err(e) = flex_hours::validate_flex(&req, &p)
        {
            err.set(Some(e.to_string()));
            return;
        }
        mutate_reporting(
            saving,
            toast,
            err,
            async move { api::create(&req).await },
            move |_| {
                toast.success("Flex hours requested");
                tick.bump();
            },
        );
    });

    let on_changed = Callback::new(move |()| tick.bump());

    // Live daily total in minutes, summing valid blocks.
    let daily_min = move || -> u16 {
        rows.get()
            .iter()
            .filter_map(|r| {
                let s = hhmm_min(&r.start.get())?;
                let e = hhmm_min(&r.end.get())?;
                (e > s).then_some(e - s)
            })
            .sum()
    };

    let muted_hint = ui::muted_class();
    let muted_quota = ui::muted_class();
    let row_layout = theme::class(format!(
        "display: grid; grid-template-columns: 1fr 1fr auto; gap: {g}; align-items: end;",
        g = space::D3,
    ));

    view! {
        <Stack gap=Gap::Lg>
            <Card>
                <Stack gap=Gap::Md>
                    {
                        let muted = muted_hint;
                        move || {
                            let muted = muted.clone();
                            match policy.get() {
                                Some(Ok(p)) => {
                                    let total = f64::from(daily_min()) / 60.0;
                                    let covers = covers_core(&rows.get(), &p);
                                    let core = format!("{} - {}", p.flex_core_start, p.flex_core_end);
                                    view! {
                                        <Stack gap=Gap::Sm>
                                            <div class=muted.clone()>
                                                {format!(
                                                    "Daily total: {total:.2}h (band {min}-{max}h, up to {n} blocks)",
                                                    min = p.flex_daily_min, max = p.flex_daily_max, n = p.flex_max_segments,
                                                )}
                                            </div>
                                            <div class=muted.clone()>
                                                {if covers {
                                                    format!("Core hours {core}: covered")
                                                } else {
                                                    format!("Core hours {core}: not yet covered")
                                                }}
                                            </div>
                                        </Stack>
                                    }.into_any()
                                }
                                _ => ().into_any(),
                            }
                        }
                    }

                    <div>
                        <FieldLabel for_id="flex-date">"Work date"</FieldLabel>
                        <Input value=work_date on_input=Callback::new(move |v| work_date.set(v)) type_="date" />
                    </div>

                    {
                        let row_layout = row_layout.clone();
                        move || {
                            let row_layout = row_layout.clone();
                            let allow_remove = rows.get().len() > 1;
                            rows.get().into_iter().map(move |r| {
                                let remove = move |_| {
                                    rows.update(|v| if v.len() > 1 { v.retain(|x| x.key != r.key); });
                                };
                                view! {
                                    <div class=row_layout.clone()>
                                        <div>
                                            <FieldLabel for_id="flex-start">"Start"</FieldLabel>
                                            <Input value=r.start on_input=Callback::new(move |v| r.start.set(v)) type_="time" />
                                        </div>
                                        <div>
                                            <FieldLabel for_id="flex-end">"End"</FieldLabel>
                                            <Input value=r.end on_input=Callback::new(move |v| r.end.set(v)) type_="time" />
                                        </div>
                                        {allow_remove.then(|| view! {
                                            <Button variant=ButtonVariant::Ghost size=ButtonSize::Sm on_click=Callback::new(remove)>
                                                "Remove"
                                            </Button>
                                        })}
                                    </div>
                                }
                            }).collect_view()
                        }
                    }

                    <div>
                        <Button variant=ButtonVariant::Secondary size=ButtonSize::Sm on_click=Callback::new(add_block)>
                            "Add block"
                        </Button>
                    </div>

                    {move || err.get().map(|m| view! { <FieldError message=m /> })}
                    <div>
                        <Button variant=ButtonVariant::Primary on_click=submit disabled=saving>
                            {move || if saving.get() { "Requesting..." } else { "Request flex hours" }}
                        </Button>
                    </div>
                </Stack>
            </Card>

            <Card>
                {
                    let muted = muted_quota;
                    move || {
                        let muted = muted.clone();
                        let quota = match (policy.get(), mine.get()) {
                            (Some(Ok(p)), Some(Ok(list))) => {
                                let (y, m) = current_year_month();
                                let used = list.iter().filter(|f| {
                                    matches!(f.status, FlexStatus::Approved) && in_month(f.work_date, y, m)
                                }).count();
                                let left = usize::from(p.flex_max_per_month).saturating_sub(used);
                                Some(format!("Flex days left this month: {left} of {}", p.flex_max_per_month))
                            }
                            _ => None,
                        };
                        let delta_line = match delta.get() {
                            Some(Ok(d)) => Some(format!("Monthly settlement delta: {:+.2}h (0 = reconciled)", d.delta)),
                            _ => None,
                        };
                        view! {
                            <Stack gap=Gap::Sm>
                                {quota.map(|q| view! { <div class=muted.clone()>{q}</div> })}
                                {delta_line.map(|d| view! { <div class=muted.clone()>{d}</div> })}
                            </Stack>
                        }
                    }
                }
            </Card>

            <Stack gap=Gap::Sm>
                {ui::eyebrow_title("My flexible hours")}
                {move || match mine.get() {
                    None => load::note("Loading..."),
                    Some(Err(e)) => load::load_error(&e),
                    Some(Ok(list)) if list.is_empty() => load::note("No flex requests."),
                    Some(Ok(list)) => view! {
                        <Stack gap=Gap::Sm>
                            {list.into_iter().map(|f| view! {
                                <MyRow flex=f on_changed=on_changed />
                            }).collect_view()}
                        </Stack>
                    }.into_any(),
                }}
            </Stack>
        </Stack>
    }
}

// --- approval queue (leader only, no HR stage) ---

async fn leader_decide(
    flex: FlexHoursDto,
    approve: bool,
    note: String,
) -> Result<FlexHoursDto, FrontendError> {
    api::decision(flex.id, &DecideFlexRequest { approve, note }).await
}

/// Owner, work date, daily total and blocks, the line a queue row is judged on.
fn decide_summary(flex: FlexHoursDto) -> AnyView {
    let muted = ui::muted_class();
    let strong = ui::strong_class();

    view! {
        <div>
            <span class=strong>{flex.user.full_name.clone()}</span>
            <span class=muted>{format!("  ·  {}", day_line(&flex))}</span>
        </div>
    }
    .into_any()
}

#[component]
pub fn Approvals() -> impl IntoView {
    view! {
        <ApprovalQueues
            leader=|| view! {
                <LeaderQueue
                    field_id="flex-grp"
                    prompt="Pick a group to review its pending flex requests."
                    fetch=api::leader_queue
                    summary=decide_summary
                    decide=leader_decide
                />
            }
        />
    }
}

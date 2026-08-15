//! The approval-queue shape the attendance features share: a leader stage behind
//! a group picker, an optional HR stage over the whole org, and one decision card
//! per pending row. A feature brings its row type, its queue fetch, its decision
//! call and its summary line; the picker, the states and the toasts live here.

use leptos::{ev::MouseEvent, prelude::*, task};
use uuid::Uuid;

use shared::dto::group::GroupDto;
use shared::dto::ids::GroupId;
use shared::dto::user::UserRole;

use crate::api::error::FrontendError;
use crate::features::groups::api as groups_api;
use crate::features::ui;
use crate::primitives::button::{Button, ButtonSize, ButtonVariant};
use crate::primitives::card::Card;
use crate::primitives::input::{FieldLabel, Input};
use crate::primitives::select::Select;
use crate::primitives::stack::{Gap, Stack};
use crate::state::auth::AuthState;
use crate::state::toast::ToastState;
use crate::theme::{self, space};
use crate::util::load::{self, Loadable};
use crate::util::mutate::{Invalidate, mutate};

/// One pending row: the feature's summary line, a decision note, and the two
/// verdicts. `decide` arrives already bound to the row it renders.
#[component]
fn DecideCard<D, Fut, T>(summary: AnyView, decide: D, on_done: Callback<()>) -> impl IntoView
where
    D: Fn(bool, String) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<T, FrontendError>> + 'static,
    T: 'static,
{
    let toast = use_context::<ToastState>().expect("ToastState context");
    let note = RwSignal::new(String::new());
    let busy = RwSignal::new(false);

    let verdict = move |approve: bool| -> Callback<MouseEvent> {
        let decide = decide.clone();
        Callback::new(move |_| {
            mutate(
                busy,
                toast,
                decide(approve, note.get_untracked()),
                move |_| {
                    toast.success(if approve { "Approved" } else { "Rejected" });
                    on_done.run(());
                },
            );
        })
    };

    view! {
        <Card>
            <Stack gap=Gap::Sm>
                {summary}
                <Input value=note on_input=Callback::new(move |v| note.set(v)) placeholder="Decision note (optional)" />
                <div class=theme::class(format!("display: flex; gap: {g};", g = space::D2))>
                    <Button variant=ButtonVariant::Primary size=ButtonSize::Sm
                        on_click=verdict(true) disabled=busy>
                        "Approve"
                    </Button>
                    <Button variant=ButtonVariant::Secondary size=ButtonSize::Sm
                        on_click=verdict(false) disabled=busy>
                        "Reject"
                    </Button>
                </div>
            </Stack>
        </Card>
    }
}

/// The loading / error / empty / rows switch both stages render.
fn queue_rows<T, S, D, Fut>(
    queue: Loadable<Vec<T>>,
    empty: &'static str,
    summary: S,
    decide: D,
    on_done: Callback<()>,
) -> AnyView
where
    T: Clone + Send + Sync + 'static,
    S: Fn(T) -> AnyView + Clone + Send + Sync + 'static,
    D: Fn(T, bool, String) -> Fut + Clone + Send + Sync + 'static,
    Fut: Future<Output = Result<T, FrontendError>> + 'static,
{
    match queue.get() {
        None => load::note("Loading…"),
        Some(Err(e)) => load::load_error(&e),
        Some(Ok(list)) if list.is_empty() => load::note(empty),
        Some(Ok(list)) => view! {
            <Stack gap=Gap::Sm>
                {list.into_iter().map(|row| {
                    let head = summary(row.clone());
                    let decide = decide.clone();
                    let bound = move |approve: bool, note: String| decide(row.clone(), approve, note);
                    view! { <DecideCard summary=head decide=bound on_done=on_done /> }
                }).collect_view()}
            </Stack>
        }
        .into_any(),
    }
}

/// The second stage: one org-wide queue, no picker. Only features whose flow has
/// an HR verdict mount it.
#[component]
pub fn HrQueue<T, Q, QFut, S, D, DFut>(
    title: &'static str,
    fetch: Q,
    summary: S,
    decide: D,
) -> impl IntoView
where
    T: Clone + Send + Sync + 'static,
    Q: Fn() -> QFut + 'static,
    QFut: Future<Output = Result<Vec<T>, FrontendError>> + 'static,
    S: Fn(T) -> AnyView + Clone + Send + Sync + 'static,
    D: Fn(T, bool, String) -> DFut + Clone + Send + Sync + 'static,
    DFut: Future<Output = Result<T, FrontendError>> + 'static,
{
    let queue: Loadable<Vec<T>> = Loadable::new();
    let tick = Invalidate::new();
    Effect::new(move |_| {
        let _ = tick.get();
        load::load(queue, fetch());
    });
    let on_done = Callback::new(move |()| tick.bump());

    view! {
        <Stack gap=Gap::Sm>
            {ui::eyebrow_title(title)}
            {move || queue_rows(
                queue,
                "Nothing awaiting HR.",
                summary.clone(),
                decide.clone(),
                on_done,
            )}
        </Stack>
    }
}

/// The first stage: pick a group, review that group's pending rows. The server
/// is the real gate, so the picker offers every group it lists.
#[component]
pub fn LeaderQueue<T, Q, QFut, S, D, DFut>(
    field_id: &'static str,
    prompt: &'static str,
    fetch: Q,
    summary: S,
    decide: D,
) -> impl IntoView
where
    T: Clone + Send + Sync + 'static,
    Q: Fn(GroupId) -> QFut + 'static,
    QFut: Future<Output = Result<Vec<T>, FrontendError>> + 'static,
    S: Fn(T) -> AnyView + Clone + Send + Sync + 'static,
    D: Fn(T, bool, String) -> DFut + Clone + Send + Sync + 'static,
    DFut: Future<Output = Result<T, FrontendError>> + 'static,
{
    let toast = use_context::<ToastState>().expect("ToastState context");
    let groups: RwSignal<Vec<GroupDto>> = RwSignal::new(Vec::new());
    Effect::new(move |_| {
        task::spawn_local(async move {
            match groups_api::list().await {
                Ok(list) => groups.set(list),
                Err(e) => toast.error_from(&e),
            }
        });
    });

    let group = RwSignal::new(String::new());
    let queue: Loadable<Vec<T>> = Loadable::new();
    let tick = Invalidate::new();
    Effect::new(move |_| {
        let _ = tick.get();
        let Ok(gid) = Uuid::parse_str(&group.get()) else {
            queue.set(None);
            return;
        };
        load::load(queue, fetch(GroupId(gid)));
    });
    let on_done = Callback::new(move |()| tick.bump());

    view! {
        <Stack gap=Gap::Sm>
            {ui::eyebrow_title("Leader queue")}
            <div class=theme::class("min-width: 220px; max-width: 320px;")>
                <FieldLabel for_id=field_id>"Group"</FieldLabel>
                <Select value=group on_change=Callback::new(move |v| group.set(v))>
                    <option value="">"— select group —"</option>
                    {move || groups.get().into_iter().map(|g| {
                        view! { <option value=g.id.0.to_string()>{g.name}</option> }
                    }).collect_view()}
                </Select>
            </div>
            {move || {
                if group.get().is_empty() {
                    return load::note(prompt);
                }
                queue_rows(
                    queue,
                    "No pending requests.",
                    summary.clone(),
                    decide.clone(),
                    on_done,
                )
            }}
        </Stack>
    }
}

/// The stages the signed-in user may act on. A feature with a single leader
/// verdict passes no `hr`, which is what keeps its gate one-stage.
#[component]
pub fn ApprovalQueues(
    #[prop(into)] leader: ViewFn,
    #[prop(optional, into)] hr: Option<ViewFn>,
) -> impl IntoView {
    let auth = use_context::<AuthState>().expect("AuthState context");
    // Leader queue is per-group membership on the server; the flattened role stays display-only.
    let show_leader = auth.leads_any_group();
    let hr = hr.filter(|_| {
        auth.user
            .with(|u| u.as_ref().is_some_and(|x| matches!(x.role, UserRole::Hr)))
    });
    let show_hr = hr.is_some();

    view! {
        <Stack gap=Gap::Lg>
            {show_leader.then(|| leader.run())}
            {hr.map(|queue| queue.run())}
            {(!show_leader && !show_hr).then(|| load::note("You have no approval queues."))}
        </Stack>
    }
}

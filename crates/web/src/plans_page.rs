//! The Plans page, the route `/plans` (§4.4, decision 96): the plans of the
//! configuration file, each changed in a form and deleted after a dialog
//! that says what becomes of its snapshots, and new ones added. What each
//! field shows, the plan a form sends, which field a refusal is about, the
//! words of each button and announcement and when a saved plan waits for its
//! next run are `plans.rs`'s, host-tested; this is the DOM glue, which the
//! `@ui` scenarios of `features/ui/plans.feature` run in Chromium.

use std::sync::Arc;
use std::time::Duration;

use api::{MsgArg, PlanDto, PlanReadDto, PlanSummaryDto, PlansDto, RepositoriesDto};
use l10n::{Localizer, msg};
use lepticons_data::LucideGlyph;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::announcer::Politeness;
use crate::components::ACTIONS;
use crate::components::button::{self, Appearance, Content};
use crate::components::skeleton::rules::Awaited;
use crate::components::{AWAITED, first_load, paced};
use crate::components::{
    Alert, Button, Checkbox, Column, ColumnsChoice, Confirmation, ErrorSummary, Name, ReviewDialog,
    Sentences, State, SummaryItem, Table, TextField, Toast, ToastTone, Toasts, Working,
    dialog_refusal_alert, focus_element, hand_focus_when_gone, recover_focus, refusal_alert,
    say_refusals, text_field,
};
use crate::live::reply;
use crate::plans::{
    ADD_ID, DELETE_BODY_ID, FORM_HEADING_ID, Field, FormOpening, Kind, LEAVES_OUT_ID,
    NEXT_RUN_EVERY, NEXT_RUN_TRIES, PLANS_PATH, PlanForm, READ_PATIENCE, REPOSITORIES_PATH, Said,
    awaits_next_run, change_id, change_label, closes_deleted_form, delete_id, delete_label,
    delete_successor, delete_title, deleted, error_of, form_change_heading, hint_of, new_plan,
    plan_path, problems_of, refusal_of, saved, saved_id,
};
use crate::repositories::Sentence;
use crate::routes::{
    PAGE_HEADING_ID, PageHeading, next_run_cell, refused_sentence, text_with, time_view,
};
use crate::text;
use crate::variants::{Rem, Size, Tone};
use crate::ws::{self, Got, Phase, Posted};

/// The text of `said` in the page's language.
fn say(localizer: &Localizer, (id, args): Said) -> String {
    text_with(localizer, id, &args)
}

/// The sentence said when the daemon did not answer a request.
fn unanswered(localizer: &Localizer) -> Sentence {
    Sentence::new(&text(localizer, msg::UI_SESSION_UNREACHABLE), None)
}

/// The plans list as the page last read it: where the reading stands, the
/// plans (`None` until the read answers, and while it is refused), and a
/// read the daemon refused, said in the table's place.
#[derive(Clone, Copy)]
struct List {
    base: StoredValue<String>,
    phase: RwSignal<Phase>,
    plans: RwSignal<Option<Vec<PlanSummaryDto>>>,
    refused: RwSignal<Option<Sentence>>,
}

impl List {
    fn new() -> Self {
        Self {
            base: StoredValue::new(ws::origin()),
            phase: RwSignal::new(Phase::Loading),
            plans: RwSignal::new(None),
            refused: RwSignal::new(None),
        }
    }

    fn url(self, path: &str) -> String {
        format!("{}{path}", self.base.get_value())
    }

    /// Reads the plans list again.
    async fn read(self, localizer: &Localizer) {
        let read = ws::get::<PlansDto>(&self.url(PLANS_PATH)).await;
        // The reader may have left the page before the answer came.
        if self.phase.try_get_untracked().is_none() {
            return;
        }
        match read {
            Some(Got::Read(read)) => {
                self.refused.set(None);
                self.plans.set(Some(read.plans));
                self.phase.set(Phase::Ready);
            }
            Some(Got::Refused(code, args, detail)) => {
                self.refused.set(Some(refused_sentence(
                    localizer,
                    code,
                    &args,
                    detail.as_deref(),
                )));
                self.plans.set(None);
                self.phase.set(Phase::Ready);
            }
            None => self.phase.set(Phase::Unreachable),
        }
    }

    /// Reads the list again while the saved plan `id` waits for the
    /// scheduler to plan its next run, as many times as `NEXT_RUN_TRIES`
    /// allows, so its row shows the run once there is one.
    async fn await_next_run(self, id: String) {
        // The reader may have left the page while the form closed.
        let Some(base) = self.base.try_get_value() else {
            return;
        };
        let url = format!("{base}{PLANS_PATH}");
        for _ in 0..NEXT_RUN_TRIES {
            let waiting = self.plans.try_with_untracked(|plans| {
                plans
                    .as_deref()
                    .is_some_and(|plans| awaits_next_run(plans, &id))
            });
            if waiting != Some(true) {
                return;
            }
            gloo_timers::future::sleep(NEXT_RUN_EVERY).await;
            if let Some(read) = ws::poll::<PlansDto>(&url, READ_PATIENCE).await
                && self.plans.try_set(Some(read.plans)).is_some()
            {
                return;
            }
        }
    }
}

/// The plan form that is open: the plan it changes (`None` for a new one),
/// the plan as it came, whether the daemon said, as it read the plan, that
/// its sources hold the data folder, and the button that opened it, where
/// focus returns once it is closed, or saved while focus fell to the page
/// with it.
#[derive(Clone)]
struct Open {
    id: Option<String>,
    base: PlanDto,
    walks_data_folder: bool,
    opener: String,
}

/// The Plans page: the heading, which says when the daemon can't be reached,
/// the toast that answers a plan saved or deleted, which nothing else on the
/// page confirms, the table of plans, the button that adds one, the plan
/// form while one is open, and the dialog that asks before a plan is
/// deleted.
#[component]
pub(crate) fn Plans(localizer: Arc<Localizer>) -> impl IntoView {
    let list = List::new();
    say_refusals(list.refused);
    let read_localizer = Arc::clone(&localizer);
    spawn_local(async move { list.read(&read_localizer).await });
    let toasts = Toasts::new();

    // The form, and why it could not open, said in its place.
    let editing = RwSignal::<Option<Open>>::new(None);
    let not_opened = RwSignal::<Option<Sentence>>::new(None);
    say_refusals(not_opened);
    // Each press of a Change button or of Add a plan opens a form once its
    // read is answered; only the latest press's answer opens one, so a slow
    // answer to an earlier press never replaces a form already in use.
    let opening = StoredValue::new(FormOpening::default());
    let next_opening = move || {
        let mut press = 0;
        opening.update_value(|latest| press = latest.next());
        press
    };
    let still_latest = move |press| FormOpening::accepts(opening.try_get_value(), press);
    let change_localizer = Arc::clone(&localizer);
    let change = Callback::new(move |id: String| {
        not_opened.set(None);
        let press = next_opening();
        let url = list.url(&plan_path(&id));
        let localizer = Arc::clone(&change_localizer);
        spawn_local(async move {
            let read = ws::get::<PlanReadDto>(&url).await;
            if !still_latest(press) {
                return;
            }
            match read {
                Some(Got::Read(read)) => {
                    let opener = change_id(&id);
                    editing.try_set(Some(Open {
                        id: Some(id),
                        base: read.plan,
                        walks_data_folder: read.walks_data_folder,
                        opener,
                    }));
                }
                Some(Got::Refused(code, args, detail)) => {
                    not_opened.try_set(Some(refused_sentence(
                        &localizer,
                        code,
                        &args,
                        detail.as_deref(),
                    )));
                }
                None => {
                    not_opened.try_set(Some(unanswered(&localizer)));
                }
            }
        });
    });
    let add = move |_| {
        not_opened.set(None);
        let press = next_opening();
        let url = list.url(REPOSITORIES_PATH);
        spawn_local(async move {
            // A list that can't be read starts the plan with no repository,
            // which the form's own check names at its field when it is saved.
            let repositories = match ws::get::<RepositoriesDto>(&url).await {
                Some(Got::Read(read)) => read.repositories,
                _ => Vec::new(),
            };
            if !still_latest(press) {
                return;
            }
            editing.try_set(Some(Open {
                id: None,
                base: new_plan(&repositories),
                walks_data_folder: false,
                opener: ADD_ID.to_owned(),
            }));
        });
    };
    let close = Callback::new(move |()| editing.set(None));

    // The delete dialog: the plan it is about, and what deleting came to.
    let deleting = RwSignal::<Option<String>>::new(None);
    let delete_open = RwSignal::new(false);
    let delete_busy = RwSignal::new(false);
    let delete_error = RwSignal::<Option<Sentence>>::new(None);
    let ask_delete = Callback::new(move |id: String| {
        delete_error.set(None);
        deleting.set(Some(id));
        delete_open.set(true);
    });
    let delete_localizer = Arc::clone(&localizer);
    let delete = Callback::new(move |id: String| {
        if delete_busy.get_untracked() {
            return;
        }
        delete_busy.set(true);
        delete_error.set(None);
        let localizer = Arc::clone(&delete_localizer);
        let url = list.url(&plan_path(&id));
        spawn_local(async move {
            let answer = ws::delete(&url).await;
            if delete_busy.try_get_untracked().is_none() {
                return;
            }
            delete_busy.set(false);
            match answer {
                Some(Posted::Done(_)) => {
                    delete_open.set(false);
                    toasts.show(ToastTone::Success, say(&localizer, deleted(&id)));
                    list.read(&localizer).await;
                    // Once the list no longer shows the plan, whose row took
                    // focus with it: a keyed row leaves the page before its
                    // Delete button's cleanup asks whether it held focus,
                    // so focus that fell to the page goes to the heading.
                    gloo_timers::future::sleep(Duration::ZERO).await;
                    recover_focus(PAGE_HEADING_ID);
                    let on_it = editing
                        .try_with_untracked(|open| {
                            closes_deleted_form(
                                open.as_ref().and_then(|open| open.id.as_deref()),
                                &id,
                            )
                        })
                        .unwrap_or(false);
                    if on_it {
                        editing.try_set(None);
                    }
                }
                Some(Posted::Refused(code, args, detail)) => delete_error.set(Some(
                    refused_sentence(&localizer, code, &args, detail.as_deref()),
                )),
                None => delete_error.set(Some(unanswered(&localizer))),
            }
        });
    });

    let heading = text(&localizer, msg::UI_PLANS_HEADING);
    let unreachable_heading = text(&localizer, msg::UI_UNREACHABLE_HEADING);
    let body = text(&localizer, msg::UI_PLANS_BODY);
    let loading = text(&localizer, msg::UI_LOADING);
    let unreachable = text(&localizer, msg::UI_UNREACHABLE_BODY);
    let none = text(&localizer, msg::UI_PLANS_NONE);
    let add_label = text(&localizer, msg::UI_PLAN_ADD);
    // What the list's place shows; a memo, so a read again that changes
    // only the plans' rows keeps the table, and the rows follow in place.
    let shape = Memo::new(move |_| {
        (
            list.phase.get(),
            list.refused.get(),
            list.plans
                .with(|plans| plans.as_ref().is_some_and(|plans| !plans.is_empty())),
        )
    });
    let (shape, pace) = paced(move || shape.get(), |shape| shape.0 == Phase::Loading);
    let table_localizer = Arc::clone(&localizer);
    let form_localizer = Arc::clone(&localizer);
    let dialog_localizer = Arc::clone(&localizer);
    let refusal_localizer = Arc::clone(&localizer);
    let not_opened_localizer = Arc::clone(&localizer);
    view! {
        <PageHeading>
            {move || {
                if list.phase.get() == Phase::Unreachable {
                    unreachable_heading.clone()
                } else {
                    heading.clone()
                }
            }}
        </PageHeading>
        <p>{body}</p>
        // Dismissed, a toast hands focus to the heading just before it.
        <Toast localizer=Arc::clone(&localizer) toasts=toasts then_focus=PAGE_HEADING_ID />
        <div class=AWAITED>
            {move || match shape.get() {
                (Phase::Loading, _, _) => {
                    first_load(loading.clone(), Awaited::table(4), pace).into_any()
                }
                (Phase::Unreachable, _, _) => view! { <p>{unreachable.clone()}</p> }.into_any(),
                (Phase::Ready, Some(sentence), _) => {
                    refusal_alert(&refusal_localizer, sentence).into_any()
                }
                (Phase::Ready, None, true) => {
                    plans_table(Arc::clone(&table_localizer), list, change, ask_delete).into_any()
                }
                (Phase::Ready, None, false) => view! { <p>{none.clone()}</p> }.into_any(),
            }}
        </div>
        <p class=ACTIONS>
            <Button
                content=Content::IconAndText {
                    glyph: LucideGlyph::Plus.into(),
                    label: add_label.into(),
                }
                appearance=Appearance::Filled
                tone=Tone::Primary
                id=ADD_ID
                on_press=Callback::new(add)
            />
        </p>
        {move || {
            not_opened.get().map(|sentence| refusal_alert(&not_opened_localizer, sentence))
        }}
        {move || {
            editing
                .get()
                .map(|open| {
                    view! {
                        <PlanEditor
                            localizer=Arc::clone(&form_localizer)
                            list=list
                            open=open
                            close=close
                            toasts=toasts
                        />
                    }
                })
        }}
        {move || {
            deleting
                .get()
                .map(|id| {
                    view! {
                        <DeleteDialog
                            localizer=Arc::clone(&dialog_localizer)
                            id=id
                            open=delete_open
                            busy=delete_busy
                            error=delete_error
                            delete=delete
                        />
                    }
                })
        }}
    }
}

/// The table of plans, named by the page's heading: each plan's ID as its
/// row's header, its repository, its next run and its Change and Delete
/// buttons, named for it. Its rows are keyed by the plan's ID, so a read
/// again changes a row's cells in place and never replaces a button a reader
/// has focused. Each button hands focus to the page's heading when its row
/// goes while it holds focus, as after a delete.
fn plans_table(
    localizer: Arc<Localizer>,
    list: List,
    change: Callback<String>,
    ask_delete: Callback<String>,
) -> impl IntoView {
    // Each next run is written in the viewer's own zone, as every instant
    // the page shows is (§8.4).
    let viewer = l10n::viewer_zone();
    let plan = Column::new(
        "plan",
        text(&localizer, msg::UI_COLUMN_PLAN),
        Rem::tenths(120),
        |row: Signal<PlanSummaryDto>| (move || row.with(|plan| plan.id.clone())).into_any(),
    );
    let repository = Column::new(
        "repository",
        text(&localizer, msg::UI_PLANS_COLUMN_REPOSITORY),
        Rem::tenths(120),
        |row: Signal<PlanSummaryDto>| (move || row.with(|plan| plan.repository.clone())).into_any(),
    );
    let next_localizer = Arc::clone(&localizer);
    let next_run = Column::new(
        "next-run",
        text(&localizer, msg::UI_COLUMN_NEXT_RUN),
        Rem::tenths(120),
        move |row: Signal<PlanSummaryDto>| {
            let localizer = Arc::clone(&next_localizer);
            let viewer = viewer.clone();
            (move || {
                let (shown, raw) =
                    row.with(|plan| next_run_cell(&localizer, plan, viewer.as_ref()));
                time_view(shown, raw)
            })
            .into_any()
        },
    );
    let actions_localizer = Arc::clone(&localizer);
    let actions = Column::new(
        "actions",
        text(&localizer, msg::UI_COLUMN_ACTIONS),
        Rem::tenths(200),
        move |row: Signal<PlanSummaryDto>| {
            plan_actions(
                &actions_localizer,
                row.with_untracked(|plan| plan.id.clone()),
                change,
                ask_delete,
            )
        },
    );
    let sentences = Sentences {
        loading: text(&localizer, msg::UI_LOADING),
        empty: text(&localizer, msg::UI_PLANS_NONE),
        unreachable: text(&localizer, msg::UI_UNREACHABLE_BODY),
    };
    view! {
        <Table
            name=Name::Heading(PAGE_HEADING_ID.to_owned())
            columns_choice=ColumnsChoice::new("plans", Arc::clone(&localizer))
            row_header=plan
            columns=vec![repository, next_run, actions]
            rows=Memo::new(move |_| list.plans.get().unwrap_or_default())
            key=|plan: &PlanSummaryDto| plan.id.clone()
            state=State::Ready
            sentences=sentences
        />
    }
}

/// A plan's Change and Delete buttons, named for it. Each hands focus to the
/// page's heading when it goes while it holds focus, but only when the whole
/// table is replaced: a row that leaves the keyed table has left the page
/// before this handoff runs, so focus has already fallen (#2068).
fn plan_actions(
    localizer: &Localizer,
    id: String,
    change: Callback<String>,
    ask_delete: Callback<String>,
) -> AnyView {
    let (change_text, delete_text) = (
        say(localizer, change_label(&id)),
        say(localizer, delete_label(&id)),
    );
    let change_button = NodeRef::<leptos::html::Button>::new();
    let delete_button = NodeRef::<leptos::html::Button>::new();
    hand_focus_when_gone(change_button, PAGE_HEADING_ID.to_owned());
    hand_focus_when_gone(delete_button, PAGE_HEADING_ID.to_owned());
    let (change_for, delete_for) = (id.clone(), id.clone());
    view! {
        <div class=ACTIONS>
            <Button
                content=Content::IconAndText {
                    glyph: LucideGlyph::Pencil.into(),
                    label: change_text.into(),
                }
                size=Size::Small
                id=change_id(&id)
                node_ref=change_button
                on_press=Callback::new(move |()| change.run(change_for.clone()))
            />
            <Button
                content=Content::IconAndText {
                    glyph: LucideGlyph::Trash.into(),
                    label: delete_text.into(),
                }
                tone=Tone::Error
                size=Size::Small
                id=delete_id(&id)
                node_ref=delete_button
                on_press=Callback::new(move |()| ask_delete.run(delete_for.clone()))
            />
        </div>
    }
    .into_any()
}

/// What a person has typed and chosen in the form, one signal per field,
/// with the error each field shows, and the summary of what is wrong, set
/// together so they never disagree.
#[derive(Clone, Copy)]
struct Inputs {
    fields: [(Field, RwSignal<String>, RwSignal<Option<String>>); 18],
    git_ignore: RwSignal<bool>,
    summary: RwSignal<Vec<SummaryItem>>,
}

impl Inputs {
    /// The inputs of `form`, each holding what the form shows.
    fn of(form: &PlanForm) -> Self {
        Self {
            fields: Field::ALL.map(|field| {
                let text = RwSignal::new(form.text(field).to_owned());
                (field, text, RwSignal::new(None))
            }),
            git_ignore: RwSignal::new(form.git_ignore),
            summary: RwSignal::new(Vec::new()),
        }
    }

    /// The text and the error of `field`.
    fn input(self, field: Field) -> Option<(RwSignal<String>, RwSignal<Option<String>>)> {
        self.fields
            .into_iter()
            .find(|(each, _, _)| *each == field)
            .map(|(_, text, error)| (text, error))
    }

    fn read(self) -> PlanForm {
        let mut form = PlanForm::default();
        for (field, text, _) in self.fields {
            if field.kind() != Kind::Flag {
                form.set_text(field, text.get_untracked());
            }
        }
        form.git_ignore = self.git_ignore.get_untracked();
        form
    }

    fn show(self, items: Vec<SummaryItem>) {
        for (field, _, error) in self.fields {
            error.set(error_of(&items, field));
        }
        self.summary.set(items);
    }
}

/// The plan form: its heading, which takes focus as it opens, a field for
/// each setting of a plan in four groups (the Name only for a new plan,
/// whose ID it is), the error summary that takes focus when a required field
/// is empty or the daemon refuses the plan, and the buttons that save it and
/// close it. Once saved, the list is read again and the form closes, unless
/// the reader has opened another plan's form in its place; focus that fell
/// to the page with it returns to the button that opened it, or to the
/// page's heading when a list that couldn't be read again took that button
/// away, and focus the reader moved out of it meanwhile stays (A1). The row
/// of a plan on a schedule then shows its next run as soon as the scheduler
/// has planned one.
/// A plan saved is answered in the page's `toasts`.
#[component]
fn PlanEditor(
    localizer: Arc<Localizer>,
    list: List,
    open: Open,
    close: Callback<()>,
    toasts: Toasts,
) -> impl IntoView {
    let Open {
        id,
        base,
        walks_data_folder,
        opener,
    } = open;
    let inputs = Inputs::of(&PlanForm::of(&base));
    // The hints are said of the plan as it came, which the save takes along.
    let shown = base.clone();
    let busy = RwSignal::new(false);
    let heading_ref = NodeRef::<leptos::html::H2>::new();
    Effect::new(move |_| {
        if let Some(heading) = heading_ref.get() {
            // A failed focus leaves focus where it was.
            let _ = heading.focus();
        }
    });
    let heading = match &id {
        Some(id) => say(&localizer, form_change_heading(id)),
        None => text(&localizer, msg::UI_PLAN_FORM_NEW),
    };
    let new = id.is_none();
    // A saved plan whose sources hold the data folder, as the daemon judged
    // it when it read the plan for the form, says what every backup of it
    // leaves out (§16, decisions 120 and 192). Its group of what to back up
    // is described by the note, so a reader who tabs through the form
    // hears it.
    let leaves_out = walks_data_folder
        .then(|| {
            (
                Arc::clone(&localizer),
                text(&localizer, msg::UI_PLAN_LEAVES_OUT),
            )
        })
        .map(|(localizer, note)| {
            view! {
                <Alert localizer=localizer>
                    <p id=LEAVES_OUT_ID>{note}</p>
                </Alert>
            }
        });
    let cancel_opener = opener.clone();
    let request = StoredValue::new((id, base, opener));
    let save_localizer = Arc::clone(&localizer);
    let save = move || {
        if busy.get_untracked() {
            return;
        }
        let (id, base, opener) = request.get_value();
        // A form lacking what every plan needs says so before sending,
        // each empty required field at once.
        let form = inputs.read();
        if let Some(items) = problems_of(&form, |message| text(&save_localizer, message)) {
            inputs.show(items);
            return;
        }
        let sent = form.request(&base);
        // What an earlier press found wrong no longer stands for the plan
        // now sent; the daemon's answer says what does.
        inputs.show(Vec::new());
        busy.set(true);
        reply(
            Politeness::Polite,
            &text(&save_localizer, msg::UI_PLAN_SAVING),
        );
        let localizer = Arc::clone(&save_localizer);
        spawn_local(async move {
            let answer = match &id {
                Some(id) => ws::put(&list.url(&plan_path(id)), &sent).await,
                None => ws::post(&list.url(PLANS_PATH), &sent).await,
            };
            if busy.try_get_untracked().is_none() {
                return;
            }
            busy.set(false);
            match answer {
                Some(Posted::Done(answer)) => {
                    // An answer that is not the one the route gives is a
                    // daemon the page cannot talk to.
                    let Some(saved_as) = saved_id(&answer) else {
                        list.phase.set(Phase::Unreachable);
                        return;
                    };
                    toasts.show(
                        ToastTone::Success,
                        say(&localizer, saved(&saved_as, &base, &sent)),
                    );
                    list.read(&localizer).await;
                    // The form is gone when the reader has left the page, or
                    // opened another plan's form in its place, which stays
                    // open, while the list was read.
                    if busy.try_get_untracked().is_some() && close.try_run(()).is_some() {
                        // Once the form has left the page and the list shows
                        // the plan, whose Change button may be new. Focus
                        // that was in the form fell to the page with it;
                        // focus the reader moved elsewhere meanwhile stays.
                        // A list that couldn't be read again took the
                        // opener with it, so focus goes to the heading.
                        gloo_timers::future::sleep(Duration::ZERO).await;
                        recover_focus(&opener);
                        recover_focus(PAGE_HEADING_ID);
                    }
                    list.await_next_run(saved_as).await;
                }
                Some(Posted::Refused(code, args, detail)) => {
                    let sentence = refused_sentence(&localizer, code, &args, detail.as_deref());
                    inputs.show(vec![refusal_of(
                        code,
                        &args,
                        |message| text(&localizer, message),
                        sentence,
                    )]);
                }
                None => inputs.show(vec![SummaryItem {
                    field: None,
                    sentence: unanswered(&localizer),
                }]),
            }
        });
    };
    let cancel = move |_| {
        close.run(());
        // The opener went with a list that couldn't be read again.
        if !focus_element(&cancel_opener) {
            focus_element(PAGE_HEADING_ID);
        }
    };

    let field_view = |field: Field| {
        let label = say(&localizer, field.label());
        let hint = say(&localizer, hint_of(field, &shown));
        let Some((value, error)) = inputs.input(field) else {
            return ().into_any();
        };
        let takes = match field.kind() {
            Kind::Flag => {
                return view! { <Checkbox id=field.id() label=label description=hint checked=inputs.git_ignore /> }
                    .into_any();
            }
            Kind::Lines => text_field::Kind::Lines { rows: 3 },
            Kind::Count => text_field::Kind::Number,
            Kind::Text => text_field::Kind::Line,
        };
        view! {
            <TextField
                id=field.id()
                localizer=Arc::clone(&localizer)
                label=label
                description=hint
                error=error
                value=value
                kind=takes
                required=field.required()
            />
        }
        .into_any()
    };
    let group = |legend, fields: &[Field], described: Option<&'static str>| {
        view! {
            <fieldset class="choices" aria-describedby=described>
                <legend>{text(&localizer, legend)}</legend>
                {fields.iter().map(|field| field_view(*field)).collect_view()}
            </fieldset>
        }
    };
    let name = new.then(|| field_view(Field::Name));
    let repository = field_view(Field::Repository);
    let groups = (
        group(
            msg::UI_PLAN_GROUP_SOURCES,
            &Field::SOURCES,
            walks_data_folder.then_some(LEAVES_OUT_ID),
        ),
        group(msg::UI_PLAN_GROUP_SCHEDULE, &[Field::Cron], None),
        group(msg::UI_PLAN_GROUP_RETENTION, &Field::RETENTION, None),
        group(msg::UI_PLAN_GROUP_HOOKS, &Field::HOOKS, None),
    );
    let save_label = text(&localizer, msg::UI_PLAN_SAVE);
    let cancel_label = text(&localizer, msg::UI_PLAN_CANCEL);
    let saving = text(&localizer, msg::UI_PLAN_SAVING);
    let summary_localizer = Arc::clone(&localizer);
    view! {
        <section aria-labelledby=FORM_HEADING_ID>
            <h2 id=FORM_HEADING_ID tabindex="-1" node_ref=heading_ref>
                {heading}
            </h2>
            {move || {
                let items = inputs.summary.get();
                (!items.is_empty())
                    .then(|| {
                        let count = u64::try_from(items.len()).unwrap_or(u64::MAX);
                        let heading = text_with(
                            &summary_localizer,
                            msg::UI_PLAN_PROBLEMS,
                            &[("count", MsgArg::Count(count))],
                        );
                        view! { <ErrorSummary heading=heading items=items advice=None /> }
                    })
            }}
            <form
                aria-labelledby=FORM_HEADING_ID
                novalidate
                on:submit=move |event| {
                    event.prevent_default();
                    save();
                }
            >
                {name}
                {repository}
                {leaves_out}
                {groups}
                <p class=ACTIONS>
                    <Button
                        content=Content::Text(save_label.into())
                        appearance=Appearance::Filled
                        tone=Tone::Primary
                        kind=button::Kind::Submit
                        busy=busy
                    />
                    <Button
                        content=Content::Text(cancel_label.into())
                        on_press=Callback::new(cancel)
                    />
                </p>
            </form>
            {move || busy.get().then(|| view! { <p>{saving.clone()}</p> })}
        </section>
    }
}

/// The dialog that asks before the plan `id` is deleted, named for it, and
/// says what becomes of its snapshots: they stay in the repository, nothing
/// forgets them on its own any more (I6), and a new plan with its ID would
/// take them over. Cancel comes first, so a stray Enter backs out. While the
/// daemon deletes the plan, the dialog holds still and says so; a refusal is
/// an Error alert inside it, which the dialog says itself.
#[component]
fn DeleteDialog(
    localizer: Arc<Localizer>,
    id: String,
    open: RwSignal<bool>,
    busy: RwSignal<bool>,
    error: RwSignal<Option<Sentence>>,
    delete: Callback<String>,
) -> impl IntoView {
    let title = say(&localizer, delete_title(&id));
    let error_localizer = Arc::clone(&localizer);
    let successor = say(&localizer, delete_successor(&id));
    let returns_to = delete_id(&id);
    let confirm = Confirmation {
        label: text(&localizer, msg::UI_PLAN_DELETE_CONFIRM),
        tone: Tone::Error,
        action: Callback::new(move |()| delete.run(id.clone())),
    };
    let working = Working {
        active: busy.into(),
        status: text(&localizer, msg::UI_PLAN_DELETING),
    };
    view! {
        <ReviewDialog
            open=open
            title=title
            dismiss_label=text(&localizer, msg::UI_REVIEW_CANCEL)
            confirm=Some(confirm)
            returns_to=returns_to
            described_by=DELETE_BODY_ID.to_owned()
            working=working
            fallback=PAGE_HEADING_ID.to_owned()
        >
            <div id=DELETE_BODY_ID>
                <p>{text(&localizer, msg::UI_PLAN_DELETE_STAY)}</p>
                <p>{text(&localizer, msg::UI_PLAN_DELETE_FORGET)}</p>
                <p>{successor}</p>
            </div>
            {move || error.get().map(|sentence| dialog_refusal_alert(&error_localizer, sentence))}
        </ReviewDialog>
    }
}

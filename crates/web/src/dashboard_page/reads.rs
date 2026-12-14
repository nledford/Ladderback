//! Following the fleet: reading the machines and the hub's own machine
//! into it, paced, and again when its verdicts can next change.

use std::sync::Arc;
use std::time::Duration;

use api::{HUB_DASHBOARD_PATH, HubMachinesDto, MachineDto, StatusDto};
use gloo_timers::callback::Timeout;
use l10n::Localizer;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::backend::{OperationsState, Rereads};
use crate::components::State;
use crate::dashboard::{
    Fleet, Own, OwnDue, OwnStory, Review, Timer, machines_review, next_run, own_machine,
    reads_again, status_review,
};
use crate::repositories::Sentence;
use crate::routes::refused_sentence;
use crate::session::Told;
use crate::visit::Visit;
use crate::ws::{self, Phase};

/// How long one read of the machines may take before it counts as
/// unanswered.
const READ_PATIENCE: Duration = Duration::from_secs(5);
/// How long the page waits before it asks again after a read that went
/// unanswered while none had answered: the "few seconds" it says.
const ASK_AGAIN: Duration = Duration::from_secs(3);

/// How often the cards read the time again, so that their ages and a
/// planned run falling due read on while nothing else changes.
const TICK: Duration = Duration::from_secs(60);

/// Lands one read's answer in `fleet`, or its lack of one: an answer
/// replaces the machines shown, and no answer keeps them, or says the hub
/// didn't answer while none has. Whether the page still waits for its
/// first answer.
fn land(fleet: Fleet, read: Option<HubMachinesDto>) -> bool {
    if let Some(read) = read {
        let _ = fleet.machines.try_set(read.machines);
        let _ = fleet.state.try_set(State::Ready);
        return false;
    }
    let waiting = matches!(
        fleet.state.try_get_untracked(),
        Some(State::Loading | State::Unreachable)
    );
    if waiting {
        let _ = fleet.state.try_set(State::Unreachable);
    }
    waiting
}

/// Reads the machines into `fleet`, paced by `reads` (`ws::reread_hub`),
/// and again when an answer's verdicts can next change (decision 198).
fn read(fleet: Fleet, reads: Reads, visit: &Visit) {
    let again = visit.clone();
    ws::reread_hub(
        format!("{}{HUB_DASHBOARD_PATH}", ws::origin()),
        reads.rereads,
        visit,
        (READ_PATIENCE, ASK_AGAIN),
        move |answer: Option<HubMachinesDto>| {
            reads.landed(answer.as_ref().map(machines_review), &again, move |visit| {
                read(fleet, reads, visit);
            });
            land(fleet, answer)
        },
    );
}

/// The app's one fleet on a hub, which the dashboard, each machine's page
/// and the header's Machines link (#1894) all show, so the count in the
/// header is the dashboard's. `main.rs` provides it and follows it on a hub
/// while the pages show (`FollowFleet`); a page drawn without it follows a
/// fleet of its own.
pub(crate) fn shared_fleet(localizer: &Arc<Localizer>) -> Fleet {
    use_context::<Fleet>().unwrap_or_else(|| {
        let fleet = Fleet::new();
        follow(fleet, localizer);
        fleet
    })
}

/// Follows `fleet` for as long as it is drawn: on a hub, while the pages
/// show (`main.rs`). It draws nothing. Once it stops (signing out, or the
/// daemon no longer a hub) the fleet forgets what it read, so the next
/// session shows "Loading…" rather than this one's machines as current.
#[component]
pub(crate) fn FollowFleet(fleet: Fleet, localizer: Arc<Localizer>) -> impl IntoView {
    on_cleanup(move || fleet.reset());
    follow(fleet, &localizer);
}

/// How one kind of read is paced (`ws::reread_hub`), whether it owes a
/// review (`Review`), and its one review timer, which reads again when an
/// answer's verdicts can next change (decision 198): replaced, so
/// canceled, as each answer lands, and stopped with the page that made
/// it, as on signing out. A pause holds what the page shows, not its
/// reads.
#[derive(Clone, Copy)]
struct Reads {
    rereads: StoredValue<Rereads>,
    review: StoredValue<Review>,
    timer: StoredValue<Option<Timeout>, LocalStorage>,
}

impl Reads {
    fn new() -> Self {
        let timer = StoredValue::new_local(None);
        on_cleanup(move || {
            let _ = timer.try_set_value(None);
        });
        Self {
            rereads: StoredValue::new(Rereads::default()),
            review: StoredValue::new(Review::default()),
            timer,
        }
    }

    /// Sets the timer as a read landing asks (`Review::landed`): `answer`
    /// the wait its answer asks for, `None` with no answer. When it fires,
    /// it reads again through `again`, as long as the `visit` lasts.
    fn landed(
        self,
        answer: Option<Option<Duration>>,
        visit: &Visit,
        again: impl FnOnce(&Visit) + 'static,
    ) {
        let gave_up = self.rereads.try_with_value(Rereads::gives_up) == Some(true);
        let Some(timer) = self
            .review
            .try_update_value(|review| review.landed(answer, gave_up, ASK_AGAIN))
        else {
            return;
        };
        let millis = match timer {
            Timer::Keep => return,
            Timer::Stop => None,
            Timer::Set(millis) => Some(millis),
        };
        let (review, visit) = (self.review, visit.clone());
        let timeout = millis.map(|millis| {
            Timeout::new(millis, move || {
                let _ = review.try_update_value(Review::fired);
                again(&visit);
            })
        });
        let _ = self.timer.try_set_value(timeout);
    }
}

/// Reads the machines into `fleet` now, when the events stream opens and
/// when an event asks for it, and the hub's own machine, as long as the
/// page shows; the time the cards are read at, every minute.
fn follow(fleet: Fleet, localizer: &Arc<Localizer>) {
    let reads = Reads::new();
    let (visit, departure) = Visit::begin();
    on_cleanup(move || drop(departure));
    fleet.now.set(ws::now_ms());
    read(fleet, reads, &visit);
    let (opening, hearing) = (visit.clone(), visit.clone());
    ws::listen(
        &ws::origin(),
        &visit,
        move || read(fleet, reads, &opening),
        move |event| {
            if reads_again(&event) {
                read(fleet, reads, &hearing);
            }
        },
    );
    follow_own(fleet, localizer, &visit);
    let ticking = visit.clone();
    spawn_local(async move {
        let _ = ticking
            .during(async move {
                loop {
                    gloo_timers::future::sleep(TICK).await;
                    if fleet.now.try_set(ws::now_ms()).is_some() {
                        break;
                    }
                }
            })
            .await;
    });
}

/// Reads the hub's own machine into `fleet` (decision 175): who it is,
/// once, asked again after each read unanswered past its patience, which
/// `fleet` notes (#1692); its operations, as the operations page follows
/// them; and its plans' status, read again each time an operation comes,
/// goes or changes its status, when its verdict can next change (decision
/// 198), and once its card's next run falls past due with no read since
/// (#1689). Its card shows once both who it is and its status are read, so
/// it never shows without its verdict.
fn follow_own(fleet: Fleet, localizer: &Arc<Localizer>, visit: &Visit) {
    let base = ws::origin();
    let identity = RwSignal::<Option<MachineDto>>::new(None);
    let status = RwSignal::<Option<StatusDto>>::new(None);
    let operations = RwSignal::new(OperationsState::default());
    // The history's read refused or unanswered leaves the card without
    // operations; the dashboard's own read says the hub didn't answer.
    let phase = RwSignal::new(Phase::Loading);
    let refused = RwSignal::<Option<Sentence>>::new(None);
    let say = Arc::clone(localizer);
    ws::watch(
        &base,
        operations,
        phase,
        refused,
        move |code, args, detail| refused_sentence(&say, code, args, detail),
        visit,
    );
    let url = format!("{base}/api/v1/machine");
    let asking = visit.clone();
    spawn_local(async move {
        let _ = asking
            .during(async move {
                loop {
                    if let Some(read) = ws::poll::<MachineDto>(&url, READ_PATIENCE).await {
                        let _ = identity.try_set(Some(read));
                        break;
                    }
                    fleet.own_unanswered(false);
                    gloo_timers::future::sleep(ASK_AGAIN).await;
                }
            })
            .await;
    });
    // Each operation and its status: the first, and each change of either,
    // reads the plans' status again. The effect reads `operations` itself,
    // so each change wakes it: a memo tracked and never read is never
    // computed, so it never hears a change.
    let story = StoredValue::new(OwnStory::default());
    let reads = Reads::new();
    let reading = visit.clone();
    Effect::new(move |_| {
        let moved = operations
            .with(|operations| story.try_update_value(|story| story.moves_on(operations)));
        if moved == Some(true) {
            read_status(fleet, (status, identity), reads, &reading);
        }
    });
    // Each read of the status that answers, when it did on the page's
    // clock: a next run that fell due before it needs no read of its own.
    let due = StoredValue::new(OwnDue::default());
    Effect::new(move |_| {
        if status.with(Option::is_some) {
            let _ = due.try_update_value(|due| due.answered(ws::now_ms()));
        }
    });
    // At each minute's tick, the card's next run found past due with no
    // read answered since reads the status again, a few tries for each: a
    // plan's next run can move on with no operation, as when a scheduled
    // run is skipped (#1689). Only the tick wakes it, not the machine's
    // changes, so a read landing never sends another. A read that fails
    // keeps the status the card shows.
    let rereading = visit.clone();
    Effect::new(move |_| {
        let now = fleet.now.get();
        let next = fleet
            .own
            .with_untracked(|own| own.card().map(|machine| next_run(machine, now)));
        let falls =
            next.is_some_and(|next| due.try_update_value(|due| due.falls(&next)) == Some(true));
        if falls {
            read_status(fleet, (status, identity), reads, &rereading);
        }
    });
    // The hub's own build, as the footer shows it, once the session told it
    // (decision 90; #1707).
    let told = use_context::<RwSignal<Option<Told>>>();
    Effect::new(move |_| {
        let Some(identity) = identity.get() else {
            return;
        };
        let build = told
            .and_then(|told| told.get())
            .map(|told| told.build.display());
        let own =
            status.with(|status| {
                let status = status.as_ref()?;
                Some(operations.with(|operations| {
                    own_machine(&identity, status, operations, build.as_deref())
                }))
            });
        if let Some(own) = own {
            fleet.own.set(Own::Read(own.map(Box::new)));
        }
    });
}

/// Reads the hub's own status into `status`, paced as `reads` says, and
/// again when its verdict can next change (decision 198). While none has
/// answered, a read unanswered past its patience is noted in `fleet`, as
/// the hub's own card can't show without it, as which read went
/// unanswered: its status once its `identity` is known.
fn read_status(
    fleet: Fleet,
    (status, identity): (RwSignal<Option<StatusDto>>, RwSignal<Option<MachineDto>>),
    reads: Reads,
    visit: &Visit,
) {
    let again = visit.clone();
    ws::reread_hub(
        format!("{}/api/v1/status", ws::origin()),
        reads.rereads,
        visit,
        (READ_PATIENCE, ASK_AGAIN),
        move |answer: Option<StatusDto>| {
            reads.landed(answer.as_ref().map(status_review), &again, move |visit| {
                read_status(fleet, (status, identity), reads, visit);
            });
            if let Some(answer) = answer {
                let _ = fleet.untold.try_set(answer.untold_failures.clone());
                let _ = status.try_set(Some(answer));
                return false;
            }
            let waiting = status.try_with_untracked(Option::is_none).unwrap_or(false);
            if waiting {
                fleet.own_unanswered(identity.try_with_untracked(Option::is_some) == Some(true));
            }
            waiting
        },
    );
}

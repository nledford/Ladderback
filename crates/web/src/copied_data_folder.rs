//! The DOM glue of the start page's notice of a copied data folder, or of a
//! machine its hub refused as a second computer or removed (§4.4, §7.1, §16
//! decisions 144, 150 and 154): it reads where the machine stands, and,
//! while its data folder came from another computer, says that backups run
//! and maintenance is stopped; while its hub refuses it, says so and the
//! two ways back, never that it is a copy; while its hub holds it removed,
//! says so and that a new ID paired again is the way back. Each offers a
//! new machine ID, which a review dialog confirms, but a copied hub's data
//! folder, whose notice names `ladderback hub-recover` instead (decision
//! 137). Once the new ID is taken, it says to restart Ladderback and links
//! to the restart. The
//! `@ui` scenarios of `features/ui/copied_data_folder.feature` run it in
//! the browsers.

use std::sync::Arc;

use api::{MachineDto, MachineStandingDto};
use l10n::{Localizer, msg};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::announcer::Politeness;
use crate::components::button::{Appearance, Content};
use crate::components::link::rules::{Destination, LinkPlacement, Matching};
use crate::components::{
    ACTIONS, Button, Confirmation, Link, ReviewDialog, Working, dialog_refusal_alert, focus_element,
};
use crate::live::reply;
use crate::repositories::Sentence;
use crate::routes::refused_sentence;
use crate::text;
use crate::variants::Tone;
use crate::ws::{self, Got, Posted};

/// The notice's heading, which names its region, and where focus goes once
/// the new ID is taken and the button that asked for it is gone.
const HEADING_ID: &str = "copied-data-folder-heading";

/// The button that asks for a new machine ID, which the review returns
/// focus to.
const NEW_ID_BUTTON_ID: &str = "copied-data-folder-new-id";

/// What the review says it is about.
const REVIEW_BODY_ID: &str = "copied-data-folder-review-body";

/// The routes the notice reads and posts to (§4.2).
const READ_PATH: &str = "/api/v1/machine";
const NEW_ID_PATH: &str = "/api/v1/machine/new-id";

/// Where the restart is offered (decision 94).
const RESTART_HREF: &str = "/settings#restart";

/// The start page's notice of a copied data folder, or of a machine its
/// hub refused or removed: nothing while the machine stands as usual, or
/// before the read is answered.
#[component]
pub(crate) fn CopiedDataFolder(localizer: Arc<Localizer>) -> impl IntoView {
    // Where the machine stands, and whether its copied data folder is a
    // hub's, which takes no new ID.
    let standing = RwSignal::<Option<(MachineStandingDto, bool)>>::new(None);
    spawn_local(async move {
        let url = format!("{}{READ_PATH}", ws::origin());
        if let Some(Got::Read(read)) = ws::get::<MachineDto>(&url).await {
            // The reader may have left the page before the answer came.
            standing.try_set(Some((read.standing, read.hub)));
        }
    });
    let open = RwSignal::new(false);
    let busy = RwSignal::new(false);
    // A request the daemon refused or didn't answer, said in the review.
    let problem = RwSignal::<Option<Sentence>>::new(None);

    let take_localizer = Arc::clone(&localizer);
    let take = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        problem.set(None);
        let localizer = Arc::clone(&take_localizer);
        spawn_local(async move {
            let url = format!("{}{NEW_ID_PATH}", ws::origin());
            let posted = ws::post(&url, &serde_json::Map::new()).await;
            busy.try_set(false);
            let said = match posted {
                Some(Posted::Done(answer)) => match serde_json::from_str::<MachineDto>(&answer) {
                    Ok(read) => {
                        // Closed first, then redrawn: the button the review
                        // returns focus to goes with the redraw, so focus
                        // moves to the notice's heading once it is drawn
                        // (WCAG 2.4.3).
                        open.try_set(false);
                        standing.try_set(Some((read.standing, read.hub)));
                        request_animation_frame(|| {
                            focus_element(HEADING_ID);
                        });
                        reply(
                            Politeness::Polite,
                            &text(&localizer, msg::UI_COPIED_DATA_FOLDER_TAKEN_SAID),
                        );
                        return;
                    }
                    Err(_) => unanswered(&localizer),
                },
                Some(Posted::Refused(code, args, detail)) => {
                    refused_sentence(&localizer, code, &args, detail.as_deref())
                }
                None => unanswered(&localizer),
            };
            problem.try_set(Some(said));
        });
    });

    let (copied, refused, removed) = offers(&localizer);
    let copied_heading = text(&localizer, msg::UI_COPIED_DATA_FOLDER_HEADING);
    let refused_heading = text(&localizer, msg::UI_REFUSED_MACHINE_HEADING);
    let removed_heading = text(&localizer, msg::UI_REMOVED_MACHINE_HEADING);
    let taken_heading = text(&localizer, msg::UI_COPIED_DATA_FOLDER_TAKEN_HEADING);
    let taken = text(&localizer, msg::UI_COPIED_DATA_FOLDER_TAKEN);
    let maintenance_off = text(&localizer, msg::UI_COPIED_DATA_FOLDER_MAINTENANCE_OFF);
    let restart_label = text(&localizer, msg::UI_COPIED_DATA_FOLDER_RESTART);
    let hub_body = text(&localizer, msg::UI_COPIED_HUB_BODY);
    (move || {
        // A machine its hub refused may be the original computer: neither
        // its notice nor the one once its new ID is taken says its data
        // folder came from another computer. One its hub removed is the
        // same computer: its button doesn't call it a new one, and its
        // review says it pairs again. A copied hub takes no new ID: the
        // notice names the recovery handover, with no button.
        let read = standing.get()?;
        if is_copied_hub(read) {
            return Some(
                view! {
                    <section aria-labelledby=HEADING_ID>
                        <h2 id=HEADING_ID tabindex="-1" class="my-1 text-[1.125rem]">
                            {copied_heading.clone()}
                        </h2>
                        <p>{hub_body.clone()}</p>
                    </section>
                }
                .into_any(),
            );
        }
        let (heading, offered) = match read.0 {
            MachineStandingDto::Copied => (copied_heading.clone(), Some(copied.clone())),
            MachineStandingDto::RefusedByHub => (refused_heading.clone(), Some(refused.clone())),
            MachineStandingDto::RemovedByHub => (removed_heading.clone(), Some(removed.clone())),
            MachineStandingDto::NewIdTaken => (taken_heading.clone(), None),
            MachineStandingDto::Same | MachineStandingDto::Unread => return None,
        };
        let content = if let Some(offer) = offered {
            let review_localizer = Arc::clone(&localizer);
            view! {
                <p>{offer.body}</p>
                <div class=ACTIONS>
                    <Button
                        content=Content::Text(offer.button.into())
                        id=NEW_ID_BUTTON_ID
                        appearance=Appearance::Filled
                        tone=Tone::Primary
                        on_press=Callback::new(move |()| {
                            problem.set(None);
                            open.set(true);
                        })
                    />
                </div>
                {review(&review_localizer, offer.review, open, busy, problem, take)}
            }
            .into_any()
        } else {
            let restart_localizer = Arc::clone(&localizer);
            let restart_label = restart_label.clone();
            view! {
                <p>{taken.clone()}</p>
                <p>{maintenance_off.clone()}</p>
                <p>
                    {Destination::route(RESTART_HREF, Matching::Exact)
                        .map(|to| {
                            view! {
                                <Link
                                    to=to
                                    localizer=restart_localizer
                                    placement=LinkPlacement::InText
                                >
                                    {restart_label}
                                </Link>
                            }
                        })}
                </p>
            }
            .into_any()
        };
        Some(
            view! {
                // The notice's region, named by its heading. The heading takes
                // focus once the new ID is taken (WCAG 2.4.3).
                <section aria-labelledby=HEADING_ID>
                    <h2 id=HEADING_ID tabindex="-1" class="my-1 text-[1.125rem]">
                        {heading}
                    </h2>
                    {content}
                </section>
            }
            .into_any(),
        )
    })
    .into_any()
}

/// Whether the notice is for a hub's copied data folder, which takes no new
/// ID and is pointed to `ladderback hub-recover` instead (decision 137). A
/// copied machine that isn't a hub, or a hub that stands as usual, isn't.
fn is_copied_hub(read: (MachineStandingDto, bool)) -> bool {
    read == (MachineStandingDto::Copied, true)
}

/// What the notice says and offers to a machine that may take a new ID:
/// its body, the button that asks, and what the review says of it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Offer {
    body: String,
    button: String,
    review: String,
}

/// What the notice offers a copied data folder, a machine its hub refused
/// and one its hub removed. A refused machine is told why in its own words
/// and offered a new ID as a copy is.
fn offers(localizer: &Localizer) -> (Offer, Offer, Offer) {
    let copied = Offer {
        body: text(localizer, msg::UI_COPIED_DATA_FOLDER_BODY),
        button: text(localizer, msg::UI_COPIED_DATA_FOLDER_NEW_ID),
        review: text(localizer, msg::UI_COPIED_DATA_FOLDER_REVIEW_BODY),
    };
    let refused = Offer {
        body: text(localizer, msg::UI_REFUSED_MACHINE_BODY),
        ..copied.clone()
    };
    let removed = Offer {
        body: text(localizer, msg::UI_REMOVED_MACHINE_BODY),
        button: text(localizer, msg::UI_REMOVED_MACHINE_NEW_ID),
        review: text(localizer, msg::UI_REMOVED_MACHINE_REVIEW_BODY),
    };
    (copied, refused, removed)
}

/// The review of taking a new machine ID: what happens to this computer's
/// plans, its maintenance and the snapshots under the old ID, as `body`
/// says it.
fn review(
    localizer: &Arc<Localizer>,
    body: String,
    open: RwSignal<bool>,
    busy: RwSignal<bool>,
    problem: RwSignal<Option<Sentence>>,
    take: Callback<()>,
) -> impl IntoView + use<> {
    let problem_localizer = Arc::clone(localizer);
    view! {
        <ReviewDialog
            open=open
            title=text(localizer, msg::UI_COPIED_DATA_FOLDER_REVIEW_TITLE)
            dismiss_label=text(localizer, msg::UI_REVIEW_CANCEL)
            confirm=Some(Confirmation {
                label: text(localizer, msg::UI_COPIED_DATA_FOLDER_REVIEW_CONFIRM),
                tone: Tone::Error,
                action: take,
            })
            returns_to=NEW_ID_BUTTON_ID.to_owned()
            described_by=REVIEW_BODY_ID.to_owned()
            working=Working {
                active: busy.into(),
                status: text(localizer, msg::UI_COPIED_DATA_FOLDER_REVIEW_TAKING),
            }
            fallback=HEADING_ID.to_owned()
        >
            <p id=REVIEW_BODY_ID>{body}</p>
            {move || {
                problem.get().map(|sentence| dialog_refusal_alert(&problem_localizer, sentence))
            }}
        </ReviewDialog>
    }
}

/// A request the daemon didn't answer, or answered with what isn't where
/// the machine stands.
fn unanswered(localizer: &Localizer) -> Sentence {
    Sentence::new(
        &text(localizer, msg::UI_COPIED_DATA_FOLDER_UNREACHABLE),
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_hubs_copied_data_folder_is_pointed_to_hub_recover() {
        assert!(is_copied_hub((MachineStandingDto::Copied, true)));
        assert!(!is_copied_hub((MachineStandingDto::Copied, false)));
        assert!(!is_copied_hub((MachineStandingDto::Same, true)));
        assert!(!is_copied_hub((MachineStandingDto::RefusedByHub, true)));
    }

    #[test]
    fn a_refused_machine_is_told_in_its_own_words_and_offered_a_new_id_as_a_copy_is() {
        let localizer = Localizer::new(&[]);
        let (copied, refused, removed) = offers(&localizer);
        assert_eq!(
            refused,
            Offer {
                body: text(&localizer, msg::UI_REFUSED_MACHINE_BODY),
                ..copied.clone()
            }
        );
        assert_ne!(refused.body, copied.body);
        assert_eq!(removed.body, text(&localizer, msg::UI_REMOVED_MACHINE_BODY));
    }
}

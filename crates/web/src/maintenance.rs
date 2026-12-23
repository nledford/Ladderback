//! The decisions behind the Snapshots page's maintenance (technical design
//! §4.4): the request each button sends, what a preview tells a person before
//! they confirm, how many rows a list shows, which group can be adopted and
//! how a run's end is awaited and announced, and what the page holds and
//! shows while a request is out or a run goes on. Every answer is data; the
//! page words it from the catalog (`wording.rs`). Host-tested here; the DOM
//! glue that sends the requests and shows the answers is `snapshots.rs`.

mod end;
mod follow;
mod groups;
mod panel;
mod request;
mod review;
mod standing;

pub(crate) use end::{End, Outcome};
pub(crate) use follow::{Awaited, Beat, Pace, Watched};
pub(crate) use groups::{
    Owner, Shown, Stuck, adopt_orphaned, adoption_targets, orphaned_stuck, shown, unmanaged_stuck,
};
pub(crate) use panel::{Effect, Panel, Refusal, Run, Step, Told};
pub(crate) use request::{
    Kind, adoption, cancel_path, groups_path, maintainer_path, operation_path, preview_path,
    request, start_path, started_run, switch_request, unreachable_after,
};
pub(crate) use review::{Confirm, Fact, Review, Rows, Wait};
pub(crate) use standing::{
    ConditionAlert, ListRefusal, Pickable, Standing, condition_alert, intro, list_refusal,
    newly_needed, offers_check, remember, visible,
};

#[cfg(test)]
mod tests;

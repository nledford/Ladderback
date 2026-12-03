//! The fleet's count of machines that need attention, in the header and on the pages.

use super::*;

/// The count is the machines the hub's verdict says need attention, as
/// the cards read it: a run falling due counts once the hub reads it so
/// (decision 198).
#[test]
fn the_count_is_the_machines_the_hubs_verdict_says_need_attention() {
    assert_eq!(attention_count(&[]), 0);
    let mut machines = [
        failing("demo-a"),
        falls_due("demo-b"),
        machine("demo-c", AT),
        failing("demo-d"),
    ];
    assert_eq!(attention_count(&machines), 2);
    if let Some(due) = machines.get_mut(1) {
        *due = fell_due("demo-b");
    }
    assert_eq!(attention_count(&machines), 3);
}

/// The link is "Machines" alone while no machine needs attention, and says
/// how many do in words, by its plural, while some do.
#[test]
fn the_machines_link_says_how_many_need_attention_only_while_some_do() {
    assert_eq!(
        machines_link(0),
        Words {
            id: msg::UI_NAV_MACHINES,
            args: Vec::new(),
        }
    );
    for (attention, said) in [(1, 1), (2, 2)] {
        assert_eq!(
            machines_link(attention),
            Words {
                id: msg::UI_NAV_MACHINES_ATTENTION,
                args: vec![("attention", MsgArg::Count(said))],
            }
        );
    }
}

/// A pause holds the count with the cards; the resume counts the latest.
#[test]
fn a_paused_fleets_count_holds_until_it_resumes() {
    let fleet = read_fleet(vec![falls_due("demo-desktop")]);
    let attention = fleet.attention();
    assert_eq!(attention.get_untracked(), 0);
    fleet.machines.set(vec![fell_due("demo-desktop")]);
    assert_eq!(attention.get_untracked(), 1, "live, it follows the reads");
    fleet.pause();
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-laptop")));
    assert_eq!(attention.get_untracked(), 1, "paused, it holds");
    fleet.resume();
    assert_eq!(attention.get_untracked(), 2);
}

/// A pause ends with the page that took it: the fleet shows the latest
/// again, saying nothing.
#[test]
fn a_released_pause_shows_the_latest_again() {
    let fleet = read_fleet(vec![machine("demo-a", AT)]);
    fleet.pause();
    fleet
        .machines
        .update(|machines| machines.push(machine("demo-b", AT)));
    fleet.release();
    assert!(!fleet.paused());
    assert_eq!(fleet.shown().get_untracked().len(), 2);
    fleet.release();
    assert!(!fleet.paused(), "a fleet not paused stays so");
}

/// Once following stops, the fleet forgets what it read: the next session
/// shows "Loading…" until its own read lands, never the last one's cards.
#[test]
fn a_reset_fleet_waits_for_its_first_read_as_a_new_one_does() {
    let fleet = read_fleet(vec![failing("demo-a")]);
    fleet
        .own
        .set(Own::Read(Some(Box::new(machine("demo-hub", AT)))));
    fleet.pause();
    fleet.reset();
    assert!(fleet.machines.get_untracked().is_empty());
    assert_eq!(fleet.state.get_untracked(), State::Loading);
    assert_eq!(fleet.own.get_untracked(), Own::Waiting);
    assert_eq!(fleet.now.get_untracked(), 0);
    assert!(!fleet.paused());
    assert_eq!(fleet.shown_state().get_untracked(), State::Loading);
    assert!(fleet.shown().get_untracked().is_empty());
}

/// The header's count follows the fleet live where the Machines link is
/// current: the dashboard and each machine's page, below `/machines`.
#[test]
fn the_count_is_live_on_the_dashboard_and_each_machines_page_alone() {
    for live in ["/", "/machines", "/machines/agent-demo-laptop"] {
        assert!(counts_live(live), "{live}");
    }
    for fixed in [
        "/operations",
        "/plans",
        "/machinesx",
        "/settings/machines",
        "",
    ] {
        assert!(!counts_live(fixed), "{fixed}");
    }
}

/// On the dashboard and a machine's page the header's count follows the
/// fleet live, and their pause holds it as it holds the cards.
#[test]
fn the_headers_count_follows_the_fleet_live_on_the_dashboard_held_by_its_pause() {
    let fleet = read_fleet(vec![falls_due("demo-desktop")]);
    let page = RwSignal::new("/".to_owned());
    let count = fleet.header_attention(page.into());
    assert_eq!(count.get_untracked(), 0);
    fleet.machines.set(vec![fell_due("demo-desktop")]);
    assert_eq!(count.get_untracked(), 1);
    fleet.pause();
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-laptop")));
    assert_eq!(count.get_untracked(), 1, "paused, it holds");
    fleet.resume();
    assert_eq!(count.get_untracked(), 2);
    page.set("/machines/agent-demo-desktop".to_owned());
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-nas")));
    assert_eq!(count.get_untracked(), 3, "a machine's page is live too");
}

/// On any other page the header's count is read as the page opens and holds
/// while the reader is there, whatever the fleet reads meanwhile; the next
/// page opened reads it again (decision 200).
#[test]
fn elsewhere_the_headers_count_is_read_as_the_page_opens_and_holds_until_another_opens() {
    let fleet = read_fleet(vec![falls_due("demo-desktop")]);
    let page = RwSignal::new("/operations".to_owned());
    let count = fleet.header_attention(page.into());
    assert_eq!(count.get_untracked(), 0);
    fleet.machines.set(vec![fell_due("demo-desktop")]);
    assert_eq!(count.get_untracked(), 0, "a run falling due");
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-laptop")));
    fleet
        .own
        .set(Own::Read(Some(Box::new(failing("demo-hub")))));
    fleet.state.set(State::Unreachable);
    assert_eq!(count.get_untracked(), 0, "reads landing");
    page.set("/plans".to_owned());
    assert_eq!(count.get_untracked(), 3);
    page.set("/operations".to_owned());
    assert_eq!(count.get_untracked(), 3);
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-nas")));
    assert_eq!(count.get_untracked(), 3, "another page opened, it holds");
}

/// A page opened before the fleet's first read has landed counts once it
/// lands, the hub's own machine with it, then holds.
#[test]
fn a_page_opened_before_the_first_read_counts_once_it_lands() {
    let fleet = Fleet::new();
    fleet.now.set(AT_MS);
    let page = RwSignal::new("/operations".to_owned());
    let count = fleet.header_attention(page.into());
    fleet.machines.set(vec![failing("demo-laptop")]);
    assert_eq!(count.get_untracked(), 0, "the machines still loading");
    fleet.state.set(State::Ready);
    assert_eq!(count.get_untracked(), 0, "the hub's own still waited for");
    fleet
        .own
        .set(Own::Read(Some(Box::new(failing("demo-hub")))));
    assert_eq!(count.get_untracked(), 2);
    fleet
        .machines
        .update(|machines| machines.push(failing("demo-nas")));
    assert_eq!(count.get_untracked(), 2);
}

/// Signed out and in again on the same page, the count the page read is the
/// last session's: it is read again once the new session's first read
/// lands.
#[test]
fn a_reset_fleet_counts_again_on_the_same_page_once_its_first_read_lands() {
    let fleet = read_fleet(vec![failing("demo-laptop")]);
    let page = RwSignal::new("/operations".to_owned());
    let count = fleet.header_attention(page.into());
    assert_eq!(count.get_untracked(), 1);
    fleet.reset();
    assert_eq!(count.get_untracked(), 0, "nothing read yet");
    fleet.now.set(AT_MS);
    fleet
        .machines
        .set(vec![failing("demo-laptop"), failing("demo-nas")]);
    fleet.own.set(Own::Read(None));
    fleet.state.set(State::Ready);
    assert_eq!(count.get_untracked(), 2);
}

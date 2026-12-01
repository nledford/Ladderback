use super::*;

fn token(token_id: &str, seconds_left: u64) -> UnusedPairingTokenDto {
    UnusedPairingTokenDto {
        token_id: token_id.to_owned(),
        made_at: "2026-11-25T09:45:00Z".to_owned(),
        expires_at: "2026-11-25T10:00:00Z".to_owned(),
        seconds_left,
    }
}

/// The IDs of `tokens`, in their order.
fn ids(tokens: &[UnusedPairingTokenDto]) -> Vec<&str> {
    tokens.iter().map(|token| token.token_id.as_str()).collect()
}

/// A list that answered with `tokens`.
fn listed(tokens: Vec<UnusedPairingTokenDto>) -> UnusedTokens {
    let listed = UnusedTokens::new();
    listed.tokens.set(tokens);
    listed.state.set(State::Ready);
    listed
}

#[test]
fn an_unread_list_shows_no_token_while_it_loads() {
    let list = UnusedTokens::new();
    assert!(list.shown().get().is_empty());
    assert_eq!(list.shown_state().get(), State::Loading);
    assert_eq!(list.pending(), 0);
}

#[test]
fn a_list_not_paused_shows_the_latest_read_and_counts_nothing() {
    let list = listed(vec![token("A1", 900)]);
    list.tokens.set(vec![token("B2", 600)]);
    assert_eq!(ids(&list.shown().get()), ["B2"]);
    assert_eq!(list.shown_state().get(), State::Ready);
    assert_eq!(list.pending(), 0);
}

#[test]
fn a_paused_list_shows_its_copy_and_counts_each_token_that_came_or_went() {
    let list = listed(vec![token("A1", 900), token("B2", 600)]);
    list.pause();
    assert_eq!(list.pending(), 0, "nothing changed yet");
    list.tokens.set(vec![token("B2", 590), token("C3", 900)]);
    list.state.set(State::Unreachable);
    assert_eq!(ids(&list.shown().get()), ["A1", "B2"]);
    assert_eq!(list.shown_state().get(), State::Ready);
    assert_eq!(
        list.pending(),
        3,
        "A1 went, C3 came, and the hub stopped answering"
    );
    list.resume();
    assert_eq!(ids(&list.shown().get()), ["B2", "C3"]);
    assert_eq!(list.shown_state().get(), State::Unreachable);
    assert_eq!(list.pending(), 0);
}

#[test]
fn a_tokens_time_left_is_no_change_while_paused() {
    let list = listed(vec![token("A1", 900)]);
    list.pause();
    list.tokens.set(vec![token("A1", 30)]);
    assert_eq!(list.pending(), 0);
    assert_eq!(
        list.shown().get()[0].seconds_left,
        900,
        "the copy holds still"
    );
}

#[test]
fn a_second_pause_keeps_the_copy_the_first_took() {
    let list = listed(vec![token("A1", 900)]);
    list.pause();
    list.tokens.set(Vec::new());
    list.pause();
    assert_eq!(ids(&list.shown().get()), ["A1"]);
    assert_eq!(list.pending(), 1);
}

#[test]
fn a_revoked_token_leaves_the_list_and_the_copy_at_once() {
    let list = listed(vec![token("A1", 900), token("B2", 600)]);
    list.revoked("A1");
    assert_eq!(ids(&list.shown().get()), ["B2"]);
    list.pause();
    list.revoked("B2");
    assert!(
        list.shown().get().is_empty(),
        "the reader's own revoke shows while paused"
    );
    assert_eq!(list.pending(), 0);
    list.resume();
    assert!(list.shown().get().is_empty());
}

#[test]
fn each_ask_to_read_again_is_seen_by_the_lists_reader() {
    let list = UnusedTokens::new();
    let before = list.asks();
    list.ask();
    let once = list.asks();
    assert_ne!(once, before);
    list.ask();
    assert_ne!(list.asks(), once);
}

#[test]
fn only_a_token_the_hub_no_longer_holds_drops_its_row_on_a_refused_revoke() {
    assert!(gone_on_refusal(ErrorCode::PairingTokenUnknown));
    assert!(!gone_on_refusal(ErrorCode::PairingNeedsSignIn));
    assert!(!gone_on_refusal(ErrorCode::StepUpFailed));
}

use super::*;
use crate::Uuid;
use crate::fleet::{BindingKind, KEY_BYTES, TokenUse};

fn key(byte: u8) -> PublicKey {
    PublicKey::from_bytes([byte; KEY_BYTES]).unwrap()
}

fn agent(n: u8) -> AgentId {
    AgentId::from_uuid(Uuid::from_bytes([n; 16]))
}

fn session(byte: u8) -> SessionDigest {
    SessionDigest::from_bytes([byte; 32])
}

/// `seconds` seconds into the hub's day.
fn at(seconds: i64) -> Timestamp {
    Timestamp::from_second(1_800_000_000 + seconds).unwrap()
}

/// The token whose pairing key is `key(n)`, made at 0 and lapsing at 900.
fn token(n: u8) -> TokenRecord {
    TokenRecord {
        pairing_key: key(n),
        hub_key: key(1),
        kind: BindingKind::None,
        made_at: at(0),
        expires_at: at(900),
        state: TokenUse::Unused,
    }
}

/// Session 1 made token 2, and agent 3 with key 3 paired with it.
fn sitting() -> SameSittings {
    let mut sittings = SameSittings::default();
    sittings.made(session(1), &token(2), at(0));
    sittings.paired(&key(2), agent(3), key(3));
    sittings
}

#[test]
fn the_session_that_made_a_token_approves_its_machine_once() {
    let mut sittings = sitting();
    assert!(sittings.take(&session(1), agent(3), &key(3), at(60)));
    assert!(!sittings.take(&session(1), agent(3), &key(3), at(61)));
}

#[test]
fn another_session_approves_nothing_and_leaves_the_sitting_to_its_own() {
    let mut sittings = sitting();
    assert!(!sittings.take(&session(9), agent(3), &key(3), at(60)));
    assert!(sittings.take(&session(1), agent(3), &key(3), at(60)));
}

#[test]
fn only_the_agent_and_key_that_paired_with_the_token_are_approved() {
    let mut sittings = sitting();
    assert!(!sittings.take(&session(1), agent(4), &key(4), at(60)));
    assert!(!sittings.take(&session(1), agent(3), &key(4), at(60)));
    assert!(!sittings.take(&session(1), agent(4), &key(3), at(60)));
    assert!(sittings.take(&session(1), agent(3), &key(3), at(60)));
}

#[test]
fn a_token_no_machine_paired_with_approves_nothing() {
    let mut sittings = SameSittings::default();
    sittings.made(session(1), &token(2), at(0));
    assert!(!sittings.take(&session(1), agent(3), &key(3), at(60)));
}

#[test]
fn a_machine_paired_with_another_token_is_not_this_tokens() {
    let mut sittings = SameSittings::default();
    sittings.made(session(1), &token(2), at(0));
    // Token 5 was made elsewhere, at the hub's terminal or in another
    // session: no sitting of session 1 stands for it.
    sittings.paired(&key(5), agent(3), key(3));
    assert!(!sittings.take(&session(1), agent(3), &key(3), at(60)));
}

#[test]
fn the_first_machine_on_a_token_is_kept() {
    let mut sittings = sitting();
    sittings.paired(&key(2), agent(4), key(4));
    assert!(!sittings.take(&session(1), agent(4), &key(4), at(60)));
    assert!(sittings.take(&session(1), agent(3), &key(3), at(60)));
}

#[test]
fn the_sitting_lapses_with_its_token() {
    assert!(sitting().take(&session(1), agent(3), &key(3), at(899)));
    assert!(!sitting().take(&session(1), agent(3), &key(3), at(900)));
    assert!(!sitting().take(&session(1), agent(3), &key(3), at(901)));
}

#[test]
fn a_spent_sitting_leaves_the_others_standing() {
    let mut sittings = sitting();
    sittings.made(session(1), &token(5), at(10));
    sittings.paired(&key(5), agent(6), key(6));
    assert!(sittings.take(&session(1), agent(3), &key(3), at(60)));
    assert!(sittings.take(&session(1), agent(6), &key(6), at(60)));
}

#[test]
fn what_lapsed_is_let_go_when_a_token_is_made_or_an_approval_asked() {
    let mut later = TokenRecord {
        made_at: at(900),
        expires_at: at(1_800),
        ..token(5)
    };
    let mut sittings = sitting();
    sittings.made(session(1), &later, at(900));
    let mut kept = SameSittings::default();
    kept.made(session(1), &later, at(900));
    assert_eq!(sittings, kept);

    later.expires_at = at(901);
    let mut sittings = sitting();
    sittings.made(session(1), &later, at(899));
    assert!(!sittings.take(&session(1), agent(3), &key(4), at(901)));
    assert_eq!(sittings, SameSittings::default());
}

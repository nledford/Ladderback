use domain::fleet::{EpochSeconds, Holder, Hostname, PublicKey, Refused, Signature, WireName};

use super::*;
use crate::ports::{IdentityError, RandomUnavailable, SigningError};

const ADDRESS: &str = "https://hub.example";

/// A refusal the hub signed with the code named `name`, naming `holder`.
fn signed(name: &str, holder: Option<Holder>) -> Refused {
    Refused {
        code: WireName::parse(name).unwrap(),
        holder,
        signature: Signature::from_bytes([0; 64]).unwrap(),
    }
}

fn closed(reason: Option<&str>) -> LinkError {
    LinkError::Closed {
        reason: reason.map(str::to_owned),
    }
}

/// A refusal of `code` naming the hub's address, with `detail`.
fn at(code: ErrorCode, detail: Option<&str>) -> Refusal {
    Refusal {
        code,
        args: vec![("address", MsgArg::Text(ADDRESS.to_owned()))],
        detail: detail.map(str::to_owned),
    }
}

fn key(byte: u8) -> PublicKey {
    PublicKey::from_bytes([byte; 32]).unwrap()
}

/// Each way `pair` can fail is said with the code that names it, the
/// address where the person can check it, and the system's words where
/// they say more than the code.
#[test]
fn each_pair_failure_is_said_with_its_code() {
    let unreachable = LinkError::Unreachable {
        detail: "refused".to_owned(),
    };
    let untrusted = LinkError::Untrusted {
        detail: "unknown issuer".to_owned(),
    };
    let tls = LinkError::TlsRefused {
        detail: "no TLS 1.3".to_owned(),
    };
    let cases = [
        (
            PairFailure::Route(RouteRefused::PlainOffLoopback),
            Refusal::of(ErrorCode::PlainAddress),
        ),
        (
            PairFailure::Route(RouteRefused::Malformed),
            at(ErrorCode::HubUnreachable, None),
        ),
        (
            PairFailure::Link(unreachable),
            at(ErrorCode::HubUnreachable, Some("refused")),
        ),
        (
            PairFailure::Link(LinkError::PinMismatch),
            at(ErrorCode::HubPinMismatch, None),
        ),
        (
            PairFailure::Link(untrusted),
            at(ErrorCode::HubUntrusted, Some("unknown issuer")),
        ),
        (
            PairFailure::Link(tls),
            at(ErrorCode::HubTlsRefused, Some("no TLS 1.3")),
        ),
        (
            PairFailure::Pairing(AgentPairingError::HubKeyMismatch),
            Refusal::of(ErrorCode::HubKeyMismatch),
        ),
        (
            PairFailure::Pairing(AgentPairingError::HubProofInvalid),
            Refusal::of(ErrorCode::HubProofInvalid),
        ),
        (
            PairFailure::Pairing(AgentPairingError::BindingUnavailable),
            Refusal::of(ErrorCode::BindingUnavailable),
        ),
        (
            PairFailure::Pairing(AgentPairingError::Refused(signed("token-used", None))),
            Refusal::of(ErrorCode::TokenUsed),
        ),
    ];
    for (failure, expected) in cases {
        assert_eq!(failure.refusal(ADDRESS), expected, "{failure:?}");
    }
}

/// A connection that broke, or a hub that answered out of turn or
/// unsigned, is a lost connection, with nothing more to say.
#[test]
fn a_pairing_that_broke_off_is_a_lost_connection() {
    for failure in [
        PairFailure::Link(closed(None)),
        PairFailure::Link(LinkError::Unreadable),
        PairFailure::OutOfTurn,
        PairFailure::Pairing(AgentPairingError::Unsigned),
    ] {
        assert_eq!(
            failure.refusal(ADDRESS),
            Refusal::of(ErrorCode::HubConnectionLost),
            "{failure:?}"
        );
    }
}

#[test]
fn a_peer_closing_before_its_proof_names_only_what_it_cannot_serve() {
    let failure = |reason| PairFailure::Link(closed(Some(reason)));
    assert_eq!(
        failure("binding-unavailable").refusal(ADDRESS),
        Refusal::of(ErrorCode::BindingUnavailable)
    );
    for reason in ["token-used", "hub-key-mismatch", "unknown", "nonsense"] {
        assert_eq!(
            failure(reason).refusal(ADDRESS),
            Refusal::of(ErrorCode::HubConnectionLost),
            "{reason}"
        );
    }
}

/// A hostname another machine holds is said with that machine's name and
/// when the hub last heard from it, so the person can find it.
#[test]
fn a_taken_hostname_names_its_holder_and_when_it_was_last_seen() {
    let holder = Holder {
        hostname: Hostname::parse("desk").unwrap(),
        last_seen: EpochSeconds::from_seconds(1_795_000_000),
    };
    let failure = PairFailure::Pairing(AgentPairingError::Refused(signed(
        "hostname-taken",
        Some(holder),
    )));
    assert_eq!(
        failure.refusal(ADDRESS),
        Refusal {
            code: ErrorCode::HostnameTaken,
            args: vec![
                ("hostname", MsgArg::Text("desk".to_owned())),
                ("last_seen", MsgArg::Text("2026-11-18 11:06 UTC".to_owned())),
            ],
            detail: None,
        }
    );
}

#[test]
fn a_moment_past_the_last_timestamp_shows_as_its_seconds() {
    assert_eq!(when(1_795_000_000), "2026-11-18 11:06 UTC");
    assert_eq!(when(u64::MAX), u64::MAX.to_string());
    let past_jiff = u64::try_from(i64::MAX).unwrap();
    assert_eq!(when(past_jiff), past_jiff.to_string());
}

/// A machine pinned to another hub is told so with both hubs' key
/// fingerprints, never in the error's debug text (#1637; decision 169).
#[test]
fn a_pin_on_another_hub_names_both_keys() {
    let failure = PairFailure::Pairing(AgentPairingError::PinnedToAnotherHub {
        pinned: key(7),
        token: key(9),
    });
    assert_eq!(
        failure.refusal(ADDRESS),
        Refusal {
            code: ErrorCode::PinnedToAnotherHub,
            args: vec![
                (
                    "pinned",
                    MsgArg::Text(Fingerprint::of_key(&key(7)).to_string())
                ),
                (
                    "token",
                    MsgArg::Text(Fingerprint::of_key(&key(9)).to_string())
                ),
            ],
            detail: None,
        }
    );
}

/// A failure no code names is said as unknown, with what went wrong as its
/// detail, so the person can report it.
#[test]
fn a_pairing_failure_no_code_names_is_unknown_with_its_detail() {
    for error in [
        AgentPairingError::NoCommonHandshake,
        AgentPairingError::Identity(IdentityError::AttemptInFlight),
        AgentPairingError::Signing(SigningError("no key".to_owned())),
    ] {
        let said = format!("{error:?}");
        assert_eq!(
            PairFailure::Pairing(error).refusal(ADDRESS),
            Refusal {
                code: ErrorCode::Unknown,
                args: Vec::new(),
                detail: Some(said),
            }
        );
    }
}

/// Each way `hub-status` can fail is said with the code that names it; a
/// link that broke for no reason the agent can act on is lost.
#[test]
fn each_connect_failure_is_said_with_its_code() {
    let code = |failure: ConnectFailure| failure.refusal(ADDRESS).code;
    let refused = |name: &str| ConnectFailure::Refused(signed(name, None));
    let lost = [
        ConnectFailure::Unsigned,
        ConnectFailure::OutOfTurn,
        ConnectFailure::Link(closed(None)),
        ConnectFailure::Link(closed(Some("token-used"))),
        ConnectFailure::Link(LinkError::Unreadable),
        ConnectFailure::Welcome(WelcomeRefused::Expiry),
        ConnectFailure::Welcome(WelcomeRefused::Protocols),
    ];
    for failure in lost {
        let said = format!("{failure:?}");
        assert_eq!(
            failure.refusal(ADDRESS),
            Refusal::of(ErrorCode::HubLinkLost),
            "{said}"
        );
    }
    let cases = [
        (
            ConnectFailure::Link(closed(Some("binding-unavailable"))),
            ErrorCode::BindingUnavailable,
        ),
        (
            ConnectFailure::Challenge(ChallengeRefused::BindingUnavailable),
            ErrorCode::BindingUnavailable,
        ),
        (
            ConnectFailure::Challenge(ChallengeRefused::HubKeyMismatch),
            ErrorCode::HubKeyMismatch,
        ),
        (
            ConnectFailure::Challenge(ChallengeRefused::HubProofInvalid),
            ErrorCode::HubProofInvalid,
        ),
        (
            ConnectFailure::Challenge(ChallengeRefused::NoCommonHandshake),
            ErrorCode::ProtocolOutOfDate,
        ),
        (
            ConnectFailure::Welcome(WelcomeRefused::NoCommonProtocol),
            ErrorCode::ProtocolOutOfDate,
        ),
        (
            ConnectFailure::Welcome(WelcomeRefused::GenerationLower),
            ErrorCode::GenerationLower,
        ),
        (
            ConnectFailure::Route(RouteRefused::PlainOffLoopback),
            ErrorCode::PlainAddress,
        ),
        (refused("proof-refused"), ErrorCode::ProofRefused),
        (refused("identity-conflict"), ErrorCode::IdentityConflict),
        (refused("machine-removed"), ErrorCode::MachineRemoved),
        (refused("generation-lower"), ErrorCode::HubLinkLost),
        (refused("hostname-taken"), ErrorCode::HubLinkLost),
        (refused("token-used"), ErrorCode::HubLinkLost),
    ];
    for (failure, expected) in cases {
        let said = format!("{failure:?}");
        assert_eq!(code(failure), expected, "{said}");
    }
}

/// A failure on the way to the hub is said as `pair` says it, naming the
/// address the person can check.
#[test]
fn a_connection_that_never_reached_the_hub_names_its_address() {
    let unreachable = LinkError::Unreachable {
        detail: "refused".to_owned(),
    };
    assert_eq!(
        ConnectFailure::Link(unreachable).refusal(ADDRESS),
        at(ErrorCode::HubUnreachable, Some("refused"))
    );
    assert_eq!(
        ConnectFailure::Link(LinkError::PinMismatch).refusal(ADDRESS),
        at(ErrorCode::HubPinMismatch, None)
    );
    assert_eq!(
        ConnectFailure::Route(RouteRefused::Malformed).refusal(ADDRESS),
        at(ErrorCode::HubUnreachable, None)
    );
}

/// A hub's signed refusal it may give a proof stands as its own code; any
/// other is a lost link whose detail still names the hub's code, so the
/// person can report it.
#[test]
fn a_refusal_a_proof_cannot_get_names_the_hubs_code() {
    let refusal = |name: &str| ConnectFailure::Refused(signed(name, None)).refusal(ADDRESS);
    for (name, code) in [
        ("proof-refused", ErrorCode::ProofRefused),
        ("identity-conflict", ErrorCode::IdentityConflict),
        ("machine-removed", ErrorCode::MachineRemoved),
    ] {
        assert_eq!(refusal(name), Refusal::of(code), "{name}");
    }
    for name in ["hostname-taken", "generation-lower", "token-used"] {
        assert_eq!(
            refusal(name),
            Refusal {
                code: ErrorCode::HubLinkLost,
                args: Vec::new(),
                detail: Some(name.to_owned()),
            }
        );
    }
}

/// A connection that failed in the machine itself, or with no pairing to
/// connect with, is said as unknown with what went wrong as its detail.
#[test]
fn a_connect_failure_no_code_names_is_unknown_with_its_detail() {
    for failure in [
        ConnectFailure::NotPaired,
        ConnectFailure::PinFull,
        ConnectFailure::Identity(IdentityError::AttemptInFlight),
        ConnectFailure::Signing(SigningError("no key".to_owned())),
        ConnectFailure::Random(RandomUnavailable("no entropy".to_owned())),
    ] {
        let said = format!("{failure:?}");
        assert_eq!(
            failure.refusal(ADDRESS),
            Refusal {
                code: ErrorCode::Unknown,
                args: Vec::new(),
                detail: Some(said),
            }
        );
    }
}

/// A hub that didn't prove the key this machine pinned is said in words of
/// its own, never with pairing's advice to pair again, which `pair` can't
/// follow while the machine holds that pin; every other failure is said
/// by its code.
#[test]
fn a_hub_that_proves_another_key_is_no_reason_to_pair_again() {
    for refused in [
        ChallengeRefused::HubKeyMismatch,
        ChallengeRefused::HubProofInvalid,
    ] {
        assert!(
            ConnectFailure::Challenge(refused).hub_unproved(),
            "{refused:?}"
        );
    }
    for other in [
        ConnectFailure::Challenge(ChallengeRefused::BindingUnavailable),
        ConnectFailure::Challenge(ChallengeRefused::NoCommonHandshake),
        ConnectFailure::Link(LinkError::PinMismatch),
        ConnectFailure::Unsigned,
    ] {
        assert!(!other.hub_unproved(), "{other:?}");
    }
}

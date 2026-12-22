use std::sync::Arc;

use domain::Uuid;
use domain::fleet::{
    Approval, EpochSeconds, Holder, HubPin, KeyFile, PublicKey, Refused, Signature, TokenTls,
    WireName,
};

use super::*;
use crate::fakes::{FakeClock, FakeSigning, InMemoryIdentity, LoopbackHubConnector, SeededRandom};
use crate::ports::{Identity, IdentityError, RandomUnavailable, SigningError};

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

/// A connect failure said by its code: the refusal it is said with.
trait SaidByCode {
    fn refusal(&self, address: &str) -> Refusal;
}

impl SaidByCode for ConnectFailure {
    fn refusal(&self, address: &str) -> Refusal {
        match self.said(address) {
            Unconnected::Refused(refusal) => refusal,
            other => panic!("{self:?} is said as {other:?}, not by its code"),
        }
    }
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

/// A machine serving as a hub is told a hub pairs with no other hub, in
/// words that name `ladderback unpair` (I10).
#[test]
fn a_hub_pairing_with_a_hub_is_told_its_own_code() {
    assert_eq!(
        PairFailure::Pairing(AgentPairingError::ServingAsHub).refusal(ADDRESS),
        Refusal::of(ErrorCode::HubPairedWithAHub)
    );
}

/// A pairing refused while a prune deletes names the prune's repository
/// and operation, so the person knows what to wait for (#2214).
#[test]
fn a_pairing_refused_while_a_prune_deletes_names_the_prune() {
    let operation = domain::OperationId::from_uuid(Uuid::from_u128(0xcc));
    assert_eq!(
        PairFailure::Pairing(AgentPairingError::MaintenanceDeleting {
            operation,
            repository: domain::RepositoryAlias::parse("demo").unwrap(),
        })
        .refusal(ADDRESS),
        Refusal {
            code: ErrorCode::PairMaintenanceDeleting,
            args: vec![
                ("repository", text("demo")),
                ("operation", text(operation.as_uuid().to_string())),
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

/// A machine a recovered hub turned away because its list of machines
/// waiting after the recovery is full is told it waits and tries again,
/// in words of its own, never pairing's advice to pair again with a token
/// (§16, decision 185; #1468).
#[test]
fn a_full_waiting_list_says_the_machine_waits_and_never_pairs_again() {
    let failure = ConnectFailure::Refused(signed("waiting-list-full", None));
    let said = failure.refusal(ADDRESS);
    assert_eq!(
        serde_json::to_value(said.code).unwrap(),
        "waiting-list-full",
        "{said:?}"
    );
    assert_eq!(said.args, Vec::new());
    assert!(!failure.pairs_again());
}

/// A connection that failed in the machine itself is said as unknown with
/// what went wrong as its detail.
#[test]
fn a_connect_failure_no_code_names_is_unknown_with_its_detail() {
    for failure in [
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
        assert_eq!(
            ConnectFailure::Challenge(refused).said(ADDRESS),
            Unconnected::HubUnproved,
            "{refused:?}"
        );
    }
    for other in [
        ConnectFailure::Challenge(ChallengeRefused::BindingUnavailable),
        ConnectFailure::Challenge(ChallengeRefused::NoCommonHandshake),
        ConnectFailure::Link(LinkError::PinMismatch),
        ConnectFailure::Unsigned,
    ] {
        assert!(
            matches!(other.said(ADDRESS), Unconnected::Refused(_)),
            "{other:?}"
        );
    }
}

/// A machine the hub no longer knows, or one that lost its key, pairs again
/// at the address it was given; any other failure keeps the addresses it
/// had and ends there.
#[test]
fn only_a_refused_proof_or_a_lost_key_pairs_again() {
    let refused = |name: &str| ConnectFailure::Refused(signed(name, None));
    assert!(ConnectFailure::NotPaired.pairs_again());
    assert!(refused("proof-refused").pairs_again());
    for other in [
        refused("hub-unavailable"),
        refused("identity-conflict"),
        ConnectFailure::Challenge(ChallengeRefused::HubKeyMismatch),
        ConnectFailure::Link(LinkError::PinMismatch),
        ConnectFailure::Unsigned,
    ] {
        assert!(!other.pairs_again(), "{other:?}");
    }
}

/// A connection to the address the person gave keeps it once the hub there
/// proved itself, pairs again with a token where the hub no longer knows
/// the machine, and stops at any other failure.
#[test]
fn a_follow_keeps_the_address_pairs_again_or_stops() {
    let address = HubAddress::parse(ADDRESS).unwrap();
    let connected = Connected {
        approval: Approval::Approved,
        pin: HubPin::new(key(7), TokenTls::Ca, key(8), address),
        agent_key: key(9),
        new_epoch: false,
    };
    assert_eq!(
        followed(Ok(connected.clone())),
        Followed::Kept(Box::new(connected))
    );
    assert_eq!(
        followed(Err(ConnectFailure::NotPaired)),
        Followed::PairsAgain(ConnectFailure::NotPaired)
    );
    let mismatch = ConnectFailure::Link(LinkError::PinMismatch);
    assert_eq!(followed(Err(mismatch.clone())), Followed::NotKept(mismatch));
}

/// Connecting on the key files in `identity`, to no hub.
fn connecting(identity: InMemoryIdentity) -> ConnectToHub {
    ConnectToHub::new(
        Arc::new(identity),
        Arc::new(FakeSigning),
        Arc::new(SeededRandom::new(77)),
        Arc::new(FakeClock::new(
            Timestamp::from_second(1_800_000_000).unwrap(),
        )),
        Arc::new(LoopbackHubConnector::unanswered()),
        "0.5.0-agent".to_owned(),
        None,
    )
}

/// Key files holding a pin of the hub at [`ADDRESS`], and no agent key.
async fn pinned_only() -> InMemoryIdentity {
    let identity = InMemoryIdentity::default();
    identity
        .write_pin(&HubPin::new(
            key(7),
            TokenTls::Ca,
            key(8),
            HubAddress::parse(ADDRESS).unwrap(),
        ))
        .await
        .unwrap();
    identity
}

/// `pair <address>` as the terminal or the web UI asks it: `asked` the
/// name the person gave, `own` the machine's.
async fn follow(
    identity: InMemoryIdentity,
    agent_id: Option<AgentId>,
    address: &str,
    asked: Option<&str>,
    own: &str,
) -> Followed {
    let own = own.to_owned();
    connecting(identity)
        .follow(
            agent_id,
            address,
            asked.map(str::to_owned),
            || own_name(None, || own),
            None,
            None,
        )
        .await
}

fn machine_id() -> Option<AgentId> {
    Some(AgentId::from_uuid(Uuid::from_u128(1)))
}

/// A machine with no machine ID, or one that holds no pin, never paired:
/// the address goes with a token, and nothing is checked of it yet.
#[tokio::test]
async fn a_machine_that_never_paired_follows_no_hub() {
    assert_eq!(
        follow(pinned_only().await, None, ADDRESS, None, "laptop").await,
        Followed::NeedsToken
    );
    assert_eq!(
        follow(
            InMemoryIdentity::default(),
            machine_id(),
            "nonsense",
            None,
            ""
        )
        .await,
        Followed::NeedsToken
    );
}

/// A machine that holds a pin follows its hub, even when the pin can't be
/// read, whose reason connecting then says rather than pairing with a
/// token.
#[tokio::test]
async fn a_machine_whose_pin_cannot_be_read_still_follows_its_hub() {
    let damaged = IdentityError::Damaged {
        file: KeyFile::HubPin,
    };
    let identity = InMemoryIdentity::unreadable(damaged.clone());
    assert_eq!(
        follow(identity, machine_id(), ADDRESS, None, "laptop").await,
        Followed::NotKept(ConnectFailure::Identity(damaged))
    );
}

/// A paired machine checks the address, then the name it pairs under,
/// before it connects; a machine that lost its key pairs again with a
/// token.
#[tokio::test]
async fn a_paired_machine_checks_the_address_and_its_name_before_it_connects() {
    assert_eq!(
        follow(pinned_only().await, machine_id(), "nonsense", None, "").await,
        Followed::NotAnAddress
    );
    assert_eq!(
        follow(pinned_only().await, machine_id(), ADDRESS, None, "").await,
        Followed::NotAHostname(NotAHostname(String::new()))
    );
    assert_eq!(
        follow(pinned_only().await, machine_id(), ADDRESS, Some("desk"), "").await,
        Followed::PairsAgain(ConnectFailure::NotPaired)
    );
}

/// The machine pairs under the name the person gave, or else its own; a
/// name a hub doesn't take is given back as it was, to be said.
#[test]
fn a_machine_pairs_under_the_name_asked_or_else_its_own() {
    let named = |asked: Option<&str>, own: &str| {
        let own = own.to_owned();
        hostname_or_own(asked.map(str::to_owned), || own_name(None, || own))
    };
    let name = |text: &str| Hostname::parse(text).unwrap();
    assert_eq!(
        named(Some("desk"), "laptop"),
        Ok(AskedName::Chosen(name("desk")))
    );
    assert_eq!(
        named(None, "laptop"),
        Ok(AskedName::Computers(name("laptop")))
    );
    assert_eq!(named(Some(""), "laptop"), Err(NotAHostname(String::new())));
    assert_eq!(named(None, ""), Err(NotAHostname(String::new())));
}

/// With no name given, a machine goes by its configured `[agent] hostname`,
/// a name its person chose, and by its computer's name only when none is
/// configured (#2179).
#[test]
fn a_machine_named_by_nobody_goes_by_its_configured_name_or_else_its_computers() {
    let desk = domain::planning::Hostname::parse("desk").unwrap();
    let name = |text: &str| Hostname::parse(text).unwrap();
    assert_eq!(
        own_name(Some(&desk), || "laptop".to_owned()),
        Ok(AskedName::Chosen(name("desk")))
    );
    assert_eq!(
        own_name(None, || "laptop".to_owned()),
        Ok(AskedName::Computers(name("laptop")))
    );
    assert_eq!(
        hostname_or_own(Some("asked".to_owned()), || own_name(
            Some(&desk),
            String::new
        )),
        Ok(AskedName::Chosen(name("asked"))),
        "a name given goes first"
    );
}

/// A configured `[agent] hostname` that config.toml takes but a hub
/// doesn't, such as one ending in a space or holding an invisible
/// character, names nothing: the machine goes by its computer's name, and
/// pairing never fails over it (#2179).
#[test]
fn a_configured_name_a_hub_doesnt_take_gives_way_to_the_computers() {
    let laptop = Hostname::parse("laptop").unwrap();
    for refused in ["desk ", "de\u{200b}sk"] {
        let configured = domain::planning::Hostname::parse(refused).unwrap();
        assert_eq!(
            own_name(Some(&configured), || "laptop".to_owned()),
            Ok(AskedName::Computers(laptop.clone())),
            "{refused:?}"
        );
    }
}

/// A connection's `Hello` carries the name the pin keeps, which goes before
/// a name the person gave, set aside to be said; the name the machine goes
/// by is worked out only for a pin that keeps none, so one a hub wouldn't
/// take stops nothing then. A pin kept before it held a name carries the
/// configured name, or else the computer's (#2179).
#[test]
fn a_hello_carries_the_kept_name_before_any_other() {
    let name = |text: &str| Hostname::parse(text).unwrap();
    let paired = name("e2e-laptop");
    let unusable = || -> Result<AskedName, NotAHostname> { Err(NotAHostname(String::new())) };
    assert_eq!(
        hello_name(Some(&paired), None, unusable),
        Ok(HelloName::Paired {
            hostname: paired.clone(),
            set_aside: None
        })
    );
    assert_eq!(
        hello_name(Some(&paired), Some("desk ".to_owned()), unusable),
        Ok(HelloName::Paired {
            hostname: paired.clone(),
            set_aside: Some("desk ".to_owned())
        })
    );
    let desk = domain::planning::Hostname::parse("desk").unwrap();
    assert_eq!(
        hello_name(None, None, || own_name(Some(&desk), || "laptop".to_owned())),
        Ok(HelloName::Own(name("desk"))),
        "an old pin goes by the configured name"
    );
    assert_eq!(
        hello_name(None, None, || own_name(None, || "laptop".to_owned())),
        Ok(HelloName::Own(name("laptop")))
    );
    assert_eq!(
        hello_name(None, Some("asked".to_owned()), unusable),
        Ok(HelloName::Own(name("asked")))
    );
    assert_eq!(
        hello_name(None, None, unusable),
        Err(NotAHostname(String::new()))
    );
}

/// A name given that is the one the pin keeps isn't set aside: only one
/// that differs is said to be (#2179).
#[test]
fn a_name_given_that_is_the_kept_one_isnt_set_aside() {
    let desk = Hostname::parse("desk").unwrap();
    let unusable = || -> Result<AskedName, NotAHostname> { Err(NotAHostname(String::new())) };
    assert_eq!(
        hello_name(Some(&desk), Some("desk".to_owned()), unusable),
        Ok(HelloName::Paired {
            hostname: desk.clone(),
            set_aside: None
        })
    );
    assert_eq!(
        hello_name(Some(&desk), Some("laptop".to_owned()), unusable),
        Ok(HelloName::Paired {
            hostname: desk.clone(),
            set_aside: Some("laptop".to_owned())
        })
    );
}

/// A machine whose pin keeps the name it paired under follows its hub
/// under it, whatever its computer's name (#2179).
#[tokio::test]
async fn a_machine_that_keeps_its_name_follows_under_it() {
    let identity = InMemoryIdentity::default();
    let mut pin = HubPin::new(
        key(7),
        TokenTls::Ca,
        key(8),
        HubAddress::parse(ADDRESS).unwrap(),
    );
    pin.pair_as(Hostname::parse("desk").unwrap()).unwrap();
    identity.write_pin(&pin).await.unwrap();
    assert_eq!(
        follow(identity, machine_id(), ADDRESS, None, "").await,
        Followed::PairsAgain(ConnectFailure::NotPaired)
    );
}

/// A key file other users can read or change, which stopped the pairing or
/// the connection, is said by its file and mode rather than as a refusal;
/// any other key file error is said by its code.
#[test]
fn an_exposed_key_file_is_said_by_its_file_and_mode() {
    let exposed = || IdentityError::Exposed {
        file: KeyFile::AgentKey,
        mode: 0o644,
    };
    assert_eq!(
        PairFailure::Pairing(AgentPairingError::Identity(exposed())).said(ADDRESS),
        Unpaired::KeyFileExposed {
            file: KeyFile::AgentKey,
            mode: 0o644,
        }
    );
    assert_eq!(
        ConnectFailure::Identity(exposed()).said(ADDRESS),
        Unconnected::KeyFileExposed {
            file: KeyFile::AgentKey,
            mode: 0o644,
        }
    );
    let damaged = || IdentityError::Damaged {
        file: KeyFile::AgentKey,
    };
    assert!(matches!(
        PairFailure::Pairing(AgentPairingError::Identity(damaged())).said(ADDRESS),
        Unpaired::Refused(Refusal {
            code: ErrorCode::Unknown,
            ..
        })
    ));
    assert_eq!(
        ConnectFailure::Identity(damaged()).refusal(ADDRESS).code,
        ErrorCode::Unknown
    );
}

/// A pairing failure other than an exposed key file is said by its code.
#[test]
fn a_pairing_failure_is_said_by_its_code() {
    assert_eq!(
        PairFailure::Route(RouteRefused::PlainOffLoopback).said(ADDRESS),
        Unpaired::Refused(Refusal::of(ErrorCode::PlainAddress))
    );
}

/// A machine with no pin or no agent key is told it never paired, not
/// given a code.
#[test]
fn a_machine_that_never_paired_is_told_so() {
    assert_eq!(
        ConnectFailure::NotPaired.said(ADDRESS),
        Unconnected::NotPaired
    );
}

/// A kept forked recovery is said as a failure to connect to it is, by
/// `hub-forked`, naming the hub followed and its number, then the fork's
/// (decision 212); a pin with none says nothing.
#[test]
fn a_kept_forked_recovery_is_said_as_the_failure_it_was_found_by() {
    let mut pin = HubPin::new(
        key(7),
        TokenTls::Ca,
        key(9),
        HubAddress::parse(ADDRESS).unwrap(),
    );
    pin.recovery_number = 3;
    assert_eq!(forked(&pin), None);
    let other = domain::fleet::Recovery {
        number: 8,
        made_at: EpochSeconds::from_seconds(1_800_000_000),
        old_recovery_key: key(2),
        new_recovery_key: key(4),
        new_hub_key: key(5),
        handover_signature: Signature::from_bytes([0; 64]).unwrap(),
        rotation_signature: Signature::from_bytes([0; 64]).unwrap(),
    };
    pin.keep_fork(
        other.clone(),
        Timestamp::from_second(1_800_000_000).unwrap(),
    )
    .unwrap();
    let said = Refusal {
        code: ErrorCode::HubForked,
        args: vec![
            (
                "hub",
                MsgArg::Text(Fingerprint::of_key(&key(7)).to_string()),
            ),
            ("number", MsgArg::Count(3)),
            (
                "other",
                MsgArg::Text(Fingerprint::of_key(&key(5)).to_string()),
            ),
            ("other_number", MsgArg::Count(8)),
        ],
        detail: None,
    };
    assert_eq!(forked(&pin), Some(said.clone()));
    let failure = ConnectFailure::Forked(Box::new(crate::pairing::connection::Forked {
        hub_key: key(7),
        number: 3,
        other,
        beside: None,
    }));
    assert_eq!(failure.refusal(ADDRESS), said);
}

/// After a connection, `hub-status` says a kept forked recovery unless the
/// connection failed on that fork, which said it already: once, never
/// twice (decision 212).
#[test]
fn a_kept_forked_recovery_is_said_after_a_connection_once() {
    let mut pin = HubPin::new(
        key(7),
        TokenTls::Ca,
        key(9),
        HubAddress::parse(ADDRESS).unwrap(),
    );
    pin.recovery_number = 3;
    let other = other_recovery();
    let fork_failure = ConnectFailure::Forked(Box::new(crate::pairing::connection::Forked {
        hub_key: key(7),
        number: 3,
        other: other.clone(),
        beside: None,
    }));
    let other_failure = ConnectFailure::NotPaired;
    for failure in [None, Some(&other_failure), Some(&fork_failure)] {
        assert_eq!(
            forked_after(failure, &pin),
            None,
            "no fork kept: {failure:?}"
        );
    }
    pin.keep_fork(other, Timestamp::from_second(1_800_000_000).unwrap())
        .unwrap();
    let said = forked(&pin);
    assert!(said.is_some());
    assert_eq!(forked_after(None, &pin), said, "after connecting");
    assert_eq!(
        forked_after(Some(&other_failure), &pin),
        said,
        "after another failure"
    );
    assert_eq!(
        forked_after(Some(&fork_failure), &pin),
        None,
        "the failure said it"
    );
    // A later probe found another fork: the pin keeps the first, which
    // the failure didn't name, so it is said too.
    let another = ConnectFailure::Forked(Box::new(crate::pairing::connection::Forked {
        hub_key: key(7),
        number: 3,
        other: domain::fleet::Recovery {
            number: 9,
            new_hub_key: key(6),
            ..other_recovery()
        },
        beside: None,
    }));
    assert_eq!(
        forked_after(Some(&another), &pin),
        said,
        "a fork the failure didn't name"
    );
}

/// Recovery 8 from the kit of `key(2)`, handing the hub to `key(5)`.
fn other_recovery() -> domain::fleet::Recovery {
    domain::fleet::Recovery {
        number: 8,
        made_at: EpochSeconds::from_seconds(1_800_000_000),
        old_recovery_key: key(2),
        new_recovery_key: key(4),
        new_hub_key: key(5),
        handover_signature: Signature::from_bytes([0; 64]).unwrap(),
        rotation_signature: Signature::from_bytes([0; 64]).unwrap(),
    }
}

/// The builds `hub` and `machine`.
fn mismatch(hub: HubBuild, machine: &str) -> BuildMismatch {
    BuildMismatch {
        hub_key: domain::fleet::PublicKey::from_bytes([7; 32]).unwrap(),
        hub,
        machine: domain::fleet::MachineVersion::parse(machine).unwrap(),
    }
}

/// The hub's build `text`.
fn named(text: &str) -> HubBuild {
    HubBuild::Named(domain::fleet::MachineVersion::parse(text).unwrap())
}

/// The refusal `hub-version-mismatch` with `older` the older side, the
/// hub's build `hub`, when it named one, and the machine's `machine`.
fn upgrade(older: &str, hub: Option<&str>, machine: &str) -> Refusal {
    let text = |value: &str| MsgArg::Text(value.to_owned());
    let mut args = vec![("older", text(older))];
    if let Some(hub) = hub {
        args.push(("hub", text(hub)));
    }
    args.push(("machine", text(machine)));
    Refusal {
        code: ErrorCode::HubVersionMismatch,
        args,
        detail: None,
    }
}

/// Builds that don't read each other's frames are said the same by
/// `hub-status`, `pair` and the page: the older side by release, the
/// machine's when the hub is newer, the hub's when it is older, neither
/// for two builds of one release or a version that isn't a release
/// number, a hub that named no build as one older than this check, and a
/// hub whose build doesn't read as unknown, never as older (#2031).
#[test]
fn builds_that_dont_read_each_other_say_which_side_to_upgrade() {
    for (hub, machine, said) in [
        (
            named("0.7.0"),
            "0.6.0",
            upgrade("machine", Some("0.7.0"), "0.6.0"),
        ),
        (
            named("0.7.0"),
            "0.8.0",
            upgrade("hub", Some("0.7.0"), "0.8.0"),
        ),
        (
            HubBuild::Unnamed,
            "0.8.0",
            upgrade("unnamed-hub", None, "0.8.0"),
        ),
        (
            HubBuild::Unknown,
            "0.8.0",
            upgrade("unknown", None, "0.8.0"),
        ),
        (
            named("0.8.0"),
            "0.8.0+3f937cf",
            upgrade("another-build", Some("0.8.0"), "0.8.0+3f937cf"),
        ),
        (
            named("nightly"),
            "0.8.0",
            upgrade("another-build", Some("nightly"), "0.8.0"),
        ),
    ] {
        let mismatch = mismatch(hub, machine);
        assert_eq!(
            ConnectFailure::VersionMismatch(mismatch.clone()).refusal(ADDRESS),
            said,
            "{mismatch:?}"
        );
        assert_eq!(
            PairFailure::VersionMismatch(mismatch.clone()).said(ADDRESS),
            Unpaired::Refused(said),
            "{mismatch:?}"
        );
    }
}

/// A failure to follow the hub to an address that found the builds don't
/// read each other's frames leaves the pin as it was: pairing again
/// wouldn't help, so the person is told which side to upgrade (#2031).
#[test]
fn a_follow_refused_for_its_build_doesnt_pair_again() {
    let failure = ConnectFailure::VersionMismatch(mismatch(named("0.7.0"), "0.6.0"));
    assert_eq!(followed(Err(failure.clone())), Followed::NotKept(failure));
}

/// A pairing refused because the prunes' marks can't be read says so, not
/// that the failure is unknown (#2214).
#[test]
fn a_pairing_refused_as_the_prunes_marks_cant_be_read_says_so() {
    let refusal = PairFailure::Pairing(AgentPairingError::Deletions(
        crate::ports::StoreError::Unavailable {
            detail: "the database is busy".to_owned(),
        },
    ))
    .refusal(ADDRESS);
    assert_eq!(refusal.code, ErrorCode::PairMaintenanceUnreadable);
}

/// A pairing stopped after its `Pair` was sent says so in its own code:
/// the hub may list the machine already (#2215).
#[test]
fn a_pairing_stopped_after_its_pair_was_sent_says_so() {
    assert_eq!(
        PairFailure::Pairing(AgentPairingError::StoppedAfterPair)
            .refusal(ADDRESS)
            .code,
        ErrorCode::PairStoppedAfterSending
    );
}

/// A pairing stopped after its `Pair` was sent as its database couldn't be
/// read says so in its own code, not as a prune or another pairing (#2215).
#[test]
fn a_pairing_stopped_after_its_pair_as_its_database_couldnt_be_read_says_so() {
    assert_eq!(
        PairFailure::Pairing(AgentPairingError::StoppedAfterPairUnreadable)
            .refusal(ADDRESS)
            .code,
        ErrorCode::PairStoppedUnreadable
    );
}

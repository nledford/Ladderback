use api::sync::{
    AgentFrame, HelloPayload, HolderFrame, HubFrame, PairingSummaryPayload, WelcomePayload,
};
use domain::fleet::{
    BindingKind, Challenge, Connect, EpochSeconds, Handshakes, Holder, Hostname, KEY_BYTES,
    MAX_READS, MAX_READS_NAME_BYTES, MachineZone, Nonce, Pair, PairAnswer, Paired, PublicKey,
    Refused, SIGNATURE_BYTES, Shape, ShapesRead, Signature, WireName,
};
use domain::{AgentId, Uuid};

use super::*;

fn key(byte: u8) -> PublicKey {
    PublicKey::from_bytes([byte; KEY_BYTES]).unwrap()
}

/// A signature of `byte`s with a scalar half of zeros, which is canonical.
fn signature(byte: u8) -> Signature {
    let mut bytes = [0; SIGNATURE_BYTES];
    bytes[..KEY_BYTES].fill(byte);
    Signature::from_bytes(bytes).unwrap()
}

fn connect() -> Connect {
    Connect {
        reads: domain::fleet::ShapesRead::NONE,
        agent_id: AgentId::from_uuid(Uuid::from_u128(0x0123_4567_89ab_4def_8123_4567_89ab_cdef)),
        agent_nonce: Nonce::from_bytes([0x21; KEY_BYTES]),
        binding_kind: BindingKind::from_byte(1).unwrap(),
    }
}

fn pair() -> Pair {
    Pair {
        pairing_key: key(0x11),
        agent_key: key(0x22),
        counter: 7,
        hostname: Hostname::parse("nas").unwrap(),
        zone: None,
        pairing_signature: signature(0x33),
        agent_signature: signature(0x44),
    }
}

fn challenge() -> Challenge {
    Challenge {
        reads: domain::fleet::ShapesRead::NONE,
        hub_nonce: Nonce::from_bytes([0x55; KEY_BYTES]),
        hub_key: key(0x66),
        hub_handshakes: Handshakes::from_bits(1),
        hub_proof: signature(0x77),
        recoveries: vec![domain::fleet::Recovery {
            number: u32::MAX,
            made_at: EpochSeconds::from_seconds(u64::MAX),
            old_recovery_key: key(0x11),
            new_recovery_key: key(0x12),
            new_hub_key: key(0x13),
            handover_signature: signature(0x14),
            rotation_signature: signature(0x15),
        }],
    }
}

fn refused() -> PairAnswer {
    PairAnswer::Refused(Refused {
        code: WireName::parse("hostname-taken").unwrap(),
        holder: Some(Holder {
            hostname: Hostname::parse("NAS").unwrap(),
            last_seen: EpochSeconds::from_seconds(1_800_000_000),
        }),
        signature: signature(0x88),
    })
}

/// Each message goes through its frame's text and back unchanged.
#[test]
fn each_message_reads_back_from_its_frame() {
    for (frame, message) in [
        (
            connect_frame(&connect(), None),
            AgentMessage::Connect(connect()),
        ),
        (pair_frame(&pair()), AgentMessage::Pair(pair())),
    ] {
        let read = AgentFrame::from_text(&frame.to_text()).unwrap();
        assert_eq!(agent_message(&read), Ok(message));
    }
    let paired = PairAnswer::Paired(Paired {
        recovery_key: key(0x99),
        signature: signature(0xaa),
        hostname: None,
        approval: None,
    });
    for (frame, message) in [
        (
            challenge_frame(&challenge(), None),
            HubMessage::Challenge(challenge()),
        ),
        (answer_frame(&paired), HubMessage::Answer(paired.clone())),
        (answer_frame(&refused()), HubMessage::Answer(refused())),
    ] {
        let read = HubFrame::from_text(&frame.to_text()).unwrap();
        assert_eq!(hub_message(&read), Ok(message));
    }
}

/// A `Challenge` carries as many recoveries as the hub keeps, 8 at most,
/// each key and signature read as strictly as the challenge's own; a list
/// past 8, or one recovery that doesn't read, refuses the whole frame
/// (decision 203).
#[test]
fn a_challenges_recoveries_are_read_strictly() {
    let with = |recoveries: Vec<domain::fleet::Recovery>| Challenge {
        recoveries,
        ..challenge()
    };
    let one = challenge().recoveries[0].clone();
    let eight = with(vec![one.clone(); MAX_RECOVERIES]);
    assert_eq!(
        hub_message(&challenge_frame(&eight, None)),
        Ok(HubMessage::Challenge(eight.clone()))
    );
    let none = with(Vec::new());
    assert_eq!(
        hub_message(&challenge_frame(&none, None)),
        Ok(HubMessage::Challenge(none))
    );
    let nine = challenge_frame(&with(vec![one; MAX_RECOVERIES + 1]), None);
    assert_eq!(hub_message(&nine), Err(WireRefused));
    let HubFrame::Challenge { recoveries, .. } = challenge_frame(&eight, None) else {
        panic!("a challenge's frame");
    };
    let good = recoveries[0].clone();
    let small_order = encoded(&domain::fleet::SMALL_ORDER_KEYS[0]);
    let padded = format!("{}=", good.new_hub_key);
    let malleated = encoded(&[0xff; SIGNATURE_BYTES]);
    let spoiled: [fn(&mut RecoveryFrame, &str, &str, &str); 5] = [
        |frame, small_order, _, _| frame.old_recovery_key = small_order.to_owned(),
        |frame, _, padded, _| frame.new_hub_key = padded.to_owned(),
        |frame, _, _, _| frame.new_recovery_key = String::new(),
        |frame, _, _, malleated| frame.handover_signature = malleated.to_owned(),
        |frame, _, _, malleated| frame.rotation_signature = malleated.to_owned(),
    ];
    for spoil in spoiled {
        let mut bad = good.clone();
        spoil(&mut bad, &small_order, &padded, &malleated);
        let frame = HubFrame::Challenge {
            reads: None,
            hub_nonce: encoded(&[0x55; KEY_BYTES]),
            hub_key: encoded(key(0x66).as_bytes()),
            hub_handshakes: 1,
            hub_proof: encoded(signature(0x77).as_bytes()),
            handovers: Vec::new(),
            recoveries: vec![good.clone(), bad.clone()],
            hub_version: None,
        };
        assert_eq!(hub_message(&frame), Err(WireRefused), "{bad:?}");
    }
}

/// A hub sends no handover until ordinary rotation is built, and a
/// `Challenge`'s handovers are read as strictly as its recoveries: 8 at
/// most, each key and signature read strictly, or the whole frame is
/// refused (decision 203).
#[test]
fn a_challenges_handovers_are_read_strictly() {
    let HubFrame::Challenge {
        hub_nonce,
        hub_key,
        hub_handshakes,
        hub_proof,
        handovers,
        recoveries,
        ..
    } = challenge_frame(&challenge(), None)
    else {
        panic!("a challenge's frame");
    };
    assert_eq!(handovers, Vec::new());
    let with = |handovers: Vec<HandoverFrame>| HubFrame::Challenge {
        reads: None,
        hub_nonce: hub_nonce.clone(),
        hub_key: hub_key.clone(),
        hub_handshakes,
        hub_proof: hub_proof.clone(),
        handovers,
        recoveries: recoveries.clone(),
        hub_version: None,
    };
    let good = HandoverFrame {
        old_key: encoded(key(0x21).as_bytes()),
        new_key: encoded(key(0x22).as_bytes()),
        made_at: u64::MAX,
        signature: encoded(signature(0x23).as_bytes()),
    };
    assert_eq!(
        hub_message(&with(vec![good.clone(); 8])),
        Ok(HubMessage::Challenge(challenge()))
    );
    assert_eq!(hub_message(&with(vec![good.clone(); 9])), Err(WireRefused));
    let small_order = encoded(&domain::fleet::SMALL_ORDER_KEYS[0]);
    let malleated = encoded(&[0xff; SIGNATURE_BYTES]);
    for bad in [
        HandoverFrame {
            old_key: small_order.clone(),
            ..good.clone()
        },
        HandoverFrame {
            new_key: format!("{}=", good.new_key),
            ..good.clone()
        },
        HandoverFrame {
            signature: malleated,
            ..good.clone()
        },
    ] {
        assert_eq!(
            hub_message(&with(vec![good.clone(), bad.clone()])),
            Err(WireRefused),
            "{bad:?}"
        );
    }
}

/// The hostname the hub holds the agent under goes in `Paired`'s frame and
/// comes back from it.
#[test]
fn a_paired_answer_carries_the_hostname_the_hub_holds() {
    let paired = PairAnswer::Paired(Paired {
        recovery_key: key(0x99),
        signature: signature(0xaa),
        hostname: Some(Hostname::parse("laptop").unwrap()),
        approval: None,
    });
    let frame = answer_frame(&paired);
    let HubFrame::Paired { hostname, .. } = &frame else {
        panic!("not a Paired");
    };
    assert_eq!(hostname.as_deref(), Some("laptop"));
    let read = HubFrame::from_text(&frame.to_text()).unwrap();
    assert_eq!(hub_message(&read), Ok(HubMessage::Answer(paired)));
}

/// Whether a person has approved the agent goes in `Paired`'s frame and
/// comes back from it; a hub that predates it says nothing, which reads as
/// no word on it (#1341), and so does a status this build doesn't know.
#[test]
fn a_paired_answer_carries_whether_the_hub_approved_the_agent() {
    for (approval, status) in [
        (Approval::Approved, AgentApproval::Approved),
        (Approval::Pending, AgentApproval::Pending),
    ] {
        let paired = PairAnswer::Paired(Paired {
            recovery_key: key(0x99),
            signature: signature(0xaa),
            hostname: Some(Hostname::parse("laptop").unwrap()),
            approval: Some(approval),
        });
        let frame = answer_frame(&paired);
        let HubFrame::Paired { status: sent, .. } = &frame else {
            panic!("not a Paired");
        };
        assert_eq!(*sent, Some(status));
        let read = HubFrame::from_text(&frame.to_text()).unwrap();
        assert_eq!(hub_message(&read), Ok(HubMessage::Answer(paired)));
    }
    let older = HubFrame::Paired {
        recovery_key: encoded(key(0x99).as_bytes()),
        signature: encoded(signature(0xaa).as_bytes()),
        hostname: None,
        status: None,
    };
    let later = HubFrame::from_text(&format!(
        r#"{{"type":"paired","recovery_key":"{}","signature":"{}","status":"suspended"}}"#,
        encoded(key(0x99).as_bytes()),
        encoded(signature(0xaa).as_bytes()),
    ));
    for frame in [Ok(older), later] {
        assert_eq!(
            frame.map(|frame| hub_message(&frame)),
            Ok(Ok(HubMessage::Answer(PairAnswer::Paired(Paired {
                recovery_key: key(0x99),
                signature: signature(0xaa),
                hostname: None,
                approval: None,
            }))))
        );
    }
}

/// A hostname in `Paired` that isn't one refuses the hub's frame, as a
/// holder's does.
#[test]
fn a_paired_answer_with_a_hostname_out_of_shape_is_refused() {
    let HubFrame::Paired {
        recovery_key,
        signature,
        ..
    } = answer_frame(&PairAnswer::Paired(Paired {
        recovery_key: key(0x99),
        signature: signature(0xaa),
        hostname: None,
        approval: None,
    }))
    else {
        panic!("not a Paired");
    };
    for hostname in ["", " padded ", "gone\u{202e}wrong"] {
        let frame = HubFrame::Paired {
            recovery_key: recovery_key.clone(),
            signature: signature.clone(),
            hostname: Some(hostname.to_owned()),
            status: None,
        };
        assert_eq!(hub_message(&frame), Err(WireRefused), "{hostname:?}");
    }
}

/// Bytes go as unpadded base64url and an agent ID as its UUID's text, so a
/// frame is the same whoever writes it (decision 120, "The handshake").
#[test]
fn a_frame_holds_its_fields_as_the_wire_defines_them() {
    let AgentFrame::Connect {
        machine_id: agent_id,
        machine_nonce: agent_nonce,
        binding_kind,
        ..
    } = connect_frame(&connect(), None)
    else {
        panic!("not a Connect");
    };
    assert_eq!(agent_id, "01234567-89ab-4def-8123-456789abcdef");
    assert_eq!(agent_nonce, "ISEhISEhISEhISEhISEhISEhISEhISEhISEhISEhISE");
    assert_eq!(binding_kind, 1);
    let HubFrame::Refused { code, holder, .. } = answer_frame(&refused()) else {
        panic!("not a refusal");
    };
    assert_eq!(code, "hostname-taken");
    assert_eq!(
        holder,
        Some(HolderFrame {
            hostname: "NAS".to_owned(),
            last_seen: 1_800_000_000,
        })
    );
}

fn connect_with(change: impl FnOnce(&mut AgentFrame)) -> AgentFrame {
    let mut frame = connect_frame(&connect(), None);
    change(&mut frame);
    frame
}

/// A field that doesn't hold what it must refuses the frame: a nonce of
/// another length, padded or in the other alphabet, an ID that isn't a
/// UUID, a binding kind the protocol doesn't name.
#[test]
fn a_connect_with_a_field_out_of_shape_is_refused() {
    let nonce = |text: &str| {
        let text = text.to_owned();
        connect_with(move |frame| {
            if let AgentFrame::Connect {
                machine_nonce: agent_nonce,
                ..
            } = frame
            {
                *agent_nonce = text;
            }
        })
    };
    let good = "ISEhISEhISEhISEhISEhISEhISEhISEhISEhISEhISE";
    for frame in [
        nonce(good.get(1..).unwrap()),
        nonce(&format!("{good}A")),
        nonce(&format!("{good}=")),
        nonce(&good.replacen('I', "+", 1)),
        nonce(&good.replacen('I', "/", 1)),
        // The last character carries bits past the 32 bytes.
        nonce(&format!("{}F", good.get(..good.len() - 1).unwrap())),
        connect_with(|frame| {
            if let AgentFrame::Connect {
                machine_id: agent_id,
                ..
            } = frame
            {
                *agent_id = "nas".to_owned();
            }
        }),
        connect_with(|frame| {
            if let AgentFrame::Connect { binding_kind, .. } = frame {
                *binding_kind = 2;
            }
        }),
    ] {
        assert_eq!(agent_message(&frame), Err(WireRefused), "{frame:?}");
    }
}

/// A key the protocol refuses (all zeros is of small order), a hostname
/// that isn't one, or a signature of another length refuses a `Pair`.
#[test]
fn a_pair_with_a_field_out_of_shape_is_refused() {
    let with = |change: fn(&mut AgentFrame)| {
        let mut frame = pair_frame(&pair());
        change(&mut frame);
        frame
    };
    for frame in [
        with(|frame| {
            if let AgentFrame::Pair {
                machine_key: agent_key,
                ..
            } = frame
            {
                *agent_key = "A".repeat(43);
            }
        }),
        with(|frame| {
            if let AgentFrame::Pair { hostname, .. } = frame {
                hostname.clear();
            }
        }),
        with(|frame| {
            if let AgentFrame::Pair {
                pairing_signature, ..
            } = frame
            {
                pairing_signature.truncate(43);
            }
        }),
    ] {
        assert_eq!(agent_message(&frame), Err(WireRefused), "{frame:?}");
    }
}

/// A refusal's code that isn't a code, or a holder whose hostname isn't one,
/// refuses the hub's frame.
#[test]
fn a_refusal_with_a_field_out_of_shape_is_refused() {
    let HubFrame::Refused {
        holder, signature, ..
    } = answer_frame(&refused())
    else {
        panic!("not a refusal");
    };
    for frame in [
        HubFrame::Refused {
            code: "Not A Code".to_owned(),
            holder: holder.clone(),
            signature: signature.clone(),
        },
        HubFrame::Refused {
            code: "hostname-taken".to_owned(),
            holder: Some(HolderFrame {
                hostname: String::new(),
                last_seen: 0,
            }),
            signature: signature.clone(),
        },
        HubFrame::Challenge {
            reads: None,
            hub_nonce: "short".to_owned(),
            hub_key: String::new(),
            hub_handshakes: 1,
            hub_proof: signature,
            handovers: Vec::new(),
            recoveries: Vec::new(),
            hub_version: None,
        },
    ] {
        assert_eq!(hub_message(&frame), Err(WireRefused), "{frame:?}");
    }
}

fn welcome() -> Welcome {
    Welcome {
        reads: domain::fleet::ShapesRead::NONE,
        protocol: Some(1),
        hub_protocols: domain::fleet::PROTOCOLS,
        agent_protocols: domain::fleet::Protocols::new(1, 3).unwrap(),
        generation: 2,
        hub_handshakes: Handshakes::from_bits(1),
        hub_version: "0.5.0+def5678".to_owned(),
        signed_at: EpochSeconds::from_seconds(1_800_000_000),
        approval: domain::fleet::Approval::Approved,
        new_epoch: false,
    }
}

fn hello() -> Hello {
    Hello {
        reads: domain::fleet::ShapesRead::NONE,
        agent_version: "0.5.0+abc1234".to_owned(),
        hostname: Hostname::parse("Nick's NAS").unwrap(),
        protocols: domain::fleet::PROTOCOLS,
        clock: EpochSeconds::from_seconds(1_800_000_001),
        zone: None,
        machine: None,
        outbox: None,
        accepts: None,
        old_hub_gone: None,
        held_after_leaving: None,
        summary: None,
    }
}

#[test]
fn a_hello_carries_the_summary_of_what_pairing_changes_on_the_machine() {
    use domain::RepositoryAlias;
    use domain::fleet::PairingSummary;

    let summary = PairingSummary::new(
        vec![RepositoryAlias::parse("photos").unwrap()],
        true,
        vec![RepositoryAlias::parse("spare").unwrap()],
    );
    let told = Hello {
        summary: Some(summary),
        ..hello()
    };
    assert_eq!(read_hello(&hello_payload(&told)), Ok(told));
}

/// A summary this hub can't take as one never refuses the `Hello`, which
/// would cut the machine off: a longer list, as a later build may send, up
/// to all a frame holds, is cut and the rest counted; a count beside fewer
/// names than a list gives, or a name that isn't an alias, is no summary.
#[test]
fn a_hello_with_a_summary_out_of_shape_is_read_without_it_or_cut() {
    let read = |pausing: Vec<String>, pausing_more, left_out: Vec<String>, left_out_more| {
        let mut payload = HelloPayload::from_bytes(&hello_payload(&hello())).unwrap();
        payload.summary = Some(PairingSummaryPayload {
            pausing,
            pausing_more,
            hub_commands: true,
            left_out,
            left_out_more,
        });
        read_hello(&payload.to_bytes()).unwrap().summary
    };
    let names =
        |names: &[&str]| -> Vec<String> { names.iter().map(|name| (*name).to_owned()).collect() };
    let four = ["a", "b", "c", "d"];
    let kept = |list: &domain::fleet::FirstRepositories| -> (Vec<String>, u64) {
        let names = list.names().iter().map(|name| name.as_str().to_owned());
        (names.collect(), list.more())
    };
    let exact = read(names(&four), 0, names(&four), 3).unwrap();
    assert_eq!(kept(&exact.pausing), (names(&four), 0));
    assert_eq!(kept(&exact.left_out), (names(&four), 3));
    let most = MAX_FRAME_BYTES / r#""a","#.len();
    let longest: Vec<String> = four
        .iter()
        .chain(std::iter::repeat_n(&"a", most - four.len()))
        .map(|name| (*name).to_owned())
        .collect();
    let cut = read(longest.clone(), 1, longest, u64::MAX).unwrap();
    assert_eq!(
        kept(&cut.pausing),
        (names(&four), u64::try_from(most - four.len()).unwrap() + 1)
    );
    assert_eq!(
        kept(&cut.left_out),
        (names(&four), domain::fleet::MAX_COUNTED)
    );
    for (pausing, pausing_more, left_out, left_out_more) in [
        (names(&[]), 7, names(&[]), 0),
        (names(&[]), 0, names(&["a", "b", "c"]), 1),
        (names(&["bad/alias"]), 0, names(&[]), 0),
        (names(&[]), 0, names(&["bad/alias"]), 0),
    ] {
        assert_eq!(read(pausing, pausing_more, left_out, left_out_more), None);
    }
}

/// A summary of the wrong type, as from a build that reshaped it, is no
/// summary, and the rest of the `Hello` stands (#2218).
#[test]
fn a_hello_with_a_summary_of_the_wrong_type_is_read_without_it() {
    let plain = String::from_utf8(hello_payload(&hello())).unwrap();
    let with = |summary: &str| {
        let fields = plain.strip_suffix('}').unwrap();
        read_hello(format!(r#"{fields},"summary":{summary}}}"#).as_bytes())
    };
    assert!(
        with(r#"{"pausing":[],"hub_commands":true,"left_out":[]}"#)
            .unwrap()
            .summary
            .is_some(),
        "one that reads"
    );
    for summary in [
        r#"{"pausing":null,"hub_commands":true,"left_out":[]}"#,
        r#"{"pausing":[],"hub_commands":true}"#,
        r#"{"pausing":[],"left_out":[]}"#,
        r#"{"pausing":[],"pausing_more":-1,"hub_commands":true,"left_out":[]}"#,
        "7",
    ] {
        assert_eq!(with(summary), Ok(hello()), "{summary}");
    }
}

#[test]
fn the_proof_and_the_envelopes_read_back_from_their_frames() {
    let proof = Proof {
        counter: u64::MAX,
        agent_key: key(0x22),
        agent_proof: signature(0x55),
    };
    assert_eq!(
        agent_message(&proof_frame(&proof)),
        Ok(AgentMessage::Proof(proof))
    );
    let sent = AgentEnvelope {
        kind: domain::fleet::hello_kind(),
        seq: 1,
        payload: b"{\"a\":1}".to_vec(),
        signature: signature(0x66),
    };
    let frame = agent_envelope_frame(&sent);
    assert_eq!(
        frame,
        AgentFrame::Signed {
            kind: "Hello".to_owned(),
            seq: 1,
            payload: "eyJhIjoxfQ".to_owned(),
            signature: encoded(signature(0x66).as_bytes()),
        }
    );
    assert_eq!(agent_message(&frame), Ok(AgentMessage::Signed(sent)));
    let answered = HubEnvelope {
        kind: domain::fleet::welcome_kind(),
        seq: 1,
        expires_at: EpochSeconds::from_seconds(1_800_000_600),
        payload: Vec::new(),
        signature: signature(0x77),
    };
    assert_eq!(
        hub_message(&hub_envelope_frame(&answered)),
        Ok(HubMessage::Signed(answered))
    );
}

/// `Proof` on the wire, byte for byte: its counter, the machine's key and
/// the machine proof, each as unpadded base64url (§16, decision 203).
#[test]
fn a_proof_frame_carries_the_machines_key_as_its_fixed_text() {
    let proof = Proof {
        counter: 7,
        agent_key: key(0x22),
        agent_proof: signature(0x55),
    };
    let text = r#"{"type":"proof","counter":7,"machine_key":"IiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiIiI","machine_proof":"VVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVVUAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#;
    assert_eq!(proof_frame(&proof).to_text(), text);
    let read = AgentFrame::from_text(text).unwrap();
    assert_eq!(agent_message(&read), Ok(AgentMessage::Proof(proof)));
}

#[test]
fn the_payloads_read_back_from_their_bytes() {
    assert_eq!(read_hello(&hello_payload(&hello())), Ok(hello()));
    assert_eq!(read_welcome(&welcome_payload(&welcome())), Ok(welcome()));
    let mut apart = welcome();
    apart.protocol = None;
    apart.approval = domain::fleet::Approval::Pending;
    assert_eq!(read_welcome(&welcome_payload(&apart)), Ok(apart));
    assert_eq!(
        String::from_utf8(welcome_payload(&welcome())).unwrap(),
        concat!(
            r#"{"protocol":1,"hub_protocols":[1,1],"machine_protocols":[1,3],"generation":2,"#,
            r#""hub_handshakes":1,"hub_version":"0.5.0+def5678","signed_at":1800000000,"#,
            r#""status":"approved"}"#
        )
    );
}

#[test]
fn a_payload_out_of_shape_is_refused() {
    for bytes in [
        &b"not json"[..],
        br#"{"machine_version":"x","hostname":"","protocols":[1,1],"clock":1}"#,
        br#"{"machine_version":"x","hostname":"nas","protocols":[0,1],"clock":1}"#,
        br#"{"machine_version":"x","hostname":"nas","protocols":[2,1],"clock":1}"#,
    ] {
        assert_eq!(read_hello(bytes), Err(WireRefused), "{bytes:?}");
    }
    let mut welcome = String::from_utf8(welcome_payload(&welcome())).unwrap();
    welcome = welcome.replace("[1,3]", "[3,1]");
    assert_eq!(read_welcome(welcome.as_bytes()), Err(WireRefused));
}

fn report_entry(happening: Happening) -> OutboxEntry {
    OutboxEntry {
        epoch: OutboxEpoch::from_uuid(Uuid::from_u128(0xe0)),
        seq: ReportSeq::new(3).unwrap(),
        report: AgentReport {
            op_id: OperationId::from_uuid(Uuid::from_u128(0x0b)),
            happening,
            at: EpochSeconds::from_seconds(1_800_000_000),
            warnings: domain::fleet::WarningCounts::none(),
        },
    }
}

/// A report of each event reads back from its payload, a failure with its
/// code; an event with a code it can't have, or without one it needs, is
/// refused, as is a place the hub's store can't hold (past `i64::MAX`).
#[test]
fn a_report_of_each_event_reads_back_from_its_payload() {
    let code = WireName::parse("repo-locked").unwrap();
    for happening in [
        Happening::Started,
        Happening::Succeeded,
        Happening::Failed {
            code,
            words: domain::fleet::FailureWords::none(),
        },
        Happening::Canceled,
    ] {
        let entry = report_entry(happening);
        assert_eq!(read_report(&report_payload(&entry)), Ok(entry));
    }
    let mut last = report_entry(Happening::Started);
    last.seq = ReportSeq::new(i64::MAX.unsigned_abs()).unwrap();
    assert_eq!(read_report(&report_payload(&last)), Ok(last));
    let started = String::from_utf8(report_payload(&report_entry(Happening::Started))).unwrap();
    for changed in [
        started.replace(r#""started""#, r#""failed""#),
        started.replace(r#""started""#, r#""exploded""#),
        started
            .replace(r#""started""#, r#""cancelled""#)
            .replace(r#""at""#, r#""code":"repo-locked","at""#),
        started.replace(r#""at""#, r#""code":"repo-locked","at""#),
        started.replace(r#""seq":3"#, r#""seq":0"#),
        started.replace(r#""seq":3"#, r#""seq":9223372036854775808"#),
    ] {
        assert_eq!(
            read_report(changed.as_bytes()),
            Err(WireRefused),
            "{changed}"
        );
    }
}

/// The machine zone travels in `Pair` and in `Hello`, and is left out of
/// both when there is none, so a frame without one reads as before (#114).
#[test]
fn the_machine_zone_travels_in_a_pair_and_a_hello() {
    let zone = Some(MachineZone::parse("America/Chicago").unwrap());
    let zoned_pair = Pair {
        zone: zone.clone(),
        ..pair()
    };
    let frame = AgentFrame::from_text(&pair_frame(&zoned_pair).to_text()).unwrap();
    assert_eq!(agent_message(&frame), Ok(AgentMessage::Pair(zoned_pair)));
    let zoned_hello = Hello { zone, ..hello() };
    assert_eq!(read_hello(&hello_payload(&zoned_hello)), Ok(zoned_hello));
    assert!(!pair_frame(&pair()).to_text().contains("zone"));
    let plain = String::from_utf8(hello_payload(&hello())).unwrap();
    assert!(!plain.contains("zone"), "{plain}");
}

/// A `Hello` carries the machine fingerprint as 64 lower-case hex digits,
/// and leaves it out when there is none, so an older hub reads it as
/// before; a fingerprint out of shape refuses the frame (decision 150).
#[test]
fn the_machine_fingerprint_travels_in_a_hello() {
    let machine = domain::fleet::MachineFingerprint::from_hex(&"5a".repeat(32)).unwrap();
    let told = Hello {
        machine: Some(machine),
        ..hello()
    };
    let payload = String::from_utf8(hello_payload(&told)).unwrap();
    assert!(
        payload.contains(&format!(r#""machine":"{}""#, "5a".repeat(32))),
        "{payload}"
    );
    assert_eq!(read_hello(payload.as_bytes()), Ok(told));
    let plain = String::from_utf8(hello_payload(&hello())).unwrap();
    assert!(!plain.contains(r#""machine":"#), "{plain}");
    let upper = format!(
        r#"{{"machine_version":"x","hostname":"nas","protocols":[1,1],"clock":1,"machine":"{}"}}"#,
        "5A".repeat(32)
    );
    assert_eq!(read_hello(upper.as_bytes()), Err(WireRefused));
}

/// A `Hello` says where the machine's outbox stands, its epoch's UUID and
/// the place it gives next, and leaves it out when it says none, so a
/// 0.6.0 hub reads it as before and a 0.6.0 `Hello` reads as saying none.
/// An epoch that isn't a UUID, or a place of 0, refuses the frame
/// (decision 177).
#[test]
fn a_hello_says_where_the_outbox_stands() {
    let epoch = Uuid::from_u128(0x0e1);
    let told = Hello {
        outbox: Some(domain::fleet::OutboxPosition {
            epoch: domain::fleet::OutboxEpoch::from_uuid(epoch),
            next: domain::fleet::ReportSeq::new(7).unwrap(),
        }),
        ..hello()
    };
    let payload = String::from_utf8(hello_payload(&told)).unwrap();
    assert!(
        payload.contains(&format!(r#""outbox":{{"epoch":"{epoch}","next":7}}"#)),
        "{payload}"
    );
    assert_eq!(read_hello(payload.as_bytes()), Ok(told));
    let plain = String::from_utf8(hello_payload(&hello())).unwrap();
    assert!(!plain.contains("outbox"), "{plain}");
    let older = br#"{"machine_version":"0.6.0","hostname":"nas","protocols":[1,1],"clock":1}"#;
    assert_eq!(read_hello(older).map(|hello| hello.outbox), Ok(None));
    for outbox in [
        r#"{"epoch":"not-a-uuid","next":7}"#,
        &format!(r#"{{"epoch":"{epoch}","next":0}}"#),
        &format!(r#"{{"epoch":"{epoch}"}}"#),
    ] {
        let shaped = format!(
            r#"{{"machine_version":"x","hostname":"nas","protocols":[1,1],"clock":1,"outbox":{outbox}}}"#
        );
        assert_eq!(read_hello(shaped.as_bytes()), Err(WireRefused), "{outbox}");
    }
}

/// A `Welcome` says `new_epoch` only when the hub tells the machine to
/// start one, and leaves it out otherwise, so a 0.6.0 machine reads it as
/// before; a 0.6.0 `Welcome`, which never says it, keeps the machine's
/// epoch (decision 177).
#[test]
fn a_welcome_says_new_epoch_only_when_the_hub_tells_one() {
    let told = Welcome {
        new_epoch: true,
        ..welcome()
    };
    let payload = String::from_utf8(welcome_payload(&told)).unwrap();
    assert!(payload.contains(r#""new_epoch":true"#), "{payload}");
    assert_eq!(read_welcome(payload.as_bytes()), Ok(told));
    let plain = String::from_utf8(welcome_payload(&welcome())).unwrap();
    assert!(!plain.contains("new_epoch"), "{plain}");
    assert_eq!(
        read_welcome(plain.as_bytes()).map(|w| w.new_epoch),
        Ok(false)
    );
}

/// Seconds after the Unix epoch at the tests' moment.
const T: u64 = 1_800_000_000;

/// How long the hold after leaving runs, in seconds.
fn hold_seconds() -> u64 {
    u64::try_from(domain::maintenance::HOLD_AFTER_LEAVING.as_secs()).unwrap()
}

fn at_second(seconds: u64) -> domain::Timestamp {
    domain::Timestamp::from_second(i64::try_from(seconds).unwrap()).unwrap()
}

/// The statement of `old_hub_gone` as a `Hello` carries it, in JSON.
fn statement(hub_key: Option<String>, stated_at: u64, hold_until: Option<u64>) -> String {
    serde_json::to_string(&api::sync::OldHubGonePayload {
        hub_key,
        stated_at,
        hold_until,
    })
    .unwrap()
}

/// The statement the hub reads of a `Hello` whose clock read `clock` and
/// which carries `statement`, after asserting the `Hello` itself is taken:
/// what was sent can't refuse it (#2078, as #1707's version can't).
fn heard(statement: &str, clock: u64) -> Option<domain::maintenance::OldHubGone> {
    let payload = format!(
        r#"{{"machine_version":"x","hostname":"nas","protocols":[1,1],"clock":{clock},"old_hub_gone":{statement}}}"#
    );
    let read = read_hello(payload.as_bytes());
    assert!(read.is_ok(), "the Hello is taken: {statement}");
    read.ok().and_then(|hello| hello.old_hub_gone)
}

/// A `Hello` carries the person's statement that the hub the machine left
/// is gone, naming that hub or none, and the end of the hold or none, and
/// leaves it out when there is none, so an older hub reads it as before and
/// an older `Hello` reads as saying none (#2078).
#[test]
fn the_statement_that_the_old_hub_is_gone_travels_in_a_hello() {
    use domain::maintenance::OldHubGone;

    for said in [
        OldHubGone {
            hub: Some(key(0x11)),
            stated_at: at_second(T),
            hold_until: Some(at_second(T + 3_600)),
        },
        OldHubGone {
            hub: None,
            stated_at: at_second(T),
            hold_until: Some(at_second(T + 3_600)),
        },
        OldHubGone {
            hub: None,
            stated_at: at_second(T),
            hold_until: None,
        },
    ] {
        let told = Hello {
            clock: EpochSeconds::from_seconds(T + 1),
            old_hub_gone: Some(said),
            ..hello()
        };
        let payload = String::from_utf8(hello_payload(&told)).unwrap();
        assert!(payload.contains(r#""old_hub_gone":{"#), "{payload}");
        assert_eq!(read_hello(payload.as_bytes()), Ok(told), "{payload}");
    }
    let named = String::from_utf8(hello_payload(&Hello {
        clock: EpochSeconds::from_seconds(T + 1),
        old_hub_gone: Some(OldHubGone {
            hub: Some(key(0x11)),
            stated_at: at_second(T),
            hold_until: Some(at_second(T + 3_600)),
        }),
        ..hello()
    }))
    .unwrap();
    assert!(
        named.contains(&format!(
            r#""old_hub_gone":{{"hub_key":"{}","stated_at":{T},"hold_until":{}}}"#,
            encoded(&[0x11; KEY_BYTES]),
            T + 3_600
        )),
        "{named}"
    );
    let plain = String::from_utf8(hello_payload(&hello())).unwrap();
    assert!(!plain.contains("old_hub_gone"), "{plain}");
    let older = br#"{"machine_version":"0.8.0","hostname":"nas","protocols":[1,1],"clock":1}"#;
    assert_eq!(read_hello(older).map(|hello| hello.old_hub_gone), Ok(None));
}

/// A statement made as the machine left, both times with a part of a
/// second, travels in whole seconds rounded down, so a hold that runs its
/// whole length from then still reads, and nothing is said after the
/// `Hello`'s own clock (#2078).
#[test]
fn a_statement_said_as_the_machine_left_travels_in_whole_seconds_rounded_down() {
    use domain::maintenance::{HoldAfterLeaving, HoldEnding, OldHubGone};

    let left_at = at_second(T)
        .checked_add(domain::SignedDuration::from_millis(999))
        .unwrap();
    let hold = HoldAfterLeaving::on_leaving(Some(key(0x11)), left_at);
    let said = OldHubGone::stated(&HoldEnding::Kept(hold), left_at);
    let told = Hello {
        clock: EpochSeconds::from_seconds(T),
        old_hub_gone: Some(said),
        ..hello()
    };
    assert_eq!(
        read_hello(&hello_payload(&told)).map(|hello| hello.old_hub_gone),
        Ok(Some(OldHubGone {
            hub: Some(key(0x11)),
            stated_at: at_second(T),
            hold_until: Some(at_second(T + hold_seconds())),
        }))
    );
}

/// A hub key that isn't 32 bytes reads as no statement, and the `Hello` is
/// taken (#2078).
#[test]
fn a_key_not_32_bytes_reads_as_no_statement() {
    let with_key = |bytes: &[u8]| statement(Some(encoded(bytes)), T, Some(T + 3_600));
    assert_eq!(
        heard(&with_key(&[0x11; KEY_BYTES]), T).and_then(|said| said.hub),
        Some(key(0x11))
    );
    assert_eq!(heard(&with_key(&[0x11; KEY_BYTES - 1]), T), None);
    assert_eq!(heard(&with_key(&[0x11; KEY_BYTES + 1]), T), None);
    assert_eq!(heard(&statement(Some("!".repeat(43)), T, None), T), None);
}

/// A time past what a timestamp holds, or past what the hub's store can
/// keep, reads as no statement and never panics; the last second there is
/// still reads (#2078).
#[test]
fn a_time_past_the_last_there_is_reads_as_no_statement() {
    let last = u64::try_from(domain::Timestamp::MAX.as_second()).unwrap();
    let first = last - hold_seconds();
    assert_eq!(
        heard(&statement(None, first, Some(last)), last),
        Some(domain::maintenance::OldHubGone {
            hub: None,
            stated_at: at_second(first),
            hold_until: Some(at_second(last)),
        })
    );
    for (stated_at, hold_until, clock) in [
        (u64::MAX, None, last),
        (i64::MAX as u64, None, last),
        (last + 1, None, last + 1),
        (first, Some(last + 1), last),
        (first, Some(u64::MAX), last),
        (first, None, u64::MAX),
        (first, None, i64::MAX as u64),
    ] {
        assert_eq!(
            heard(&statement(None, stated_at, hold_until), clock),
            None,
            "{stated_at} {hold_until:?} {clock}"
        );
    }
}

/// A hold that ended before the statement reads as no statement; one that
/// ends as it is made still reads (#2078).
#[test]
fn a_hold_ending_before_it_was_said_reads_as_no_statement() {
    assert!(heard(&statement(None, T, Some(T)), T).is_some());
    assert_eq!(heard(&statement(None, T, Some(T - 1)), T), None);
}

/// A hold ending more than the hold's length after the statement reads as
/// no statement, none naming the hub sent included; one ending that long
/// after still reads (#2078).
#[test]
fn a_hold_ending_more_than_its_length_after_it_was_said_reads_as_no_statement() {
    let longest = T + hold_seconds();
    assert!(heard(&statement(None, T, Some(longest)), T).is_some());
    assert_eq!(heard(&statement(None, T, Some(longest + 1)), T), None);
    assert_eq!(
        heard(
            &statement(Some(encoded(&[0x11; KEY_BYTES])), T, Some(longest + 1)),
            T
        ),
        None
    );
}

/// A statement made after the `Hello` that carries it, by the `Hello`'s own
/// clock, reads as no statement; one made as it was sent still reads
/// (#2078).
#[test]
fn a_statement_made_after_its_hello_reads_as_no_statement() {
    assert!(heard(&statement(None, T, None), T).is_some());
    assert_eq!(heard(&statement(None, T + 1, None), T), None);
    assert_eq!(heard(&statement(None, T + 1, Some(T + 2)), T), None);
}

/// The largest `Hello` this build sends, a statement with a hub and both
/// times at the last second there is, and the longest hold after leaving
/// naming a hub, included, and every shape listed in `reads` (#2212),
/// fits a frame, signed and encoded (#2078).
#[test]
fn the_largest_hello_with_a_statement_and_a_hold_fits_a_frame() {
    use domain::fleet::{
        Accepts, AgentEnvelope, FirstRepositories, MAX_HOSTNAME_BYTES, MAX_SUMMARY_REPOSITORIES,
        MAX_ZONE_BYTES, MachineFingerprint, OutboxEpoch, OutboxPosition, PairingSummary, ReportSeq,
    };
    use domain::maintenance::{OldHubGone, ReportedHold};

    // An alias holds at most 64 bytes.
    let longest_list = || {
        let names = vec!["a".repeat(64); MAX_SUMMARY_REPOSITORIES];
        FirstRepositories::told(&names, u64::MAX).unwrap()
    };
    let last = domain::Timestamp::from_second(domain::Timestamp::MAX.as_second()).unwrap();
    let largest = Hello {
        reads: domain::fleet::ShapesRead::of(domain::fleet::Shape::ALL),
        agent_version: "9".repeat(domain::fleet::MAX_VERSION_BYTES),
        hostname: Hostname::parse(&"a".repeat(MAX_HOSTNAME_BYTES)).unwrap(),
        protocols: domain::fleet::PROTOCOLS,
        clock: EpochSeconds::from_timestamp(last).unwrap(),
        zone: Some(MachineZone::parse(&"a".repeat(MAX_ZONE_BYTES)).unwrap()),
        machine: Some(MachineFingerprint::from_hex(&"f".repeat(64)).unwrap()),
        outbox: Some(OutboxPosition {
            epoch: OutboxEpoch::from_uuid(Uuid::max()),
            next: ReportSeq::new(i64::MAX as u64).unwrap(),
        }),
        accepts: Some(Accepts::all()),
        old_hub_gone: Some(OldHubGone {
            hub: Some(key(0x31)),
            stated_at: last,
            hold_until: Some(last),
        }),
        held_after_leaving: ReportedHold::heard(hold_seconds(), Some(key(0x32))),
        summary: Some(PairingSummary {
            pausing: longest_list(),
            hub_commands: false,
            consent: false,
            left_out: longest_list(),
        }),
    };
    let payload = hello_payload(&largest);
    assert_eq!(read_hello(&payload), Ok(largest));
    let text = String::from_utf8(payload.clone()).unwrap();
    assert!(text.contains("old_hub_gone"), "the statement is sent");
    assert!(text.contains("held_after_leaving"), "the hold is sent");
    assert!(text.contains("left_out_more"), "the summary is sent");
    let sent = agent_envelope_frame(&AgentEnvelope {
        kind: domain::fleet::hello_kind(),
        seq: u64::MAX,
        payload,
        signature: signature(7),
    })
    .to_text();
    assert!(
        sent.len() <= MAX_FRAME_BYTES,
        "the largest Hello takes {} bytes",
        sent.len()
    );
}

/// A zone that isn't an IANA-shaped name refuses the frame, as a hostname
/// that isn't one does (#114).
#[test]
fn a_zone_out_of_shape_is_refused() {
    let mut frame = pair_frame(&pair());
    if let AgentFrame::Pair { zone, .. } = &mut frame {
        *zone = Some("../etc/passwd".to_owned());
    }
    assert_eq!(agent_message(&frame), Err(WireRefused));
    let hello =
        br#"{"machine_version":"x","hostname":"nas","protocols":[1,1],"clock":1,"zone":"Europe/"}"#;
    assert_eq!(read_hello(hello), Err(WireRefused));
}

#[test]
fn an_envelope_or_proof_out_of_shape_is_refused() {
    let signature = encoded(signature(0x66).as_bytes());
    for frame in [
        AgentFrame::Proof {
            counter: 1,
            machine_key: encoded(key(0x22).as_bytes()),
            machine_proof: "short".to_owned(),
        },
        // A machine key out of shape, or one of the small-order points
        // no key may be (decision 120).
        AgentFrame::Proof {
            counter: 1,
            machine_key: "short".to_owned(),
            machine_proof: signature.clone(),
        },
        AgentFrame::Proof {
            counter: 1,
            machine_key: encoded(&[0; KEY_BYTES]),
            machine_proof: signature.clone(),
        },
        AgentFrame::Signed {
            kind: "Hello".to_owned(),
            seq: 1,
            payload: "eyJhIjoxfQ==".to_owned(),
            signature: signature.clone(),
        },
        AgentFrame::Signed {
            kind: "Hello".to_owned(),
            seq: 1,
            payload: "eyJhIjoxfR".to_owned(),
            signature: signature.clone(),
        },
        AgentFrame::Signed {
            kind: "Hel lo".to_owned(),
            seq: 1,
            payload: "eyJhIjoxfQ".to_owned(),
            signature: signature.clone(),
        },
        AgentFrame::Signed {
            kind: "Hello".to_owned(),
            seq: 1,
            payload: "eyJhIjoxfQ+".to_owned(),
            signature: signature.clone(),
        },
    ] {
        assert_eq!(agent_message(&frame), Err(WireRefused), "{frame:?}");
    }
    let frame = HubFrame::Signed {
        kind: "Welcome".to_owned(),
        seq: 1,
        expires_at: 1,
        payload: "A".repeat(MAX_FRAME_BYTES + 1),
        signature,
    };
    assert_eq!(hub_message(&frame), Err(WireRefused));
}

/// A `ReposSnapshot` of the most repositories it names, each asking for
/// `local`, and the `RepoGrants` that grants them all at the largest numbers
/// the wire takes, each fit in one frame, signed and encoded: a machine that
/// uses that many repositories still gets its leases (§7.2, I1).
#[test]
fn a_full_report_of_repositories_and_its_grants_each_fit_a_frame() {
    use domain::fleet::{AgentEnvelope, HubEnvelope, grants_kind, repos_kind};
    use domain::maintenance::{
        Grant, LeaseEpoch, RepoGrants, ReportedFloor, RepositoryReport, RepositoryReports,
    };
    use domain::planning::Maintenance;
    use domain::{RepositoryId, Timestamp};

    let largest = i64::MAX as u64;
    let repositories: Vec<RepositoryId> = (0..MAX_REPORTED_REPOSITORIES)
        .map(|n| RepositoryId::parse(&format!("{n:064x}")).unwrap())
        .collect();
    let reports = RepositoryReports::new(repositories.iter().map(|repository| RepositoryReport {
        repository: repository.clone(),
        request: Maintenance::Local,
        holds_other_agents_snapshots: true,
        floor: Some(ReportedFloor {
            epoch: LeaseEpoch::new(largest).unwrap(),
            expires_at: Timestamp::from_second(Timestamp::MAX.as_second()).unwrap(),
            signature: signature(7),
            held: true,
        }),
    }));
    let sent = agent_envelope_frame(&AgentEnvelope {
        kind: repos_kind(),
        seq: u64::MAX,
        payload: repos_payload(reports.entries(), None),
        signature: signature(7),
    })
    .to_text();
    assert!(
        sent.len() <= MAX_FRAME_BYTES,
        "a full ReposSnapshot takes {} bytes",
        sent.len()
    );
    let grants = RepoGrants {
        generation: largest,
        signed_at: Timestamp::MAX,
        grants: repositories
            .iter()
            .map(|repository| Grant {
                repository: repository.clone(),
                epoch: LeaseEpoch::new(largest).unwrap(),
                expires_at: Timestamp::MAX,
                signature: signature(7),
            })
            .collect(),
        refused: Vec::new(),
        deferred: Vec::new(),
    };
    // The hub may refuse every claim instead, each naming a holder whose
    // name is as long as a refusal carries, in a script the frame escapes.
    let holder =
        domain::fleet::Hostname::parse(&"\"".repeat(domain::maintenance::MAX_HELD_BY_BYTES))
            .unwrap();
    let refused = RepoGrants {
        generation: largest,
        signed_at: Timestamp::MAX,
        grants: vec![],
        refused: vec![],
        deferred: vec![],
    }
    .with_verdicts(
        repositories
            .iter()
            .map(|repository| {
                (
                    repository.clone(),
                    domain::maintenance::Verdict::Refused {
                        held_by: Some(holder.clone()),
                    },
                )
            })
            .collect(),
    );
    assert_eq!(refused.refused.len(), MAX_REPORTED_REPOSITORIES);
    for answer in [grants, refused] {
        let answered = hub_envelope_frame(&HubEnvelope {
            kind: grants_kind(),
            seq: u64::MAX,
            expires_at: EpochSeconds::from_seconds(u64::MAX),
            payload: grants_payload(&answer, None),
            signature: signature(7),
        })
        .to_text();
        assert!(
            answered.len() <= MAX_FRAME_BYTES,
            "full RepoGrants take {} bytes",
            answered.len()
        );
    }
}

/// A signing time with any part of a second past it rounds up to the next
/// second, and a whole second stays as it is, so a grant's lease counted
/// from it never runs longer than the hub's.
#[test]
fn a_signing_time_rounds_up_to_its_second_and_an_expiry_down() {
    let whole = Timestamp::new(1_000, 0).unwrap();
    let past = Timestamp::new(1_000, 1).unwrap();
    assert_eq!(seconds_up(whole), 1_000);
    assert_eq!(seconds_up(past), 1_001);
    assert_eq!(seconds_down(whole), 1_000);
    assert_eq!(seconds_down(past), 1_000);
}

/// The hub's grants read back from their bytes with the generation and the
/// epochs it signed, up to the largest the agent's store holds; one past it
/// is refused (§7.2, I1).
#[test]
fn grants_read_back_from_their_bytes_up_to_the_largest_the_store_holds() {
    use domain::RepositoryId;
    use domain::maintenance::{Grant, LeaseEpoch, RepoGrants};

    let grants = |generation: u64, epoch: u64| RepoGrants {
        generation,
        signed_at: Timestamp::from_second(1_000).unwrap(),
        grants: vec![Grant {
            repository: RepositoryId::parse(&"0a".repeat(32)).unwrap(),
            epoch: LeaseEpoch::new(epoch).unwrap(),
            expires_at: Timestamp::from_second(2_000).unwrap(),
            signature: signature(9),
        }],
        refused: Vec::new(),
        deferred: Vec::new(),
    };
    let largest = i64::MAX as u64;
    for (generation, epoch) in [(7, 3), (largest, largest)] {
        let sent = grants(generation, epoch);
        assert_eq!(
            read_grants(&grants_payload(&sent, None)),
            Ok((sent, PageOf::WHOLE))
        );
    }
    assert_eq!(
        read_grants(&grants_payload(&grants(largest + 1, 3), None)),
        Err(WireRefused)
    );
    assert_eq!(
        read_grants(&grants_payload(&grants(7, largest + 1), None)),
        Err(WireRefused)
    );
}

/// Grants with neither verdict list are an older hub's answer, which
/// [`read_grants`] still refuses; grants missing only one list, holding
/// anything but grants, or not grants at all are no hub's answer
/// (decision 210).
#[test]
fn grants_with_neither_verdict_list_are_an_older_hubs_answer() {
    let older = br#"{"generation":3,"signed_at":1000,"grants":[{"repo_id":"0a0a","epoch":1,"expires_at":2000}]}"#;
    assert!(read_grants(older).is_err());
    assert!(from_an_older_hub(older));
    let current = br#"{"generation":3,"signed_at":1000,"grants":[],"refused":[],"deferred":[]}"#;
    assert!(!from_an_older_hub(current));
    for malformed in [
        &br#"{"generation":3,"signed_at":1000,"grants":[],"refused":[]}"#[..],
        br#"{"generation":3,"signed_at":1000,"grants":[],"deferred":[]}"#,
        br#"{"generation":3,"signed_at":1000,"grants":"none"}"#,
        br#"{"generation":3,"grants":[]}"#,
        br#"[]"#,
        b"not json",
    ] {
        assert!(!from_an_older_hub(malformed), "{malformed:?}");
    }
}

/// A machine's floor on a repository reads back from its report's bytes
/// with the proof the hub signed, and a repository it holds no floor on
/// reads back with none (§7.3, decision 137).
#[test]
fn a_floor_reads_back_with_its_proof() {
    use domain::RepositoryId;
    use domain::maintenance::{LeaseEpoch, ReportedFloor, RepositoryReport, RepositoryReports};
    use domain::planning::Maintenance;

    let report = |digit: &str, floor| RepositoryReport {
        repository: RepositoryId::parse(&digit.repeat(64)).unwrap(),
        request: Maintenance::Local,
        holds_other_agents_snapshots: false,
        floor,
    };
    for held in [true, false] {
        let sent = RepositoryReports::new([
            report(
                "a",
                Some(ReportedFloor {
                    epoch: LeaseEpoch::new(4).unwrap(),
                    expires_at: Timestamp::from_second(2_000).unwrap(),
                    signature: signature(5),
                    held,
                }),
            ),
            report("b", None),
        ]);
        assert_eq!(
            read_repos(&repos_payload(sent.entries(), None)),
            Ok((sent.entries().to_vec(), None))
        );
    }
}

/// A legacy agent may still send more repositories than the recovery frame
/// cap; the new hub only accepts the first capped set.
#[test]
fn a_legacy_report_is_capped_when_read() {
    use api::sync::{RepoPayload, ReposPayload};

    let bytes = ReposPayload {
        repos: (0..=MAX_REPORTED_REPOSITORIES)
            .map(|n| RepoPayload {
                repo_id: format!("{n:064x}"),
                requested_maintenance: "local".to_owned(),
                others_snapshots: false,
                floor: None,
            })
            .collect(),
        page: None,
        pages: None,
    }
    .to_bytes();
    let (reports, page) = read_repos(&bytes).expect("the legacy report is readable");
    assert_eq!(reports.len(), MAX_REPORTED_REPOSITORIES);
    assert_eq!(page, None);
}

/// A grant from a pre-recovery hub has no floor proof, but remains a usable
/// lease when read by a recovery-capable agent.
#[test]
fn a_legacy_grant_without_a_signature_reads_as_unproved() {
    let bytes = br#"{"generation":1,"signed_at":1000,"grants":[{"repo_id":"0000000000000000000000000000000000000000000000000000000000000000","epoch":1,"expires_at":2000}],"refused":[],"deferred":[]}"#;
    let (grants, _) = read_grants(bytes).expect("the legacy grant is readable");
    assert_eq!(grants.grants.len(), 1);
    assert_eq!(grants.grants[0].signature.as_bytes(), &[0; SIGNATURE_BYTES]);
}

/// A `GrantsWithheld` reads back from its payload, and bytes that hold none
/// are refused.
#[test]
fn a_withheld_payload_reads_back_and_other_bytes_are_refused() {
    assert_eq!(read_withheld(&withheld_payload()), Ok(()));
    assert_eq!(read_withheld(b"not json"), Err(WireRefused));
}

/// A signed message's payload is read up to a frame's size, and one longer
/// is refused unread, however well it decodes.
#[test]
fn a_signed_payload_is_read_up_to_a_frames_size() {
    let frame = |payload: String| HubFrame::Signed {
        kind: "Welcome".to_owned(),
        seq: 1,
        expires_at: 1,
        payload,
        signature: encoded(signature(0x66).as_bytes()),
    };
    let longest = hub_message(&frame("A".repeat(MAX_FRAME_BYTES)));
    assert!(
        matches!(
            &longest,
            Ok(HubMessage::Signed(envelope)) if envelope.payload.len() == MAX_FRAME_BYTES / 4 * 3
        ),
        "{longest:?}"
    );
    assert_eq!(
        hub_message(&frame("A".repeat(MAX_FRAME_BYTES + 4))),
        Err(WireRefused)
    );
}

/// A canceled operation's report keeps the British spelling on the wire:
/// changing it would change the sync protocol between machines.
#[test]
fn a_cancel_report_keeps_its_wire_spelling() {
    let payload = String::from_utf8(report_payload(&report_entry(Happening::Canceled))).unwrap();
    assert!(payload.contains(r#""cancelled""#), "{payload}");
}

/// The hub reads a machine's answer that it started a backup, or canceled
/// one, as the machine wrote it, with the operation it names (decision
/// 176).
#[test]
fn the_hub_reads_a_machines_start_and_cancel_as_written() {
    use crate::hub_commands::CommandAnswer;
    use domain::OperationId;
    use domain::fleet::CommandId;

    let id = CommandId::from_uuid(Uuid::from_u128(0x0191));
    let operation = OperationId::from_uuid(Uuid::from_u128(0x0e));
    for answer in [
        CommandAnswer::Started(operation),
        CommandAnswer::Canceled(operation),
    ] {
        assert_eq!(
            read_command_result(&command_result_payload(id, &answer)),
            Ok((id, answer.clone())),
            "{answer:?}"
        );
    }
}

/// The hub reads each refusal a machine answers its command with by its
/// own code, and when to ask again only of a rate limit; a code no machine
/// refuses with is `machine-run-refused`, so a machine can't have the hub
/// say what it doesn't mean (decision 176).
#[test]
fn the_hub_reads_a_machines_refusal_by_its_code() {
    use crate::hub_commands::CommandAnswer;
    use api::ErrorCode;
    use domain::Timestamp;
    use domain::fleet::CommandId;

    let id = CommandId::from_uuid(Uuid::from_u128(0x0191));
    let at = Timestamp::from_second(1_800_000_300).unwrap();
    let read = |code, retry_at| {
        let sent = CommandAnswer::Refused { code, retry_at };
        let (read_id, answer) = read_command_result(&command_result_payload(id, &sent)).unwrap();
        assert_eq!(read_id, id);
        answer
    };
    for code in [
        ErrorCode::PlanUnknown,
        ErrorCode::OperationUnknown,
        ErrorCode::OperationNotRunning,
        ErrorCode::KeyFilesNotLeftOut,
        ErrorCode::PlanRunWaiting,
        ErrorCode::MachineCommandsOff,
        ErrorCode::CommandExpired,
        ErrorCode::CommandReplayed,
        ErrorCode::MachineRunRefused,
        ErrorCode::CommandBackupsOnly,
        ErrorCode::MachineCancelRefused,
    ] {
        assert_eq!(
            read(code, Some(at)),
            CommandAnswer::Refused {
                code,
                retry_at: None
            }
        );
    }
    assert_eq!(
        read(ErrorCode::CommandRateLimited, Some(at)),
        CommandAnswer::Refused {
            code: ErrorCode::CommandRateLimited,
            retry_at: Some(at)
        }
    );
    for code in [ErrorCode::TokenUsed, ErrorCode::HubUnavailable] {
        assert_eq!(
            read(code, None),
            CommandAnswer::Refused {
                code: ErrorCode::MachineRunRefused,
                retry_at: None
            }
        );
    }
}

/// The hub passes on a machine's answer only as one to the kind of command
/// it sent: a result of the other kind, a refusal no machine gives that
/// kind, or one missing an argument its code needs, is the kind's own
/// refusal, which names what was asked (#1464).
#[test]
fn the_hub_passes_on_only_an_answer_to_the_command_it_sent() {
    use crate::hub_commands::CommandAnswer;
    use api::ErrorCode;
    use domain::fleet::CommandKind;
    use domain::{OperationId, Timestamp};

    let operation = OperationId::from_uuid(Uuid::from_u128(0x0e));
    let at = Timestamp::from_second(1_800_000_300).unwrap();
    let refused = |code, retry_at| CommandAnswer::Refused { code, retry_at };
    let run = |answer| answer_to(CommandKind::RunPlan, answer);
    let cancel = |answer| answer_to(CommandKind::CancelOp, answer);

    assert_eq!(
        run(CommandAnswer::Started(operation)),
        CommandAnswer::Started(operation)
    );
    assert_eq!(
        cancel(CommandAnswer::Canceled(operation)),
        CommandAnswer::Canceled(operation)
    );
    for code in [
        ErrorCode::PlanUnknown,
        ErrorCode::KeyFilesNotLeftOut,
        ErrorCode::PlanRunWaiting,
        ErrorCode::MachineCommandsOff,
        ErrorCode::CommandExpired,
        ErrorCode::CommandReplayed,
        ErrorCode::MachineRunRefused,
    ] {
        assert_eq!(run(refused(code, None)), refused(code, None), "{code:?}");
    }
    for code in [
        ErrorCode::OperationUnknown,
        ErrorCode::OperationNotRunning,
        ErrorCode::CommandBackupsOnly,
        ErrorCode::MachineCommandsOff,
        ErrorCode::CommandExpired,
        ErrorCode::CommandReplayed,
        ErrorCode::MachineCancelRefused,
    ] {
        assert_eq!(cancel(refused(code, None)), refused(code, None), "{code:?}");
    }
    for kind in [CommandKind::RunPlan, CommandKind::CancelOp] {
        let limited = refused(ErrorCode::CommandRateLimited, Some(at));
        assert_eq!(answer_to(kind, limited.clone()), limited);
    }

    let run_refused = refused(ErrorCode::MachineRunRefused, None);
    for answer in [
        CommandAnswer::Canceled(operation),
        refused(ErrorCode::OperationUnknown, None),
        refused(ErrorCode::OperationNotRunning, None),
        refused(ErrorCode::CommandBackupsOnly, None),
        refused(ErrorCode::MachineCancelRefused, None),
        refused(ErrorCode::CommandRateLimited, None),
    ] {
        assert_eq!(run(answer.clone()), run_refused, "{answer:?}");
    }
    let cancel_refused = refused(ErrorCode::MachineCancelRefused, None);
    for answer in [
        CommandAnswer::Started(operation),
        refused(ErrorCode::PlanUnknown, None),
        refused(ErrorCode::KeyFilesNotLeftOut, None),
        refused(ErrorCode::PlanRunWaiting, None),
        refused(ErrorCode::MachineRunRefused, None),
        refused(ErrorCode::CommandRateLimited, None),
    ] {
        assert_eq!(cancel(answer.clone()), cancel_refused, "{answer:?}");
    }
}

fn failed_with(args: Option<&str>, detail: &str) -> Happening {
    Happening::Failed {
        code: WireName::parse("hook-failed").unwrap(),
        words: domain::fleet::FailureWords {
            args: args.map(str::to_owned),
            detail: domain::fleet::FailureDetail::cut(detail),
        },
    }
}

fn warnings(codes: u64) -> domain::fleet::WarningCounts {
    domain::fleet::WarningCounts::of((0..codes).map(|n| {
        (
            WireName::parse(&format!("warning-code-{n:02}")).unwrap(),
            n + 1,
        )
    }))
}

/// A failure's words and an end's warnings read back from the payload
/// (decision 187).
#[test]
fn a_reports_words_and_warnings_read_back_from_its_payload() {
    let mut entry = report_entry(failed_with(
        Some(r#"{"phase":{"type":"text","value":"before"}}"#),
        "exit 3",
    ));
    entry.report.warnings = warnings(3);
    assert_eq!(read_report(&report_payload(&entry)), Ok(entry));
}

/// Words that don't read refuse nothing: arguments of a kind this build
/// doesn't know are left out, warnings past 16 codes too, and the code
/// shows alone; the warnings of a start are none. A field of the wrong
/// type is left out too, so the outbox never stalls at its report.
#[test]
fn words_that_dont_read_leave_the_code_alone() {
    let payload = |extra: &str| {
        format!(
            r#"{{"epoch":"{}","seq":3,"op_id":"{}","event":"failed","at":1,"code":"hook-failed",{extra}}}"#,
            Uuid::from_u128(0xe0),
            Uuid::from_u128(0x0b)
        )
    };
    let read = |extra: &str| read_report(payload(extra).as_bytes()).unwrap().report;
    let newer = read(r#""args":{"phase":{"type":"hue","value":1}},"detail":"exit 3""#);
    assert_eq!(newer.happening, failed_with(None, "exit 3"));
    let many: Vec<String> = (0..17)
        .map(|n| format!(r#"{{"code":"w{n}","count":1}}"#))
        .collect();
    let crowded = read(&format!(r#""warnings":[{}]"#, many.join(",")));
    assert!(crowded.warnings.counts().is_empty() && crowded.warnings.more() == 0);
    let started = payload(r#""warnings":[{"code":"w","count":1}]"#)
        .replace(r#""event":"failed""#, r#""event":"started""#)
        .replace(r#","code":"hook-failed""#, "");
    let started = read_report(started.as_bytes()).unwrap().report;
    assert!(started.warnings.counts().is_empty() && started.warnings.more() == 0);
    for wrong in [
        r#""warnings":"x""#,
        r#""more_warnings":-1"#,
        r#""detail":5"#,
        r#""args":[]"#,
    ] {
        let report = read_report(payload(wrong).as_bytes())
            .unwrap_or_else(|_| panic!("{wrong} refuses the report"))
            .report;
        assert_eq!(report.happening, failed_with(None, ""), "{wrong}");
        assert!(
            report.warnings.counts().is_empty() && report.warnings.more() == 0,
            "{wrong}"
        );
    }
    // A field of the wrong type leaves the others as they read.
    let kept = read(r#""more_warnings":"x","warnings":[{"code":"w","count":2}],"detail":"exit 3""#);
    assert_eq!(kept.happening, failed_with(None, "exit 3"));
    let counted: Vec<(&str, u64)> = kept
        .warnings
        .counts()
        .iter()
        .map(|count| (count.code.as_str(), count.count.get()))
        .collect();
    assert_eq!(counted, [("w", 2)]);
    assert_eq!(kept.warnings.more(), 0);
}

/// However much a failure says, its report fits one frame: the engine's
/// words are cut first, then the warnings past what fits are counted with
/// the rest, and the code always stays (decision 187).
#[test]
fn a_report_always_fits_its_frame() {
    let frame = |report: &AgentReport| {
        let entry = OutboxEntry {
            epoch: OutboxEpoch::from_uuid(Uuid::from_u128(0xe0)),
            seq: ReportSeq::new(i64::MAX.unsigned_abs()).unwrap(),
            report: report.clone(),
        };
        agent_envelope_frame(&AgentEnvelope {
            kind: domain::fleet::report_kind(),
            seq: u64::MAX,
            payload: report_payload(&entry),
            signature: signature(7),
        })
        .to_text()
        .len()
    };
    // Control characters are six bytes each once written as JSON.
    let detail = "\u{1}".repeat(domain::fleet::MAX_FAILURE_DETAIL_BYTES);
    let args = format!(
        r#"{{"phase":{{"type":"text","value":"{}"}}}}"#,
        "p".repeat(200)
    );
    let mut report = report_entry(failed_with(Some(&args), &detail)).report;
    report.warnings = warnings(16);
    assert!(frame(&report) > MAX_FRAME_BYTES);
    let fit = fitted(report.clone());
    assert!(frame(&fit) <= MAX_FRAME_BYTES, "{}", frame(&fit));
    let Happening::Failed { code, words } = &fit.happening else {
        panic!("{fit:?}")
    };
    assert_eq!(code.as_str(), "hook-failed");
    assert_eq!(words.args.as_deref(), Some(args.as_str()));
    let cut = words.detail.as_ref().unwrap().as_str();
    assert!(
        cut.len() < detail.len() && detail.starts_with(cut),
        "{}",
        cut.len()
    );
    // The cut is the longest that fits: one more character doesn't.
    let mut longer = fit.clone();
    if let Happening::Failed { words, .. } = &mut longer.happening {
        words.detail = domain::fleet::FailureDetail::cut(detail.get(..=cut.len()).unwrap());
    }
    assert!(frame(&longer) > MAX_FRAME_BYTES, "{}", frame(&longer));
    assert_eq!(fit.warnings, report.warnings);
    // Arguments too long for any frame leave the code alone, every warning
    // counted with the rest.
    let huge = format!(
        r#"{{"phase":{{"type":"text","value":"{}"}}}}"#,
        "p".repeat(4096)
    );
    let mut report = report_entry(failed_with(Some(&huge), &detail)).report;
    report.warnings = warnings(16);
    let alone = fitted(report);
    assert!(frame(&alone) <= MAX_FRAME_BYTES);
    assert_eq!(alone.happening, failed_with(None, ""));
    assert!(alone.warnings.counts().is_empty());
    assert_eq!(alone.warnings.more(), (1..=16).sum::<u64>());
    // A report that fits is kept whole.
    let small = report_entry(failed_with(Some(&args), "exit 3")).report;
    assert_eq!(fitted(small.clone()), small);
}

/// A payload says nothing of warnings left out when none were.
#[test]
fn a_payload_without_warnings_left_out_leaves_out_their_field() {
    let mut entry = report_entry(failed_with(None, "exit 3"));
    entry.report.warnings = warnings(3);
    let bytes = String::from_utf8(report_payload(&entry)).unwrap();
    assert!(!bytes.contains("more_warnings"), "{bytes}");
}

/// One warning that doesn't read, a code out of shape or a count of none,
/// leaves out the whole list rather than a part of it (decision 187).
#[test]
fn a_warning_that_doesnt_read_leaves_out_them_all() {
    for bad in [
        r#"{"code":"Not A Code","count":1}"#,
        r#"{"code":"w2","count":0}"#,
    ] {
        let payload = format!(
            r#"{{"epoch":"{}","seq":3,"op_id":"{}","event":"succeeded","at":1,"warnings":[{{"code":"w1","count":2}},{bad}],"more_warnings":4}}"#,
            Uuid::from_u128(0xe0),
            Uuid::from_u128(0x0b)
        );
        let report = read_report(payload.as_bytes()).unwrap().report;
        assert!(
            report.warnings.counts().is_empty() && report.warnings.more() == 0,
            "{bad}"
        );
    }
}

/// The hub's verdicts read back from their bytes: each refusal with the
/// holder it names, or none, and each deferral (§7.2, decision 210).
#[test]
fn verdicts_read_back_from_their_bytes() {
    use domain::RepositoryId;
    use domain::fleet::Hostname;
    use domain::maintenance::{RepoGrants, Verdict};

    let id = |digit: &str| RepositoryId::parse(&digit.repeat(64)).unwrap();
    let sent = RepoGrants {
        generation: 7,
        signed_at: Timestamp::from_second(1_000).unwrap(),
        grants: vec![],
        refused: vec![],
        deferred: vec![],
    }
    .with_verdicts(vec![
        (
            id("a"),
            Verdict::Refused {
                held_by: Some(Hostname::parse("Nick's NAS").unwrap()),
            },
        ),
        (id("b"), Verdict::Refused { held_by: None }),
        (id("c"), Verdict::Deferred),
    ]);
    assert_eq!(sent.refused.len(), 2);
    assert_eq!(
        read_grants(&grants_payload(&sent, None)),
        Ok((sent, PageOf::WHOLE))
    );
}

/// A repository the hub's answer names twice, granted and refused, refused
/// twice or refused and deferred, refuses the whole answer: no claim has two
/// verdicts.
#[test]
fn an_answer_that_names_a_repository_twice_is_refused() {
    let id = "a".repeat(64);
    let grant = format!(r#"{{"repo_id":"{id}","epoch":3,"expires_at":2000,"signature":""}}"#);
    let refusal = format!(r#"{{"repo_id":"{id}","held_by":null}}"#);
    let answer = |grants: &str, refused: &str, deferred: &str| {
        format!(
            r#"{{"generation":1,"signed_at":1000,"grants":[{grants}],"refused":[{refused}],"deferred":[{deferred}]}}"#
        )
    };
    let quoted = format!("\"{id}\"");
    assert!(read_grants(answer(&grant, "", "").as_bytes()).is_ok());
    assert!(read_grants(answer("", &refusal, "").as_bytes()).is_ok());
    for twice in [
        answer(&grant, &refusal, ""),
        answer("", &format!("{refusal},{refusal}"), ""),
        answer("", &refusal, &quoted),
        answer(&grant, "", &quoted),
        answer("", "", &format!("{quoted},{quoted}")),
    ] {
        assert_eq!(read_grants(twice.as_bytes()), Err(WireRefused), "{twice}");
    }
}

/// An answer without the verdicts, as a hub before them sent it, is
/// refused: the hub is upgraded before its machines (decision 210).
#[test]
fn an_answer_without_its_verdicts_is_refused() {
    let bare = r#"{"generation":1,"signed_at":1000,"grants":[]}"#;
    assert_eq!(read_grants(bare.as_bytes()), Err(WireRefused));
    let bad_holder = format!(
        r#"{{"generation":1,"signed_at":1000,"grants":[],"refused":[{{"repo_id":"{}","held_by":""}}],"deferred":[]}}"#,
        "a".repeat(64)
    );
    assert_eq!(read_grants(bad_holder.as_bytes()), Err(WireRefused));
}

/// The hold a `Hello` carrying `held` in JSON says, after asserting the
/// `Hello` itself is taken: what was sent can't refuse it (#2078).
fn hold_heard(held: &str) -> Option<domain::maintenance::ReportedHold> {
    let payload = format!(
        r#"{{"machine_version":"x","hostname":"nas","protocols":[1,1],"clock":{T},"held_after_leaving":{held}}}"#
    );
    let read = read_hello(payload.as_bytes());
    assert!(read.is_ok(), "the Hello is taken: {held}");
    read.ok().and_then(|hello| hello.held_after_leaving)
}

/// A `Hello` carries the machine's hold after leaving as the seconds it
/// still runs and the hub it names, or none, and leaves it out when there
/// is none, so an older hub reads past it and an older `Hello` reads as
/// holding none (#2078).
#[test]
fn the_hold_after_leaving_travels_in_a_hello() {
    use domain::maintenance::ReportedHold;

    for held in [
        ReportedHold::heard(3_600, Some(key(0x11))).unwrap(),
        ReportedHold::heard(hold_seconds(), None).unwrap(),
    ] {
        let told = Hello {
            held_after_leaving: Some(held),
            ..hello()
        };
        let payload = String::from_utf8(hello_payload(&told)).unwrap();
        assert!(payload.contains(r#""held_after_leaving":{"#), "{payload}");
        assert_eq!(read_hello(payload.as_bytes()), Ok(told), "{payload}");
    }
    let named = String::from_utf8(hello_payload(&Hello {
        held_after_leaving: ReportedHold::heard(3_600, Some(key(0x11))),
        ..hello()
    }))
    .unwrap();
    assert!(
        named.contains(&format!(
            r#""held_after_leaving":{{"held_for_secs":3600,"hub_key":"{}"}}"#,
            encoded(&[0x11; KEY_BYTES])
        )),
        "{named}"
    );
    let plain = String::from_utf8(hello_payload(&hello())).unwrap();
    assert!(!plain.contains("held_after_leaving"), "{plain}");
    let older = br#"{"machine_version":"0.8.0","hostname":"nas","protocols":[1,1],"clock":1}"#;
    assert_eq!(
        read_hello(older).map(|hello| hello.held_after_leaving),
        Ok(None)
    );
}

/// A hold of 0 seconds reads as none, and one longer than the hold after
/// leaving runs, the largest number there is included, is cut to it, the
/// `Hello` taken either way (#2078).
#[test]
fn a_hold_in_a_hello_is_none_at_0_and_capped_to_the_hold_after_leaving() {
    use domain::maintenance::ReportedHold;

    assert_eq!(hold_heard(r#"{"held_for_secs":0}"#), None);
    assert_eq!(
        hold_heard(r#"{"held_for_secs":1}"#),
        ReportedHold::heard(1, None)
    );
    for longer in [hold_seconds() + 1, u64::MAX] {
        assert_eq!(
            hold_heard(&format!(r#"{{"held_for_secs":{longer}}}"#)),
            ReportedHold::heard(hold_seconds(), None),
            "{longer}"
        );
    }
}

/// A hub key that isn't 32 bytes keeps the hold, naming no hub, so a
/// machine's hold is never dropped for its key (#2078).
#[test]
fn a_hold_whose_key_isnt_32_bytes_is_kept_naming_no_hub() {
    use domain::maintenance::ReportedHold;

    let with_key = |text: String| format!(r#"{{"held_for_secs":60,"hub_key":"{text}"}}"#);
    assert_eq!(
        hold_heard(&with_key(encoded(&[0x11; KEY_BYTES]))),
        ReportedHold::heard(60, Some(key(0x11)))
    );
    for bad in [
        encoded(&[0x11; KEY_BYTES - 1]),
        encoded(&[0x11; KEY_BYTES + 1]),
        "!".repeat(43),
    ] {
        assert_eq!(
            hold_heard(&with_key(bad.clone())),
            ReportedHold::heard(60, None),
            "{bad}"
        );
    }
}

/// A hold with a millisecond left travels as a whole second, so the hub
/// holds at least as long as the machine (#2078).
#[test]
fn a_hold_with_a_millisecond_left_travels_as_1_second() {
    use domain::maintenance::HoldAfterLeaving;

    let now = at_second(T);
    let hold = HoldAfterLeaving {
        left_at: now,
        until: now + domain::SignedDuration::from_millis(1),
        hub: None,
    };
    let told = Hello {
        held_after_leaving: hold.reported(now),
        ..hello()
    };
    assert_eq!(
        read_hello(&hello_payload(&told)).map(|hello| hello.held_after_leaving),
        Ok(ReportedHold::heard(1, None))
    );
}

/// The build a hub's `Challenge` names is read up to 64 bytes: one longer,
/// or one that isn't shaped like a version, is unknown, a frame that names
/// none names no build, and the frame still reads (#2031).
#[test]
fn a_challenges_build_is_read_up_to_64_bytes() {
    let named = |version: &str| {
        let challenge = challenge();
        let mut frame = challenge_frame(&challenge, None);
        if let HubFrame::Challenge { hub_version, .. } = &mut frame {
            *hub_version = Some(version.to_owned());
        }
        assert_eq!(
            hub_message(&frame),
            Ok(HubMessage::Challenge(challenge)),
            "{version}"
        );
        hub_version(&frame)
    };
    let build = |text: &str| HubBuild::Named(MachineVersion::parse(text).unwrap());
    let longest = format!("0.7.0+{}", "a".repeat(58));
    assert_eq!(named(&longest), build(&longest));
    assert_eq!(named(&format!("{longest}a")), HubBuild::Unknown);
    assert_eq!(named("0.7.0 beta"), HubBuild::Unknown);
    assert_eq!(named("0.7.0"), build("0.7.0"));
    assert_eq!(
        hub_version(&challenge_frame(&challenge(), None)),
        HubBuild::Unnamed
    );
}

/// Each side's `reads` list travels in its `Connect`, `Challenge`, `Hello`
/// and `Welcome` and reads back as the same shapes (#2212).
#[test]
fn a_reads_list_travels_in_each_handshake_message() {
    let reads = ShapesRead::of([Shape::PagedReports]);
    let connect = Connect { reads, ..connect() };
    let frame = AgentFrame::from_text(&connect_frame(&connect, None).to_text()).unwrap();
    assert_eq!(agent_message(&frame), Ok(AgentMessage::Connect(connect)));
    let challenge = Challenge {
        reads,
        ..challenge()
    };
    let frame = HubFrame::from_text(&challenge_frame(&challenge, None).to_text()).unwrap();
    assert_eq!(hub_message(&frame), Ok(HubMessage::Challenge(challenge)));
    let hello = Hello { reads, ..hello() };
    assert_eq!(read_hello(&hello_payload(&hello)), Ok(hello));
    let welcome = Welcome { reads, ..welcome() };
    assert_eq!(read_welcome(&welcome_payload(&welcome)), Ok(welcome));
}

/// A list that names no shape is left out of each message, which then
/// reads as one from a build before the lists: reading none.
#[test]
fn a_message_without_a_reads_list_reads_none() {
    let texts = [
        connect_frame(&connect(), None).to_text(),
        challenge_frame(&challenge(), None).to_text(),
        String::from_utf8(hello_payload(&hello())).unwrap(),
        String::from_utf8(welcome_payload(&welcome())).unwrap(),
    ];
    for text in texts {
        assert!(!text.contains("reads"), "{text}");
    }
    assert_eq!(read_as_each(None), [Ok(ShapesRead::NONE); 4]);
}

/// The shapes each message reads as when it carries `names` as its
/// `reads`: its `Connect`, `Challenge`, `Hello` and `Welcome`, in order.
fn read_as_each(names: Option<&[&str]>) -> [Result<ShapesRead, WireRefused>; 4] {
    let names: Option<Vec<String>> =
        names.map(|names| names.iter().map(|name| (*name).to_owned()).collect());
    let mut connect = connect_frame(&connect(), None);
    if let AgentFrame::Connect { reads, .. } = &mut connect {
        reads.clone_from(&names);
    }
    let mut challenge = challenge_frame(&challenge(), None);
    if let HubFrame::Challenge { reads, .. } = &mut challenge {
        reads.clone_from(&names);
    }
    let mut hello = HelloPayload::from_bytes(&hello_payload(&hello())).unwrap();
    hello.reads.clone_from(&names);
    let mut welcome = WelcomePayload::from_bytes(&welcome_payload(&welcome())).unwrap();
    welcome.reads = names;
    [
        agent_message(&connect).and_then(|message| match message {
            AgentMessage::Connect(connect) => Ok(connect.reads),
            _ => Err(WireRefused),
        }),
        hub_message(&challenge).and_then(|message| match message {
            HubMessage::Challenge(challenge) => Ok(challenge.reads),
            _ => Err(WireRefused),
        }),
        read_hello(&hello.to_bytes()).map(|hello| hello.reads),
        read_welcome(&welcome.to_bytes()).map(|welcome| welcome.reads),
    ]
}

/// An empty list reads none; a name this build doesn't know, as one a
/// newer peer reads, is passed over in each message.
#[test]
fn an_empty_list_reads_none_and_an_unknown_name_is_passed_over() {
    assert_eq!(read_as_each(Some(&[])), [Ok(ShapesRead::NONE); 4]);
    assert_eq!(
        read_as_each(Some(&["consent", "paged-reports", "op-history"])),
        [Ok(ShapesRead::of([Shape::PagedReports, Shape::Consent])); 4]
    );
}

/// A list over its bounds never refuses the message, as a later build's
/// longer list would be: names past the 16th, and longer ones, are passed
/// over in each message.
#[test]
fn a_reads_list_over_its_bounds_reads_its_first_names() {
    let mut over = vec!["future-shape"; MAX_READS];
    over.push("paged-reports");
    assert_eq!(read_as_each(Some(&over)), [Ok(ShapesRead::NONE); 4]);
    over[0] = "paged-reports";
    let longer = "x".repeat(MAX_READS_NAME_BYTES + 1);
    over[1] = longer.as_str();
    assert_eq!(
        read_as_each(Some(&over)),
        [Ok(ShapesRead::of([Shape::PagedReports])); 4]
    );
}

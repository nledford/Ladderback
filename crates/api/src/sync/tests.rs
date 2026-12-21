use super::*;

#[test]
fn a_connect_is_json_named_by_its_type() {
    let frame = AgentFrame::Connect {
        reads: None,
        machine_id: "0194f6a2-0000-7000-8000-000000000001".into(),
        machine_nonce: "AAAA".into(),
        binding_kind: 1,
        machine_version: None,
    };
    assert_eq!(
        frame.to_text(),
        r#"{"type":"connect","machine_id":"0194f6a2-0000-7000-8000-000000000001","machine_nonce":"AAAA","binding_kind":1}"#
    );
    assert_eq!(AgentFrame::from_text(&frame.to_text()), Ok(frame));
}

/// Every handshake field that names the machine says `machine` on the wire
/// (§16, decision 163): the frames and payloads read and write these names
/// and no others.
#[test]
fn the_handshake_names_the_machine_on_the_wire() {
    for text in [
        r#"{"type":"connect","machine_id":"x","machine_nonce":"y","binding_kind":0}"#,
        r#"{"type":"pair","pairing_key":"pk","machine_key":"mk","counter":1,"hostname":"nas","pairing_signature":"ps","machine_signature":"ms"}"#,
        r#"{"type":"proof","counter":1,"machine_key":"mk","machine_proof":"p"}"#,
    ] {
        let frame = AgentFrame::from_text(text).unwrap();
        assert_eq!(frame.to_text(), text);
    }
    let hello = br#"{"machine_version":"v","hostname":"nas","protocols":[1,1],"clock":1}"#;
    let read = HelloPayload::from_bytes(hello).unwrap();
    assert_eq!(read.to_bytes(), hello.to_vec());
    let welcome = br#"{"protocol":1,"hub_protocols":[1,1],"machine_protocols":[1,1],"generation":1,"hub_handshakes":1,"hub_version":"v","signed_at":1,"status":"approved"}"#;
    let read = WelcomePayload::from_bytes(welcome).unwrap();
    assert_eq!(read.to_bytes(), welcome.to_vec());
    for text in [
        r#"{"type":"connect","agent_id":"x","agent_nonce":"y","binding_kind":0}"#,
        r#"{"type":"proof","counter":1,"machine_key":"mk","agent_proof":"p"}"#,
        // `machine_key` is required on every `Proof` (decision 203).
        r#"{"type":"proof","counter":1,"machine_proof":"p"}"#,
        r#"{"type":"proof","counter":1,"machine_key":null,"machine_proof":"p"}"#,
    ] {
        assert_eq!(AgentFrame::from_text(text), Err(UnreadableFrame), "{text}");
    }
}

/// The handshake's refusals that name the machine go by `machine-` codes
/// (§16, decision 163), and the old `agent-` codes are none of them.
#[test]
fn the_refusals_name_the_machine_on_the_wire() {
    for code in [
        "machine-key-mismatch",
        "machine-removed",
        "machine-key-removed",
    ] {
        assert_ne!(refusal_code(code), ErrorCode::Unknown, "{code}");
        assert_eq!(code_name(refusal_code(code)), code);
    }
    for code in ["agent-key-mismatch", "agent-removed", "agent-key-removed"] {
        assert_eq!(refusal_code(code), ErrorCode::Unknown, "{code}");
    }
}

#[test]
fn every_frame_reads_back_as_written() {
    let agent = [
        AgentFrame::Pair {
            pairing_key: "pk".into(),
            machine_key: "ak".into(),
            counter: u64::MAX,
            hostname: "Nick's NAS \u{e9}".into(),
            zone: Some("America/Chicago".into()),
            pairing_signature: "ps".into(),
            machine_signature: "as".into(),
        },
        AgentFrame::Proof {
            counter: u64::MAX,
            machine_key: "mk".into(),
            machine_proof: "p".into(),
        },
    ];
    for frame in agent {
        assert_eq!(AgentFrame::from_text(&frame.to_text()), Ok(frame));
    }
    let hub = [
        HubFrame::Challenge {
            reads: None,
            hub_nonce: "n".into(),
            hub_key: "k".into(),
            hub_handshakes: 1,
            hub_proof: "p".into(),
            handovers: Vec::new(),
            recoveries: Vec::new(),
            hub_version: None,
        },
        HubFrame::Challenge {
            reads: None,
            hub_nonce: "n".into(),
            hub_key: "k".into(),
            hub_handshakes: 1,
            hub_proof: "p".into(),
            handovers: vec![HandoverFrame {
                old_key: "o".into(),
                new_key: "n".into(),
                made_at: u64::MAX,
                signature: "s".into(),
            }],
            recoveries: vec![RecoveryFrame {
                number: u32::MAX,
                made_at: u64::MAX,
                old_recovery_key: "o".into(),
                new_recovery_key: "r".into(),
                new_hub_key: "h".into(),
                handover_signature: "hs".into(),
                rotation_signature: "rs".into(),
            }],
            hub_version: None,
        },
        HubFrame::Paired {
            recovery_key: "r".into(),
            signature: "s".into(),
            hostname: None,
            status: None,
        },
        HubFrame::Paired {
            recovery_key: "r".into(),
            signature: "s".into(),
            hostname: Some("laptop".into()),
            status: Some(AgentApproval::Approved),
        },
        HubFrame::Refused {
            code: "token-used".into(),
            holder: None,
            signature: "s".into(),
        },
        HubFrame::Refused {
            code: "hostname-taken".into(),
            holder: Some(HolderFrame {
                hostname: "laptop".into(),
                last_seen: 1_700_000_000,
            }),
            signature: "s".into(),
        },
    ];
    for frame in hub {
        assert_eq!(HubFrame::from_text(&frame.to_text()), Ok(frame));
    }
}

/// A machine's plans write how many conditions it counts only when it
/// counts some, so a hub reads the count it wrote, and a machine with none
/// writes its plans as a release before conditions did (#2235).
#[test]
fn a_plans_count_of_conditions_is_written_only_when_there_are_some() {
    let plans = |repos_total| PlansPayload {
        plans: Vec::new(),
        left_out: 0,
        skipped: Vec::new(),
        repos: Vec::new(),
        repos_total,
    };
    let counted = plans(3).to_bytes();
    assert_eq!(PlansPayload::from_bytes(&counted), Ok(plans(3)));
    assert_eq!(plans(0).to_bytes(), br#"{"plans":[],"left_out":0}"#);
}

/// A later hub may add a field; this build reads the message without it.
#[test]
fn a_field_this_build_does_not_know_is_ignored() {
    assert_eq!(
        HubFrame::from_text(
            r#"{"type":"challenge","hub_nonce":"n","hub_key":"k","hub_handshakes":3,"hub_proof":"p","handovers":[],"recoveries":[],"a_later_field":1}"#
        ),
        Ok(HubFrame::Challenge {
            reads: None,
            hub_nonce: "n".into(),
            hub_key: "k".into(),
            hub_handshakes: 3,
            hub_proof: "p".into(),
            handovers: Vec::new(),
            recoveries: Vec::new(),
            hub_version: None,
        })
    );
}

#[test]
fn a_frame_that_is_no_message_is_unreadable() {
    for text in [
        "",
        "not json",
        "{}",
        r#"{"type":"hello"}"#,
        r#"{"type":"connect","machine_id":"x","machine_nonce":"y"}"#,
        r#"{"type":"connect","machine_id":"x","machine_nonce":"y","binding_kind":256}"#,
        r#"{"type":"connect","machine_id":"x","machine_nonce":"y","binding_kind":-1}"#,
        r#"{"type":"challenge","hub_nonce":"n","hub_key":"k","hub_handshakes":1,"hub_proof":"p"}"#,
    ] {
        assert_eq!(AgentFrame::from_text(text), Err(UnreadableFrame), "{text}");
    }
    let recovery = r#""number":1,"made_at":2,"old_recovery_key":"o","new_recovery_key":"r","new_hub_key":"h","handover_signature":"hs","rotation_signature":"rs""#;
    let handover = r#""old_key":"o","new_key":"n","made_at":2,"signature":"s""#;
    for text in [
        r#"{"type":"connect","machine_id":"x","machine_nonce":"y","binding_kind":0}"#.to_owned(),
        // `handovers` and `recoveries` are required, each always a list
        // (decision 203).
        r#"{"type":"challenge","hub_nonce":"n","hub_key":"k","hub_handshakes":1,"hub_proof":"p"}"#
            .to_owned(),
        r#"{"type":"challenge","hub_nonce":"n","hub_key":"k","hub_handshakes":1,"hub_proof":"p","handovers":[]}"#
            .to_owned(),
        r#"{"type":"challenge","hub_nonce":"n","hub_key":"k","hub_handshakes":1,"hub_proof":"p","recoveries":[]}"#
            .to_owned(),
        r#"{"type":"challenge","hub_nonce":"n","hub_key":"k","hub_handshakes":1,"hub_proof":"p","handovers":[],"recoveries":null}"#
            .to_owned(),
        r#"{"type":"challenge","hub_nonce":"n","hub_key":"k","hub_handshakes":1,"hub_proof":"p","handovers":null,"recoveries":[]}"#
            .to_owned(),
        // A recovery number past what the signed bytes carry.
        format!(
            r#"{{"type":"challenge","hub_nonce":"n","hub_key":"k","hub_handshakes":1,"hub_proof":"p","handovers":[],"recoveries":[{}]}}"#,
            recovery.replace(r#""number":1"#, r#""number":4294967296"#)
        ),
        // A recovery missing a field.
        format!(
            r#"{{"type":"challenge","hub_nonce":"n","hub_key":"k","hub_handshakes":1,"hub_proof":"p","handovers":[],"recoveries":[{}]}}"#,
            recovery.replace(r#","new_hub_key":"h""#, "")
        ),
        // A handover missing a field.
        format!(
            r#"{{"type":"challenge","hub_nonce":"n","hub_key":"k","hub_handshakes":1,"hub_proof":"p","handovers":[{}],"recoveries":[]}}"#,
            handover.replace(r#","new_key":"n""#, "")
        ),
    ] {
        assert_eq!(HubFrame::from_text(&text), Err(UnreadableFrame), "{text}");
    }
}

#[test]
fn a_refusal_names_its_error_code() {
    for (code, expected) in [
        ("token-used", ErrorCode::TokenUsed),
        ("token-expired", ErrorCode::TokenExpired),
        ("token-revoked", ErrorCode::TokenRevoked),
        ("hostname-taken", ErrorCode::HostnameTaken),
        ("machine-key-mismatch", ErrorCode::MachineKeyMismatch),
        ("hub-key-mismatch", ErrorCode::HubKeyMismatch),
        ("proof-refused", ErrorCode::ProofRefused),
        ("pending-limit", ErrorCode::PendingLimit),
        ("waiting-list-full", ErrorCode::WaitingListFull),
        ("machine-removed", ErrorCode::MachineRemoved),
        ("machine-key-removed", ErrorCode::MachineKeyRemoved),
        ("binding-unavailable", ErrorCode::BindingUnavailable),
        ("identity-conflict", ErrorCode::IdentityConflict),
        ("a-code-of-a-later-hub", ErrorCode::Unknown),
        ("", ErrorCode::Unknown),
    ] {
        assert_eq!(refusal_code(code), expected, "{code}");
    }
}

/// A failure's words and an end's warnings ride beside the code, and a
/// report that names fields this build doesn't know still reads, as a
/// release before decision 187 reads one of a newer machine.
#[test]
fn a_reports_words_and_warnings_read_back_and_unknown_fields_pass() {
    let text = r#"{"epoch":"e","seq":7,"op_id":"o","event":"failed","at":1800000000,"code":"hook-failed","args":{"phase":{"type":"text","value":"before"}},"detail":"exit 3","warnings":[{"code":"hook-warning","count":3}],"more_warnings":2,"later":true}"#;
    let report = ReportPayload::from_bytes(text.as_bytes()).unwrap();
    assert_eq!(report.detail.as_deref(), Some("exit 3"));
    assert_eq!(
        report.warnings,
        [WarningCountPayload {
            code: "hook-warning".to_owned(),
            count: 3,
        }]
    );
    assert_eq!(report.more_warnings, Some(2));
    assert_eq!(
        report.args.as_ref().and_then(|args| args.get("phase")),
        Some(&serde_json::json!({"type": "text", "value": "before"}))
    );
    assert_eq!(ReportPayload::from_bytes(&report.to_bytes()), Ok(report));
}

/// A report and its acknowledgement are the JSON the other side reads, and
/// read back as written; a failure's code goes by its wire name (§7.2).
#[test]
fn reports_and_acks_read_back_as_written() {
    let report = ReportPayload {
        epoch: "e".to_owned(),
        seq: 7,
        op_id: "o".to_owned(),
        event: "failed".to_owned(),
        at: 1_800_000_000,
        code: Some(code_name(ErrorCode::TokenUsed)),
        args: None,
        detail: None,
        warnings: Vec::new(),
        more_warnings: None,
    };
    let bytes = report.to_bytes();
    assert_eq!(
        String::from_utf8(bytes.clone()).unwrap(),
        r#"{"epoch":"e","seq":7,"op_id":"o","event":"failed","at":1800000000,"code":"token-used"}"#
    );
    assert_eq!(ReportPayload::from_bytes(&bytes), Ok(report));
    let ack = AckPayload {
        epoch: "e".to_owned(),
        seq: 7,
    };
    let bytes = ack.to_bytes();
    assert_eq!(
        String::from_utf8(bytes.clone()).unwrap(),
        r#"{"epoch":"e","seq":7}"#
    );
    assert_eq!(AckPayload::from_bytes(&bytes), Ok(ack));
}

/// A `paired` frame from a hub that predates the hostname or the status has
/// neither, and one from a later hub with a field this build doesn't know
/// still reads (decision 120: optional fields stay within a protocol).
#[test]
fn a_paired_frame_reads_with_or_without_the_hostname_and_unknown_fields() {
    let without = r#"{"type":"paired","recovery_key":"r","signature":"s"}"#;
    assert_eq!(
        HubFrame::from_text(without),
        Ok(HubFrame::Paired {
            recovery_key: "r".into(),
            signature: "s".into(),
            hostname: None,
            status: None,
        })
    );
    let sent = HubFrame::Paired {
        recovery_key: "r".into(),
        signature: "s".into(),
        hostname: None,
        status: None,
    }
    .to_text();
    assert!(
        !sent.contains("hostname") && !sent.contains("status"),
        "{sent}"
    );
    let later = r#"{"type":"paired","recovery_key":"r","signature":"s","hostname":"laptop","status":"approved","a_later_field":1}"#;
    assert_eq!(
        HubFrame::from_text(later),
        Ok(HubFrame::Paired {
            recovery_key: "r".into(),
            signature: "s".into(),
            hostname: Some("laptop".into()),
            status: Some(AgentApproval::Approved),
        })
    );
}

/// A `paired` status this build doesn't know, or of another type, reads as
/// none, as from a hub that doesn't say: the status is shown, never decided
/// on, so a later hub's word can't refuse the whole frame (#1341). The
/// signed `Welcome`'s status, which the machine acts on, stays strict.
#[test]
fn a_paired_status_this_build_doesnt_know_reads_as_none() {
    for status in [r#""suspended""#, "7", "null"] {
        let text =
            format!(r#"{{"type":"paired","recovery_key":"r","signature":"s","status":{status}}}"#);
        assert_eq!(
            HubFrame::from_text(&text),
            Ok(HubFrame::Paired {
                recovery_key: "r".into(),
                signature: "s".into(),
                hostname: None,
                status: None,
            }),
            "{status}"
        );
    }
    let welcome = |status: &str| {
        format!(
            r#"{{"hub_protocols":[1,1],"machine_protocols":[1,1],"generation":1,"hub_handshakes":1,"hub_version":"v","signed_at":1,"status":"{status}"}}"#
        )
    };
    assert!(WelcomePayload::from_bytes(welcome("pending").as_bytes()).is_ok());
    assert_eq!(
        WelcomePayload::from_bytes(welcome("suspended").as_bytes()),
        Err(UnreadableFrame)
    );
}

/// A plan's `overdue` reads three ways (decision 198): left out, it is
/// `None`, a plan without a schedule or a machine before decision 198;
/// `null`, it is `Some(None)`, a schedule with no moment left; a moment, it
/// is that moment. Each writes back as it read.
#[test]
fn a_plans_overdue_tells_null_from_absent_and_a_moment() {
    for (overdue, expected) in [
        ("", None),
        (r#","overdue":null"#, Some(None)),
        (r#","overdue":1800000000"#, Some(Some(1_800_000_000))),
    ] {
        let json = format!(r#"{{"plans":[{{"plan":"p"{overdue}}}],"left_out":0}}"#);
        let snapshot = PlansPayload::from_bytes(json.as_bytes());
        let plan = PlanPayload {
            plan: "p".to_owned(),
            last: None,
            last_success: None,
            next: None,
            overdue: expected,
        };
        assert_eq!(
            snapshot,
            Ok(PlansPayload {
                plans: vec![plan],
                left_out: 0,
                skipped: Vec::new(),
                repos: Vec::new(),
                repos_total: 0,
            })
        );
        assert_eq!(snapshot.map(|read| read.to_bytes()), Ok(json.into_bytes()));
    }
}

/// The largest `Challenge` decision 203 allows fits one frame (decision 120,
/// "Bounds before the proofs"), every field at its longest: 8 recoveries,
/// each its number and time at their most, three keys and two signatures,
/// and 8 handovers, each the old and the new hub key, its time at its most
/// and a signature, a 64-byte build, and a `reads` list of 16 names of 32
/// bytes (#2212).
#[test]
fn the_largest_challenge_fits_a_frame() {
    let key = "k".repeat(43);
    let signature = "s".repeat(86);
    let latest = u64::MAX;
    let challenge = HubFrame::Challenge {
        reads: Some(vec!["r".repeat(32); 16]),
        hub_nonce: key.clone(),
        hub_key: key.clone(),
        hub_handshakes: u64::MAX,
        hub_proof: signature.clone(),
        handovers: vec![
            HandoverFrame {
                old_key: key.clone(),
                new_key: key.clone(),
                made_at: latest,
                signature: signature.clone(),
            };
            8
        ],
        recoveries: vec![
            RecoveryFrame {
                number: u32::MAX,
                made_at: latest,
                old_recovery_key: key.clone(),
                new_recovery_key: key.clone(),
                new_hub_key: key.clone(),
                handover_signature: signature.clone(),
                rotation_signature: signature.clone(),
            };
            8
        ],
        hub_version: Some("9".repeat(64)),
    };
    let bytes = challenge.to_text().len();
    assert!(bytes <= MAX_HANDSHAKE_FRAME_BYTES, "{bytes} bytes");
    assert!(bytes > MAX_FRAME_BYTES, "{bytes} bytes");
}

/// A first frame of a shape this build can't read still says which machine
/// sent it and which build it runs, when it names them as text (#2031).
#[test]
fn a_connect_that_does_not_read_still_names_its_machine_and_build() {
    let head = |text: &str| ConnectHead::from_text(text);
    assert_eq!(
        head(
            r#"{"type":"connect","machine_id":"m","binding_kind":"later","machine_version":"0.8.0"}"#
        ),
        Some(ConnectHead {
            machine_id: Some("m".to_owned()),
            version: Some("0.8.0".to_owned()),
        })
    );
    assert_eq!(
        head(r#"{"type":"connect","machine_id":7,"machine_version":["0.8.0"]}"#),
        Some(ConnectHead::default()),
        "a field that isn't text is left out"
    );
    for text in [
        r#"{"type":"proof","machine_id":"m","machine_version":"0.8.0"}"#,
        r#"{"machine_id":"m","machine_version":"0.8.0"}"#,
        r#"["connect"]"#,
        "not json",
    ] {
        assert_eq!(head(text), None, "{text}");
    }
}

use serde_json::json;

use super::{
    CursorError, LimitProblem, MAX_KEY_BYTES, OPERATIONS_LIMITS, PageCursor, PageDto,
    SNAPSHOTS_LIMITS, TimeBoundError, TimeWindow, hex_decode, hex_encode,
};

fn hex_json(value: &serde_json::Value) -> String {
    format!("v1.{}", hex_encode(&serde_json::to_vec(value).unwrap()))
}

fn valid_key() -> &'static str {
    "018f0000-0000-7000-8000-000000000001"
}

#[test]
fn the_contract_keeps_operations_limits_and_states_snapshots_limits() {
    assert_eq!(OPERATIONS_LIMITS, super::PageLimits::new(50, 200));
    assert_eq!(SNAPSHOTS_LIMITS, super::PageLimits::new(50, 200));
}

#[test]
fn a_limit_defaults_when_absent_and_refuses_everything_outside_its_range() {
    assert_eq!(OPERATIONS_LIMITS.parse(None), Ok(50));
    for value in ["1", "50", "200"] {
        assert_eq!(
            OPERATIONS_LIMITS.parse(Some(value)),
            Ok(value.parse().unwrap()),
            "{value}"
        );
    }
    for value in ["0", "201"] {
        assert_eq!(
            OPERATIONS_LIMITS.parse(Some(value)),
            Err(LimitProblem::OutOfRange),
            "{value}"
        );
    }
    for value in [
        "",
        " ",
        "-1",
        "1.5",
        "many",
        "２０",
        "999999999999999999999999999999999999999",
    ] {
        assert_eq!(
            OPERATIONS_LIMITS.parse(Some(value)),
            Err(LimitProblem::NotANumber),
            "{value}"
        );
    }
}

#[test]
fn a_window_is_since_inclusive_and_until_exclusive() {
    let window =
        TimeWindow::parse(Some("2026-11-09T10:00:00Z"), Some("2026-11-09T10:01:00Z")).unwrap();
    assert!(window.contains("2026-11-09T10:00:00Z".parse().unwrap()));
    assert!(window.contains("2026-11-09T10:00:59.999999999Z".parse().unwrap()));
    assert!(!window.contains("2026-11-09T09:59:59.999999999Z".parse().unwrap()));
    assert!(!window.contains("2026-11-09T10:01:00Z".parse().unwrap()));
    let open = TimeWindow::parse(None, None).unwrap();
    assert!(open.contains("1970-01-01T00:00:00Z".parse().unwrap()));
    assert!(TimeWindow::default().contains("2026-11-09T10:00:00Z".parse().unwrap()));
    let since_only = TimeWindow::parse(Some("2026-11-09T10:00:00Z"), None).unwrap();
    assert!(since_only.contains("2026-11-09T10:00:00Z".parse().unwrap()));
    let until_only = TimeWindow::parse(None, Some("2026-11-09T10:00:00Z")).unwrap();
    assert!(!until_only.contains("2026-11-09T10:00:00Z".parse().unwrap()));
}

#[test]
fn a_bad_time_bound_names_the_parameter_it_refused() {
    assert_eq!(
        TimeWindow::parse(Some("yesterday"), None),
        Err(TimeBoundError::Since)
    );
    assert_eq!(
        TimeWindow::parse(None, Some("tomorrow")),
        Err(TimeBoundError::Until)
    );
    assert_eq!(TimeBoundError::Since.field(), "since");
    assert_eq!(TimeBoundError::Until.field(), "until");
}

#[test]
fn a_window_writes_only_the_bounds_it_has_as_utc_filter_pairs() {
    assert!(TimeWindow::default().filters().is_empty());
    let window = TimeWindow::parse(
        Some("2026-11-09T11:00:00+01:00"),
        Some("2026-11-09T12:00:00+01:00"),
    )
    .unwrap();
    assert_eq!(
        window.filters(),
        vec![
            ("since", "2026-11-09T10:00:00Z".to_owned()),
            ("until", "2026-11-09T11:00:00Z".to_owned()),
        ]
    );
}

#[test]
fn a_page_has_items_and_leaves_next_out_when_none_remains() {
    let last: PageDto<u32> = PageDto {
        items: vec![1, 2],
        next: None,
    };
    assert_eq!(
        serde_json::to_value(&last).unwrap(),
        json!({"items": [1, 2]})
    );
    let more: PageDto<u32> = PageDto {
        items: vec![3],
        next: Some("v1.abcd".to_owned()),
    };
    assert_eq!(
        serde_json::to_value(&more).unwrap(),
        json!({"items": [3], "next": "v1.abcd"})
    );
    assert_eq!(
        serde_json::from_value::<PageDto<u32>>(json!({"items": []})).unwrap(),
        PageDto {
            items: Vec::new(),
            next: None
        }
    );
}

#[test]
fn a_cursor_round_trips_and_keeps_its_key() {
    let cursor = PageCursor::new(
        "operations",
        &[("plan", "home"), ("until", "2026-11-09T11:00:00Z")],
        valid_key(),
    );
    let token = cursor.token();
    let encoded = token.strip_prefix("v1.").expect("the v1 prefix");
    assert!(encoded.bytes().all(|byte| byte.is_ascii_hexdigit()));
    let decoded = PageCursor::decode(
        &token,
        "operations",
        &[("until", "2026-11-09T11:00:00Z"), ("plan", "home")],
    )
    .unwrap();
    assert_eq!(decoded, cursor);
    assert_eq!(decoded.key(), valid_key());
}

#[test]
fn a_cursor_from_another_list_or_other_filters_is_refused() {
    let cursor = PageCursor::new("operations", &[("plan", "home")], "abc");
    let token = cursor.token();
    assert_eq!(
        PageCursor::decode(&token, "snapshots", &[("plan", "home")]),
        Err(CursorError::AnotherScope)
    );
    assert_eq!(
        PageCursor::decode(&token, "operations", &[("plan", "work")]),
        Err(CursorError::AnotherScope)
    );
    assert_eq!(
        PageCursor::decode(&token, "operations", &[]),
        Err(CursorError::AnotherScope)
    );
    assert_eq!(
        PageCursor::decode(
            &token,
            "operations",
            &[("plan", "home"), ("since", "2026-11-09T10:00:00Z")]
        ),
        Err(CursorError::AnotherScope)
    );
    let no_filters = PageCursor::new("operations", &[], "abc").token();
    assert!(PageCursor::decode(&no_filters, "operations", &[]).is_ok());
    assert_eq!(
        PageCursor::decode(&no_filters, "operations", &[("plan", "home")]),
        Err(CursorError::AnotherScope)
    );
}

#[test]
fn a_malformed_cursor_is_refused_before_any_scope_is_read() {
    let payload = |v, key: &str, extra: bool| {
        let mut value = json!({"v": v, "list": "operations", "filters": [], "key": key});
        if extra {
            value["other"] = json!(1);
        }
        hex_json(&value)
    };
    let cases = [
        String::new(),
        "v1".to_owned(),
        "v1.".to_owned(),
        "v2.00".to_owned(),
        "v1.0".to_owned(),
        "v1.zz".to_owned(),
        "v1.7B".to_owned(),
        format!("v1.{}", hex_encode(b"not json")),
        payload(2, "abc", false),
        payload(1, "", false),
        payload(1, "abc", true),
        format!(
            "v1.{}",
            hex_encode(br#"{"v":1,"list":"operations","filters":[],"key":"abc","x":1}"#)
        ),
        format!(
            "v1.{}",
            hex_encode(br#"{"v":1,"list":"operations","filters":[],"key":1}"#)
        ),
    ];
    for token in cases {
        assert!(
            PageCursor::decode(&token, "operations", &[]).is_err(),
            "{token:?}"
        );
    }
    let oversized = format!("v1.{}", "00".repeat(super::MAX_TOKEN_BYTES));
    assert_eq!(
        PageCursor::decode(&oversized, "operations", &[]),
        Err(CursorError::Malformed)
    );
}

#[test]
fn a_cursor_key_past_its_bound_is_refused() {
    let key = "a".repeat(MAX_KEY_BYTES + 1);
    let token = PageCursor::new("operations", &[], &key).token();
    assert_eq!(
        PageCursor::decode(&token, "operations", &[]),
        Err(CursorError::Malformed)
    );
    let at_bound = "a".repeat(MAX_KEY_BYTES);
    let token = PageCursor::new("operations", &[], &at_bound).token();
    assert_eq!(
        PageCursor::decode(&token, "operations", &[]).unwrap().key(),
        at_bound
    );
}

#[test]
fn hex_encoding_round_trips_and_refuses_odd_or_non_hex_text() {
    for bytes in [b"".as_slice(), b"\x00", b"hello", b"\xff\x80"] {
        let text = hex_encode(bytes);
        assert_eq!(hex_decode(&text).unwrap(), bytes);
    }
    for bad in ["0", "0g", "0G", "zz", "\u{ff}0"] {
        assert!(hex_decode(bad).is_none(), "{bad:?}");
    }
}

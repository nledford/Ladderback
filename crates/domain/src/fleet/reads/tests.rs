use super::*;

#[test]
fn a_run_logs_read_is_named_op_log_and_accepted_as_read_op_log() {
    assert_eq!(ReadKind::OpLog.wire_name(), "op-log");
    assert_eq!(ReadKind::OpLog.accepts_name(), "read-op-log");
    assert_eq!(ReadKind::from_wire_name("op-log"), Some(ReadKind::OpLog));
    assert_eq!(
        ReadKind::from_accepts_name("read-op-log"),
        Some(ReadKind::OpLog)
    );
}

#[test]
fn a_name_this_build_doesnt_know_is_no_read() {
    assert_eq!(ReadKind::from_wire_name("op-warnings"), None);
    assert_eq!(ReadKind::from_wire_name("read-op-log"), None);
    assert_eq!(ReadKind::from_accepts_name("op-log"), None);
    assert_eq!(ReadKind::from_accepts_name("run-plan"), None);
}

#[test]
fn a_read_id_is_a_random_uuid() {
    let id = ReadId::random([7; 16]);
    assert_eq!(id.as_uuid().get_version_num(), 4);
    assert_ne!(id, ReadId::random([8; 16]));
}

#[test]
fn a_hub_read_names_its_kind() {
    let read = HubRead::OpLog {
        op: OperationId::from_uuid(Uuid::from_u128(1)),
        before: None,
    };
    assert_eq!(read.kind(), ReadKind::OpLog);
}

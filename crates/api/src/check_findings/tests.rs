use super::*;

#[test]
fn advice_to_run_a_command_is_left_out_of_rustics_words() {
    for (text, kept) in [
        (
            "pack 5ca1ab1e not referenced in index. Can be a parallel backup job. To repair: 'rustic repair index'.",
            "pack 5ca1ab1e not referenced in index. Can be a parallel backup job.",
        ),
        (
            "hot pack 5ca1ab1e is gone! To repair: 'rustic repair snapshots'. Then prune.",
            "hot pack 5ca1ab1e is gone!",
        ),
        ("To repair: 'rustic repair index'.", ""),
        (
            "pack 5ca1ab1e: No time is set! Run prune to correct this!",
            "pack 5ca1ab1e: No time is set!",
        ),
        (
            "The data may be corrupted.\nPlease check the backend and try again. You can also try to run `rustic check --read-data` to check for corruption. This may take a long time.",
            "The data may be corrupted. Please check the backend and try again. This may take a long time.",
        ),
        (
            "pack 5ca1ab1e: Hash mismatch. Computed hash: 0dd0dd0d",
            "pack 5ca1ab1e: Hash mismatch. Computed hash: 0dd0dd0d",
        ),
        (
            "file \"/home/demo/v1.2.txt\" doesn't have a content",
            "file \"/home/demo/v1.2.txt\" doesn't have a content",
        ),
    ] {
        assert_eq!(without_advice(text), kept, "{text}");
    }
}

/// An error of rustic_core's, written out whole inside a finding, keeps its
/// message alone: not the line that names rustic_core, where to report it,
/// nor its causes.
#[test]
fn an_error_of_rustic_cores_keeps_its_message_alone() {
    let text = "error checking trees : `rustic_core` experienced an error related to `Repository`.\n\nMessage:\nTree ID `abcd1234` not found in index.\nYou can also try to run `rustic check` to check for corruption.\n\nFor more information, see: https://rustic.cli.rs/docs/errors/C001\n\nSome additional details ...\n\nCaused by:\nrestic said no\n";
    assert_eq!(
        without_advice(text),
        "error checking trees : Tree ID `abcd1234` not found in index."
    );
}

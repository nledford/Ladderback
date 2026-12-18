use super::*;

#[test]
fn a_progress_on_the_wire_counts_what_its_unit_says() {
    assert_eq!(progress_unit(api::ProgressUnit::Bytes), ProgressUnit::Bytes);
    assert_eq!(progress_unit(api::ProgressUnit::Count), ProgressUnit::Count);
}

#[test]
fn a_unit_this_build_doesnt_know_counts_things() {
    assert_eq!(
        progress_unit(api::ProgressUnit::Unknown),
        ProgressUnit::Count
    );
}

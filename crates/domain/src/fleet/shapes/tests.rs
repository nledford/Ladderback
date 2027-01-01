use super::*;

#[test]
fn shapes_are_named_on_the_wire() {
    assert_eq!(Shape::PagedReports.wire_name(), "paged-reports");
    assert_eq!(
        Shape::from_wire_name("paged-reports"),
        Some(Shape::PagedReports)
    );
    assert_eq!(Shape::Consent.wire_name(), "consent");
    assert_eq!(Shape::from_wire_name("consent"), Some(Shape::Consent));
    assert_eq!(Shape::from_wire_name("hello-repos"), None);
}

#[test]
fn a_peer_without_a_list_reads_no_later_shape() {
    assert!(ShapesRead::NONE.is_empty());
    assert!(!ShapesRead::NONE.reads(Shape::PagedReports));
    assert_eq!(ShapesRead::default(), ShapesRead::NONE);
}

#[test]
fn an_empty_list_reads_no_later_shape() {
    assert_eq!(ShapesRead::from_names([]), ShapesRead::NONE);
}

#[test]
fn its_names_read_back_as_the_same_shapes() {
    let reads = ShapesRead::of([Shape::PagedReports]);
    assert!(reads.reads(Shape::PagedReports));
    assert!(!reads.is_empty());
    let names: Vec<_> = reads.names().collect();
    assert_eq!(names, ["paged-reports"]);
    assert_eq!(ShapesRead::from_names(names), reads);
}

#[test]
fn a_name_this_build_doesnt_know_is_passed_over() {
    assert_eq!(
        ShapesRead::from_names(["op-history", "paged-reports", "consent"]),
        ShapesRead::of([Shape::PagedReports, Shape::Consent])
    );
}

#[test]
fn consent_is_read_only_when_listed() {
    let consent = ShapesRead::of([Shape::Consent]);
    assert!(consent.reads(Shape::Consent));
    assert!(!consent.reads(Shape::PagedReports));
    assert!(ShapesRead::OWN_SESSION.reads(Shape::Consent));
    assert!(!ShapesRead::NONE.reads(Shape::Consent));
}

#[test]
fn sixteen_names_of_thirty_two_bytes_read() {
    let name = "x".repeat(MAX_READS_NAME_BYTES);
    let names = vec![name.as_str(); MAX_READS];
    assert_eq!(ShapesRead::from_names(names), ShapesRead::NONE);
}

#[test]
fn names_past_the_sixteenth_are_passed_over() {
    let mut names = vec!["future-shape"; MAX_READS];
    names.push("paged-reports");
    assert_eq!(ShapesRead::from_names(names.clone()), ShapesRead::NONE);
    names[MAX_READS - 1] = "paged-reports";
    assert_eq!(
        ShapesRead::from_names(names),
        ShapesRead::of([Shape::PagedReports])
    );
}

#[test]
fn a_name_over_thirty_two_bytes_is_passed_over() {
    let name = format!("paged-reports{}", "x".repeat(MAX_READS_NAME_BYTES));
    assert_eq!(
        ShapesRead::from_names([name.as_str(), "paged-reports"]),
        ShapesRead::of([Shape::PagedReports])
    );
    assert_eq!(ShapesRead::from_names([name.as_str()]), ShapesRead::NONE);
}

#[test]
fn a_list_of_none_names_nothing() {
    assert_eq!(ShapesRead::NONE.names().next(), None);
}

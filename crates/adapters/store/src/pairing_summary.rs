//! The machine's pairing summary as `machines.summary_json` and
//! `hub_intake.summary_json` keep it (#2218).

use app::ports::StoreError;
use domain::fleet::PairingSummary;

/// `summary` as the column keeps it.
pub(crate) fn encode(_summary: &PairingSummary) -> Result<String, StoreError> {
    todo!()
}

/// The summary `text` holds; none when this build can't read it.
pub(crate) fn decode(_text: &str) -> Option<PairingSummary> {
    todo!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::RepositoryAlias;

    fn aliases(names: &[&str]) -> Vec<RepositoryAlias> {
        names
            .iter()
            .map(|name| RepositoryAlias::parse(name).unwrap())
            .collect()
    }

    #[test]
    fn a_summary_writes_and_reads_back() {
        let summary = PairingSummary::new(
            aliases(&["a", "b", "c", "d", "e"]),
            false,
            aliases(&["spare"]),
        );
        assert_eq!(decode(&encode(&summary).unwrap()), Some(summary));
    }

    /// What a later build adds, a field or longer lists, doesn't keep this
    /// one from reading the rest.
    #[test]
    fn a_later_builds_summary_reads_without_what_it_added() {
        let later = r#"{"pausing":["a","b","c","d","e"],"pausing_more":2,"hub_commands":true,
            "left_out":[],"left_out_more":0,"since":"later"}"#;
        assert_eq!(
            decode(later),
            Some(PairingSummary::new(
                aliases(&["a", "b", "c", "d", "e", "f", "g"]),
                true,
                vec![]
            ))
        );
    }

    #[test]
    fn a_summary_not_shaped_like_one_reads_as_none() {
        for text in [
            r#"{"pausing":[],"left_out":[]}"#,
            r#"{"pausing":["bad/alias"],"hub_commands":true,"left_out":[]}"#,
            r#"{"pausing":[],"hub_commands":true,"left_out":[],"left_out_more":3}"#,
            "[]",
        ] {
            assert_eq!(decode(text), None, "{text}");
        }
    }
}

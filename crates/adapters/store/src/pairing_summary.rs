//! The machine's pairing summary as `machines.summary_json` and
//! `hub_intake.summary_json` keep it (#2218).

use app::ports::StoreError;
use domain::RepositoryAlias;
use domain::fleet::{FirstRepositories, PairingSummary};
use serde::{Deserialize, Serialize};

/// The JSON the column holds. A field a later build added is ignored
/// (data-model.md, "Reads are lenient only about additions").
#[derive(Serialize, Deserialize)]
struct Stored<Name> {
    pausing: Vec<Name>,
    #[serde(default)]
    pausing_more: u64,
    hub_commands: bool,
    left_out: Vec<Name>,
    #[serde(default)]
    left_out_more: u64,
}

fn names(list: &FirstRepositories) -> Vec<&str> {
    list.names().iter().map(RepositoryAlias::as_str).collect()
}

/// `summary` as the column keeps it.
pub(crate) fn encode(summary: &PairingSummary) -> Result<String, StoreError> {
    serde_json::to_string(&Stored {
        pausing: names(&summary.pausing),
        pausing_more: summary.pausing.more(),
        hub_commands: summary.hub_commands,
        left_out: names(&summary.left_out),
        left_out_more: summary.left_out.more(),
    })
    .map_err(|error| StoreError::Unavailable {
        detail: format!("a pairing summary can't be encoded: {error}"),
    })
}

/// The summary `text` holds; none when this build can't read it.
pub(crate) fn decode(text: &str) -> Option<PairingSummary> {
    let stored: Stored<String> = serde_json::from_str(text).ok()?;
    Some(PairingSummary {
        pausing: FirstRepositories::told(&stored.pausing, stored.pausing_more)?,
        hub_commands: stored.hub_commands,
        left_out: FirstRepositories::told(&stored.left_out, stored.left_out_more)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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

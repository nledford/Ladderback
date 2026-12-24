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
    /// Absent in a row an earlier build wrote, whose machines it heard
    /// without their `consent` (#2220).
    #[serde(default)]
    consent: bool,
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
        consent: summary.consent,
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
        consent: stored.consent,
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
        assert_eq!(decode(&encode(&summary).unwrap()), Some(summary.clone()));
        let asking = summary.with_consent(true);
        assert_eq!(decode(&encode(&asking).unwrap()), Some(asking));
    }

    /// The build before `consent` reads a row this one writes, all but that
    /// field: it neither refuses the row nor the list the row is in. This
    /// one reads that build's as of a machine that doesn't ask first
    /// (#2220).
    #[test]
    fn this_build_and_the_one_before_consent_read_each_others_rows() {
        #[derive(Deserialize)]
        struct BeforeConsent {
            pausing: Vec<String>,
            hub_commands: bool,
        }
        let row =
            encode(&PairingSummary::new(aliases(&["photos"]), true, vec![]).with_consent(true))
                .unwrap();
        let read: BeforeConsent = serde_json::from_str(&row).unwrap();
        assert_eq!(read.pausing, ["photos"]);
        assert!(read.hub_commands);
        let earlier = r#"{"pausing":[],"pausing_more":0,"hub_commands":true,
            "left_out":[],"left_out_more":0}"#;
        assert_eq!(
            decode(earlier),
            Some(PairingSummary::new(vec![], true, vec![]))
        );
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

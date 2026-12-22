//! The machine's pairing summary as `machines.summary_json` and
//! `hub_intake.summary_json` keep it (#2218).

use app::ports::StoreError;
use domain::fleet::PairingSummary;

/// `summary` as the column keeps it.
pub(crate) fn encode(summary: &PairingSummary) -> Result<String, StoreError> {
    serde_json::to_string(summary).map_err(|error| StoreError::Unavailable {
        detail: format!("a pairing summary can't be encoded: {error}"),
    })
}

/// The summary `text` holds, or why a row is corrupt.
pub(crate) fn decode(text: &str) -> Result<PairingSummary, String> {
    let summary: PairingSummary = serde_json::from_str(text).map_err(|error| error.to_string())?;
    if !summary.within_bounds() {
        return Err("has more repositories than a summary can name".to_owned());
    }
    Ok(summary)
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::RepositoryAlias;

    #[test]
    fn a_summary_writes_and_reads_back() {
        let summary = PairingSummary::new(
            vec![RepositoryAlias::parse("photos").unwrap()],
            false,
            vec![RepositoryAlias::parse("spare").unwrap()],
        );
        assert_eq!(decode(&encode(&summary).unwrap()), Ok(summary));
    }

    #[test]
    fn a_summary_past_its_bounds_or_not_shaped_like_one_is_corrupt() {
        let too_many = r#"{"pausing":["a","b","c","d","e"],"pausing_more":0,"hub_commands":true,"left_out":[],"left_out_more":0}"#;
        assert!(decode(too_many).is_err());
        assert!(decode("{\"pausing\":[],\"left_out\":[]}").is_err());
        assert!(decode("not json").is_err());
    }
}

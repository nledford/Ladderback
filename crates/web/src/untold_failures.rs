//! What the start page's warning of scheduled plans whose failed backups no
//! notification rule would tell says (technical design §11; #1730), decided
//! on the host; `untold_failures_notice.rs` draws it.

use api::{MsgArg, UntoldFailuresDto};
use l10n::MessageId;

/// Where setting up notifications in `config.toml` is described: §11 of the
/// technical design, at the tag of the release this build is, so a reader
/// gets the format their build reads.
pub(crate) const NOTIFICATIONS_URL: &str = concat!(
    env!("CARGO_PKG_REPOSITORY"),
    "/blob/v",
    env!("CARGO_PKG_VERSION"),
    "/docs/design/operations.md#11-notifications"
);

/// The most plans the warning names; beyond them it counts them.
pub(crate) const MOST_NAMED: usize = 3;

/// The warning's sentence, given what the daemon `found`: its message and
/// arguments, or `None` when there is nothing to warn of. Every scheduled
/// plan untold is said in general, some by name, more than [`MOST_NAMED`]
/// by their count. A daemon before #2298 says nothing, nor does one in a
/// state this release doesn't know, so no false alarm is raised.
pub(crate) fn sentence(
    found: Option<&UntoldFailuresDto>,
) -> Option<(MessageId, Vec<(&'static str, MsgArg)>)> {
    let _ = found;
    todo!()
}

#[cfg(test)]
mod tests {
    use l10n::msg;

    use super::*;

    fn untold(plans: &[&str], every: bool) -> UntoldFailuresDto {
        UntoldFailuresDto::Untold {
            plans: plans.iter().map(|plan| (*plan).to_owned()).collect(),
            every,
        }
    }

    #[test]
    fn nothing_is_said_unless_some_plans_failures_go_untold() {
        assert_eq!(sentence(None), None);
        for found in [
            UntoldFailuresDto::NoScheduledPlan,
            UntoldFailuresDto::Covered,
            UntoldFailuresDto::Unknown,
            untold(&[], false),
        ] {
            assert_eq!(sentence(Some(&found)), None, "{found:?}");
        }
    }

    #[test]
    fn every_scheduled_plan_untold_is_said_in_general() {
        for plans in [&["home"][..], &["home", "docs", "photos", "music"]] {
            assert_eq!(
                sentence(Some(&untold(plans, true))),
                Some((msg::UI_UNTOLD_FAILURES, Vec::new()))
            );
        }
    }

    #[test]
    fn some_plans_untold_are_named_up_to_three() {
        assert_eq!(
            sentence(Some(&untold(&["home"], false))),
            Some((
                msg::UI_UNTOLD_FAILURES_PLANS,
                vec![("plans", MsgArg::Text("home".to_owned()))]
            ))
        );
        assert_eq!(
            sentence(Some(&untold(&["home", "docs", "photos"], false))),
            Some((
                msg::UI_UNTOLD_FAILURES_PLANS,
                vec![("plans", MsgArg::Text("home, docs, photos".to_owned()))]
            ))
        );
    }

    #[test]
    fn more_than_three_plans_untold_are_counted() {
        assert_eq!(
            sentence(Some(&untold(&["home", "docs", "photos", "music"], false))),
            Some((
                msg::UI_UNTOLD_FAILURES_COUNT,
                vec![("count", MsgArg::Count(4))]
            ))
        );
    }
}

//! What a paired machine's operation says on the hub beside how it came
//! out (technical design §4.4; §16, decision 187): why it failed, in the
//! sentence the machine's own Operations page says or as its code alone,
//! and each of its warning codes in the catalog's words with its count.
//! Which words, and whether a code is one this build knows, is decided
//! here, on the host; `machine_page.rs` renders it.

use api::{ErrorCode, ErrorDto, MachineOperationDto, MsgArg, WarningCode};
use l10n::{Localizer, code, msg};

use super::failure_sentence;
use crate::repositories::Sentence;

/// How a machine's failed operation reads on the hub (decision 187).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// In the sentence the machine's own Operations page says, or, for a
    /// code the hub doesn't know, the code with a note that the machine
    /// runs a newer release.
    Sentence(Sentence),
    /// Its code alone, as a machine of a release before decision 187
    /// reports a code whose sentence needs arguments.
    Code(String),
}

/// What a machine's operation says beside how it came out: why it failed,
/// and each of its warning codes in the catalog's words with its count,
/// then how many warnings of other codes it had (decision 187).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OperationDetails {
    pub(crate) failure: Option<Failure>,
    pub(crate) warnings: Vec<String>,
}

/// The details `operation` says, in `localizer`'s words.
pub(crate) fn details(localizer: &Localizer, operation: &MachineOperationDto) -> OperationDetails {
    let failure = operation.code.as_deref().map(|code| {
        let Some(known) = known::<ErrorCode>(code, ErrorCode::Unknown) else {
            let note = localizer
                .message(
                    msg::UI_MACHINE_FAILURE_NEWER,
                    &[("code", MsgArg::Text(code.to_owned()))],
                )
                .into_text();
            return Failure::Sentence(Sentence::new(&note, None));
        };
        let error = ErrorDto {
            code: known,
            args: operation.args.clone(),
            detail: operation.detail.clone(),
        };
        // A release before decision 187 sends the code alone: a sentence
        // that needs an argument it lacks would read wrong.
        let lacks = known
            .args()
            .iter()
            .any(|spec| !spec.optional && !error.args.contains_key(spec.name));
        if lacks {
            Failure::Code(code.to_owned())
        } else {
            Failure::Sentence(failure_sentence(localizer, &error))
        }
    });
    let mut warnings: Vec<String> = operation
        .warnings
        .iter()
        .map(|warning| {
            let count = ("count", MsgArg::Count(warning.count));
            match known::<WarningCode>(&warning.code, WarningCode::Unknown) {
                Some(code) => localizer.message(code::warning_count_message(code), &[count]),
                None => localizer.message(
                    msg::UI_MACHINE_WARNINGS_NEWER,
                    &[("code", MsgArg::Text(warning.code.clone())), count],
                ),
            }
            .into_text()
        })
        .collect();
    if let Some(more) = operation.more_warnings.filter(|more| *more > 0) {
        warnings.push(
            localizer
                .message(
                    msg::UI_MACHINE_WARNINGS_MORE,
                    &[("count", MsgArg::Count(more))],
                )
                .into_text(),
        );
    }
    OperationDetails { failure, warnings }
}

/// The code `name` names, when this build knows it: a name it doesn't know
/// reads as `unknown`, which is that code only when the machine named it.
fn known<C: serde::de::DeserializeOwned + PartialEq>(name: &str, unknown: C) -> Option<C> {
    let code: C = serde_json::from_value(serde_json::Value::String(name.to_owned())).ok()?;
    (code != unknown || name == "unknown").then_some(code)
}

#[cfg(test)]
mod tests;

//! `ladderback recovery-kit` (§16, decisions 120 and 121): the hub's
//! Recovery Kit on a terminal, or in a new file only its owner can read.

use std::path::PathBuf;

use app::pairing::RecoveryKit;
use l10n::Localizer;
#[cfg(test)]
use signing_adapter::AwsLcSigning;
use zeroize::Zeroizing;

/// Where the kit is shown.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum KitOutput {
    /// On the terminal standard output is.
    Terminal,
    /// In a new file at this path, which only its owner can read.
    File(PathBuf),
}

/// Why the kit isn't shown where the command was asked to show it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum KitOutputRefused {
    /// Standard output isn't a terminal, and no `--out` was given.
    NotATerminal,
}

/// Where the kit is shown.
pub(crate) fn kit_output(
    stdout_is_terminal: bool,
    out: Option<PathBuf>,
) -> Result<KitOutput, KitOutputRefused> {
    let _ = (stdout_is_terminal, out);
    todo!()
}

/// The kit as the command shows it.
pub(crate) fn kit_text(
    localizer: &Localizer,
    kit: &RecoveryKit,
    zone: &domain::TimeZone,
) -> Zeroizing<String> {
    let _ = (localizer, kit, zone);
    todo!()
}

/// `ladderback recovery-kit [--out <path>]`.
pub(crate) fn recovery_kit(out: Option<PathBuf>, plain: bool) -> std::process::ExitCode {
    let _ = (out, plain);
    todo!()
}

/// The message that says why the kit wasn't shown, and its arguments, or
/// `None` when only the system's words say it.
#[cfg(test)]
pub(crate) fn refusal_said(
    refusal: &KitAskRefused,
) -> Option<(l10n::MessageId, Vec<(&'static str, api::MsgArg)>)> {
    let _ = refusal;
    todo!()
}

#[cfg(test)]
use app::pairing::{HubPairingError, KitAskRefused, TokenAskRefused};
#[cfg(test)]
use app::ports::KitViewsError;
#[cfg(test)]
use domain::fleet::KeyFile;
#[cfg(test)]
use l10n::msg;

#[cfg(test)]
mod tests;

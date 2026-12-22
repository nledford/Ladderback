//! Asking the person at the terminal before a command goes ahead.

use std::io;

use api::MsgArg;
use l10n::{Localizer, MessageId};

use crate::output::to_stderr;
use crate::say;

/// The words of one question: what is asked, ending in `[y/N]`; what is
/// said when the answer is not `y`; and what is said when nobody is there
/// to answer.
pub(crate) struct Question {
    pub ask: MessageId,
    pub declined: MessageId,
    pub no_terminal: MessageId,
}

/// Whether the person said `y`: at a terminal they are asked; piped, only
/// `--yes` goes ahead.
pub(crate) fn confirmed(
    localizer: &Localizer,
    question: &Question,
    at_terminal: bool,
    yes: bool,
) -> io::Result<bool> {
    confirmed_with(localizer, question, &[], at_terminal, yes)
}

/// As [`confirmed`], with `args` in each of the question's messages.
pub(crate) fn confirmed_with(
    localizer: &Localizer,
    question: &Question,
    args: &[(&str, MsgArg)],
    at_terminal: bool,
    yes: bool,
) -> io::Result<bool> {
    if yes {
        return Ok(true);
    }
    if !at_terminal {
        say(localizer, question.no_terminal, args)?;
        return Ok(false);
    }
    to_stderr(&format!("{} ", localizer.message(question.ask, args)))?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    let yes = matches!(answer.trim(), "y" | "Y");
    if !yes {
        say(localizer, question.declined, args)?;
    }
    Ok(yes)
}

/// What an answer to whether the hub may run commands means (#2220).
fn consent_answer(_answer: &str, _default: bool) -> bool {
    todo!("#2220: ask whether the hub may run commands")
}

#[cfg(test)]
mod tests {
    use super::consent_answer;

    #[test]
    fn an_empty_consent_answer_takes_the_offered_default_and_y_grants() {
        assert!(consent_answer("\n", true));
        assert!(!consent_answer("\n", false));
        assert!(consent_answer("y\n", false));
        assert!(consent_answer(" YES ", false));
        assert!(!consent_answer("n\n", true));
        assert!(!consent_answer("anything else\n", true));
        assert!(!consent_answer("", true));
    }
}

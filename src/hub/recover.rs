//! `ladderback hub-recover` (§16, decisions 120, "Rotation, recovery and
//! the handover chain", and 137; #1468): the hub moved to a new hub key and
//! a new recovery key with its recovery seed, after its key leaked or was
//! lost. Only the data folder's owner may run it, and only while the
//! daemon is stopped, so no connection signs with the old key meanwhile.
//!
//! The seed is the hub's root key, so it is read only at a prompt that
//! doesn't show it, or on standard input, never as an argument, where `ps`
//! and the shell's history would keep it: one given there is refused
//! without being used or shown. The command shows the fingerprint of the
//! seed's recovery key, the one on its Recovery Kit, and the use case
//! compares the key with the one the hub keeps before anything changes. The
//! new kit is shown where `ladderback recovery-kit` shows one: on a
//! terminal, or in a new file only its owner can read (`--out`).

use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use api::MsgArg;
use app::pairing::{HubPairingError, HubRecovery, RecoverRefused, RecoveryKit};
use domain::fleet::{OsUserName, SEED_CHARACTERS, SeedText, SigningSeed};
use l10n::{Localizer, msg};
use platform::data_dir_lock::{DataDirLock, LockError};
use platform::identity::FileIdentity;
use platform::kit_views::FileKitViews;
use platform::{SystemClock, private_file, terminal};
use signing_adapter::AwsLcSigning;
use zeroize::Zeroizing;

use super::recovery_kit::{
    KitOutput, KitOutputRefused, discard, kit_output, kit_text, owner, write_kit,
};
use super::{exposed, refused, runtime};
use crate::output::{to_stderr, to_stdout};
use crate::{finish, say, text};

/// The most bytes a line of the seed may have: its 52 characters, the
/// hyphens of its 13 groups, and room for the spaces a paste brings.
const MAX_SEED_LINE_BYTES: usize = 256;

/// The most lines the seed is read over: one character a line, and blank
/// lines around them.
const MAX_SEED_LINES: usize = SEED_CHARACTERS + 12;

/// `ladderback hub-recover [--out <path>]`. `given` says whether anything
/// was given after the command, which is refused unread: a seed there
/// would be kept by `ps` and the shell's history.
pub(crate) fn hub_recover(out: Option<PathBuf>, given: bool, plain: bool) -> ExitCode {
        todo!()
    }

fn run(localizer: &Localizer, out: Option<PathBuf>) -> io::Result<ExitCode> {
    let output = match kit_output(terminal::stdout_is_terminal(), out) {
        Ok(output) => output,
        Err(KitOutputRefused::NotATerminal) => {
            say(localizer, msg::CLI_RECOVERY_KIT_NO_TERMINAL, &[])?;
            return Ok(ExitCode::FAILURE);
        }
    };
    let (user, data_dir) = match owner(
        localizer,
        msg::CLI_HUB_RECOVER_NO_USER,
        msg::CLI_HUB_RECOVER_NOT_OWNER,
    )? {
        Ok(owner) => owner,
        Err(code) => return Ok(code),
    };
    if !data_dir.is_dir() {
        say(localizer, msg::CLI_HUB_RECOVER_NOT_A_HUB, &[])?;
        return Ok(ExitCode::FAILURE);
    }
    // Held until the command ends: the daemon can't start meanwhile.
    let _lock = match DataDirLock::acquire(&data_dir) {
        Ok(lock) => lock,
        Err(LockError::InUse { .. }) => {
            say(
                localizer,
                msg::CLI_HUB_RECOVER_DAEMON_RUNNING,
                &[("path", text(data_dir.display()))],
            )?;
            return Ok(ExitCode::FAILURE);
        }
        Err(LockError::Unavailable { detail }) => return refused(localizer, &detail),
    };
    let runtime = match runtime(localizer)? {
        Ok(runtime) => runtime,
        Err(code) => return Ok(code),
    };
    // The file is made before the seed is read, so a path that is taken is
    // refused before anything is asked for.
    let file = match &output {
        KitOutput::Terminal => None,
        KitOutput::File(path) => match private_file::create_new(path) {
            Ok(file) => Some(file),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                say(
                    localizer,
                    msg::CLI_RECOVERY_KIT_FILE_EXISTS,
                    &[("path", text(path.display()))],
                )?;
                return Ok(ExitCode::FAILURE);
            }
            Err(error) => return refused(localizer, &error.to_string()),
        },
    };
    let kit = match recover(localizer, &runtime, &data_dir, user) {
        Ok(Ok(kit)) => kit,
        recovered => {
            if let KitOutput::File(path) = &output {
                discard(path);
            }
            return recovered.map(|_| ExitCode::FAILURE);
        }
    };
    let shown = kit_text(localizer, &kit, &domain::TimeZone::system());
    match (output, file) {
        (KitOutput::File(path), Some(file)) => {
            if let Err(error) = write_kit(file, &shown) {
                discard(&path);
                return refused(localizer, &error.to_string());
            }
            say(
                localizer,
                msg::CLI_RECOVERY_KIT_WRITTEN,
                &[("path", text(path.display()))],
            )?;
        }
        _ => {
            to_stdout(&shown)?;
            say(localizer, msg::CLI_RECOVERY_KIT_SCROLLBACK, &[])?;
        }
    }
    say(
        localizer,
        msg::CLI_HUB_RECOVER_DONE,
        &[
            ("fingerprint", text(kit.hub_key)),
            ("number", MsgArg::Count(u64::from(kit.recovery_number))),
        ],
    )?;
    Ok(ExitCode::SUCCESS)
}

/// Reads the seed, shows its recovery key's fingerprint and recovers the
/// hub in `data_dir` with it: the new kit, or the status to end with once
/// said why it wasn't recovered.
fn recover(
    localizer: &Localizer,
    runtime: &tokio::runtime::Runtime,
    data_dir: &Path,
    user: OsUserName,
) -> io::Result<Result<RecoveryKit, ExitCode>> {
    let seed = match read_seed(localizer) {
        Ok(Some(seed)) => seed,
        Ok(None) => {
            say(localizer, msg::CLI_HUB_RECOVER_NOT_A_SEED, &[])?;
            return Ok(Err(ExitCode::FAILURE));
        }
        Err(error) => return refused(localizer, &error.to_string()).map(Err),
    };
    let recovery = HubRecovery::new(
        Arc::new(FileIdentity::in_data_dir(data_dir)),
        Arc::new(AwsLcSigning),
        Arc::new(SystemClock),
        Arc::new(FileKitViews::in_data_dir(data_dir)),
        Arc::new(platform::random::OsRandom),
    );
    match recovery.fingerprint(&seed) {
        Ok(fingerprint) => say(
            localizer,
            msg::CLI_HUB_RECOVER_SEED_KEY,
            &[("fingerprint", text(fingerprint))],
        )?,
        Err(refusal) => return recover_refused(localizer, &refusal).map(Err),
    }
    match runtime.block_on(recovery.recover(seed, user)) {
        Ok(kit) => Ok(Ok(kit)),
        Err(refusal) => recover_refused(localizer, &refusal).map(Err),
    }
}

/// Says why the hub wasn't recovered.
fn recover_refused(localizer: &Localizer, refusal: &RecoverRefused) -> io::Result<ExitCode> {
    let (id, args) = match refusal {
        RecoverRefused::NoRecoveryKey => (msg::CLI_HUB_RECOVER_NOT_A_HUB, Vec::new()),
        RecoverRefused::WrongSeed { seed, kept } => (
            msg::CLI_HUB_RECOVER_WRONG_SEED,
            vec![("seed", text(seed)), ("kept", text(kept))],
        ),
        RecoverRefused::NumberExhausted => (msg::CLI_HUB_RECOVER_NUMBER_EXHAUSTED, Vec::new()),
        RecoverRefused::ClockBeforeEpoch => (msg::CLI_HUB_RECOVER_CLOCK, Vec::new()),
        RecoverRefused::Hub(HubPairingError::Identity(error)) => match exposed(error) {
            Some(args) => (msg::CLI_KEY_FILE_EXPOSED, args),
            None => return refused(localizer, &format!("{error:?}")),
        },
        RecoverRefused::Hub(error) | RecoverRefused::KeptNotFinished(error) => {
            return refused(localizer, &format!("{error:?}"));
        }
    };
    say(localizer, id, &args)?;
    Ok(ExitCode::FAILURE)
}

/// The seed, read at a prompt that doesn't show it or from standard input,
/// a line at a time until its 52 characters are in, an empty line ends it,
/// or standard input does: `None` when what was read is no seed. Each line
/// is wiped once read.
fn read_seed(localizer: &Localizer) -> io::Result<Option<SigningSeed>> {
    let at_terminal = terminal::stdin_is_terminal();
    // Echo is off before the prompt is shown, so nothing typed after it is
    // shown, nor discarded when the terminal's settings change.
    let mut input = terminal::SecretInput::stdin()?;
    if at_terminal {
        to_stderr(&format!(
            "{} ",
            localizer
                .message(msg::CLI_HUB_RECOVER_PROMPT, &[])
                .into_text()
        ))?;
    }
    let mut typed = Zeroizing::new(String::with_capacity(MAX_SEED_LINES * MAX_SEED_LINE_BYTES));
    for _ in 0..MAX_SEED_LINES {
        let line = match input.read_line(MAX_SEED_LINE_BYTES) {
            Ok(line) => Zeroizing::new(line),
            Err(error) if error.kind() == io::ErrorKind::InvalidData => return Ok(None),
            Err(error) => return Err(error),
        };
        // An empty line ends what was typed, and so does the end of
        // standard input, which reads as one.
        if line.is_empty() && !typed.is_empty() {
            break;
        }
        typed.push_str(&line);
        typed.push('\n');
        if SeedText::characters_in(&typed) >= SEED_CHARACTERS {
            break;
        }
    }
    drop(input);
    if at_terminal {
        to_stderr("\n")?;
    }
    Ok(SeedText::read(&typed))
}

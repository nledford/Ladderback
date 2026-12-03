//! `ladderback recovery-kit` (§16, decisions 120, "The recovery key", and
//! 121, "The Recovery Kit"): the hub's Recovery Kit, shown on the hub's own
//! machine at any time while the hub holds its recovery seed, sign-in on or
//! off. It shows the kit only on a terminal, or in a new file only its
//! owner can read (`--out`): a redirect would write the root key with the
//! shell's file mode, and may overwrite a file. Each view is recorded
//! before the seed is shown, and the daemon tells it as
//! `hub.recovery_kit_viewed` (§11). With `--confirm` it asks for one
//! group of the seed, picked at random, typed back on the terminal without
//! being shown; the right group is recorded, told as
//! `hub.recovery_kit_confirmed`, and the seed file deleted. Either way only
//! the data folder's owner may run it.

use std::fs::File;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use api::MsgArg;
use app::pairing::{
    HubPairingError, KitAskRefused, KitConfirmRefused, RecoveryKit, RecoveryKitCommand,
    TokenAskRefused,
};
use app::ports::KitViewsError;
use domain::fleet::{KeyFile, MAX_TYPED_GROUP_BYTES, OsUserName, SeedGroup, TypedGroup};
use l10n::{Localizer, MessageId, msg};
use platform::data_dir_lock::{DataDirLock, LockError};
use platform::identity::FileIdentity;
use platform::kit_views::FileKitViews;
use platform::{SystemClock, dirs, os_user, private_file, terminal};
use signing_adapter::AwsLcSigning;
use zeroize::Zeroizing;

use super::{exposed, refused, runtime, written_at};
use crate::output::{to_stderr, to_stdout};
use crate::{finish, say, text};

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

/// Where the kit is shown: in the file `out` when it is given, and else on
/// standard output only when it is a terminal.
pub(crate) fn kit_output(
    stdout_is_terminal: bool,
    out: Option<PathBuf>,
) -> Result<KitOutput, KitOutputRefused> {
    match out {
        Some(path) => Ok(KitOutput::File(path)),
        None if stdout_is_terminal => Ok(KitOutput::Terminal),
        None => Err(KitOutputRefused::NotATerminal),
    }
}

/// `ladderback recovery-kit [--out <path> | --confirm]`. It reads the key
/// files and records the view or the confirmation in the data folder, never
/// the hub's database, so it runs whether the daemon runs or not.
pub(crate) fn recovery_kit(out: Option<PathBuf>, confirm: bool, plain: bool) -> ExitCode {
    // Core dumps and debugger attach are off before the seed is read
    // (decision 98).
    let localizer = crate::start_protected(plain, None, None);
    let ran = if confirm {
        run_confirm(&localizer)
    } else {
        run(&localizer, out)
    };
    finish(&localizer, ran)
}

/// What the command runs on: the user who ran it, the data folder it owns,
/// and the kit's use cases there.
struct OwnHub {
    user: OsUserName,
    data_dir: PathBuf,
    command: RecoveryKitCommand,
    runtime: tokio::runtime::Runtime,
}

/// The data folder's lock while the daemon is stopped, held as the kit's
/// use case reads the key files: it finishes a recovery cut short first, so
/// `hub-recover` and the daemon's start can't meanwhile. `None` while the
/// daemon holds it, which finished any at its start, or with no data
/// folder, which holds no recovery; `Err` with the system's words when the
/// lock can't be taken.
fn while_stopped(data_dir: &Path) -> Result<Option<DataDirLock>, String> {
    if !data_dir.is_dir() {
        return Ok(None);
    }
    match DataDirLock::acquire(data_dir) {
        Ok(lock) => Ok(Some(lock)),
        Err(LockError::InUse { .. }) => Ok(None),
        Err(LockError::Unavailable { detail }) => Err(detail),
    }
}

/// The user who runs the command and the data folder, when the folder is
/// that user's or isn't there; otherwise the status to end with, once
/// `no_user` or `not_owner` said why.
pub(super) fn owner(
    localizer: &Localizer,
    no_user: MessageId,
    not_owner: MessageId,
) -> io::Result<Result<(OsUserName, PathBuf), ExitCode>> {
    let Some(user) = os_user::name().as_deref().and_then(OsUserName::parse) else {
        say(localizer, no_user, &[])?;
        return Ok(Err(ExitCode::FAILURE));
    };
    let Some(data_dir) = dirs::data_dir() else {
        say(localizer, msg::CLI_NO_DATA_DIR, &[])?;
        return Ok(Err(ExitCode::FAILURE));
    };
    match os_user::owns(&data_dir) {
        Ok(true) => {}
        Ok(false) => {
            say(localizer, not_owner, &[])?;
            return Ok(Err(ExitCode::FAILURE));
        }
        // No data folder holds no hub key: the use case says so.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return refused(localizer, &error.to_string()).map(Err),
    }
    Ok(Ok((user, data_dir)))
}

/// The hub's folder, as its owner runs the command, or the status to end
/// with once said.
fn own_hub(localizer: &Localizer) -> io::Result<Result<OwnHub, ExitCode>> {
    let (user, data_dir) = match owner(
        localizer,
        msg::CLI_RECOVERY_KIT_NO_USER,
        msg::ERROR_RECOVERY_KIT_NOT_OWNER,
    )? {
        Ok(owner) => owner,
        Err(code) => return Ok(Err(code)),
    };
    let runtime = match runtime(localizer)? {
        Ok(runtime) => runtime,
        Err(code) => return Ok(Err(code)),
    };
    let command = RecoveryKitCommand::new(
        Arc::new(FileIdentity::in_data_dir(&data_dir)),
        Arc::new(AwsLcSigning),
        Arc::new(SystemClock),
        Arc::new(FileKitViews::in_data_dir(&data_dir)),
        Arc::new(platform::random::OsRandom),
    );
    Ok(Ok(OwnHub {
        user,
        data_dir,
        command,
        runtime,
    }))
}

fn run(localizer: &Localizer, out: Option<PathBuf>) -> io::Result<ExitCode> {
    let output = match kit_output(terminal::stdout_is_terminal(), out) {
        Ok(output) => output,
        Err(KitOutputRefused::NotATerminal) => {
            say(localizer, msg::CLI_RECOVERY_KIT_NO_TERMINAL, &[])?;
            return Ok(ExitCode::FAILURE);
        }
    };
    let OwnHub {
        user,
        data_dir,
        command,
        runtime,
    } = match own_hub(localizer)? {
        Ok(hub) => hub,
        Err(code) => return Ok(code),
    };
    // The file is made before the kit is read, so a path that is taken is
    // refused before a view is recorded.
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
    let shown_kit = match while_stopped(&data_dir) {
        Ok(lock) => {
            let shown_kit = runtime.block_on(command.show(user));
            drop(lock);
            shown_kit
        }
        Err(detail) => {
            if let KitOutput::File(path) = &output {
                discard(path);
            }
            return refused(localizer, &detail);
        }
    };
    let kit = match shown_kit {
        Ok(kit) => kit,
        Err(refusal) => {
            if let KitOutput::File(path) = &output {
                discard(path);
            }
            return kit_refused(localizer, &refusal);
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
    Ok(ExitCode::SUCCESS)
}

/// `ladderback recovery-kit --confirm`: asks for one group of the seed on
/// the terminal, and confirms the kit when it is typed back.
fn run_confirm(localizer: &Localizer) -> io::Result<ExitCode> {
    if !terminal::stdin_is_terminal() {
        say(localizer, msg::CLI_RECOVERY_KIT_CONFIRM_NO_TERMINAL, &[])?;
        return Ok(ExitCode::FAILURE);
    }
    let OwnHub {
        user,
        data_dir,
        command,
        runtime,
    } = match own_hub(localizer)? {
        Ok(hub) => hub,
        Err(code) => return Ok(code),
    };
    // The lock is let go while the person types, so the daemon may start
    // meanwhile.
    let asked = match while_stopped(&data_dir) {
        Ok(_lock) => runtime.block_on(command.group_to_ask()),
        Err(detail) => return refused(localizer, &detail),
    };
    let group = match asked {
        Ok(group) => group,
        Err(refusal) => return kit_refused(localizer, &refusal),
    };
    let confirmed = match typed_group(localizer, group)? {
        Some(typed) => match while_stopped(&data_dir) {
            Ok(_lock) => runtime.block_on(command.confirm(user, group, &typed)),
            Err(detail) => return refused(localizer, &detail),
        },
        None => Err(KitConfirmRefused::WrongGroup),
    };
    match confirmed {
        Ok(()) => {
            say(localizer, msg::CLI_RECOVERY_KIT_CONFIRMED, &[])?;
            Ok(ExitCode::SUCCESS)
        }
        Err(refusal) => {
            let Some((id, args)) = confirm_refusal_said(&refusal) else {
                return refused(localizer, &format!("{refusal:?}"));
            };
            say(localizer, id, &args)?;
            Ok(ExitCode::FAILURE)
        }
    }
}

/// Asks for `group` and reads it, which the terminal doesn't show; the line
/// the person ended with Enter then ends on stderr too. A line too long for
/// a group, or not UTF-8, is no group: `None`.
fn typed_group(localizer: &Localizer, group: SeedGroup) -> io::Result<Option<TypedGroup>> {
    // Echo is off before the prompt is shown, so nothing typed after it is
    // shown, nor discarded when the terminal's settings change.
    let mut input = terminal::SecretInput::stdin()?;
    let number = MsgArg::Count(u64::from(group.number()));
    to_stderr(&format!(
        "{} ",
        localizer.message(msg::CLI_RECOVERY_KIT_GROUP_PROMPT, &[("number", number)])
    ))?;
    let line = input.read_line(MAX_TYPED_GROUP_BYTES);
    drop(input);
    to_stderr("\n")?;
    match line {
        Ok(line) => Ok(TypedGroup::parse(line)),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok(None),
        Err(error) => Err(error),
    }
}

/// The message that says why the kit wasn't confirmed, and its arguments,
/// or `None` when only the system's words say it.
pub(crate) fn confirm_refusal_said(
    refusal: &KitConfirmRefused,
) -> Option<(MessageId, Vec<(&'static str, MsgArg)>)> {
    match refusal {
        KitConfirmRefused::WrongGroup => Some((msg::ERROR_RECOVERY_KIT_GROUP_WRONG, Vec::new())),
        KitConfirmRefused::Kit(refusal) => refusal_said(refusal),
        KitConfirmRefused::NotAsked => None,
    }
}

/// Writes the kit's text to `file` and onto the disk.
pub(super) fn write_kit(mut file: File, shown: &str) -> io::Result<()> {
    file.write_all(shown.as_bytes())?;
    file.sync_all()
}

/// Deletes the file made for a kit that wasn't written whole. A file that
/// can't be deleted holds no more of the seed than was written to it.
pub(super) fn discard(path: &Path) {
    let _ = std::fs::remove_file(path);
}

/// The kit as the command shows it: a title, the seed in 13 groups of
/// four joined by hyphens, the recovery key's and the hub key's
/// fingerprints, when the seed was made in `zone`, and the recovery
/// number. The text is made at its full size at once, so it is never
/// moved as it grows, and wiped when it is dropped; what standard output
/// buffers, and the file's pages in the system's cache, are not (I4).
pub(crate) fn kit_text(
    localizer: &Localizer,
    kit: &RecoveryKit,
    zone: &domain::TimeZone,
) -> Zeroizing<String> {
    let line = |id: MessageId, args: &[(&str, MsgArg)]| localizer.message(id, args).into_text();
    let (made, offset) = written_at(kit.made_at, zone);
    let title = line(msg::CLI_RECOVERY_KIT_TITLE, &[]);
    let lines = [
        line(
            msg::CLI_RECOVERY_KIT_RECOVERY_KEY,
            &[("fingerprint", text(kit.recovery_key))],
        ),
        line(
            msg::CLI_RECOVERY_KIT_HUB_KEY,
            &[("fingerprint", text(kit.hub_key))],
        ),
        line(
            msg::CLI_RECOVERY_KIT_MADE,
            &[
                ("made", made),
                ("offset", offset),
                ("number", MsgArg::Count(u64::from(kit.recovery_number))),
            ],
        ),
    ];
    // The seed's groups and the hyphens between them, each line's end,
    // and the blank lines after the title and the seed.
    let seed: usize = kit.seed.groups().map(|group| group.len() + 1).sum();
    let size = title.len() + 2 + seed + 1 + lines.iter().map(|text| text.len() + 1).sum::<usize>();
    let mut shown = Zeroizing::new(String::with_capacity(size));
    shown.push_str(&title);
    shown.push_str("\n\n");
    for (n, group) in kit.seed.groups().enumerate() {
        if n > 0 {
            shown.push('-');
        }
        shown.push_str(group);
    }
    shown.push_str("\n\n");
    for text in &lines {
        shown.push_str(text);
        shown.push('\n');
    }
    shown
}

/// Says why the kit wasn't shown.
fn kit_refused(localizer: &Localizer, refusal: &KitAskRefused) -> io::Result<ExitCode> {
    let Some((id, args)) = refusal_said(refusal) else {
        return refused(localizer, &format!("{refusal:?}"));
    };
    say(localizer, id, &args)?;
    Ok(ExitCode::FAILURE)
}

/// The message that says why the kit wasn't shown, and its arguments, or
/// `None` when only the system's words say it.
pub(crate) fn refusal_said(
    refusal: &KitAskRefused,
) -> Option<(MessageId, Vec<(&'static str, MsgArg)>)> {
    let KitAskRefused::Asked(TokenAskRefused::Hub(error)) = refusal else {
        return matches!(refusal, KitAskRefused::NoSeed)
            .then(|| (msg::ERROR_RECOVERY_KIT_CONFIRMED, Vec::new()));
    };
    match error {
        HubPairingError::KeyMissing {
            file: KeyFile::HubKey,
        } => Some((msg::CLI_RECOVERY_KIT_NOT_A_HUB, Vec::new())),
        HubPairingError::KitViews(KitViewsError::Damaged) => {
            Some((msg::ERROR_RECOVERY_KIT_VIEWS_DAMAGED, Vec::new()))
        }
        HubPairingError::Identity(error) => {
            exposed(error).map(|args| (msg::CLI_KEY_FILE_EXPOSED, args))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;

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

use std::io::{self, BufRead as _, Read as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use api::MsgArg;
use app::pairing::{
    Folder, HubPairingError, HubRecovery, KitClaim, KitFingerprint, MachineRecorded,
    RecoverRefused, Recovered, kit_recovery_number,
};
use app::ports::MachineError;
use domain::execution::data_folder::DATABASE_FILE;
use domain::fleet::{
    Fingerprint, OsUserName, SEED_CHARACTERS, SeedText, SigningSeed, TypedFingerprint,
};
use l10n::{Localizer, MessageId, msg};
use platform::data_dir_lock::{DataDirLock, LockError};
use platform::identity::FileIdentity;
use platform::kit_views::FileKitViews;
use platform::this_machine::SystemMachine;
use platform::{SystemClock, private_file, terminal};
use signing_adapter::AwsLcSigning;
use store::{OpenError, SqliteStore};
use zeroize::Zeroizing;

use super::recovery_kit::{
    KitOutput, KitOutputRefused, discard, kit_output, kit_text, owner, write_kit,
};
use super::{exposed, refused, runtime};
use crate::confirm::{Question, confirmed, confirmed_with};
use crate::output::{to_stderr, to_stdout};
use crate::{finish, say, text};

/// The most bytes a line of the seed may have: its 52 characters, the
/// hyphens of its 13 groups, and room for the spaces a paste brings.
const MAX_SEED_LINE_BYTES: usize = 256;

/// The most lines the seed is read over: one character a line, and blank
/// lines around them.
const MAX_SEED_LINES: usize = SEED_CHARACTERS + 12;

/// What the person read from the Recovery Kit and gave ahead, for a
/// recovery onto an empty data folder (decision 185): its recovery number
/// (`--number`), and its recovery key's fingerprint (`--fingerprint`). At a
/// terminal the command asks for the number and the confirmation instead.
#[derive(Debug, Default)]
pub(crate) struct KitGiven {
    pub number: Option<u32>,
    pub fingerprint: Option<String>,
}

/// `ladderback hub-recover [--out <path>] [--yes] [--number <n>]
/// [--fingerprint <fp>]`. `given` says whether anything was given after
/// the command, which is refused unread: a seed there would be kept by
/// `ps` and the shell's history. `yes` answers that the old hub is stopped
/// or gone, which the command asks on another machine than the data folder
/// records, and on every recovery from the kit (decisions 137 and 185); it
/// never confirms the kit's fingerprint.
pub(crate) fn hub_recover(
    out: Option<PathBuf>,
    yes: bool,
    kit: KitGiven,
    given: bool,
    plain: bool,
) -> ExitCode {
    // Core dumps and debugger attach are off before the seed is read
    // (decision 98).
    let localizer = crate::start_protected(plain, None, None);
    let ran = if given {
        say(&localizer, msg::CLI_HUB_RECOVER_SEED_GIVEN, &[]).map(|()| ExitCode::FAILURE)
    } else {
        run(&localizer, out, yes, kit)
    };
    finish(&localizer, ran)
}

fn run(
    localizer: &Localizer,
    out: Option<PathBuf>,
    yes: bool,
    kit: KitGiven,
) -> io::Result<ExitCode> {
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
    // A disk lost with no backup leaves no data folder: the recovery from
    // the kit makes one, as the daemon's first start would (decision 185).
    if let Err(error) = platform::dirs::create_private_dir(&data_dir) {
        return refused(localizer, &error.to_string());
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
    // A path that is taken is refused before the seed is asked for. The
    // file is made only once the seed is read, so a command stopped at the
    // prompt, by Ctrl-C or the end of standard input, leaves none behind,
    // and before anything changes, so a path taken meanwhile changes
    // nothing either.
    if let KitOutput::File(path) = &output
        && path.symlink_metadata().is_ok()
    {
        return file_exists(localizer, path);
    }
    let recovery = match runtime.block_on(recovery(&data_dir)) {
        Ok(recovery) => recovery,
        Err(error) => return super::log_refused(localizer, &data_dir.join(DATABASE_FILE), &error),
    };
    let asked = Asked {
        localizer,
        data_dir: &data_dir,
        output,
        user,
        read_seed: &read_seed,
    };
    asked.recover(&runtime, recovery, yes, kit)
}

/// Reads the seed: `None` when what was read is no seed. The command reads
/// it at a terminal or on standard input ([`read_seed`]).
type SeedReader<'a> = &'a dyn Fn(&Localizer) -> io::Result<Option<SigningSeed>>;

/// What every recovery the command runs shares: where it speaks, the data
/// folder, where the new kit goes, who runs it, and how the seed is read.
struct Asked<'a> {
    localizer: &'a Localizer,
    data_dir: &'a Path,
    output: KitOutput,
    user: OsUserName,
    read_seed: SeedReader<'a>,
}

impl Asked<'_> {
    /// Recovers by the stored key's path or the kit's, as what the data
    /// folder holds decides (decision 185, "What counts as empty").
    fn recover(
        self,
        runtime: &tokio::runtime::Runtime,
        recovery: HubRecovery,
        yes: bool,
        kit: KitGiven,
    ) -> io::Result<ExitCode> {
        match runtime.block_on(recovery.folder()) {
            Ok(Folder::Used) => self.with_stored_key(runtime, recovery, yes),
            Ok(folder) => self.with_kit(runtime, recovery, folder, yes, kit),
            Err(refusal) => recover_refused(self.localizer, self.data_dir, &refusal, false),
        }
    }

    /// The recovery of a hub whose data folder has been used: the seed is
    /// compared with the recovery key it keeps (decision 120).
    fn with_stored_key(
        self,
        runtime: &tokio::runtime::Runtime,
        recovery: HubRecovery,
        yes: bool,
    ) -> io::Result<ExitCode> {
        let localizer = self.localizer;
        // A used folder with no recovery key, as a paired machine's, has
        // nothing to compare the seed with: refused before it is read.
        match runtime.block_on(recovery.holds_recovery_key()) {
            Ok(true) => {}
            Ok(false) => {
                return recover_refused(
                    localizer,
                    self.data_dir,
                    &RecoverRefused::NoRecoveryKey,
                    false,
                );
            }
            Err(refusal) => return recover_refused(localizer, self.data_dir, &refusal, false),
        }
        // On another machine than the data folder records, the hub is in
        // recovery mode, and the recovery ends it only once the person says
        // the old hub is stopped or gone: asked before the seed is read, so a
        // "no" reads no seed and changes nothing. An identifier, this
        // machine's or the one recorded, that can't be read refuses before
        // the seed too (decision 137).
        let elsewhere = match recovery.elsewhere() {
            Ok(elsewhere) => elsewhere,
            Err(refusal) => return recover_refused(localizer, self.data_dir, &refusal, false),
        };
        let recovery = if elsewhere {
            if !confirmed(localizer, &OLD_HUB_GONE, terminal::stdin_is_terminal(), yes)? {
                return Ok(ExitCode::FAILURE);
            }
            recovery.old_hub_gone()
        } else {
            recovery
        };
        let seed = match read(localizer, self.data_dir, &recovery, self.read_seed)? {
            Ok(seed) => seed,
            Err(code) => return Ok(code),
        };
        let Some(file) = self.kit_file()? else {
            return Ok(ExitCode::FAILURE);
        };
        let recovered = runtime.block_on(recovery.recover(seed, self.user.clone()));
        self.show(recovered, file, elsewhere, false)
    }

    /// The recovery onto an empty data folder, or one that holds only a
    /// hub's unused keys, from the Recovery Kit: the person says the old
    /// hub is gone, gives the kit's number, and matches the seed's
    /// fingerprint with the kit's, each before anything changes (decision
    /// 185).
    fn with_kit(
        self,
        runtime: &tokio::runtime::Runtime,
        recovery: HubRecovery,
        folder: Folder,
        yes: bool,
        kit: KitGiven,
    ) -> io::Result<ExitCode> {
        let localizer = self.localizer;
        let folder_arg = [("path", text(self.data_dir.display()))];
        // This machine's identifier and the one the data folder records
        // are read before the seed, as on the stored key's path: one that
        // can't be read refuses with nothing read (decision 137).
        if let Err(refusal) = recovery.elsewhere() {
            return recover_refused(localizer, self.data_dir, &refusal, false);
        }
        // A fingerprint given ahead is read before the seed, so one of
        // another shape, a pasted seed among them, is refused at once.
        let typed = match kit.fingerprint.as_deref().map(TypedFingerprint::parse) {
            None => None,
            Some(Some(typed)) => Some(typed),
            Some(None) => {
                say(localizer, msg::CLI_HUB_RECOVER_NOT_A_FINGERPRINT, &[])?;
                return Ok(ExitCode::FAILURE);
            }
        };
        let at_terminal = terminal::stdin_is_terminal();
        if !confirmed_with(localizer, &KIT_OLD_HUB_GONE, &folder_arg, at_terminal, yes)? {
            return Ok(ExitCode::FAILURE);
        }
        let recovery = recovery.old_hub_gone();
        if matches!(folder, Folder::Unused { .. }) {
            say(localizer, msg::CLI_HUB_RECOVER_UNUSED_KEYS, &[])?;
        }
        let number = match kit.number {
            Some(number) => number,
            None if at_terminal => match ask_number(localizer)? {
                Some(number) => number,
                None => {
                    say(localizer, msg::CLI_HUB_RECOVER_NOT_A_NUMBER, &[])?;
                    return Ok(ExitCode::FAILURE);
                }
            },
            None => {
                say(localizer, msg::CLI_HUB_RECOVER_NUMBER_NO_TERMINAL, &[])?;
                return Ok(ExitCode::FAILURE);
            }
        };
        // A number with too little room above it is refused before the
        // seed is read.
        if let Err(refusal) = kit_recovery_number(number) {
            return recover_refused(localizer, self.data_dir, &refusal, false);
        }
        // `--yes` answers only whether the old hub is gone: the fingerprint
        // is matched at a terminal or given (decision 185, Q2 b).
        if typed.is_none() && !at_terminal {
            say(localizer, msg::CLI_HUB_RECOVER_FINGERPRINT_NO_TERMINAL, &[])?;
            return Ok(ExitCode::FAILURE);
        }
        let seed = match read(localizer, self.data_dir, &recovery, self.read_seed)? {
            Ok(seed) => seed,
            Err(code) => return Ok(code),
        };
        let fingerprint = match typed {
            Some(typed) => KitFingerprint::Typed(typed),
            None => {
                let shown = match recovery.fingerprint(&seed) {
                    Ok(shown) => shown,
                    Err(refusal) => {
                        return recover_refused(localizer, self.data_dir, &refusal, false);
                    }
                };
                if !kit_matches(localizer, &shown, number)? {
                    say(localizer, msg::CLI_HUB_RECOVER_KIT_DECLINED, &[])?;
                    return Ok(ExitCode::FAILURE);
                }
                KitFingerprint::Confirmed
            }
        };
        let Some(file) = self.kit_file()? else {
            return Ok(ExitCode::FAILURE);
        };
        let claim = KitClaim {
            number,
            fingerprint,
        };
        let recovered = runtime.block_on(recovery.recover_from_kit(seed, claim, self.user.clone()));
        self.show(recovered, file, false, true)
    }

    /// The new file the kit goes into, made once the seed is read; `None`
    /// once said why there is none. A terminal's output needs no file.
    fn kit_file(&self) -> io::Result<Option<Option<std::fs::File>>> {
        let KitOutput::File(path) = &self.output else {
            return Ok(Some(None));
        };
        match private_file::create_new(path) {
            Ok(file) => Ok(Some(Some(file))),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                file_exists(self.localizer, path).map(|_| None)
            }
            Err(error) => refused(self.localizer, &error.to_string()).map(|_| None),
        }
    }

    /// Shows the new kit of `recovered`, in `file` or on the terminal, and
    /// says what the recovery did; or says why it was refused, removing the
    /// kit's file. `elsewhere` when on another machine than the data folder
    /// recorded, `from_kit` when recovered from the Recovery Kit.
    fn show(
        self,
        recovered: Result<Recovered, RecoverRefused>,
        file: Option<std::fs::File>,
        elsewhere: bool,
        from_kit: bool,
    ) -> io::Result<ExitCode> {
        let localizer = self.localizer;
        let recovered = match recovered {
            Ok(recovered) => recovered,
            Err(refusal) => {
                if let KitOutput::File(path) = &self.output {
                    discard(path);
                }
                return recover_refused(localizer, self.data_dir, &refusal, elsewhere);
            }
        };
        let kit = recovered.kit;
        let shown = kit_text(localizer, &kit, &domain::TimeZone::system());
        match (self.output, file) {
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
        if from_kit {
            say(
                localizer,
                msg::CLI_HUB_RECOVER_FROM_KIT_DONE,
                &[("path", text(self.data_dir.display()))],
            )?;
        } else if !recovered.replaced_hub_key_known {
            say(localizer, msg::CLI_HUB_RECOVER_OLD_KEY_NOT_KEPT, &[])?;
        }
        // An identifier that couldn't be recorded leaves the hub in recovery
        // mode at its next start: the command failed at what it was run for.
        match recovered.machine {
            MachineRecorded::Already => Ok(ExitCode::SUCCESS),
            MachineRecorded::Recorded => {
                say(localizer, msg::CLI_HUB_RECOVER_MACHINE_RECORDED, &[])?;
                Ok(ExitCode::SUCCESS)
            }
            MachineRecorded::Failed(error) => {
                say(
                    localizer,
                    msg::CLI_HUB_RECOVER_MACHINE_NOT_RECORDED,
                    &[("detail", text(error.detail))],
                )?;
                Ok(ExitCode::FAILURE)
            }
        }
    }
}

/// The most bytes the recovery number's line may have: a `u32` is at most
/// 10 digits, and room is left for spaces around them.
const MAX_NUMBER_LINE_BYTES: u64 = 64;

/// Asks for the recovery number the Recovery Kit shows, at a terminal:
/// `None` when what was typed isn't one.
fn ask_number(localizer: &Localizer) -> io::Result<Option<u32>> {
    to_stderr(&format!(
        "{} ",
        localizer
            .message(msg::CLI_HUB_RECOVER_NUMBER_PROMPT, &[])
            .into_text()
    ))?;
    let mut line = String::new();
    io::stdin()
        .lock()
        .take(MAX_NUMBER_LINE_BYTES)
        .read_line(&mut line)?;
    Ok(line.trim().parse().ok())
}

/// Asks the person, at a terminal, whether the seed's recovery key's
/// fingerprint `shown` and the recovery number `number` both match their
/// Recovery Kit.
fn kit_matches(localizer: &Localizer, shown: &Fingerprint, number: u32) -> io::Result<bool> {
    let ask = localizer.message(
        msg::CLI_HUB_RECOVER_KIT_CONFIRM,
        &[
            ("fingerprint", text(shown)),
            ("number", MsgArg::Count(u64::from(number))),
        ],
    );
    to_stderr(&format!("{} ", ask.into_text()))?;
    let mut answer = String::new();
    io::stdin()
        .lock()
        .take(MAX_NUMBER_LINE_BYTES)
        .read_line(&mut answer)?;
    Ok(matches!(answer.trim(), "y" | "Y"))
}

/// Says the kit's file `path` is taken, and nothing was changed.
fn file_exists(localizer: &Localizer, path: &Path) -> io::Result<ExitCode> {
    say(
        localizer,
        msg::CLI_RECOVERY_KIT_FILE_EXISTS,
        &[("path", text(path.display()))],
    )?;
    Ok(ExitCode::FAILURE)
}

/// The recovery of the hub in `data_dir`, on this machine, which reads
/// its database, when there is one, opened to read alone under the data
/// folder's lock, to tell whether it was ever used (decision 185, "What
/// counts as empty").
async fn recovery(data_dir: &Path) -> Result<HubRecovery, OpenError> {
    let recovery = HubRecovery::new(
        Arc::new(FileIdentity::in_data_dir(data_dir)),
        Arc::new(AwsLcSigning),
        Arc::new(SystemClock),
        Arc::new(FileKitViews::in_data_dir(data_dir)),
        Arc::new(platform::random::OsRandom),
        Arc::new(SystemMachine::in_data_dir(data_dir)),
    );
    let database = data_dir.join(DATABASE_FILE);
    // Only a database that isn't there at all makes the folder one without
    // a registry: a link to none, or a file that can't be looked at, is
    // refused, never read as no registry.
    match database.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(recovery),
        Err(error) => {
            return Err(OpenError::Database {
                detail: error.to_string(),
            });
        }
        Ok(_) => {}
    }
    let store = SqliteStore::open_read_only(&database).await?;
    Ok(recovery.with_registry(Arc::new(store)))
}

/// Reads the seed and shows its recovery key's fingerprint, as `recovery`
/// makes it: the seed, or the status to end with once said why there is
/// none.
fn read(
    localizer: &Localizer,
    data_dir: &Path,
    recovery: &HubRecovery,
    read_seed: SeedReader<'_>,
) -> io::Result<Result<SigningSeed, ExitCode>> {
    let seed = match read_seed(localizer) {
        Ok(Some(seed)) => seed,
        Ok(None) => {
            say(localizer, msg::CLI_HUB_RECOVER_NOT_A_SEED, &[])?;
            return Ok(Err(ExitCode::FAILURE));
        }
        Err(error) => return refused(localizer, &error.to_string()).map(Err),
    };
    match recovery.fingerprint(&seed) {
        Ok(fingerprint) => say(
            localizer,
            msg::CLI_HUB_RECOVER_SEED_KEY,
            &[("fingerprint", text(fingerprint))],
        )?,
        Err(refusal) => return recover_refused(localizer, data_dir, &refusal, false).map(Err),
    }
    Ok(Ok(seed))
}

/// Says why the hub in `data_dir` wasn't recovered, or wasn't finished, on
/// another machine than the data folder records when `elsewhere`.
fn recover_refused(
    localizer: &Localizer,
    data_dir: &Path,
    refusal: &RecoverRefused,
    elsewhere: bool,
) -> io::Result<ExitCode> {
    let (id, args) = match refusal {
        // A used folder with no recovery key, as a paired machine's, is
        // one the kit can't recover onto either.
        RecoverRefused::NoRecoveryKey | RecoverRefused::FolderUsed => (
            msg::CLI_HUB_RECOVER_FOLDER_USED,
            vec![("path", text(data_dir.display()))],
        ),
        RecoverRefused::EarlierRecoveryFinished => (
            msg::CLI_HUB_RECOVER_EARLIER_RECOVERY_FINISHED,
            vec![("path", text(data_dir.display()))],
        ),
        RecoverRefused::WrongSeed { seed, kept } => (
            msg::CLI_HUB_RECOVER_WRONG_SEED,
            vec![("seed", text(seed)), ("kept", text(kept))],
        ),
        RecoverRefused::NumberExhausted => (msg::CLI_HUB_RECOVER_NUMBER_EXHAUSTED, Vec::new()),
        RecoverRefused::ClockBeforeEpoch => (msg::CLI_HUB_RECOVER_CLOCK, Vec::new()),
        RecoverRefused::FingerprintMismatch { seed } => (
            msg::CLI_HUB_RECOVER_FINGERPRINT_MISMATCH,
            vec![("seed", text(seed))],
        ),
        RecoverRefused::NumberTooHigh { most } => (
            msg::CLI_HUB_RECOVER_NUMBER_TOO_HIGH,
            vec![("most", MsgArg::Count(u64::from(*most)))],
        ),
        RecoverRefused::MachineUnread(error) => return machine_unread(localizer, error),
        // The question was answered before the seed was read, so this
        // is said only if the record changed meanwhile: nothing changed.
        RecoverRefused::OldHubNotGone => (msg::CLI_HUB_RECOVER_OLD_HUB_GONE_DECLINED, Vec::new()),
        RecoverRefused::Hub(HubPairingError::Identity(error)) => match exposed(error) {
            Some(args) => (msg::CLI_KEY_FILE_EXPOSED, args),
            None => return refused(localizer, &format!("{error:?}")),
        },
        RecoverRefused::Hub(error) => return refused(localizer, &format!("{error:?}")),
        RecoverRefused::KeptNotFinished(error) => (
            kept_not_finished(elsewhere),
            vec![("detail", text(format!("{error:?}")))],
        ),
    };
    say(localizer, id, &args)?;
    Ok(ExitCode::FAILURE)
}

/// What a recovery kept but not finished says. On another machine than the
/// data folder records, this machine isn't recorded, so finishing it
/// leaves the hub in recovery mode: the person runs `hub-recover` again
/// with the new kit's seed, which records it (decision 137).
fn kept_not_finished(elsewhere: bool) -> MessageId {
    if elsewhere {
        msg::CLI_HUB_RECOVER_KEPT_NOT_FINISHED_ELSEWHERE
    } else {
        msg::CLI_HUB_RECOVER_KEPT_NOT_FINISHED
    }
}

/// Says this machine's identifier couldn't be read, so nothing changed.
fn machine_unread(localizer: &Localizer, error: &MachineError) -> io::Result<ExitCode> {
    say(
        localizer,
        msg::CLI_HUB_RECOVER_MACHINE_UNREAD,
        &[("detail", text(&error.detail))],
    )?;
    Ok(ExitCode::FAILURE)
}

/// What `hub-recover` asks on another machine than the data folder
/// records, before it reads the seed (decision 137).
const OLD_HUB_GONE: Question = Question {
    ask: msg::CLI_HUB_RECOVER_OLD_HUB_GONE_CONFIRM,
    declined: msg::CLI_HUB_RECOVER_OLD_HUB_GONE_DECLINED,
    no_terminal: msg::CLI_HUB_RECOVER_OLD_HUB_GONE_NO_TERMINAL,
};

/// What `hub-recover` asks on every recovery from the Recovery Kit, before
/// it reads the seed: the data folder records no other machine to tell it
/// the old hub ran elsewhere (decision 185, Q4).
const KIT_OLD_HUB_GONE: Question = Question {
    ask: msg::CLI_HUB_RECOVER_KIT_OLD_HUB_GONE_CONFIRM,
    declined: msg::CLI_HUB_RECOVER_KIT_OLD_HUB_GONE_DECLINED,
    no_terminal: msg::CLI_HUB_RECOVER_KIT_OLD_HUB_GONE_NO_TERMINAL,
};

/// The seed, read at a prompt that doesn't show it or from standard input,
/// a line at a time until its 52 characters are in, an empty line ends it,
/// or standard input does: `None` when what was read is no seed. Each line
/// is wiped once read.
fn read_seed(localizer: &Localizer) -> io::Result<Option<SigningSeed>> {
    let at_terminal = terminal::stdin_is_terminal();
    // Echo is off before the prompt is shown, so nothing typed after it is
    // shown, nor discarded when the terminal's settings change. Standard
    // input's own buffer keeps what it read, unwiped, until the process
    // ends; no safe code reaches it, and core dumps and debugger attach are
    // off (decision 98).
    let mut input = terminal::SecretInput::stdin()?;
    if at_terminal {
        to_stderr(&format!(
            "{} ",
            localizer
                .message(msg::CLI_HUB_RECOVER_PROMPT, &[])
                .into_text()
        ))?;
    }
    // Each line and the line ending pushed after it: the text never grows
    // past this, so it is never moved, leaving a copy behind.
    let mut typed = Zeroizing::new(String::with_capacity(
        MAX_SEED_LINES * (MAX_SEED_LINE_BYTES + 1),
    ));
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

#[cfg(test)]
mod tests {
    use super::*;

    use std::cell::Cell;

    use app::fakes::{
        FakeClock, FakeSigning, FakeThisMachine, InMemoryIdentity, InMemoryKitViews, SeededRandom,
    };
    use app::ports::{Identity as _, Signing as _};
    use domain::fleet::{HubAddress, HubPin, TokenTls};

    /// A recovery kept but not finished on another machine than the data
    /// folder records tells the person to run `hub-recover` again with the
    /// new kit's seed, which ends recovery mode there; on its own machine,
    /// the hub's next start ends it (decision 137).
    #[test]
    fn a_recovery_cut_short_on_another_machine_says_to_run_it_again() {
        let localizer = Localizer::new(&[]);
        let elsewhere = localizer
            .message(kept_not_finished(true), &[("detail", text("disk full"))])
            .into_text();
        assert!(elsewhere.contains("ladderback recovery-kit"), "{elsewhere}");
        assert!(elsewhere.contains("ladderback hub-recover"), "{elsewhere}");
        let here = localizer
            .message(kept_not_finished(false), &[("detail", text("disk full"))])
            .into_text();
        assert!(!here.contains("ladderback hub-recover"), "{here}");
    }

    /// The recovery over `identity`, on `machine`.
    fn recovery_on(identity: InMemoryIdentity, machine: FakeThisMachine) -> HubRecovery {
        HubRecovery::new(
            Arc::new(identity),
            Arc::new(FakeSigning),
            Arc::new(FakeClock::new(
                domain::Timestamp::from_second(1_800_000_000).unwrap(),
            )),
            Arc::new(InMemoryKitViews::default()),
            Arc::new(SeededRandom::new(7)),
            Arc::new(machine),
        )
    }

    /// How many times `hub-recover` asked for the seed over `recovery`,
    /// run with `--yes`, `--number 2` and `fingerprint`, on a data folder
    /// it holds.
    fn seeds_read(recovery: HubRecovery, fingerprint: Option<&str>) -> usize {
        let localizer = Localizer::new(&[]);
        let folder = tempfile::tempdir().unwrap();
        let reads = Cell::new(0_usize);
        let reader = |_: &Localizer| {
            reads.set(reads.get() + 1);
            Ok(None)
        };
        let asked = Asked {
            localizer: &localizer,
            data_dir: folder.path(),
            output: KitOutput::Terminal,
            user: OsUserName::parse("nick").unwrap(),
            read_seed: &reader,
        };
        let runtime = runtime(&localizer).unwrap().unwrap();
        let kit = KitGiven {
            number: Some(2),
            fingerprint: fingerprint.map(str::to_owned),
        };
        let ended = asked.recover(&runtime, recovery, true, kit).unwrap();
        assert_eq!(ended, ExitCode::FAILURE);
        reads.get()
    }

    /// The fingerprint of a recovery key, as the Recovery Kit shows it.
    fn a_fingerprint() -> String {
        let key = FakeSigning
            .public_key(&SigningSeed::from_bytes([9; 32]))
            .unwrap();
        Fingerprint::of_key(&key).to_string()
    }

    /// On the kit's path, this machine's identifier is read before the
    /// seed, as on the stored key's: one that can't be read refuses with
    /// no seed asked for (decision 137).
    #[test]
    fn an_unread_identifier_refuses_the_kits_path_before_the_seed() {
        let recovery = recovery_on(InMemoryIdentity::default(), FakeThisMachine::new(None));
        assert_eq!(seeds_read(recovery, Some(&a_fingerprint())), 0);
    }

    /// A used data folder with no recovery key, as a paired machine's, has
    /// nothing to compare the seed with: it is refused before the seed is
    /// asked for (decision 185).
    #[test]
    fn a_used_folder_with_no_recovery_key_refuses_before_the_seed() {
        let identity = InMemoryIdentity::default();
        let key = |byte| {
            FakeSigning
                .public_key(&SigningSeed::from_bytes([byte; 32]))
                .unwrap()
        };
        let pin = HubPin::new(
            key(40),
            TokenTls::Ca,
            key(41),
            HubAddress::parse("https://hub.example:9898").unwrap(),
        );
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(identity.write_pin(&pin))
            .unwrap();
        let machine = FakeThisMachine::new(Some("here")).with_recorded("here");
        assert_eq!(seeds_read(recovery_on(identity, machine), None), 0);
    }

    /// `--fingerprint` is read before the seed: one that isn't a
    /// fingerprint's 20 characters, a pasted seed among them, is refused
    /// with no seed asked for, never as a mismatch once the seed was typed
    /// (decision 185).
    #[test]
    fn a_fingerprint_of_another_shape_refuses_before_the_seed() {
        let seed = SeedText::of(&SigningSeed::from_bytes([9; 32]));
        for given in ["", "7K3Q-M9XD", "not a fingerprint", seed.expose()] {
            let recovery = recovery_on(
                InMemoryIdentity::default(),
                FakeThisMachine::new(Some("here")),
            );
            assert_eq!(seeds_read(recovery, Some(given)), 0, "{given:?}");
        }
        let recovery = recovery_on(
            InMemoryIdentity::default(),
            FakeThisMachine::new(Some("here")),
        );
        assert_eq!(
            seeds_read(recovery, Some(&a_fingerprint())),
            1,
            "a fingerprint's shape goes on to the seed"
        );
    }

    /// Only a database that isn't there reads as no registry: a link to
    /// none is refused, never read as a folder that was never used
    /// (decision 185).
    #[cfg(unix)]
    #[test]
    fn a_dangling_database_link_is_refused() {
        let folder = tempfile::tempdir().unwrap();
        let localizer = Localizer::new(&[]);
        let runtime = runtime(&localizer).unwrap().unwrap();
        assert!(
            runtime.block_on(recovery(folder.path())).is_ok(),
            "no database"
        );
        std::os::unix::fs::symlink(
            folder.path().join("gone.db"),
            folder.path().join(DATABASE_FILE),
        )
        .unwrap();
        assert!(
            runtime.block_on(recovery(folder.path())).is_err(),
            "a link to no database"
        );
    }
}

//! `ladderback old-hub-gone` (technical design §7.3, I1; §16, decision
//! 213; #2078): the person says, at the machine's terminal and while its
//! daemon is stopped, that the hub it left is gone, which ends the hold
//! after leaving at once. The machine keeps their word, and its daemon
//! says so in its log at each start while it stands.

use std::io;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use api::MsgArg;
use app::pairing::{AgentPairing, HoldToEnd, OldHubGoneRefused, RunningHold};
use app::ports::IdentityError;
use domain::Timestamp;
use domain::execution::data_folder::DATABASE_FILE;
use domain::fleet::Fingerprint;
use domain::maintenance::{HoldAfterLeaving, HoldEnding, OldHubGone};
use l10n::{Localizer, MessageId, PosixEnv, msg};
use platform::data_dir_lock::{DataDirLock, LockError};
use platform::identity::FileIdentity;
use platform::random::OsRandom;
use platform::{SystemClock, dirs, terminal};
use signing_adapter::AwsLcSigning;
use store::SqliteStore;

use super::{identity_refused, log_refused, refused, runtime, said_refusal, written_at};
use crate::composition::upgrade;
use crate::confirm::{Question, confirmed};
use crate::{finish, say, text};

/// `ladderback old-hub-gone`: once the person confirms, ends the hold
/// after leaving and keeps that they said the hub it left is gone.
pub(crate) fn old_hub_gone(yes: bool) -> ExitCode {
    let localizer = Localizer::new(&PosixEnv::from_process().preferences());
    finish(&localizer, run(&localizer, yes))
}

fn run(localizer: &Localizer, yes: bool) -> io::Result<ExitCode> {
    let Some(data_dir) = dirs::data_dir() else {
        say(localizer, msg::CLI_NO_DATA_DIR, &[])?;
        return Ok(ExitCode::FAILURE);
    };
    let runtime = match runtime(localizer)? {
        Ok(runtime) => runtime,
        Err(code) => return Ok(code),
    };
    runtime.block_on(end_hold(localizer, &data_dir, yes))
}

/// What `old-hub-gone` asks before it changes anything.
const OLD_HUB_GONE: Question = Question {
    ask: msg::CLI_OLD_HUB_GONE_CONFIRM,
    declined: msg::CLI_OLD_HUB_GONE_DECLINED,
    no_terminal: msg::CLI_OLD_HUB_GONE_NO_TERMINAL,
};

/// What `old-hub-gone` asks before it ends a hold naming no hub: the
/// person vouches for every hub left since it began (#2078).
const OLD_HUBS_GONE: Question = Question {
    ask: msg::CLI_OLD_HUB_GONE_CONFIRM_UNNAMED,
    ..OLD_HUB_GONE
};

/// What `old-hub-gone` asks before it ends a hold it can't read: the hold,
/// named or not, may cover several hubs, and when it began is unknown, so
/// the person vouches for every hub the machine left (#2078, decision 217).
const OLD_HUBS_GONE_UNREADABLE: Question = Question {
    ask: msg::CLI_OLD_HUB_GONE_CONFIRM_UNREADABLE,
    ..OLD_HUB_GONE
};

/// The question for the hold to end: consent covering every hub it may
/// protect.
fn question(ending: &HoldEnding) -> &'static Question {
    match ending {
        HoldEnding::Kept(HoldAfterLeaving { hub: Some(_), .. }) => &OLD_HUB_GONE,
        // It may cover more than one hub: the person vouches for every hub
        // left since it began (#2078).
        HoldEnding::Kept(HoldAfterLeaving { hub: None, .. }) => &OLD_HUBS_GONE,
        HoldEnding::Unreadable => &OLD_HUBS_GONE_UNREADABLE,
    }
}

async fn end_hold(localizer: &Localizer, data_dir: &Path, yes: bool) -> io::Result<ExitCode> {
    // The daemon holds off maintenance under the hold: it stops first, and
    // the lock keeps it, `unpair` and another `old-hub-gone` out meanwhile.
    let lock = match DataDirLock::acquire(data_dir) {
        Ok(lock) => lock,
        Err(LockError::InUse { .. }) => {
            say(
                localizer,
                msg::CLI_OLD_HUB_GONE_DAEMON_RUNNING,
                &[("path", text(data_dir.display()))],
            )?;
            return Ok(ExitCode::FAILURE);
        }
        Err(LockError::Unavailable { detail }) => return refused(localizer, &detail),
    };
    match upgrade::under(&lock, data_dir).await {
        Ok(copy) => upgrade::tell(localizer, copy.as_ref())?,
        Err(refusal) => return said_refusal(localizer, &refusal),
    }
    let store = match SqliteStore::open(&data_dir.join(DATABASE_FILE)).await {
        Ok(store) => Arc::new(store),
        Err(error) => return log_refused(localizer, &data_dir.join(DATABASE_FILE), &error),
    };
    let pairing = AgentPairing::new(
        Arc::new(FileIdentity::in_data_dir(data_dir)),
        Arc::new(AwsLcSigning),
        Arc::new(OsRandom),
        Arc::<SqliteStore>::clone(&store),
        Arc::<SqliteStore>::clone(&store),
        Arc::new(SystemClock),
        Arc::<SqliteStore>::clone(&store),
    );
    let code = ask_and_end(localizer, &pairing, yes).await;
    store.close().await;
    code
}

/// Says the hold found, asks, and ends it, all under the connection
/// attempt's lock the running hold carries.
async fn ask_and_end(
    localizer: &Localizer,
    pairing: &AgentPairing,
    yes: bool,
) -> io::Result<ExitCode> {
    let zone = domain::TimeZone::system();
    let found = match pairing.hold_to_end().await {
        Ok(found) => found,
        Err(refusal) => return say_refused(localizer, &refusal),
    };
    let running = match running_or_told(found, &zone) {
        Ok(running) => running,
        Err(told) => return say_told(localizer, &told),
    };
    match running.ending() {
        HoldEnding::Kept(hold) => {
            let (until, offset) = written_at(hold.until, &zone);
            match hold.hub {
                Some(hub) => {
                    say(
                        localizer,
                        msg::CLI_OLD_HUB_GONE_HELD,
                        &[
                            ("fingerprint", text(Fingerprint::of_key(&hub))),
                            ("until", until),
                            ("offset", offset),
                        ],
                    )?;
                }
                None => {
                    let (left, left_offset) = written_at(hold.left_at, &zone);
                    say(
                        localizer,
                        msg::CLI_OLD_HUB_GONE_HELD_UNNAMED,
                        &[
                            ("left", left),
                            ("left_offset", left_offset),
                            ("until", until),
                            ("offset", offset),
                        ],
                    )?;
                }
            }
        }
        HoldEnding::Unreadable => say(localizer, msg::CLI_OLD_HUB_GONE_HOLD_UNREADABLE, &[])?,
    }
    if !confirmed(
        localizer,
        question(running.ending()),
        terminal::stdin_is_terminal(),
        yes,
    )? {
        return Ok(ExitCode::FAILURE);
    }
    match pairing.end_hold(running).await {
        Ok(statement) => {
            say_done(localizer, &statement, &zone)?;
            Ok(ExitCode::SUCCESS)
        }
        Err(refusal) => say_refused(localizer, &refusal),
    }
}

/// Says the hold ended, naming the hub and when it would have run out
/// where the statement knows them.
fn say_done(
    localizer: &Localizer,
    statement: &OldHubGone,
    zone: &domain::TimeZone,
) -> io::Result<()> {
    match (statement.hub, statement.hold_until) {
        (Some(hub), Some(until)) => {
            let (until, offset) = written_at(until, zone);
            say(
                localizer,
                msg::CLI_OLD_HUB_GONE_DONE,
                &[
                    ("fingerprint", text(Fingerprint::of_key(&hub))),
                    ("until", until),
                    ("offset", offset),
                ],
            )
        }
        (_, Some(until)) => {
            let (until, offset) = written_at(until, zone);
            say(
                localizer,
                msg::CLI_OLD_HUB_GONE_DONE_UNNAMED,
                &[("until", until), ("offset", offset)],
            )
        }
        (_, None) => say(localizer, msg::CLI_OLD_HUB_GONE_DONE_HOLD_UNREADABLE, &[]),
    }
}

/// Says why nothing was ended.
fn say_refused(localizer: &Localizer, refusal: &OldHubGoneRefused) -> io::Result<ExitCode> {
    match saying(refusal, &domain::TimeZone::system()) {
        Saying::Told(told) => say_told(localizer, &told),
        Saying::Identity(error) => identity_refused(localizer, error),
        Saying::Generic => refused(localizer, &format!("{refusal:?}")),
    }
}

/// What the terminal says, and the status the command ends with.
#[derive(Debug, PartialEq)]
struct Told {
    id: MessageId,
    args: Vec<(&'static str, MsgArg)>,
    code: ExitCode,
}

fn say_told(localizer: &Localizer, told: &Told) -> io::Result<ExitCode> {
    say(localizer, told.id, &told.args)?;
    Ok(told.code)
}

/// How a refusal is said: in this command's own words, as every command
/// says a key file it can't use, or, for a hold that changed or ran out
/// meanwhile or a store that failed, as the generic refusal with its
/// detail.
#[derive(Debug, PartialEq)]
enum Saying<'a> {
    Told(Told),
    Identity(&'a IdentityError),
    Generic,
}

fn saying<'a>(refusal: &'a OldHubGoneRefused, zone: &domain::TimeZone) -> Saying<'a> {
    let told = |id, args, code| Saying::Told(Told { id, args, code });
    match refusal {
        OldHubGoneRefused::Identity(error)
        | OldHubGoneRefused::PinUnreadable(error @ IdentityError::Exposed { .. }) => {
            Saying::Identity(error)
        }
        OldHubGoneRefused::StillPaired { hub } => told(
            msg::CLI_OLD_HUB_GONE_STILL_PAIRED,
            vec![("fingerprint", text(Fingerprint::of_key(hub)))],
            ExitCode::FAILURE,
        ),
        OldHubGoneRefused::PairedHoldUnreadable { hub } => told(
            msg::CLI_OLD_HUB_GONE_HOLD_UNREADABLE_PAIRED,
            vec![("fingerprint", text(Fingerprint::of_key(hub)))],
            ExitCode::FAILURE,
        ),
        OldHubGoneRefused::PinUnreadable(_) => told(
            msg::CLI_OLD_HUB_GONE_PIN_UNREADABLE,
            Vec::new(),
            ExitCode::FAILURE,
        ),
        OldHubGoneRefused::StatementUnreadable(_) => told(
            msg::CLI_OLD_HUB_GONE_UNREADABLE,
            Vec::new(),
            ExitCode::FAILURE,
        ),
        OldHubGoneRefused::RanOut { until } => Saying::Told(ran_out(*until, zone)),
        OldHubGoneRefused::NotKept | OldHubGoneRefused::Store(_) => Saying::Generic,
    }
}

/// A hold that ran out at `until` has nothing left to end: not a failure.
fn ran_out(until: Timestamp, zone: &domain::TimeZone) -> Told {
    let (until, offset) = written_at(until, zone);
    Told {
        id: msg::CLI_OLD_HUB_GONE_RAN_OUT,
        args: vec![("until", until), ("offset", offset)],
        code: ExitCode::SUCCESS,
    }
}

/// The hold `found` to ask about, or what the terminal says instead: there
/// is none, it ran out, or the person already said the hub is gone.
fn running_or_told(found: HoldToEnd, zone: &domain::TimeZone) -> Result<RunningHold, Told> {
    match found {
        HoldToEnd::Running(running) => Ok(running),
        HoldToEnd::NotHeld => Err(Told {
            id: msg::CLI_OLD_HUB_GONE_NOT_HELD,
            args: Vec::new(),
            code: ExitCode::SUCCESS,
        }),
        HoldToEnd::RanOut { until } => Err(ran_out(until, zone)),
        HoldToEnd::Already(statement) => {
            let (stated, offset) = written_at(statement.stated_at, zone);
            Err(Told {
                id: msg::CLI_OLD_HUB_GONE_ALREADY,
                args: vec![("stated", stated), ("offset", offset)],
                code: ExitCode::SUCCESS,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use domain::fleet::{KEY_BYTES, KeyFile, PublicKey};

    fn utc() -> domain::TimeZone {
        domain::TimeZone::UTC
    }

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_millisecond(ms).expect("a time")
    }

    /// Each finding that ends nothing says why, and only a hold to ask
    /// about goes on; none of them is a failure.
    /// Ending a hold ends it for every hub it covers, so the person
    /// vouches for each: one named hub, every hub left since an unnamed
    /// hold began, and every hub left at all when the hold can't be read.
    #[test]
    fn the_question_covers_every_hub_the_hold_may_protect() {
        let hub = PublicKey::from_bytes([0x11; KEY_BYTES]).expect("a key");
        let hold = |hub| {
            HoldEnding::Kept(domain::maintenance::HoldAfterLeaving {
                left_at: at(1_700_000_000_000),
                until: at(1_800_000_000_000),
                hub,
            })
        };
        let cases = [
            (hold(Some(hub)), msg::CLI_OLD_HUB_GONE_CONFIRM),
            (hold(None), msg::CLI_OLD_HUB_GONE_CONFIRM_UNNAMED),
            (
                HoldEnding::Unreadable,
                msg::CLI_OLD_HUB_GONE_CONFIRM_UNREADABLE,
            ),
        ];
        for (ending, ask) in cases {
            assert_eq!(question(&ending).ask, ask, "{ending:?}");
        }
    }

    #[test]
    fn a_hold_not_to_end_is_said_and_ends_well() {
        let zone = utc();
        let until = at(1_800_000_000_123);
        let stated = at(1_700_000_000_456);
        let cases = [
            (
                HoldToEnd::NotHeld,
                msg::CLI_OLD_HUB_GONE_NOT_HELD,
                Vec::new(),
            ),
            (
                HoldToEnd::RanOut { until },
                msg::CLI_OLD_HUB_GONE_RAN_OUT,
                vec![
                    ("until", written_at(until, &zone).0),
                    ("offset", written_at(until, &zone).1),
                ],
            ),
            (
                HoldToEnd::Already(OldHubGone {
                    hub: None,
                    stated_at: stated,
                    hold_until: None,
                }),
                msg::CLI_OLD_HUB_GONE_ALREADY,
                vec![
                    ("stated", written_at(stated, &zone).0),
                    ("offset", written_at(stated, &zone).1),
                ],
            ),
        ];
        for (found, id, args) in cases {
            assert_eq!(
                running_or_told(found, &zone).err(),
                Some(Told {
                    id,
                    args,
                    code: ExitCode::SUCCESS
                })
            );
        }
    }

    /// A pin of a hub the hold covers, a pin that can't be read, a hold
    /// that ran out while the person was asked: each in its own words. Only
    /// the last ends well; a key file others can read is said as every
    /// command says it, and a changed hold or a failed store as the
    /// generic refusal.
    #[test]
    fn a_refusal_is_said_in_its_own_words() {
        let zone = utc();
        let hub = PublicKey::from_bytes([0x11; KEY_BYTES]).expect("a key");
        let fingerprint = || vec![("fingerprint", text(Fingerprint::of_key(&hub)))];
        let until = at(1_800_000_000_123);
        let damaged = || app::ports::StoreError::Corrupt {
            detail: "a row".to_owned(),
        };
        let told = |id, args, code| Saying::Told(Told { id, args, code });
        let cases = [
            (
                OldHubGoneRefused::StillPaired { hub },
                told(
                    msg::CLI_OLD_HUB_GONE_STILL_PAIRED,
                    fingerprint(),
                    ExitCode::FAILURE,
                ),
            ),
            (
                OldHubGoneRefused::PairedHoldUnreadable { hub },
                told(
                    msg::CLI_OLD_HUB_GONE_HOLD_UNREADABLE_PAIRED,
                    fingerprint(),
                    ExitCode::FAILURE,
                ),
            ),
            (
                OldHubGoneRefused::PinUnreadable(IdentityError::Damaged {
                    file: KeyFile::HubPin,
                }),
                told(
                    msg::CLI_OLD_HUB_GONE_PIN_UNREADABLE,
                    Vec::new(),
                    ExitCode::FAILURE,
                ),
            ),
            (
                OldHubGoneRefused::StatementUnreadable(damaged()),
                told(
                    msg::CLI_OLD_HUB_GONE_UNREADABLE,
                    Vec::new(),
                    ExitCode::FAILURE,
                ),
            ),
            (
                OldHubGoneRefused::RanOut { until },
                Saying::Told(ran_out(until, &zone)),
            ),
            (OldHubGoneRefused::NotKept, Saying::Generic),
            (OldHubGoneRefused::Store(damaged()), Saying::Generic),
        ];
        for (refusal, said) in &cases {
            assert_eq!(&saying(refusal, &zone), said, "{refusal:?}");
        }
        let exposed = IdentityError::Exposed {
            file: KeyFile::HubPin,
            mode: 0o644,
        };
        for refusal in [
            OldHubGoneRefused::PinUnreadable(exposed.clone()),
            OldHubGoneRefused::Identity(exposed.clone()),
        ] {
            assert_eq!(saying(&refusal, &zone), Saying::Identity(&exposed));
        }
    }
}

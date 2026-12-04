//! The Recovery Kit's pages, decided on the host (§16, decisions 120, "The
//! recovery key", and 121, "The Recovery Kit"): what the kit's page says
//! before it asks for a password, the seed's groups it shows, the kit's
//! date in the viewer's offset, what the confirmation's page shows and
//! when it asks for a group, which field a refusal belongs to, which read
//! of how the kit stands the page keeps and what a confirmation changes of
//! it, where the banner shows and what it says while the kit waits, and
//! what Settings says of the kit and its last view. `recovery_kit_page.rs`
//! is their DOM glue. Nothing here holds the seed but [`seed_groups`]'s
//! check of it (I4).

use api::{ErrorCode, KitShownDto, KitWayDto, MsgArg, RecoveryKitStateDto};
use l10n::{MessageId, msg};

use crate::repositories::Sentence;

/// The kit's page.
pub(crate) const KIT_PATH: &str = "/recovery-kit";

/// The kit's confirmation, a page of its own.
pub(crate) const CONFIRM_PATH: &str = "/recovery-kit/confirm";

/// The number of groups of the seed.
pub(crate) const GROUPS: usize = 13;

/// Crockford's base32, as the seed is written.
const CROCKFORD: &str = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// What the kit's page shows before any kit: the step-up that opens it,
/// the sentence that says only the command shows it, or that it was
/// confirmed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KitPage {
    /// The admin password, which opens the kit.
    Asks,
    /// Only `ladderback recovery-kit` shows it, for the reason the
    /// sentence says; the page asks for no password.
    CommandOnly(MessageId),
    /// The hub no longer holds the seed.
    Confirmed,
}

/// What the kit's page shows where the kit is `shown`.
pub(crate) fn kit_page(shown: KitShownDto) -> KitPage {
    match shown {
        KitShownDto::Here => KitPage::Asks,
        KitShownDto::SignInOff => KitPage::CommandOnly(msg::UI_RECOVERY_KIT_SIGN_IN_OFF),
        KitShownDto::Connection => KitPage::CommandOnly(msg::UI_RECOVERY_KIT_CONNECTION),
        KitShownDto::Lapsed => KitPage::CommandOnly(msg::UI_RECOVERY_KIT_LAPSED),
        KitShownDto::Confirmed => KitPage::Confirmed,
    }
}

/// The seed's groups as the hub sent them, when they are 13 of four
/// Crockford characters; otherwise none, and the page shows no seed.
pub(crate) fn seed_groups(seed: &[String]) -> Option<&[String]> {
    let fits = seed.len() == GROUPS
        && seed.iter().all(|group| {
            group.len() == 4 && group.chars().all(|character| CROCKFORD.contains(character))
        });
    fits.then_some(seed)
}

/// The day the kit was made, `made_at` (RFC 3339) read in the viewer's
/// `offset`, as `2026-11-18`; none when it can't be read.
pub(crate) fn made_on(made_at: &str, offset: jiff::tz::Offset) -> Option<String> {
    let at = made_at.parse::<jiff::Timestamp>().ok()?;
    Some(at.to_zoned(offset.to_time_zone()).date().to_string())
}

/// What a page of the kit does with a refusal of the hub.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KitRefusal {
    /// The password was wrong: said as the password field's error.
    Password(MessageId),
    /// The group typed wasn't the one asked for: said as the group field's.
    Group(MessageId),
    /// The hub no longer waits for the group asked for: said on the page,
    /// and a new group is asked for.
    NewGroup,
    /// The page may no longer show or confirm the kit: how the kit stands
    /// is read again, and the page says what it says then.
    Reread,
    /// The kit was confirmed meanwhile.
    Confirmed,
    /// The kit's Download came past the 10 minutes its password covers:
    /// the kit goes, the password is asked for again and the refusal said.
    Reopen,
    /// Any other refusal, said on the page.
    Said,
}

/// What the kit's page does with its kit refused with `code`.
pub(crate) fn open_refusal(code: ErrorCode) -> KitRefusal {
    match code {
        ErrorCode::StepUpFailed => KitRefusal::Password(msg::UI_RECOVERY_KIT_STEP_UP_FAILED),
        ErrorCode::KitCommandOnly => KitRefusal::Reread,
        ErrorCode::RecoveryKitConfirmed => KitRefusal::Confirmed,
        _ => KitRefusal::Said,
    }
}

/// What the confirmation does with the hub's refusal `code`, of its group
/// or of the kit's confirmation.
pub(crate) fn confirm_refusal(code: ErrorCode) -> KitRefusal {
    match code {
        ErrorCode::StepUpFailed => {
            KitRefusal::Password(msg::UI_RECOVERY_KIT_CONFIRM_STEP_UP_FAILED)
        }
        ErrorCode::RecoveryKitGroupWrong => KitRefusal::Group(msg::ERROR_RECOVERY_KIT_GROUP_WRONG),
        ErrorCode::RecoveryKitGroupLapsed => KitRefusal::NewGroup,
        ErrorCode::KitCommandOnly => KitRefusal::Reread,
        ErrorCode::RecoveryKitConfirmed => KitRefusal::Confirmed,
        _ => KitRefusal::Said,
    }
}

/// What the kit's page does with its Download refused with `code`: past
/// the 10 minutes its password covers, the kit goes and the password is
/// asked for again, with the refusal said.
pub(crate) fn download_refusal(code: ErrorCode) -> KitRefusal {
    match code {
        ErrorCode::RecoveryKitNotOpen => KitRefusal::Reopen,
        ErrorCode::KitCommandOnly => KitRefusal::Reread,
        ErrorCode::RecoveryKitConfirmed => KitRefusal::Confirmed,
        _ => KitRefusal::Said,
    }
}

/// What the kit's page does once the hub recorded its Download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DownloadRecorded {
    /// The page still holds the kit: it saves the file.
    Save,
    /// The kit went while the hub recorded the Download, as the session
    /// ended or the kit was dropped: there is no sheet left to save from
    /// or to say anything under.
    Gone,
}

/// What the kit's page does once the hub recorded its Download, as it
/// `holds_kit` and its session `ended` or not.
pub(crate) fn download_recorded(holds_kit: bool, ended: bool) -> DownloadRecorded {
    if holds_kit && !ended {
        DownloadRecorded::Save
    } else {
        DownloadRecorded::Gone
    }
}

/// How the kit stands as the page knows it: not read yet, or on a daemon
/// that isn't a hub; a read that failed, said with a way to read again;
/// or what the hub said.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum KitRead {
    Unread,
    Failed(Sentence),
    Read(RecoveryKitStateDto),
}

impl KitRead {
    /// What the hub said, once it did.
    pub(crate) fn state(&self) -> Option<&RecoveryKitStateDto> {
        match self {
            Self::Read(state) => Some(state),
            Self::Unread | Self::Failed(_) => None,
        }
    }

    /// What the page knows once `answer` came: a failed read leaves what
    /// the hub said before as it was, so a page that shows the kit, the
    /// banner or Settings' line keeps it.
    pub(crate) fn answered(self, answer: Self) -> Self {
        match (self, answer) {
            (Self::Read(state), Self::Failed(_)) => Self::Read(state),
            (_, answer) => answer,
        }
    }
}

/// The order of the page's reads of how the kit stands, against what the
/// page changed itself: an answer stands only when its read was sent after
/// the page's last change and after the read whose answer stands, so a
/// read sent before a confirmation never brings the banner back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReadOrder {
    sent: u64,
    changed: u64,
    taken: u64,
}

impl ReadOrder {
    /// A read is sent: its number.
    pub(crate) fn send(&mut self) -> u64 {
        self.sent += 1;
        self.sent
    }

    /// The page changed how the kit stands: every read on its way is older.
    pub(crate) fn change(&mut self) {
        self.changed = self.sent;
    }

    /// Whether the answer to the read `read` stands, which it then does.
    pub(crate) fn take(&mut self, read: u64) -> bool {
        let stands = read > self.changed && read > self.taken;
        if stands {
            self.taken = read;
        }
        stands
    }
}

/// `state` once the page confirmed the kit: the hub no longer holds the
/// seed, so nothing waits and nothing is left to confirm.
pub(crate) fn confirmed(state: &mut RecoveryKitStateDto) {
    state.shown = KitShownDto::Confirmed;
    state.confirms = false;
}

/// What the confirmation's page shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfirmPage {
    /// The kit was confirmed: nothing is left to confirm.
    Confirmed,
    /// Only `ladderback recovery-kit --confirm` confirms it now, as the
    /// hub's refusal says.
    CommandOnly,
    /// The group asked for and the password.
    Form,
}

/// What the confirmation's page shows where the kit stands so.
pub(crate) fn confirm_page(state: &RecoveryKitStateDto) -> ConfirmPage {
    if !waits(state) {
        ConfirmPage::Confirmed
    } else if state.confirms {
        ConfirmPage::Form
    } else {
        ConfirmPage::CommandOnly
    }
}

/// Whether the confirmation asks the hub for a group now: once its page
/// shows the form, and only once, `asked` saying whether it did.
pub(crate) fn asks_group(state: Option<&RecoveryKitStateDto>, asked: bool) -> bool {
    !asked && state.is_some_and(|state| confirm_page(state) == ConfirmPage::Form)
}

/// The errors of the confirmation's two fields after a refusal: a wrong
/// group is the group field's alone, a wrong password the password's
/// alone, and any other refusal leaves both clear.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FieldErrors {
    pub(crate) group: Option<MessageId>,
    pub(crate) password: Option<MessageId>,
}

/// The fields' errors after the confirmation was refused so.
pub(crate) fn field_errors(refusal: KitRefusal) -> FieldErrors {
    match refusal {
        KitRefusal::Group(id) => FieldErrors {
            group: Some(id),
            password: None,
        },
        KitRefusal::Password(id) => FieldErrors {
            group: None,
            password: Some(id),
        },
        _ => FieldErrors::default(),
    }
}

/// Whether the kit waits to be confirmed: the hub still holds its seed.
pub(crate) fn waits(state: &RecoveryKitStateDto) -> bool {
    state.shown != KitShownDto::Confirmed
}

/// Whether the page at `path` shows the banner that says the kit waits:
/// on every page while it does, but the kit's own two.
pub(crate) fn banner_shown(state: Option<&RecoveryKitStateDto>, path: &str) -> bool {
    let kit_page = [KIT_PATH, CONFIRM_PATH].contains(&path.trim_end_matches('/'));
    !kit_page && state.is_some_and(waits)
}

/// What the banner says while the kit waits, and its link's words and
/// page: the kit's page in its 7 days, and after them, when only the
/// command shows the kit, the confirmation (decision 121).
pub(crate) fn banner_words(state: &RecoveryKitStateDto) -> (MessageId, MessageId, &'static str) {
    if state.shown == KitShownDto::Lapsed {
        (
            msg::UI_RECOVERY_KIT_BANNER_LAPSED,
            msg::UI_RECOVERY_KIT_CONFIRM,
            CONFIRM_PATH,
        )
    } else {
        (
            msg::UI_RECOVERY_KIT_BANNER,
            msg::UI_RECOVERY_KIT_BANNER_LINK,
            KIT_PATH,
        )
    }
}

/// What Settings says of how the kit stands: after the 7 days, that only
/// the command shows it.
pub(crate) fn status_words(state: &RecoveryKitStateDto) -> MessageId {
    match state.shown {
        KitShownDto::Confirmed => msg::UI_RECOVERY_KIT_STATUS_CONFIRMED,
        KitShownDto::Lapsed => msg::UI_RECOVERY_KIT_STATUS_LAPSED,
        _ => msg::UI_RECOVERY_KIT_STATUS_WAITING,
    }
}

/// What Settings says of the kit's last view: how, by whom, from where and
/// `when` it was, which reads the view's time; none before the first, and
/// to move the file of views aside when it is damaged.
pub(crate) fn last_view_words(
    state: &RecoveryKitStateDto,
    when: impl FnOnce(&str) -> String,
) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    if state.views_damaged {
        return (msg::UI_RECOVERY_KIT_VIEWS_DAMAGED, Vec::new());
    }
    let Some(view) = state.last_view.as_ref() else {
        return (msg::UI_RECOVERY_KIT_NEVER_VIEWED, Vec::new());
    };
    let when = ("when", MsgArg::Text(when(&view.at)));
    let peer = ("peer", MsgArg::Text(view.peer.clone().unwrap_or_default()));
    match view.way {
        KitWayDto::Page => (msg::UI_RECOVERY_KIT_VIEWED_PAGE, vec![peer, when]),
        KitWayDto::Download => (msg::UI_RECOVERY_KIT_VIEWED_DOWNLOAD, vec![peer, when]),
        KitWayDto::Command => (
            msg::UI_RECOVERY_KIT_VIEWED_COMMAND,
            vec![
                ("user", MsgArg::Text(view.user.clone().unwrap_or_default())),
                when,
            ],
        ),
    }
}

#[cfg(test)]
mod tests;

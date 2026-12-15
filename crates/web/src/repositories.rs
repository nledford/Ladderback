//! The decisions behind the Repositories page (technical design §4.4): what a
//! form is missing, the request each button sends, which field a refusal
//! belongs to, what a password source reads as, and what an answer means for
//! the form and the list. Host-tested here; the DOM glue that holds the
//! signals and sends the requests is `repositories_page.rs` and `ws.rs`.

use std::collections::BTreeMap;

use api::{
    ConnectRepositoryDto, ErrorCode, IanaZone, InitRepositoryDto, LocationAlternativeDto,
    LocationDto, LocationOptionDto, LocationTriedDto, LocationsTestDto, MaintenanceStandingDto,
    MsgArg, PasswordDto, PasswordSourceDto, PauseReasonDto, RepositoryIdDto, RepositoryInitDto,
    RepositoryMaintenanceDto, RepositorySettingsDto, TestRepositoryDto, WarningDto,
};
use l10n::{Localizer, MessageId, msg};

use crate::components::SummaryItem;
use crate::components::alert::rules::AlertTone;
use crate::ws::Phase;

/// A field of the form, in the order the page shows them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Field {
    Name,
    Location,
    HotStorage,
    Password,
}

impl Field {
    /// The `id` of the field's input, which an error summary's link points at.
    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Name => "repository-name",
            Self::Location => "repository-location",
            Self::HotStorage => "repository-hot-storage",
            Self::Password => "repository-password",
        }
    }

    /// The message that says the field is empty, for a field a form can leave
    /// empty and still be refused: hot storage is optional.
    pub(crate) fn required(self) -> Option<MessageId> {
        match self {
            Self::Name => Some(msg::UI_REPOSITORIES_NAME_REQUIRED),
            Self::Location => Some(msg::UI_REPOSITORIES_LOCATION_REQUIRED),
            Self::HotStorage => None,
            Self::Password => Some(msg::UI_REPOSITORIES_PASSWORD_REQUIRED),
        }
    }
}

/// What a button asks the daemon to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    /// Open the repository and save nothing.
    Test,
    /// Open the repository and save it under the name.
    Connect,
    /// Create the repository where there is none, saving it when it has a name.
    Create,
}

impl Action {
    /// The route the action posts to, from the API's root.
    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Test => "/api/v1/repositories/_test",
            Self::Connect => "/api/v1/repositories",
            Self::Create => "/api/v1/repositories/_init",
        }
    }
}

/// What a person has typed and chosen. It has no `Debug`, so nothing can
/// print the password it holds (I4).
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Form {
    pub(crate) name: String,
    pub(crate) location: String,
    pub(crate) hot_storage: String,
    pub(crate) password: String,
    /// Whether a connected repository is to be maintained by this agent.
    /// Off unless the person turns it on: only one place may maintain a
    /// repository, and another may already do it (I1).
    pub(crate) maintain_here: bool,
    /// Whether a typed password is to be kept in the system keyring rather
    /// than in the configuration file. The configuration file unless the
    /// person chooses the keyring (§4.4).
    pub(crate) keep_in_keyring: bool,
}

impl Form {
    /// The fields the action needs and the form leaves empty, in the order the
    /// page shows them. Spaces around a name or a location are not part of it,
    /// so a field of only spaces is empty; a password is taken as typed.
    pub(crate) fn missing(&self, action: Action) -> Vec<Field> {
        let wanted = [
            (
                Field::Name,
                action == Action::Connect && self.name.trim().is_empty(),
            ),
            (Field::Location, self.location.trim().is_empty()),
            (Field::Password, self.password.is_empty()),
        ];
        wanted
            .into_iter()
            .filter_map(|(field, missing)| missing.then_some(field))
            .collect()
    }

    /// The name the repository is to be saved under: what was typed, without
    /// the spaces around it.
    pub(crate) fn alias(&self) -> &str {
        self.name.trim()
    }

    /// The settings the form describes: the password is the one typed, and
    /// hot storage is left out when it is empty.
    pub(crate) fn settings(&self) -> RepositorySettingsDto {
        RepositorySettingsDto {
            repository: self.location.trim().to_owned(),
            repo_hot: Some(self.hot_storage.trim())
                .filter(|hot| !hot.is_empty())
                .map(str::to_owned),
            password: PasswordDto::Inline {
                value: self.password.clone(),
            },
            options: BTreeMap::new(),
            options_hot: BTreeMap::new(),
            options_cold: BTreeMap::new(),
        }
    }

    /// The body of `Action::Test`.
    pub(crate) fn test_request(&self) -> TestRepositoryDto {
        TestRepositoryDto {
            settings: self.settings(),
        }
    }

    /// The body of `Action::Connect`.
    pub(crate) fn connect_request(&self) -> ConnectRepositoryDto {
        ConnectRepositoryDto {
            alias: self.alias().to_owned(),
            settings: self.settings(),
            maintain_here: self.maintain_here,
            keep_in_keyring: self.keeps_in_keyring(),
        }
    }

    /// The body of `Action::Create`: the repository is saved only when the
    /// form names it.
    pub(crate) fn create_request(&self) -> InitRepositoryDto {
        InitRepositoryDto {
            alias: Some(self.alias())
                .filter(|name| !name.is_empty())
                .map(str::to_owned),
            settings: self.settings(),
            keep_in_keyring: self.keeps_in_keyring(),
        }
    }

    /// Whether the request asks to keep the typed password in the system
    /// keyring: only for a repository saved under a name, whose entry the
    /// name gives (§10.2).
    fn keeps_in_keyring(&self) -> bool {
        self.keep_in_keyring && !self.alias().is_empty()
    }
}

/// What the form lacks for `action`, as the error summary lists it: one item
/// for each field the action needs and the form leaves empty, in the page's
/// order, worded by `say`. `None` when nothing is lacking.
pub(crate) fn problems_of(
    form: &Form,
    action: Action,
    say: impl Fn(MessageId) -> String,
) -> Option<Vec<SummaryItem>> {
    let items: Vec<_> = form
        .missing(action)
        .into_iter()
        .filter_map(|field| {
            Some(SummaryItem {
                field: Some(field.id()),
                sentence: Sentence::new(&say(field.required()?), None),
            })
        })
        .collect();
    (!items.is_empty()).then_some(items)
}

/// The error `field` shows under the summary `items`: the sentence of the
/// item that is about it, if there is one.
pub(crate) fn error_of(items: &[SummaryItem], field: Field) -> Option<String> {
    items
        .iter()
        .find(|item| item.field == Some(field.id()))
        .map(|item| item.sentence.plain())
}

/// Whether an answer to a request makes the page read its list again: any
/// answer shows a daemon that is there, and a page that could not read the
/// list takes it up again.
pub(crate) fn rereads_list(answered: bool, phase: Phase) -> bool {
    answered && phase == Phase::Unreachable
}

/// The field a refusal is about, when it is about one: a name the daemon will
/// not take, a secret it could not read, or a path it would read from
/// wherever it was started.
pub(crate) fn field_of(code: ErrorCode, args: &[(String, MsgArg)]) -> Option<Field> {
    match code {
        ErrorCode::RepositoryAliasTaken | ErrorCode::RepositoryAliasInvalid => Some(Field::Name),
        // The repository answered, and the password typed opened none of
        // its keys (#481); or the password typed couldn't be kept in the
        // keyring the person chose (§10.2).
        ErrorCode::PasswordNotAccepted
        | ErrorCode::KeyringUnavailable
        | ErrorCode::KeyringLocked
        | ErrorCode::KeyringUnwritable
        | ErrorCode::KeyringEntryTaken => Some(Field::Password),
        ErrorCode::SecretMissing
        | ErrorCode::SecretUnreadable
        | ErrorCode::SecretKeyringUnavailable
        | ErrorCode::SecretKeyringLocked
        | ErrorCode::SecretNotText
        | ErrorCode::SecretTooLarge
        | ErrorCode::SecretCommandFailed
        | ErrorCode::SecretCommandOutputOpen
        | ErrorCode::SecretCommandTimedOut
        | ErrorCode::SecretCommandGuardNotReady
        | ErrorCode::SecretKeyringTimedOut
        | ErrorCode::SecretFileTimedOut
        | ErrorCode::SecretInProcessArguments
        | ErrorCode::SecretExpansionTooLong
        | ErrorCode::SecretsTooLargeToMask
        | ErrorCode::TemplateInvalid
        | ErrorCode::LocationTooManyCredentials
        | ErrorCode::RepositoryPathRelative => {
            let named = args.iter().find_map(|(name, value)| match value {
                MsgArg::Text(field) if name == "field" => Some(field.as_str()),
                _ => None,
            })?;
            match named {
                "password" => Some(Field::Password),
                "repository" => Some(Field::Location),
                "repo-hot" => Some(Field::HotStorage),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Whether a refusal comes with the page's own advice for the next try: the
/// engine could not open the repository with what was typed.
pub(crate) fn advises_retry(code: ErrorCode) -> bool {
    code == ErrorCode::OperationFailed
}

/// What an answer from the daemon means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The repository opened; nothing was saved.
    Opens { id: String },
    /// The repository opened and was saved.
    Connected { id: String },
    /// The repository was created, and saved when `saved`.
    Created { id: String, saved: bool },
}

impl Outcome {
    /// What the daemon's answer to `action` says, or `None` when it is not
    /// the answer that action gets.
    pub(crate) fn of(action: Action, answer: &str) -> Option<Self> {
        match action {
            Action::Test => serde_json::from_str::<RepositoryIdDto>(answer)
                .ok()
                .map(|answered| Self::Opens { id: answered.id }),
            Action::Connect => serde_json::from_str::<RepositoryIdDto>(answer)
                .ok()
                .map(|answered| Self::Connected { id: answered.id }),
            Action::Create => {
                serde_json::from_str::<RepositoryInitDto>(answer)
                    .ok()
                    .map(|answered| Self::Created {
                        id: answered.id,
                        saved: answered.saved,
                    })
            }
        }
    }

    /// Whether the configuration changed, so the list is read again and what
    /// was typed has been kept.
    pub(crate) fn saved(&self) -> bool {
        match self {
            Self::Opens { .. } => false,
            Self::Connected { .. } => true,
            Self::Created { saved, .. } => *saved,
        }
    }
}

impl Outcome {
    /// The sentence the page shows once the daemon answered: the message and
    /// its arguments. `alias` is the name the form was connected under.
    pub(crate) fn shown(&self, alias: &str) -> (MessageId, Vec<(&'static str, MsgArg)>) {
        match self {
            Self::Opens { id } => (msg::UI_REPOSITORIES_OPENS_WITH_ID, vec![("id", text(id))]),
            Self::Connected { .. } => {
                (msg::UI_REPOSITORIES_CONNECTED, vec![("alias", text(alias))])
            }
            Self::Created { id, .. } => {
                (msg::UI_REPOSITORIES_CREATED_WITH_ID, vec![("id", text(id))])
            }
        }
    }

    /// The sentence the announcer says politely: the same news without the
    /// ID, which is a long run of digits a screen reader would spell out.
    pub(crate) fn announced(&self, alias: &str) -> (MessageId, Vec<(&'static str, MsgArg)>) {
        match self {
            Self::Opens { .. } => (msg::UI_REPOSITORIES_OPENS, vec![]),
            Self::Connected { .. } => self.shown(alias),
            Self::Created { .. } => (msg::UI_REPOSITORIES_CREATED, vec![]),
        }
    }
}

/// The route a row's Create posts to: the saved repository named `alias` is
/// created where its entry says, with the password the entry names. An
/// alias is lower-case letters, digits and hyphens, so it needs no escaping.
pub(crate) fn create_saved_path(alias: &str) -> String {
    format!("/api/v1/repositories/{alias}/init")
}

/// The name of a row's Create button: it names the row, so each one is told
/// apart by name alone.
pub(crate) fn create_label(alias: &str) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    (msg::UI_REPOSITORY_CREATE, vec![("alias", text(alias))])
}

/// A repository created from its row: the daemon answered with its ID.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowCreated {
    pub(crate) id: String,
}

impl RowCreated {
    /// What the daemon's answer to a row's Create says, or `None` when it is
    /// not that answer.
    pub(crate) fn of(answer: &str) -> Option<Self> {
        serde_json::from_str::<RepositoryIdDto>(answer)
            .ok()
            .map(|answered| Self { id: answered.id })
    }

    /// The short confirmation the page shows, and moves focus to: the
    /// repository by name, without its ID.
    pub(crate) fn confirmation(alias: &str) -> (MessageId, Vec<(&'static str, MsgArg)>) {
        (msg::UI_REPOSITORY_CREATED, vec![("alias", text(alias))])
    }

    /// The sentence that follows the confirmation, outside what has focus:
    /// the repository's ID, which a screen reader would spell out digit by
    /// digit.
    pub(crate) fn id_sentence(&self) -> (MessageId, Vec<(&'static str, MsgArg)>) {
        (msg::UI_REPOSITORY_CREATED_ID, vec![("id", text(&self.id))])
    }
}

/// The row's own words for a refusal of its Create, when it has them: a
/// repository already where the entry says names the row. Any other refusal
/// reads as the daemon's sentence, as the form shows it.
pub(crate) fn row_refusal(
    code: ErrorCode,
    alias: &str,
) -> Option<(MessageId, Vec<(&'static str, MsgArg)>)> {
    (code == ErrorCode::RepositoryExists).then(|| {
        (
            msg::UI_REPOSITORY_ALREADY_THERE,
            vec![("alias", text(alias))],
        )
    })
}

/// The route a row's Test posts to: every location of the saved repository
/// named `alias` is probed, in order, and nothing is recorded (decision 80).
pub(crate) fn test_locations_path(alias: &str) -> String {
    format!("/api/v1/repositories/{alias}/test")
}

/// The name of a row's Test button: it names the row, so each one is told
/// apart by name alone, and from the form's own Test.
pub(crate) fn test_locations_label(alias: &str) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    (
        msg::UI_REPOSITORY_TEST_LOCATIONS,
        vec![("alias", text(alias))],
    )
}

/// The name of a row's list of locations, which names the row.
pub(crate) fn locations_label(alias: &str) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    (msg::UI_REPOSITORY_LOCATIONS, vec![("alias", text(alias))])
}

/// What heads a location in its row's list: its place in the order, and,
/// on the first, that a job tries it first.
pub(crate) fn location_heading(position: u8) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    let id = if position == 1 {
        msg::UI_LOCATION_TRIED_FIRST
    } else {
        msg::UI_LOCATION_POSITION
    };
    (id, vec![("position", MsgArg::Count(u64::from(position)))])
}

/// What one option of a location reads as: by its name and set, with the
/// references its value is made of, or saying the value is not shown. A
/// value written in the configuration may be the secret itself (I4).
pub(crate) fn location_option(
    option: &LocationOptionDto,
) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    let named = [("name", text(&option.name)), ("set", text(&option.set))];
    match &option.reference {
        Some(reference) => (
            msg::UI_LOCATION_OPTION_REFERENCE,
            [named.to_vec(), vec![("reference", text(reference))]].concat(),
        ),
        None => (msg::UI_LOCATION_OPTION_WRITTEN, named.to_vec()),
    }
}

/// What a location's rule reads as, under the location: each alternative,
/// any one of which lets it be tried, then where it is skipped. An
/// alternative that lists networks by name reads as a line per name: each
/// network it is tried on (`only`), or the kind of network, then each one
/// it isn't tried on (`except`). Nothing for a location with no rule, which
/// is tried on every network.
pub(crate) fn location_rule(
    when: &[LocationAlternativeDto],
) -> Vec<(MessageId, Vec<(&'static str, MsgArg)>)> {
    if when.is_empty() {
        return Vec::new();
    }
    let named = |id, names: &[String]| {
        names
            .iter()
            .map(move |name| (id, vec![("name", text(name))]))
            .collect::<Vec<_>>()
    };
    when.iter()
        .flat_map(|alternative| {
            if alternative.only.is_empty() {
                std::iter::once((
                    msg::UI_LOCATION_RULE,
                    vec![("network", text(&alternative.network))],
                ))
                .chain(named(msg::UI_LOCATION_RULE_EXCEPT, &alternative.except))
                .collect()
            } else {
                named(msg::UI_LOCATION_RULE_ONLY, &alternative.only)
            }
        })
        .chain(std::iter::once((
            msg::UI_LOCATION_RULE_ELSEWHERE,
            Vec::new(),
        )))
        .collect()
}

/// Whether a row lists its repository's locations, each with what a Test
/// found there, and offers that Test: only for a repository reached at
/// several. One of one location reads as its address alone, as before
/// (decision 80).
pub(crate) fn lists_locations(locations: &[LocationDto]) -> bool {
    !locations.is_empty()
}

/// What the row's last Test found at the location at `position`, from 1;
/// `None` before a Test, or when it didn't answer for that location.
pub(crate) fn found_at(tested: &[LocationTriedDto], position: u8) -> Option<&LocationTriedDto> {
    tested.iter().find(|tried| tried.position == position)
}

/// What a row's Test found at one location: its outcome, then, when the
/// daemon named one, where a secret was looked for or the setting that
/// can't be used, never a value.
pub(crate) fn location_tested(
    tried: &LocationTriedDto,
) -> Vec<(MessageId, Vec<(&'static str, MsgArg)>)> {
    let outcome = ("outcome", text(&tried.outcome));
    let mut said = vec![(msg::UI_LOCATION_TESTED, vec![outcome.clone()])];
    if let Some(source) = &tried.source {
        said.push((
            msg::UI_LOCATION_TESTED_SOURCE,
            vec![outcome, ("source", text(source))],
        ));
    }
    said
}

/// What the daemon's answer to a row's Test says: each location's outcome,
/// in order, or `None` when it is not that answer.
pub(crate) fn locations_tested(answer: &str) -> Option<Vec<LocationTriedDto>> {
    serde_json::from_str::<LocationsTestDto>(answer)
        .ok()
        .map(|tested| tested.locations)
}

/// What the page announces, politely, once a row's Test answered: how many
/// of the row's locations answer and hold the repository. Focus stays on
/// the button; each location's own outcome is in its list.
pub(crate) fn tested_announcement(
    alias: &str,
    tested: &[LocationTriedDto],
) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    let count = |n: usize| MsgArg::Count(u64::try_from(n).unwrap_or(u64::MAX));
    let answering = tested
        .iter()
        .filter(|tried| tried.outcome == "used")
        .count();
    (
        msg::UI_REPOSITORY_LOCATIONS_TESTED,
        vec![
            ("alias", text(alias)),
            ("answering", count(answering)),
            ("count", count(tested.len())),
        ],
    )
}

fn text(value: &str) -> MsgArg {
    MsgArg::Text(value.to_owned())
}

/// The message that says where a configured repository's password comes
/// from, with its arguments. Never the password itself.
pub(crate) fn password_source(
    source: &PasswordSourceDto,
) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    match source {
        PasswordSourceDto::Inline => (msg::UI_PASSWORD_INLINE, vec![]),
        PasswordSourceDto::File { path } => (msg::UI_PASSWORD_FILE, vec![("path", text(path))]),
        PasswordSourceDto::Keyring { entry } => {
            (msg::UI_PASSWORD_KEYRING, vec![("entry", text(entry))])
        }
        PasswordSourceDto::Env { name } => (msg::UI_PASSWORD_ENV, vec![("name", text(name))]),
        PasswordSourceDto::Command { program } => {
            (msg::UI_PASSWORD_COMMAND, vec![("program", text(program))])
        }
    }
}

/// The note that says who a configured repository's entry asks to maintain
/// it (§7.3), in words rather than a color, with its arguments: for this
/// machine, whether its `standing` is paused, and if so each reason in
/// words of its own, so a new reason has none until it is given some; a
/// forked machine keeps its lease, and every other reason leaves it
/// without one from its hub (decisions 210, 212 and 213). A hold names its
/// end in the viewer's zone `zone`, when the daemon wrote one the page can
/// read.
pub(crate) fn maintainer_note(
    maintenance: RepositoryMaintenanceDto,
    standing: Option<&MaintenanceStandingDto>,
    zone: Option<&IanaZone>,
) -> (MessageId, Vec<(&'static str, MsgArg)>) {
    let (paused, until) = match standing {
        Some(MaintenanceStandingDto::Paused { reason, until, .. }) => {
            (Some(*reason), until.as_deref())
        }
        Some(
            MaintenanceStandingDto::Maintaining { .. } | MaintenanceStandingDto::NotOurs { .. },
        )
        | None => (None, None),
    };
    match maintenance {
        RepositoryMaintenanceDto::Local => match paused {
            None => (msg::UI_REPOSITORY_MAINTAINED_HERE, vec![]),
            Some(
                PauseReasonDto::AwaitingApproval
                | PauseReasonDto::AwaitingGrant
                | PauseReasonDto::LeaseExpired,
            ) => (msg::UI_REPOSITORY_MAINTAINED_HERE_PAUSED, vec![]),
            Some(PauseReasonDto::Deferred) => (msg::UI_REPOSITORY_MAINTAINED_HERE_DEFERRED, vec![]),
            Some(PauseReasonDto::LeftOutOfReport) => (
                msg::UI_REPOSITORY_MAINTAINED_HERE_LEFT_OUT_OF_REPORT,
                vec![],
            ),
            Some(PauseReasonDto::NoRecordedId) => {
                (msg::UI_REPOSITORY_MAINTAINED_HERE_NO_RECORDED_ID, vec![])
            }
            Some(PauseReasonDto::ListingFailing) => {
                (msg::UI_REPOSITORY_MAINTAINED_HERE_LISTING_FAILING, vec![])
            }
            Some(PauseReasonDto::Refused) => (msg::UI_REPOSITORY_MAINTAINED_HERE_REFUSED, vec![]),
            Some(PauseReasonDto::HeldAfterLeaving) => {
                let until = until.and_then(|until| until.parse::<jiff::Timestamp>().ok());
                let mut args = vec![(
                    "ending",
                    MsgArg::Text(if until.is_some() { "yes" } else { "no" }.to_owned()),
                )];
                if let Some(until) = until {
                    args.push((
                        "until",
                        MsgArg::Timestamp {
                            utc_ms: until.as_millisecond(),
                            zone: zone.cloned(),
                        },
                    ));
                }
                (msg::UI_REPOSITORY_MAINTAINED_HERE_HELD, args)
            }
            Some(PauseReasonDto::HoldAfterLeavingUnreadable) => {
                (msg::UI_REPOSITORY_MAINTAINED_HERE_HOLD_UNREADABLE, vec![])
            }
            Some(PauseReasonDto::HubForked) => {
                (msg::UI_REPOSITORY_MAINTAINED_HERE_HUB_FORKED, vec![])
            }
        },
        RepositoryMaintenanceDto::Hub => (msg::UI_REPOSITORY_MAINTAINED_BY_HUB, vec![]),
        RepositoryMaintenanceDto::None => (msg::UI_REPOSITORY_MAINTAINED_BY_NOBODY, vec![]),
    }
}

/// The muted note a repository's row adds when its entry doesn't ask
/// this machine to maintain it, and its report to the hub leaves it out, so
/// the hub doesn't know this machine uses it (#2211, decision 156). A
/// claim left out says so in its pause instead.
pub(crate) fn left_out_note(standing: Option<&MaintenanceStandingDto>) -> Option<MessageId> {
    matches!(
        standing,
        Some(MaintenanceStandingDto::NotOurs { left_out: true })
    )
    .then_some(msg::UI_REPOSITORY_LEFT_OUT_OF_REPORT)
}

/// What a repository's page says to keep restic and the rustic command line
/// from maintaining it (I5), and in which tone. An entry that asks this
/// machine or the hub to maintain it leaves it to Ladderback, so the page
/// warns that they mustn't. One that asks nobody may leave it to Ladderback
/// on another machine or to something outside Ladderback, such as a cron job,
/// which nothing here can tell apart, so the page tells, as information, that
/// they mustn't in the first case.
pub(crate) fn restic_warning(maintenance: RepositoryMaintenanceDto) -> (MessageId, AlertTone) {
    match maintenance {
        RepositoryMaintenanceDto::Local | RepositoryMaintenanceDto::Hub => {
            (msg::UI_MAINTENANCE_RESTIC, AlertTone::Warning)
        }
        RepositoryMaintenanceDto::None => {
            (msg::UI_MAINTENANCE_RESTIC_ELSEWHERE, AlertTone::Primary)
        }
    }
}

/// The notes a repository's row carries, one per warning, as the catalog
/// writes them in the page's language (§8.4). A warning holds a code and the
/// names of the settings it is about, never a secret (I4).
pub(crate) fn repository_notes(localizer: &Localizer, warnings: &[WarningDto]) -> Vec<String> {
    warnings
        .iter()
        .map(|warning| {
            let args: Vec<(&str, MsgArg)> = warning
                .args
                .iter()
                .map(|(name, arg)| (name.as_str(), arg.clone()))
                .collect();
            localizer.warning(warning.code, &args, None).into_text()
        })
        .collect()
}

/// A refusal's sentence, in two parts when the engine's own words are in it:
/// those are English whatever the page's language, and are marked so.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sentence {
    pub(crate) before: String,
    /// The engine's words, and the text after them.
    pub(crate) detail: Option<(String, String)>,
}

impl Sentence {
    /// The whole sentence as plain text, for a place that cannot mark the
    /// engine's words.
    pub(crate) fn plain(&self) -> String {
        match &self.detail {
            Some((detail, after)) => format!("{}{detail}{after}", self.before),
            None => self.before.clone(),
        }
    }

    /// `text` with `detail` marked, when `detail` is in it. The catalog puts
    /// bidi isolation marks around a placeable, and the words are found
    /// between them; a text without marks has them where they stand last,
    /// which is where a message puts the sender's words. A text that holds
    /// none of them (the catalog cut a long one short) is one plain run.
    pub(crate) fn new(text: &str, detail: Option<&str>) -> Self {
        let Some(detail) = detail.filter(|detail| !detail.is_empty()) else {
            return Self::plain_run(text);
        };
        let isolated = format!("{FIRST_ISOLATE}{detail}{POP_ISOLATE}");
        let (start, end) = match text.find(&isolated) {
            Some(at) => (
                at + FIRST_ISOLATE.len_utf8(),
                at + isolated.len() - POP_ISOLATE.len_utf8(),
            ),
            None => match text.rfind(detail) {
                Some(at) => (at, at + detail.len()),
                None => return Self::plain_run(text),
            },
        };
        match (text.get(..start), text.get(end..)) {
            (Some(before), Some(after)) => Self {
                before: before.to_owned(),
                detail: Some((detail.to_owned(), after.to_owned())),
            },
            _ => Self::plain_run(text),
        }
    }

    fn plain_run(text: &str) -> Self {
        Self {
            before: text.to_owned(),
            detail: None,
        }
    }
}

/// The marks the catalog's placeables are wrapped in, which keep a text that
/// runs the other way from reordering the sentence around it (§4.5).
const FIRST_ISOLATE: char = '\u{2068}';
const POP_ISOLATE: char = '\u{2069}';

/// A stretch of a catalog's text as a cell lays it out: words, which break
/// where words do, or a placeable the catalog isolated (a name, a path, an
/// address), its marks kept, which a cell keeps whole on a line that has room
/// for it (#430, #482).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Run<'a> {
    Words(&'a str),
    Placeable(&'a str),
}

/// `text` in its runs, in order, which joined are `text`: each outermost
/// placeable from its first isolate to the pop that closes it, and the words
/// between. A mark that closes nothing, or one never closed, is a character
/// of the words around it.
pub(crate) fn runs(text: &str) -> Vec<Run<'_>> {
    let mut found = Vec::new();
    // Where the words not yet taken start, and the placeable that is open:
    // where its first isolate is and how many isolates are open in it.
    let mut words = 0;
    let mut open: Option<(usize, usize)> = None;
    for (at, char) in text.char_indices() {
        match (char, open) {
            (FIRST_ISOLATE, None) => open = Some((at, 1)),
            (FIRST_ISOLATE, Some((start, depth))) => open = Some((start, depth.saturating_add(1))),
            (POP_ISOLATE, Some((start, 1))) => {
                let end = at.saturating_add(POP_ISOLATE.len_utf8());
                if let Some(before) = text.get(words..start).filter(|before| !before.is_empty()) {
                    found.push(Run::Words(before));
                }
                if let Some(placeable) = text.get(start..end) {
                    found.push(Run::Placeable(placeable));
                }
                words = end;
                open = None;
            }
            (POP_ISOLATE, Some((start, depth))) => open = Some((start, depth.saturating_sub(1))),
            _ => {}
        }
    }
    if let Some(rest) = text.get(words..).filter(|rest| !rest.is_empty()) {
        found.push(Run::Words(rest));
    }
    found
}

/// The punctuation that closes what comes before it, which a cell keeps on
/// the line of the placeable it follows (#512): sentence ends and closing
/// brackets and quotes, in the scripts the catalogs may be written in. A
/// space, or punctuation that opens what follows, stays with the words.
const TRAILING_PUNCTUATION: &[char] = &[
    '.', ',', ';', ':', '!', '?', '…', '‼', ')', ']', '}', '’', '”', '»', '›', '。', '、', '．',
    '，', '；', '：', '！', '？', '）', '］', '｝', '〉', '》', '」', '』', '】', '〕', '｡', '､',
    '｣', '،', '؛', '؟', '۔', '।',
];

/// A stretch of a catalog's text as a table's cell shows it ([`runs`]): words,
/// or a placeable with the punctuation right after it, which moves to the
/// next line with it rather than starting a line of its own (#512).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CellRun<'a> {
    Words(&'a str),
    Placeable { value: &'a str, trailing: &'a str },
}

/// `text` in its [`CellRun`]s, in order, which joined are `text`: its
/// [`runs`], each placeable taking the [`TRAILING_PUNCTUATION`] that starts
/// the words after it.
pub(crate) fn cell_runs(text: &str) -> Vec<CellRun<'_>> {
    let mut found = Vec::new();
    for run in runs(text) {
        match run {
            Run::Placeable(value) => found.push(CellRun::Placeable {
                value,
                trailing: "",
            }),
            Run::Words(words) => {
                let words = match found.last_mut() {
                    Some(CellRun::Placeable { trailing, .. }) => {
                        let rest = words.trim_start_matches(TRAILING_PUNCTUATION);
                        *trailing = words.strip_suffix(rest).unwrap_or_default();
                        rest
                    }
                    _ => words,
                };
                if !words.is_empty() {
                    found.push(CellRun::Words(words));
                }
            }
        }
    }
    found
}

/// Which way a text runs, for an element's `dir`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    LeftToRight,
    RightToLeft,
}

impl Direction {
    /// The value of `dir` that says it.
    pub(crate) fn attribute(self) -> &'static str {
        match self {
            Self::LeftToRight => "ltr",
            Self::RightToLeft => "rtl",
        }
    }
}

/// Which way the words of `runs` run, from their first letter that has a
/// direction, the placeables' values left out: a value set in a script
/// that runs the other way (a Hebrew keyring entry first in an English
/// sentence) never turns the sentence. `None` when no word has a letter
/// with a direction, so the cell's direction holds.
pub(crate) fn prose_direction(runs: &[CellRun<'_>]) -> Option<Direction> {
    runs.iter()
        .filter_map(|run| match run {
            CellRun::Words(words) => Some(*words),
            CellRun::Placeable { .. } => None,
        })
        .flat_map(str::chars)
        .find_map(direction_of)
}

/// The direction a character sets, as Unicode's bidirectional classes L, R
/// and AL do, for the letters of the scripts a catalog is written in: the
/// marks that say a direction, a letter of a right-to-left script (Hebrew,
/// Arabic, Syriac, Thaana, N'Ko and their presentation forms), or another
/// letter. A digit, a space or punctuation sets none.
fn direction_of(char: char) -> Option<Direction> {
    match char {
        '\u{200E}' => Some(Direction::LeftToRight),
        '\u{200F}' => Some(Direction::RightToLeft),
        _ if !char.is_alphabetic() => None,
        '\u{0590}'..='\u{08FF}'
        | '\u{FB1D}'..='\u{FDFF}'
        | '\u{FE70}'..='\u{FEFF}'
        | '\u{10800}'..='\u{10FFF}'
        | '\u{1E800}'..='\u{1EFFF}' => Some(Direction::RightToLeft),
        _ => Some(Direction::LeftToRight),
    }
}

/// `address` in the parts a reader splits it into (#482): each ends after a
/// slash, a dot, an at sign or a colon that a letter follows, so
/// `backup@storage.example.net` is `backup@`, `storage.`, `example.`, `net`.
/// A separator before a digit or another separator stays inside its part,
/// as in `10.0.0.1` or `https://`. Joined, the parts are `address`.
pub(crate) fn address_parts(address: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut chars = address.char_indices().peekable();
    while let Some((_, char)) = chars.next() {
        if matches!(char, '/' | '.' | '@' | ':')
            && let Some(&(next, letter)) = chars.peek()
            && letter.is_alphabetic()
        {
            if let Some(part) = address.get(start..next) {
                parts.push(part);
            }
            start = next;
        }
    }
    if let Some(rest) = address.get(start..).filter(|rest| !rest.is_empty()) {
        parts.push(rest);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn form() -> Form {
        Form {
            name: "copy".to_owned(),
            location: "/srv/backups/main".to_owned(),
            hot_storage: String::new(),
            password: "not-a-real-password".to_owned(),
            maintain_here: false,
            keep_in_keyring: false,
        }
    }

    fn text(value: &str) -> MsgArg {
        MsgArg::Text(value.to_owned())
    }

    #[test]
    fn each_field_has_its_own_id_for_a_link_to_point_at() {
        let ids = [
            Field::Name,
            Field::Location,
            Field::HotStorage,
            Field::Password,
        ]
        .map(Field::id);
        assert_eq!(
            ids,
            [
                "repository-name",
                "repository-location",
                "repository-hot-storage",
                "repository-password"
            ]
        );
    }

    #[test]
    fn each_action_posts_to_its_own_route() {
        assert_eq!(Action::Test.path(), "/api/v1/repositories/_test");
        assert_eq!(Action::Connect.path(), "/api/v1/repositories");
        assert_eq!(Action::Create.path(), "/api/v1/repositories/_init");
    }

    #[test]
    fn a_complete_form_misses_nothing() {
        for action in [Action::Test, Action::Connect, Action::Create] {
            assert_eq!(form().missing(action), vec![], "{action:?}");
        }
    }

    #[test]
    fn an_empty_form_misses_the_location_and_the_password_in_page_order() {
        let empty = Form::default();
        assert_eq!(
            empty.missing(Action::Test),
            vec![Field::Location, Field::Password]
        );
        assert_eq!(
            empty.missing(Action::Create),
            vec![Field::Location, Field::Password],
            "a repository can be created without a name: it is then not saved"
        );
        assert_eq!(
            empty.missing(Action::Connect),
            vec![Field::Name, Field::Location, Field::Password],
            "a repository is connected under a name"
        );
    }

    #[test]
    fn spaces_alone_are_no_name_and_no_location_but_a_password_is_taken_as_typed() {
        let spaces = Form {
            name: "  ".to_owned(),
            location: " \t".to_owned(),
            hot_storage: " ".to_owned(),
            password: " ".to_owned(),
            maintain_here: false,
            keep_in_keyring: false,
        };
        assert_eq!(
            spaces.missing(Action::Connect),
            vec![Field::Name, Field::Location],
            "a password of one space is a password"
        );
    }

    #[test]
    fn hot_storage_is_never_required() {
        assert_eq!(form().missing(Action::Connect), vec![]);
    }

    fn english(id: MessageId) -> String {
        crate::text(&l10n::Localizer::new(&[]), id)
    }

    #[test]
    fn a_form_that_lacks_nothing_has_no_problems() {
        for action in [Action::Test, Action::Connect, Action::Create] {
            assert_eq!(problems_of(&form(), action, english), None, "{action:?}");
        }
    }

    #[test]
    fn each_missing_field_is_a_problem_about_it_in_page_order() {
        let items = problems_of(&Form::default(), Action::Connect, english)
            .expect("an empty form lacks fields");
        let listed: Vec<_> = items
            .iter()
            .map(|item| (item.field, item.sentence.plain()))
            .collect();
        assert_eq!(
            listed,
            vec![
                (
                    Some("repository-name"),
                    "Enter a name for the repository.".to_owned()
                ),
                (
                    Some("repository-location"),
                    "Enter where the repository is.".to_owned()
                ),
                (
                    Some("repository-password"),
                    "Enter the repository's password.".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn a_field_shows_the_error_of_the_item_about_it_and_no_other() {
        let items = problems_of(&Form::default(), Action::Test, english).expect("problems");
        assert_eq!(error_of(&items, Field::Name), None);
        assert_eq!(
            error_of(&items, Field::Location).as_deref(),
            Some("Enter where the repository is.")
        );
        assert_eq!(error_of(&items, Field::HotStorage), None);
        assert_eq!(
            error_of(&items, Field::Password).as_deref(),
            Some("Enter the repository's password.")
        );
        assert_eq!(error_of(&[], Field::Location), None);
    }

    #[test]
    fn only_an_answer_to_a_page_that_could_not_read_its_list_rereads_it() {
        assert!(rereads_list(true, Phase::Unreachable));
        assert!(!rereads_list(false, Phase::Unreachable), "no answer at all");
        assert!(!rereads_list(true, Phase::Ready));
        assert!(!rereads_list(true, Phase::Loading));
    }

    #[test]
    fn the_settings_carry_the_typed_password_and_leave_out_empty_hot_storage() {
        let settings = form().settings();
        assert_eq!(settings.repository, "/srv/backups/main");
        assert_eq!(settings.repo_hot, None);
        assert_eq!(
            settings.password,
            PasswordDto::Inline {
                value: "not-a-real-password".to_owned()
            }
        );
        assert!(settings.options.is_empty());
        assert!(settings.options_hot.is_empty());
        assert!(settings.options_cold.is_empty());
    }

    #[test]
    fn the_settings_trim_the_locations_and_keep_the_password_whole() {
        let padded = Form {
            location: "  /srv/backups/main \n".to_owned(),
            hot_storage: " /srv/hot ".to_owned(),
            password: " pass word ".to_owned(),
            ..form()
        };
        let settings = padded.settings();
        assert_eq!(settings.repository, "/srv/backups/main");
        assert_eq!(settings.repo_hot.as_deref(), Some("/srv/hot"));
        assert_eq!(
            settings.password,
            PasswordDto::Inline {
                value: " pass word ".to_owned()
            }
        );
    }

    #[test]
    fn a_test_sends_only_the_settings() {
        assert_eq!(form().test_request().settings, form().settings());
    }

    #[test]
    fn a_connection_sends_the_trimmed_name_with_the_settings() {
        let padded = Form {
            name: " copy ".to_owned(),
            ..form()
        };
        let request = padded.connect_request();
        assert_eq!(request.alias, "copy");
        assert_eq!(request.settings, form().settings());
    }

    #[test]
    fn a_connection_asks_to_maintain_the_repository_here_only_when_the_form_does() {
        assert!(!form().connect_request().maintain_here);
        let chosen = Form {
            maintain_here: true,
            ..form()
        };
        assert!(chosen.connect_request().maintain_here);
    }

    #[test]
    fn a_connection_keeps_the_password_in_the_keyring_only_when_the_form_chose_it() {
        assert!(!form().connect_request().keep_in_keyring);
        let chosen = Form {
            keep_in_keyring: true,
            ..form()
        };
        assert!(chosen.connect_request().keep_in_keyring);
    }

    /// A creation under no name saves nothing, so there is nothing to keep
    /// the password for: the choice goes only with a name.
    #[test]
    fn a_creation_keeps_the_password_in_the_keyring_only_with_a_name() {
        let chosen = Form {
            keep_in_keyring: true,
            ..form()
        };
        assert!(chosen.create_request().keep_in_keyring);
        assert!(!form().create_request().keep_in_keyring);
        for blank in ["", "   "] {
            let unnamed = Form {
                name: blank.to_owned(),
                ..chosen.clone()
            };
            assert!(!unnamed.create_request().keep_in_keyring, "{blank:?}");
        }
    }

    #[test]
    fn a_creation_names_the_repository_only_when_the_form_does() {
        let named = form().create_request();
        assert_eq!(named.alias.as_deref(), Some("copy"));
        assert_eq!(named.settings, form().settings());
        for blank in ["", "   "] {
            let unnamed = Form {
                name: blank.to_owned(),
                ..form()
            };
            assert_eq!(unnamed.create_request().alias, None, "{blank:?}");
        }
    }

    #[test]
    fn a_refused_name_belongs_to_the_name_field() {
        for code in [
            ErrorCode::RepositoryAliasTaken,
            ErrorCode::RepositoryAliasInvalid,
        ] {
            assert_eq!(field_of(code, &[]), Some(Field::Name), "{code:?}");
        }
    }

    #[test]
    fn every_secret_and_template_refusal_belongs_to_the_field_that_holds_it() {
        for code in [
            ErrorCode::SecretMissing,
            ErrorCode::SecretUnreadable,
            ErrorCode::SecretNotText,
            ErrorCode::SecretTooLarge,
            ErrorCode::SecretCommandFailed,
            ErrorCode::SecretCommandOutputOpen,
            ErrorCode::SecretCommandTimedOut,
            ErrorCode::SecretCommandGuardNotReady,
            ErrorCode::SecretKeyringTimedOut,
            ErrorCode::SecretFileTimedOut,
            ErrorCode::SecretInProcessArguments,
            ErrorCode::SecretExpansionTooLong,
            ErrorCode::SecretsTooLargeToMask,
            ErrorCode::TemplateInvalid,
        ] {
            assert_eq!(
                field_of(code, &[("field".into(), text("password"))]),
                Some(Field::Password),
                "{code:?}"
            );
        }
    }

    #[test]
    fn a_keyring_with_no_service_belongs_to_the_password_field() {
        assert_eq!(
            field_of(
                ErrorCode::SecretKeyringUnavailable,
                &[("field".into(), text("password"))]
            ),
            Some(Field::Password)
        );
    }

    #[test]
    fn a_locked_keyring_belongs_to_the_password_field() {
        assert_eq!(
            field_of(
                ErrorCode::SecretKeyringLocked,
                &[("field".into(), text("password"))]
            ),
            Some(Field::Password)
        );
    }

    #[test]
    fn a_password_the_keyring_could_not_keep_belongs_to_the_password_field() {
        for code in [
            ErrorCode::KeyringUnavailable,
            ErrorCode::KeyringLocked,
            ErrorCode::KeyringUnwritable,
            ErrorCode::KeyringEntryTaken,
        ] {
            assert_eq!(
                field_of(code, &[("entry".into(), text("ladderback/copy"))]),
                Some(Field::Password),
                "{code:?}"
            );
        }
    }

    #[test]
    fn a_location_with_too_many_credentials_belongs_to_the_location_it_is() {
        let field = |name: &str| {
            field_of(
                ErrorCode::LocationTooManyCredentials,
                &[("field".into(), text(name))],
            )
        };
        assert_eq!(field("repository"), Some(Field::Location));
        assert_eq!(field("repo-hot"), Some(Field::HotStorage));
    }

    #[test]
    fn a_relative_path_belongs_to_the_field_that_holds_it() {
        let field = |name: &str| {
            field_of(
                ErrorCode::RepositoryPathRelative,
                &[("field".into(), text(name))],
            )
        };
        assert_eq!(field("repository"), Some(Field::Location));
        assert_eq!(field("repo-hot"), Some(Field::HotStorage));
        assert_eq!(field("password"), Some(Field::Password));
        assert_eq!(
            field("options.root"),
            None,
            "the form has no field for an option"
        );
    }

    #[test]
    fn an_unreadable_secret_belongs_to_the_field_that_holds_it() {
        let field =
            |name: &str| field_of(ErrorCode::SecretMissing, &[("field".into(), text(name))]);
        assert_eq!(field("password"), Some(Field::Password));
        assert_eq!(field("repository"), Some(Field::Location));
        assert_eq!(field("repo-hot"), Some(Field::HotStorage));
        assert_eq!(
            field("options.token"),
            None,
            "the form has no field for an option"
        );
        assert_eq!(field_of(ErrorCode::SecretMissing, &[]), None);
        assert_eq!(
            field_of(
                ErrorCode::SecretMissing,
                &[("field".into(), MsgArg::Count(1))]
            ),
            None
        );
        assert_eq!(
            field_of(
                ErrorCode::SecretMissing,
                &[("other".into(), text("password"))]
            ),
            None,
            "only the argument named field says which field"
        );
    }

    /// The repository answered and its password opened none of its keys: the
    /// password typed is the field to fix (#481).
    #[test]
    fn a_password_not_accepted_belongs_to_the_password_field() {
        assert_eq!(
            field_of(ErrorCode::PasswordNotAccepted, &[]),
            Some(Field::Password)
        );
    }

    #[test]
    fn a_refusal_about_the_repository_or_the_daemon_belongs_to_no_field() {
        for code in [
            ErrorCode::OperationFailed,
            ErrorCode::RepositoryExists,
            // The repository is configured under another name: no name typed
            // here makes it another repository, so the name field is not it.
            ErrorCode::RepositoryAlreadyConfigured,
            ErrorCode::EngineUnavailable,
            ErrorCode::ConfigUnavailable,
            ErrorCode::InvalidBody,
        ] {
            assert_eq!(field_of(code, &[]), None, "{code:?}");
        }
    }

    #[test]
    fn only_a_repository_that_would_not_open_is_followed_by_advice() {
        assert!(advises_retry(ErrorCode::OperationFailed));
        for code in [
            ErrorCode::RepositoryExists,
            ErrorCode::EngineUnavailable,
            ErrorCode::RepositoryAliasTaken,
            ErrorCode::SecretMissing,
        ] {
            assert!(!advises_retry(code), "{code:?} says its own next step");
        }
    }

    #[test]
    fn a_test_and_a_connection_answer_with_the_repository_id() {
        assert_eq!(
            Outcome::of(Action::Test, r#"{"id":"abc"}"#),
            Some(Outcome::Opens { id: "abc".into() })
        );
        assert_eq!(
            Outcome::of(Action::Connect, r#"{"id":"abc"}"#),
            Some(Outcome::Connected { id: "abc".into() })
        );
    }

    #[test]
    fn a_creation_answers_with_the_id_and_whether_it_was_saved() {
        assert_eq!(
            Outcome::of(Action::Create, r#"{"id":"abc","saved":true}"#),
            Some(Outcome::Created {
                id: "abc".into(),
                saved: true
            })
        );
        assert_eq!(
            Outcome::of(Action::Create, r#"{"id":"abc","saved":false}"#),
            Some(Outcome::Created {
                id: "abc".into(),
                saved: false
            })
        );
    }

    #[test]
    fn an_answer_that_is_not_the_one_the_action_gets_is_no_outcome() {
        assert_eq!(Outcome::of(Action::Create, r#"{"id":"abc"}"#), None);
        assert_eq!(Outcome::of(Action::Test, "not json"), None);
        assert_eq!(Outcome::of(Action::Connect, "{}"), None);
    }

    #[test]
    fn only_a_connection_and_a_saved_creation_change_the_configuration() {
        let id = || "abc".to_owned();
        assert!(!Outcome::Opens { id: id() }.saved());
        assert!(Outcome::Connected { id: id() }.saved());
        assert!(
            Outcome::Created {
                id: id(),
                saved: true
            }
            .saved()
        );
        assert!(
            !Outcome::Created {
                id: id(),
                saved: false
            }
            .saved()
        );
    }

    #[test]
    fn a_password_source_reads_as_its_own_message_and_never_as_a_value() {
        let cases = [
            (PasswordSourceDto::Inline, msg::UI_PASSWORD_INLINE, vec![]),
            (
                PasswordSourceDto::File {
                    path: "/etc/pw".into(),
                },
                msg::UI_PASSWORD_FILE,
                vec![("path", text("/etc/pw"))],
            ),
            (
                PasswordSourceDto::Keyring {
                    entry: "svc/name".into(),
                },
                msg::UI_PASSWORD_KEYRING,
                vec![("entry", text("svc/name"))],
            ),
            (
                PasswordSourceDto::Env {
                    name: "REPO_PW".into(),
                },
                msg::UI_PASSWORD_ENV,
                vec![("name", text("REPO_PW"))],
            ),
            (
                PasswordSourceDto::Command {
                    program: "pass".into(),
                },
                msg::UI_PASSWORD_COMMAND,
                vec![("program", text("pass"))],
            ),
        ];
        for (source, id, args) in cases {
            assert_eq!(password_source(&source), (id, args), "{source:?}");
        }
    }

    #[test]
    fn a_repositorys_note_says_in_words_who_its_entry_asks_to_maintain_it() {
        let paused = |reason| MaintenanceStandingDto::Paused {
            reason,
            held_by: None,
            since: None,
            refused_at: None,
            until: None,
        };
        for (maintenance, standing, id) in [
            (
                RepositoryMaintenanceDto::Local,
                None,
                msg::UI_REPOSITORY_MAINTAINED_HERE,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(MaintenanceStandingDto::Maintaining {
                    until: "2026-11-01T12:00:00Z".to_owned(),
                }),
                msg::UI_REPOSITORY_MAINTAINED_HERE,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(MaintenanceStandingDto::NotOurs { left_out: false }),
                msg::UI_REPOSITORY_MAINTAINED_HERE,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(paused(PauseReasonDto::AwaitingApproval)),
                msg::UI_REPOSITORY_MAINTAINED_HERE_PAUSED,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(paused(PauseReasonDto::Deferred)),
                msg::UI_REPOSITORY_MAINTAINED_HERE_DEFERRED,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(paused(PauseReasonDto::LeftOutOfReport)),
                msg::UI_REPOSITORY_MAINTAINED_HERE_LEFT_OUT_OF_REPORT,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(paused(PauseReasonDto::NoRecordedId)),
                msg::UI_REPOSITORY_MAINTAINED_HERE_NO_RECORDED_ID,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(paused(PauseReasonDto::ListingFailing)),
                msg::UI_REPOSITORY_MAINTAINED_HERE_LISTING_FAILING,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(paused(PauseReasonDto::AwaitingGrant)),
                msg::UI_REPOSITORY_MAINTAINED_HERE_PAUSED,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(paused(PauseReasonDto::LeaseExpired)),
                msg::UI_REPOSITORY_MAINTAINED_HERE_PAUSED,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(paused(PauseReasonDto::Refused)),
                msg::UI_REPOSITORY_MAINTAINED_HERE_REFUSED,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(paused(PauseReasonDto::HeldAfterLeaving)),
                msg::UI_REPOSITORY_MAINTAINED_HERE_HELD,
            ),
            (
                RepositoryMaintenanceDto::Local,
                Some(paused(PauseReasonDto::HoldAfterLeavingUnreadable)),
                msg::UI_REPOSITORY_MAINTAINED_HERE_HOLD_UNREADABLE,
            ),
            (
                RepositoryMaintenanceDto::Hub,
                None,
                msg::UI_REPOSITORY_MAINTAINED_BY_HUB,
            ),
            (
                RepositoryMaintenanceDto::None,
                None,
                msg::UI_REPOSITORY_MAINTAINED_BY_NOBODY,
            ),
        ] {
            assert_eq!(
                maintainer_note(maintenance, standing.as_ref(), None).0,
                id,
                "{maintenance:?} {standing:?}"
            );
        }
    }

    /// Only a `hub` or `none` repository the report leaves out has the
    /// note; a claim left out says so in its pause (#2211).
    #[test]
    fn only_a_repository_not_ours_and_left_out_has_the_left_out_note() {
        for (standing, note) in [
            (
                Some(MaintenanceStandingDto::NotOurs { left_out: true }),
                Some(msg::UI_REPOSITORY_LEFT_OUT_OF_REPORT),
            ),
            (
                Some(MaintenanceStandingDto::NotOurs { left_out: false }),
                None,
            ),
            (
                Some(MaintenanceStandingDto::Paused {
                    reason: PauseReasonDto::LeftOutOfReport,
                    held_by: None,
                    since: None,
                    refused_at: None,
                    until: None,
                }),
                None,
            ),
            (None, None),
        ] {
            assert_eq!(left_out_note(standing.as_ref()), note, "{standing:?}");
        }
    }

    /// A repository held after this machine left its hub says until when,
    /// in the viewer's zone, and only that it is held when it can't read
    /// the time (decision 213).
    #[test]
    fn a_held_repositorys_note_says_until_when_in_the_viewers_zone() {
        let zone = IanaZone::try_from("Europe/Berlin".to_owned()).unwrap();
        let held = |reason, until: Option<&str>| MaintenanceStandingDto::Paused {
            reason,
            held_by: None,
            since: None,
            refused_at: None,
            until: until.map(str::to_owned),
        };
        let (_, args) = maintainer_note(
            RepositoryMaintenanceDto::Local,
            Some(&held(
                PauseReasonDto::HeldAfterLeaving,
                Some("2026-11-08T13:00:00.250Z"),
            )),
            Some(&zone),
        );
        assert_eq!(
            args,
            vec![
                ("ending", MsgArg::Text("yes".to_owned())),
                (
                    "until",
                    MsgArg::Timestamp {
                        utc_ms: 1_794_142_800_250,
                        zone: Some(zone.clone()),
                    }
                ),
            ]
        );
        for standing in [
            held(PauseReasonDto::HeldAfterLeaving, Some("soon")),
            held(PauseReasonDto::HeldAfterLeaving, None),
        ] {
            let (_, args) = maintainer_note(
                RepositoryMaintenanceDto::Local,
                Some(&standing),
                Some(&zone),
            );
            assert_eq!(
                args,
                vec![("ending", MsgArg::Text("no".to_owned()))],
                "{standing:?}"
            );
        }
        // A hold it can't read names no end, even one the page was sent.
        let unreadable = held(
            PauseReasonDto::HoldAfterLeavingUnreadable,
            Some("2026-11-08T13:00:00Z"),
        );
        assert_eq!(
            maintainer_note(
                RepositoryMaintenanceDto::Local,
                Some(&unreadable),
                Some(&zone)
            ),
            (msg::UI_REPOSITORY_MAINTAINED_HERE_HOLD_UNREADABLE, vec![])
        );
    }

    /// A repository of a machine that saw two hubs recovered from one
    /// Recovery Kit says that, not that it holds no lease: it keeps renewing
    /// its lease, and runs only checks until a token pairs it again
    /// (decision 212). The standing is read from the wire, as the page gets
    /// it.
    #[test]
    fn a_forked_machines_repository_note_says_two_hubs_were_recovered_from_one_kit() {
        let standing: MaintenanceStandingDto = serde_json::from_str(
            r#"{"state":"paused","reason":"hub-forked","since":"2026-12-01T10:00:00Z"}"#,
        )
        .unwrap();
        assert_eq!(
            maintainer_note(RepositoryMaintenanceDto::Local, Some(&standing), None),
            (
                MessageId::new("ui-repository-maintained-here-hub-forked"),
                vec![]
            )
        );
    }

    #[test]
    fn a_repository_left_to_ladderback_warns_off_restic_and_one_left_to_nobody_says_when_to_keep_off()
     {
        for (maintenance, said) in [
            (
                RepositoryMaintenanceDto::Local,
                (msg::UI_MAINTENANCE_RESTIC, AlertTone::Warning),
            ),
            (
                RepositoryMaintenanceDto::Hub,
                (msg::UI_MAINTENANCE_RESTIC, AlertTone::Warning),
            ),
            (
                RepositoryMaintenanceDto::None,
                (msg::UI_MAINTENANCE_RESTIC_ELSEWHERE, AlertTone::Primary),
            ),
        ] {
            assert_eq!(restic_warning(maintenance), said, "{maintenance:?}");
        }
    }

    #[test]
    fn a_repositorys_warnings_read_as_notes_in_the_catalogs_words_naming_the_setting() {
        let localizer = Localizer::new(&[]);
        let warning = |field: &str| WarningDto {
            code: api::WarningCode::ConfigInlineSecret,
            args: [("field".to_owned(), text(field))].into(),
        };
        let notes = repository_notes(
            &localizer,
            &[warning("password"), warning("options.secret_access_key")],
        );
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(
            notes[0]
                .contains("The password setting of this repository holds a secret written as text"),
            "{notes:?}"
        );
        assert!(notes[1].contains("options.secret_access_key"), "{notes:?}");
    }

    #[test]
    fn a_repository_with_no_warnings_has_no_notes() {
        assert_eq!(
            repository_notes(&Localizer::new(&[]), &[]),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_sentence_marks_the_engines_words_where_they_stand() {
        assert_eq!(
            Sentence::new(
                "The operation failed: wrong password.",
                Some("wrong password")
            ),
            Sentence {
                before: "The operation failed: ".to_owned(),
                detail: Some(("wrong password".to_owned(), ".".to_owned())),
            }
        );
    }

    #[test]
    fn the_engines_words_are_found_between_the_marks_the_catalog_put_around_them() {
        // A word as short as `a` is in the catalog's own text too.
        let text = "The operation failed: \u{2068}a\u{2069}";
        assert_eq!(
            Sentence::new(text, Some("a")),
            Sentence {
                before: "The operation failed: \u{2068}".to_owned(),
                detail: Some(("a".to_owned(), "\u{2069}".to_owned())),
            }
        );
    }

    #[test]
    fn without_marks_the_engines_words_are_where_they_stand_last() {
        assert_eq!(
            Sentence::new("The operation failed: a", Some("a")),
            Sentence {
                before: "The operation failed: ".to_owned(),
                detail: Some(("a".to_owned(), String::new())),
            }
        );
    }

    #[test]
    fn a_sentence_with_no_detail_or_not_holding_it_is_one_plain_run() {
        let plain = |text: &str| Sentence {
            before: text.to_owned(),
            detail: None,
        };
        assert_eq!(
            Sentence::new("Nothing to add.", None),
            plain("Nothing to add.")
        );
        assert_eq!(
            Sentence::new("The operation failed: wrong", Some("wrong password")),
            plain("The operation failed: wrong"),
            "a detail the catalog cut short is not marked"
        );
        assert_eq!(
            Sentence::new("The operation failed.", Some("")),
            plain("The operation failed."),
            "nothing to mark is no mark"
        );
    }

    #[test]
    fn only_a_field_a_form_can_leave_empty_and_be_refused_has_a_required_message() {
        assert_eq!(
            Field::Name.required(),
            Some(msg::UI_REPOSITORIES_NAME_REQUIRED)
        );
        assert_eq!(
            Field::Location.required(),
            Some(msg::UI_REPOSITORIES_LOCATION_REQUIRED)
        );
        assert_eq!(
            Field::Password.required(),
            Some(msg::UI_REPOSITORIES_PASSWORD_REQUIRED)
        );
        assert_eq!(
            Field::HotStorage.required(),
            None,
            "hot storage is optional"
        );
    }

    #[test]
    fn each_outcome_is_shown_with_what_the_reader_needs_and_announced_without_the_id() {
        let opens = Outcome::Opens { id: "abc".into() };
        assert_eq!(
            opens.shown("copy"),
            (
                msg::UI_REPOSITORIES_OPENS_WITH_ID,
                vec![("id", text("abc"))]
            )
        );
        assert_eq!(
            opens.announced("copy"),
            (msg::UI_REPOSITORIES_OPENS, vec![])
        );
        let created = Outcome::Created {
            id: "abc".into(),
            saved: false,
        };
        assert_eq!(
            created.shown("copy"),
            (
                msg::UI_REPOSITORIES_CREATED_WITH_ID,
                vec![("id", text("abc"))]
            )
        );
        assert_eq!(
            created.announced("copy"),
            (msg::UI_REPOSITORIES_CREATED, vec![])
        );
        let connected = Outcome::Connected { id: "abc".into() };
        let said = (
            msg::UI_REPOSITORIES_CONNECTED,
            vec![("alias", text("copy"))],
        );
        assert_eq!(connected.shown("copy"), said);
        assert_eq!(connected.announced("copy"), said);
    }

    #[test]
    fn a_sentence_is_whole_again_as_plain_text() {
        let text = "The operation failed: wrong password.";
        assert_eq!(Sentence::new(text, Some("wrong password")).plain(), text);
        assert_eq!(Sentence::new(text, None).plain(), text);
    }

    #[test]
    fn a_rows_create_posts_to_the_route_of_its_saved_repository() {
        assert_eq!(create_saved_path("demo"), "/api/v1/repositories/demo/init");
        assert_eq!(
            create_saved_path("off-site-2"),
            "/api/v1/repositories/off-site-2/init"
        );
    }

    #[test]
    fn a_rows_create_button_is_named_after_its_row() {
        assert_eq!(
            create_label("demo"),
            (msg::UI_REPOSITORY_CREATE, vec![("alias", text("demo"))])
        );
        assert_eq!(english_of(create_label("demo")), "Create demo");
    }

    #[test]
    fn a_rows_test_posts_to_the_route_that_probes_each_location() {
        assert_eq!(test_locations_path("nas"), "/api/v1/repositories/nas/test");
    }

    /// The row's Test and its list name the row, so each is told apart by
    /// name alone, and the row's Test from the form's.
    #[test]
    fn a_rows_test_and_its_locations_are_named_after_the_row() {
        assert_eq!(
            test_locations_label("nas"),
            (
                msg::UI_REPOSITORY_TEST_LOCATIONS,
                vec![("alias", text("nas"))]
            )
        );
        assert_eq!(
            english_of(test_locations_label("nas")),
            "Test the locations of nas"
        );
        assert_ne!(
            english_of(test_locations_label("nas")),
            english_of((msg::UI_REPOSITORIES_TEST, vec![]))
        );
        assert_eq!(english_of(locations_label("nas")), "Locations of nas");
    }

    #[test]
    fn a_locations_rule_reads_as_each_alternative_then_where_it_is_skipped() {
        let alternative = |network: &str| LocationAlternativeDto {
            network: network.to_owned(),
            only: Vec::new(),
            except: Vec::new(),
        };
        assert_eq!(location_rule(&[]), Vec::new());
        let said: Vec<String> = location_rule(&[alternative("wired"), alternative("wifi")])
            .into_iter()
            .map(english_of)
            .collect();
        assert_eq!(
            said,
            [
                "May be tried on a wired network.",
                "May be tried on any Wi-Fi network.",
                "Skipped on any other network, and behind a VPN that carries all of this machine's traffic.",
            ]
        );
    }

    #[test]
    fn a_rule_that_names_networks_reads_as_a_line_per_name() {
        let names = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let only = LocationAlternativeDto {
            network: "wifi".to_owned(),
            only: names(&["Office", "Lab"]),
            except: Vec::new(),
        };
        let except = LocationAlternativeDto {
            network: "wifi".to_owned(),
            only: Vec::new(),
            except: names(&["Guest"]),
        };
        let said: Vec<String> = location_rule(&[only, except])
            .into_iter()
            .map(english_of)
            .collect();
        assert_eq!(
            said,
            [
                "May be tried on the Wi-Fi network “Office”.",
                "May be tried on the Wi-Fi network “Lab”.",
                "May be tried on any Wi-Fi network.",
                "Not tried on the Wi-Fi network “Guest”.",
                "Skipped on any other network, and behind a VPN that carries all of this machine's traffic.",
            ]
        );
    }

    #[test]
    fn the_first_location_says_it_is_tried_first() {
        assert_eq!(
            location_heading(1),
            (
                msg::UI_LOCATION_TRIED_FIRST,
                vec![("position", MsgArg::Count(1))]
            )
        );
        assert_eq!(english_of(location_heading(1)), "Location 1, tried first");
        assert_eq!(
            location_heading(2),
            (
                msg::UI_LOCATION_POSITION,
                vec![("position", MsgArg::Count(2))]
            )
        );
        assert_eq!(english_of(location_heading(2)), "Location 2");
    }

    /// An option shows the references its value is made of, and a value
    /// written in the configuration never (I4): the page has only the name.
    #[test]
    fn an_option_shows_its_reference_and_says_a_written_value_is_not_shown() {
        let referenced = LocationOptionDto {
            set: "options".into(),
            name: "application_key".into(),
            reference: Some("${LAN_KEY}".into()),
        };
        assert_eq!(
            location_option(&referenced),
            (
                msg::UI_LOCATION_OPTION_REFERENCE,
                vec![
                    ("name", text("application_key")),
                    ("set", text("options")),
                    ("reference", text("${LAN_KEY}")),
                ]
            )
        );
        assert_eq!(
            english_of(location_option(&referenced)),
            "The option application_key in options comes from ${LAN_KEY}."
        );
        let written = LocationOptionDto {
            reference: None,
            ..referenced
        };
        assert_eq!(
            location_option(&written),
            (
                msg::UI_LOCATION_OPTION_WRITTEN,
                vec![("name", text("application_key")), ("set", text("options"))]
            )
        );
    }

    fn tried(position: u8, outcome: &str, source: Option<&str>) -> LocationTriedDto {
        LocationTriedDto {
            position,
            address: "/srv/nas".into(),
            outcome: outcome.into(),
            source: source.map(str::to_owned),
        }
    }

    /// Each outcome a Test can find has words of its own; one the page
    /// doesn't know reads as a location that couldn't be used, never as one
    /// that answers.
    #[test]
    fn each_outcome_of_a_test_reads_as_what_it_found() {
        let english = |outcome: &str| {
            location_tested(&tried(1, outcome, None))
                .into_iter()
                .map(english_of)
                .collect::<Vec<_>>()
        };
        assert_eq!(english("used"), ["Answers and holds the repository."]);
        let mut seen = std::collections::BTreeSet::new();
        for outcome in [
            "used",
            "silent",
            "refused",
            "not-a-repository",
            "other-repository",
            "password-not-accepted",
            "secret-unavailable",
            "template-invalid",
            "repository-path-relative",
            "secret-expansion-too-long",
            "secret-in-process-arguments",
            "location-too-many-credentials",
        ] {
            let [said] = english(outcome).try_into().expect("one sentence");
            assert!(
                seen.insert(said.clone()),
                "{outcome} reads as another: {said}"
            );
        }
        let [unknown] = english("a-later-outcome").try_into().expect("one sentence");
        assert_eq!(unknown, "Could not be used.");
    }

    #[test]
    fn a_tested_location_names_where_its_secret_was_looked_for() {
        let said = location_tested(&tried(2, "secret-unavailable", Some("env LAN_KEY")));
        assert_eq!(
            said,
            [
                (
                    msg::UI_LOCATION_TESTED,
                    vec![("outcome", text("secret-unavailable"))]
                ),
                (
                    msg::UI_LOCATION_TESTED_SOURCE,
                    vec![
                        ("outcome", text("secret-unavailable")),
                        ("source", text("env LAN_KEY"))
                    ]
                ),
            ]
        );
        let english: Vec<_> = said.into_iter().map(english_of).collect();
        assert_eq!(
            english,
            [
                "Not tried: a secret it needs could not be read.",
                "The secret was looked for in env LAN_KEY."
            ]
        );
        let setting = location_tested(&tried(2, "template-invalid", Some("options.key")));
        assert_eq!(
            setting.into_iter().map(english_of).nth(1).as_deref(),
            Some("The setting is options.key.")
        );
    }

    /// A row lists its locations, and offers a Test of them, only for a
    /// repository reached at several: the daemon lists none for one of one.
    #[test]
    fn only_a_repository_reached_at_several_locations_lists_them() {
        assert!(!lists_locations(&[]));
        let location = |position| LocationDto {
            position,
            repository: "/srv/nas".into(),
            repo_hot: None,
            options: Vec::new(),
            when: Vec::new(),
        };
        assert!(lists_locations(&[location(1), location(2)]));
    }

    /// Each location of a row shows what the last Test found at its own
    /// position, and nothing when the Test didn't answer for it.
    #[test]
    fn a_location_shows_what_the_test_found_at_its_own_position() {
        let tested = [tried(1, "silent", None), tried(2, "used", None)];
        assert_eq!(found_at(&tested, 2), Some(&tested[1]));
        assert_eq!(found_at(&tested, 1), Some(&tested[0]));
        assert_eq!(found_at(&tested, 3), None);
        assert_eq!(found_at(&[], 1), None);
    }

    #[test]
    fn a_rows_test_answers_with_each_locations_outcome() {
        assert_eq!(
            locations_tested(
                r#"{"locations":[{"position":1,"address":"/srv/nas","outcome":"used"}]}"#
            ),
            Some(vec![tried(1, "used", None)])
        );
        assert_eq!(locations_tested(r#"{"id":"abc"}"#), None);
        assert_eq!(locations_tested("not json"), None);
    }

    #[test]
    fn a_finished_test_is_announced_by_how_many_locations_answer() {
        let tested = [tried(1, "silent", None), tried(2, "used", None)];
        assert_eq!(
            tested_announcement("nas", &tested),
            (
                msg::UI_REPOSITORY_LOCATIONS_TESTED,
                vec![
                    ("alias", text("nas")),
                    ("answering", MsgArg::Count(1)),
                    ("count", MsgArg::Count(2)),
                ]
            )
        );
        assert_eq!(
            english_of(tested_announcement("nas", &tested)),
            "Tested nas: 1 of its 2 locations answers and holds the repository."
        );
        assert_eq!(
            english_of(tested_announcement(
                "nas",
                &[tried(1, "used", None), tried(2, "used", None)]
            )),
            "Tested nas: 2 of its 2 locations answer and hold the repository."
        );
    }

    #[test]
    fn a_rows_create_answers_with_the_repository_id() {
        assert_eq!(
            RowCreated::of(r#"{"id":"abc"}"#),
            Some(RowCreated { id: "abc".into() })
        );
        assert_eq!(RowCreated::of("not json"), None);
        assert_eq!(RowCreated::of("{}"), None);
    }

    #[test]
    fn a_row_created_is_confirmed_by_name_and_its_id_said_apart() {
        assert_eq!(
            RowCreated::confirmation("demo"),
            (msg::UI_REPOSITORY_CREATED, vec![("alias", text("demo"))])
        );
        assert_eq!(
            english_of(RowCreated::confirmation("demo")),
            "Created demo."
        );
        let created = RowCreated { id: "abc".into() };
        assert_eq!(
            created.id_sentence(),
            (msg::UI_REPOSITORY_CREATED_ID, vec![("id", text("abc"))])
        );
        assert_eq!(english_of(created.id_sentence()), "Its ID is abc.");
    }

    #[test]
    fn a_repository_already_there_is_refused_in_the_rows_own_words() {
        let said = row_refusal(ErrorCode::RepositoryExists, "demo");
        assert_eq!(
            said,
            Some((
                msg::UI_REPOSITORY_ALREADY_THERE,
                vec![("alias", text("demo"))]
            ))
        );
        assert!(
            english_of(said.unwrap_or((msg::UI_REPOSITORY_CREATE, vec![])))
                .starts_with("There is already a repository at the location of")
        );
    }

    #[test]
    fn any_other_refusal_of_a_rows_create_reads_as_the_daemons_sentence() {
        for code in [
            ErrorCode::OperationFailed,
            ErrorCode::RepositoryUnknown,
            ErrorCode::SecretMissing,
            ErrorCode::EngineUnavailable,
            ErrorCode::InvalidBody,
        ] {
            assert_eq!(row_refusal(code, "demo"), None, "{code:?}");
        }
    }

    fn english_of((id, args): (MessageId, Vec<(&'static str, MsgArg)>)) -> String {
        crate::routes::text_with(&Localizer::new(&[]), id, &args)
    }
}

#[cfg(test)]
mod runs {
    use super::{Run, address_parts, runs};

    #[test]
    fn text_with_no_placeable_is_one_run_of_words_and_no_text_is_none() {
        assert_eq!(runs("Took 1 second"), vec![Run::Words("Took 1 second")]);
        assert_eq!(runs(""), Vec::<Run<'_>>::new());
    }

    #[test]
    fn a_placeable_is_a_run_of_its_own_with_its_marks() {
        assert_eq!(
            runs("Used location 2 of 2: \u{2068}rest:https://backup.example.org/laptop\u{2069}"),
            vec![
                Run::Words("Used location 2 of 2: "),
                Run::Placeable("\u{2068}rest:https://backup.example.org/laptop\u{2069}"),
            ]
        );
        assert_eq!(
            runs("\u{2068}3\u{2069} files in \u{2068}home\u{2069}."),
            vec![
                Run::Placeable("\u{2068}3\u{2069}"),
                Run::Words(" files in "),
                Run::Placeable("\u{2068}home\u{2069}"),
                Run::Words("."),
            ]
        );
    }

    #[test]
    fn a_placeable_inside_another_is_part_of_the_outer_one() {
        assert_eq!(
            runs("a \u{2068}b \u{2068}c\u{2069} d\u{2069} e"),
            vec![
                Run::Words("a "),
                Run::Placeable("\u{2068}b \u{2068}c\u{2069} d\u{2069}"),
                Run::Words(" e"),
            ]
        );
    }

    #[test]
    fn a_mark_that_closes_nothing_or_is_never_closed_is_part_of_the_words() {
        assert_eq!(
            runs("a \u{2069}b \u{2068}c\u{2069}"),
            vec![
                Run::Words("a \u{2069}b "),
                Run::Placeable("\u{2068}c\u{2069}")
            ]
        );
        assert_eq!(
            runs("x \u{2068}y\u{2069} z \u{2068}w"),
            vec![
                Run::Words("x "),
                Run::Placeable("\u{2068}y\u{2069}"),
                Run::Words(" z \u{2068}w"),
            ]
        );
        assert_eq!(
            runs("\u{2068}\u{2068}y\u{2069}"),
            vec![Run::Words("\u{2068}\u{2068}y\u{2069}")]
        );
    }

    #[test]
    fn the_runs_joined_are_the_text() {
        for text in [
            "The password file \u{2068}/srv/données/été.password\u{2069} could not be read.",
            "\u{2069}\u{2068}\u{2068}a\u{2069}\u{2069}\u{2068}",
            "plain",
        ] {
            let joined: String = runs(text)
                .into_iter()
                .map(|run| match run {
                    Run::Words(words) | Run::Placeable(words) => words,
                })
                .collect();
            assert_eq!(joined, text);
        }
    }

    #[test]
    fn an_address_parts_after_a_separator_that_a_letter_follows() {
        assert_eq!(
            address_parts("sftp:backup@storage.example.net:/srv/restic/laptop"),
            [
                "sftp:", "backup@", "storage.", "example.", "net:/", "srv/", "restic/", "laptop"
            ]
        );
        assert_eq!(
            address_parts("rest:https://backup.example.org/laptop"),
            ["rest:", "https://", "backup.", "example.", "org/", "laptop"]
        );
        assert_eq!(
            address_parts("/srv/home-laptop.password"),
            ["/", "srv/", "home-laptop.", "password"]
        );
    }

    #[test]
    fn a_separator_before_a_digit_another_separator_or_the_end_stays_in_its_part() {
        assert_eq!(address_parts("10.0.0.1:8000/"), ["10.0.0.1:8000/"]);
        assert_eq!(address_parts("s3:"), ["s3:"]);
        assert_eq!(address_parts(""), Vec::<&str>::new());
    }

    #[test]
    fn the_parts_joined_are_the_address_whatever_its_letters() {
        for address in [
            "\u{2068}/srv/données/été.password\u{2069}",
            "sftp:ünïcode@例え.jp:/バックアップ",
            "@:./",
        ] {
            assert_eq!(address_parts(address).concat(), address);
        }
        assert_eq!(
            address_parts("/srv/données/été"),
            ["/", "srv/", "données/", "été"]
        );
    }
}

#[cfg(test)]
mod cell_runs {
    use super::{CellRun, Direction, cell_runs, prose_direction};

    fn placeable<'a>(value: &'a str, trailing: &'a str) -> CellRun<'a> {
        CellRun::Placeable { value, trailing }
    }

    #[test]
    fn a_placeable_takes_the_punctuation_that_closes_on_it() {
        for (text, expected) in [
            (
                "\u{2068}sftp:me@nas:/srv/data\u{2069}, then try again.",
                vec![
                    placeable("\u{2068}sftp:me@nas:/srv/data\u{2069}", ","),
                    CellRun::Words(" then try again."),
                ],
            ),
            (
                "\u{2068}/srv/données\u{2069}。」次へ",
                vec![
                    placeable("\u{2068}/srv/données\u{2069}", "。」"),
                    CellRun::Words("次へ"),
                ],
            ),
            (
                "Read from \u{2068}home\u{2069}.",
                vec![
                    CellRun::Words("Read from "),
                    placeable("\u{2068}home\u{2069}", "."),
                ],
            ),
        ] {
            assert_eq!(cell_runs(text), expected, "{text}");
        }
    }

    #[test]
    fn a_placeable_takes_the_closing_punctuation_of_other_scripts() {
        for mark in [
            "\u{060C}", "\u{061B}", "\u{061F}", "\u{06D4}", "\u{0964}", "\u{FF61}", "\u{FF64}",
            "\u{FF63}", "‼",
        ] {
            let text = format!("\u{2068}/a\u{2069}{mark} b");
            assert_eq!(
                cell_runs(&text),
                vec![placeable("\u{2068}/a\u{2069}", mark), CellRun::Words(" b")],
                "{mark}"
            );
        }
    }

    #[test]
    fn a_space_opening_punctuation_or_the_next_placeable_stays_out_of_a_placeable() {
        for (text, expected) in [
            (
                "\u{2068}/srv/data\u{2069} (read only)",
                vec![
                    placeable("\u{2068}/srv/data\u{2069}", ""),
                    CellRun::Words(" (read only)"),
                ],
            ),
            (
                "\u{2068}/srv/data\u{2069}（読み取り専用）",
                vec![
                    placeable("\u{2068}/srv/data\u{2069}", ""),
                    CellRun::Words("（読み取り専用）"),
                ],
            ),
            (
                "\u{2068}a\u{2069}\u{2068}b\u{2069},",
                vec![
                    placeable("\u{2068}a\u{2069}", ""),
                    placeable("\u{2068}b\u{2069}", ","),
                ],
            ),
            (
                ", \u{2068}a\u{2069}",
                vec![CellRun::Words(", "), placeable("\u{2068}a\u{2069}", "")],
            ),
        ] {
            assert_eq!(cell_runs(text), expected, "{text}");
        }
    }

    #[test]
    fn the_cell_runs_joined_are_the_text() {
        for text in [
            "\u{2068}/srv/données/été.password\u{2069}, which holds no text.",
            "\u{2069}\u{2068}\u{2068}a\u{2069}\u{2069}.,\u{2068}",
            "plain.",
        ] {
            let joined: String = cell_runs(text)
                .into_iter()
                .flat_map(|run| match run {
                    CellRun::Words(words) => [words, ""],
                    CellRun::Placeable { value, trailing } => [value, trailing],
                })
                .collect();
            assert_eq!(joined, text);
        }
    }

    #[test]
    fn the_prose_runs_the_way_its_first_letter_with_a_direction_does() {
        for (text, expected) in [
            (
                "\u{2068}/גיבוי/סיסמה\u{2069}, which the repository’s \u{2068}password\u{2069} refers to.",
                Some(Direction::LeftToRight),
            ),
            (
                "12, ؟ \u{2068}/a\u{2069} גיבוי abc",
                Some(Direction::RightToLeft),
            ),
            (
                "\u{200F}12 \u{2068}/a\u{2069}",
                Some(Direction::RightToLeft),
            ),
            ("\u{200E}גיבוי", Some(Direction::LeftToRight)),
            ("كلمة", Some(Direction::RightToLeft)),
            ("été", Some(Direction::LeftToRight)),
            ("次へ", Some(Direction::LeftToRight)),
        ] {
            assert_eq!(prose_direction(&cell_runs(text)), expected, "{text}");
        }
    }

    #[test]
    fn prose_with_no_letter_that_has_a_direction_has_none() {
        for text in ["\u{2068}גיבוי\u{2069}.", "\u{2068}12\u{2069}, 3 ؟", ""] {
            assert_eq!(prose_direction(&cell_runs(text)), None, "{text}");
        }
    }

    #[test]
    fn a_direction_is_said_as_dir_says_it() {
        assert_eq!(Direction::LeftToRight.attribute(), "ltr");
        assert_eq!(Direction::RightToLeft.attribute(), "rtl");
    }
}

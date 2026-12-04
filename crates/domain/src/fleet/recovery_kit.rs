//! The hub's Recovery Kit (§16, decisions 120, "The recovery key", and 121,
//! "The Recovery Kit"): the recovery seed as a person reads it, 52
//! characters of Crockford base32 in 13 groups of four, and when the kit
//! may be shown in a browser: for 7 days after the seed was made. The
//! person confirms the kit by typing back one group the hub picks at
//! random, and a view and a confirmation are each recorded, never with the
//! seed.

use std::fmt;
use std::net::IpAddr;

use jiff::{SignedDuration, Timestamp};
use zeroize::Zeroizing;

use super::fingerprint::{CROCKFORD, typed_symbols};
use super::keys::{KEY_BYTES, SigningSeed};
use crate::access::SessionDigest;
use crate::execution::next_run::RandomDraw;

/// How long after the recovery seed was made its kit may be shown in a
/// browser. After that only `ladderback recovery-kit`, on the hub's
/// machine, shows it.
pub const KIT_IN_BROWSER_FOR: SignedDuration = SignedDuration::from_hours(7 * 24);

/// How many characters the seed is shown as: 256 bits, 5 to a character.
pub const SEED_CHARACTERS: usize = 52;

/// How many groups of four the seed is shown in.
pub const SEED_GROUPS: usize = SEED_CHARACTERS / 4;

/// The recovery seed as the kit shows it: 52 characters of Crockford base32,
/// upper case. Its `Debug` form never shows it, and it wipes its text when it
/// is dropped (I4).
pub struct SeedText(Zeroizing<String>);

impl SeedText {
    /// The text of `seed`: its 256 bits, most significant first, five to a
    /// character, the last character padded with four zero bits.
    pub fn of(seed: &SigningSeed) -> Self {
        let mut text = Zeroizing::new(String::with_capacity(SEED_CHARACTERS));
        // The bits not yet written, at most 12, in the low end of `held`.
        let mut held: u16 = 0;
        let mut count: u32 = 0;
        for byte in seed.expose() {
            held = (held << 8) | u16::from(*byte);
            count += 8;
            while count >= 5 {
                count -= 5;
                text.push(symbol(held >> count));
            }
        }
        if count > 0 {
            text.push(symbol(held << (5 - count)));
        }
        Self(text)
    }

    /// The 52 characters, with no hyphen.
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// The 13 groups of four, in order.
    pub fn groups(&self) -> impl Iterator<Item = &str> {
        // Every character is ASCII, so each group of four is whole.
        (0..SEED_GROUPS).filter_map(|group| self.0.get(group * 4..group * 4 + 4))
    }

    /// The four characters of `group`.
    pub fn group(&self, group: SeedGroup) -> &str {
        let start = usize::from(group.0.saturating_sub(1)) * 4;
        self.0.get(start..start + 4).unwrap_or_default()
    }

    /// The seed the person typed back from a kit: its 52 characters in any
    /// case, with or without hyphens, spaces and line breaks, with
    /// Crockford's aliases (O for 0, I and L for 1), as `hub-recover` reads
    /// it (decision 120, "Rotation, recovery and the handover chain").
    /// `None` for any other text, and for one whose last character carries
    /// bits past the seed's 256, so each seed is read from one text only.
    pub fn read(text: &str) -> Option<SigningSeed> {
        let mut bytes = Zeroizing::new([0_u8; KEY_BYTES]);
        // The bits not yet written, at most 12, in the low end of `held`.
        let mut held: u16 = 0;
        let mut count: u32 = 0;
        let mut written = 0;
        let mut characters = 0;
        for symbol in typed_symbols(text) {
            let value = CROCKFORD.iter().position(|c| char::from(*c) == symbol)?;
            characters += 1;
            if characters > SEED_CHARACTERS {
                return None;
            }
            held = (held << 5) | u16::try_from(value).ok()?;
            count += 5;
            if count >= 8 {
                count -= 8;
                *bytes.get_mut(written)? = u8::try_from((held >> count) & 0xff).ok()?;
                written += 1;
            }
        }
        let padding = held & ((1 << count) - 1);
        (characters == SEED_CHARACTERS && padding == 0).then(|| SigningSeed::from_bytes(*bytes))
    }

    /// How many characters of a seed `text` holds, read as [`SeedText::read`]
    /// reads them, separators left out: a seed typed line by line is whole
    /// at [`SEED_CHARACTERS`].
    pub fn characters_in(text: &str) -> usize {
        typed_symbols(text).count()
    }
}

/// The number of one of the seed's [`SEED_GROUPS`] groups, from 1: the one
/// the kit's confirmation asks the person to type back (decision 120, "The
/// recovery key").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SeedGroup(u8);

impl SeedGroup {
    /// The group numbered `number`, or `None` when the seed has none.
    pub fn new(number: u8) -> Option<Self> {
        (1..=SEED_GROUPS)
            .contains(&usize::from(number))
            .then_some(Self(number))
    }

    /// The group `draw` picks: each of the [`SEED_GROUPS`] alike, so the
    /// confirmation never asks for the same one each time.
    pub fn drawn(draw: RandomDraw) -> Self {
        let groups = u64::try_from(SEED_GROUPS).unwrap_or(1);
        let index = u8::try_from(draw.below(groups)).unwrap_or(0);
        Self(index + 1)
    }

    /// Its number, from 1.
    pub const fn number(self) -> u8 {
        self.0
    }
}

/// The most bytes a typed group may have: four characters, and room for
/// the spaces and hyphens a paste brings.
pub const MAX_TYPED_GROUP_BYTES: usize = 64;

/// A group of the seed as the person typed or pasted it to confirm the kit.
/// It is part of the root key, so its `Debug` never shows it and it wipes
/// its text when it is dropped (I4).
pub struct TypedGroup(Zeroizing<String>);

impl TypedGroup {
    /// `text` as a typed group, or `None` when it is longer than
    /// [`MAX_TYPED_GROUP_BYTES`]; either way `text` is wiped when dropped.
    pub fn parse(text: String) -> Option<Self> {
        let text = Zeroizing::new(text);
        (text.len() <= MAX_TYPED_GROUP_BYTES).then_some(Self(text))
    }

    /// Whether it is `group` of `seed`: its four characters in any case,
    /// with or without spaces and hyphens, with Crockford's aliases (O for
    /// 0, I and L for 1).
    pub fn is_group_of(&self, seed: &SeedText, group: SeedGroup) -> bool {
        typed_symbols(&self.0).eq(seed.group(group).chars())
    }
}

impl fmt::Debug for TypedGroup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TypedGroup(***)")
    }
}

/// How long the group a confirmation asked for stands: the page asks for
/// it when it loads, and after this asks again.
pub const KIT_GROUP_ASKED_FOR: SignedDuration = SignedDuration::from_mins(10);

/// The most sessions whose asked group is kept at once: the oldest goes
/// first.
pub const MAX_KIT_GROUP_ASKS: usize = 16;

/// The most wrong groups the kit's page takes, from any session, address
/// or password: then only `ladderback recovery-kit --confirm` confirms
/// the kit until the hub restarts, since a right password at sign-in
/// starts the waits a wrong group counts against over (decision 121).
pub const MAX_WRONG_KIT_GROUPS: u32 = 5;

/// One session's asked group, until it lapses.
#[derive(Clone, Debug, PartialEq, Eq)]
struct GroupAsk {
    session: SessionDigest,
    group: SeedGroup,
    lapses_at: Timestamp,
}

/// The groups the kit's confirmation asked each session for, kept by the
/// hub, so the group a confirmation is checked against is the one the hub
/// picked, never one the browser names; and the wrong groups typed back,
/// which nothing but a restart forgets.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KitGroupAsks {
    asks: Vec<GroupAsk>,
    wrong: u32,
}

impl KitGroupAsks {
    /// `session` was asked for `group` at `now`, in place of what it was
    /// asked before. What lapsed by `now` is let go, and beyond
    /// [`MAX_KIT_GROUP_ASKS`] the oldest ask goes.
    pub fn asked(&mut self, session: SessionDigest, group: SeedGroup, now: Timestamp) {
        self.let_go(now);
        self.asks.retain(|ask| ask.session != session);
        let over = (self.asks.len() + 1).saturating_sub(MAX_KIT_GROUP_ASKS);
        self.asks.drain(..over);
        self.asks.push(GroupAsk {
            session,
            group,
            lapses_at: now.saturating_add(KIT_GROUP_ASKED_FOR).unwrap_or(now),
        });
    }

    /// The group `session` was asked for, while that ask stands at `now`.
    pub fn of(&mut self, session: &SessionDigest, now: Timestamp) -> Option<SeedGroup> {
        self.let_go(now);
        self.asks
            .iter()
            .find(|ask| ask.session == *session)
            .map(|ask| ask.group)
    }

    /// Takes out `session`'s ask when it stands at `now` and asks for
    /// `group`, so a group typed back confirms only the ask it answered:
    /// whether it was taken out.
    pub fn taken(&mut self, session: &SessionDigest, group: SeedGroup, now: Timestamp) -> bool {
        self.let_go(now);
        let before = self.asks.len();
        self.asks
            .retain(|ask| ask.session != *session || ask.group != group);
        self.asks.len() < before
    }

    /// A wrong group was typed back with the right password.
    pub fn wrong_group(&mut self) {
        self.wrong = self.wrong.saturating_add(1);
    }

    /// Whether the page confirms no more: [`MAX_WRONG_KIT_GROUPS`] wrong
    /// groups were typed back.
    pub fn page_closed(&self) -> bool {
        self.wrong >= MAX_WRONG_KIT_GROUPS
    }

    /// Lets go of every ask that lapsed by `now`.
    fn let_go(&mut self, now: Timestamp) {
        self.asks.retain(|ask| now < ask.lapses_at);
    }
}

/// How long the step-up that opened the kit's page covers its Download
/// (decision 120, "The recovery key"): after this the page asks for the
/// password again.
pub const KIT_OPENED_FOR: SignedDuration = SignedDuration::from_mins(10);

/// The sessions whose step-up opened the kit's page, kept by the hub, so
/// the kit's Download needs no second step-up while the first one holds.
/// At most [`MAX_KIT_GROUP_ASKS`] sessions are kept, the oldest opening
/// going first.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KitOpenings {
    /// Each session's opening, oldest first, with when it lapses.
    openings: Vec<(SessionDigest, Timestamp)>,
}

impl KitOpenings {
    /// `session`'s step-up opened the kit at `now`, in place of the
    /// opening it had before.
    pub fn opened(&mut self, session: SessionDigest, now: Timestamp) {
        self.let_go(now);
        self.openings.retain(|(opened, _)| *opened != session);
        let over = (self.openings.len() + 1).saturating_sub(MAX_KIT_GROUP_ASKS);
        self.openings.drain(..over);
        let lapses_at = now.saturating_add(KIT_OPENED_FOR).unwrap_or(now);
        self.openings.push((session, lapses_at));
    }

    /// Whether `session`'s step-up still covers the kit's Download at
    /// `now`: for [`KIT_OPENED_FOR`] from when it opened the kit.
    pub fn covers(&mut self, session: &SessionDigest, now: Timestamp) -> bool {
        self.let_go(now);
        self.openings.iter().any(|(opened, _)| opened == session)
    }

    /// Lets go of every opening that lapsed by `now`.
    fn let_go(&mut self, now: Timestamp) {
        self.openings.retain(|(_, lapses_at)| now < *lapses_at);
    }
}

/// The Crockford character of the low five bits of `bits`.
fn symbol(bits: u16) -> char {
    CROCKFORD
        .get(usize::from(bits & 0x1f))
        .copied()
        .map_or('0', char::from)
}

impl fmt::Debug for SeedText {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SeedText(***)")
    }
}

/// Whether a kit whose seed was made at `made_at` may be shown in a browser
/// at `now`: from when it was made until [`KIT_IN_BROWSER_FOR`] later. A
/// seed made after `now`, by a clock that has since gone back, isn't
/// shown: nothing tells how long it has waited.
pub fn kit_shown_in_browser(made_at: Timestamp, now: Timestamp) -> bool {
    made_at <= now && made_at.duration_until(now) < KIT_IN_BROWSER_FOR
}

/// The most views of the kit kept untold: a hub whose daemon stays stopped
/// while the command is run more often than this tells the newest.
pub const MAX_UNTOLD_KIT_VIEWS: usize = 64;

/// The most bytes an operating-system user's name may have.
pub const MAX_OS_USER_BYTES: usize = 64;

/// How the kit was viewed, as `hub.recovery_kit_viewed` names it (§11;
/// decision 120, "The recovery key").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KitWay {
    /// On the kit's page.
    Page,
    /// As the downloaded file.
    Download,
    /// By `ladderback recovery-kit`, on the hub's machine.
    Command,
}

impl KitWay {
    /// Every way, in the order the name of each is checked.
    pub const ALL: [Self; 3] = [Self::Page, Self::Download, Self::Command];

    /// The way's name, as an event and the file of views say it.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::Download => "download",
            Self::Command => "command",
        }
    }

    /// The way `text` names.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|way| way.name() == text)
    }
}

/// The name of the operating-system user who ran `ladderback recovery-kit`:
/// at most [`MAX_OS_USER_BYTES`] bytes, not empty, with no control
/// character and no space, so it reads as one word in a line of views.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct OsUserName(String);

impl OsUserName {
    /// `text` as a user's name, or `None` when it can't be one.
    pub fn parse(text: &str) -> Option<Self> {
        let fits = !text.is_empty()
            && text.len() <= MAX_OS_USER_BYTES
            && !text.chars().any(|c| c.is_control() || c.is_whitespace());
        fits.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Who viewed the kit: the signed-in admin, on the page or by a download,
/// or the operating-system user who ran the command.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum KitViewer {
    Admin,
    OsUser(OsUserName),
}

impl KitViewer {
    /// The name an event gives the viewer: `admin` for the signed-in
    /// admin, and else the operating-system user's name.
    pub fn name(&self) -> &str {
        match self {
            Self::Admin => "admin",
            Self::OsUser(user) => user.as_str(),
        }
    }
}

/// What was done with the kit: viewed, or confirmed, which deletes the
/// hub's copy of the seed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum KitAct {
    Viewed,
    Confirmed,
}

/// One view of the kit, or its confirmation: what, how, when, by whom, and
/// from which peer address, none for the command. A confirmation is made
/// on the page or by the command, never by a download. It holds nothing of
/// the seed (I4).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KitView {
    pub act: KitAct,
    pub way: KitWay,
    pub at: Timestamp,
    pub viewer: KitViewer,
    pub peer: Option<IpAddr>,
}

#[cfg(test)]
mod tests;

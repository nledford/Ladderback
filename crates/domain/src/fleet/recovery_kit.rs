//! The hub's Recovery Kit (§16, decisions 120, "The recovery key", and 121,
//! "The Recovery Kit"): the recovery seed as a person reads it, 52
//! characters of Crockford base32 in 13 groups of four, and when the kit
//! may be shown in a browser: for 7 days after the seed was made.

use std::fmt;
use std::net::IpAddr;

use jiff::{SignedDuration, Timestamp};
use zeroize::Zeroizing;

use super::fingerprint::CROCKFORD;
use super::keys::SigningSeed;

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

/// One view of the kit: how, when, by whom, and from which peer address,
/// none for the command. It holds nothing of the seed (I4).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct KitView {
    pub way: KitWay,
    pub at: Timestamp,
    pub viewer: KitViewer,
    pub peer: Option<IpAddr>,
}

#[cfg(test)]
mod tests;

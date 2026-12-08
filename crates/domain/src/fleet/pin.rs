//! The agent's pin of its hub (§16, decision 120, "The hub key"): what the
//! agent learned at pairing and keeps in `hub-pin`, a text file of
//! `name = value` lines in its data folder, never its database. A reader
//! keeps the names it doesn't know and writes them back, so a newer agent's
//! file survives an older agent that rewrites it.

use super::fingerprint::Fingerprint;
use super::keys::{PublicKey, decode_hex32};
use super::recovery::Recovery;
use super::recovery_chain::Followed;
use super::token::{HubAddress, TokenTls};
use crate::{SignedDuration, Timestamp};

/// The most bytes a pin's text may have. A pin holds a few keys and at most
/// a few dozen addresses; more isn't one.
pub const MAX_PIN_BYTES: usize = 64 * 1024;

const HUB_KEY: &str = "hub-key";
const TLS: &str = "tls";
const RECOVERY_KEY: &str = "recovery-key";
const RECOVERY_NUMBER: &str = "recovery-number";
const GENERATION: &str = "generation";
const ADDRESS: &str = "address";
/// The address the person gave after pairing; optional, so not in `KNOWN`.
/// Its kind is the pin's `tls`: an address of another kind would need a
/// name of its own, so a build that reads this pin still reads that one.
const GIVEN_ADDRESS: &str = "given-address";
/// The certificate key pinned at the address the person gave, when a new
/// key there was pinned alone (§16, decision 186); optional, so not in
/// `KNOWN`. A build that doesn't read it checks that address against
/// `tls`.
const GIVEN_TLS: &str = "given-tls";
/// When a token last paired this machine with the hub; optional, as a pin
/// written before it was kept has none, so not in `KNOWN`.
const PAIRED_AT: &str = "paired-at";
/// The recovery key the machine followed from, then the one it led to;
/// optional, so not in `KNOWN`. A reader uses it only while the second is
/// the pin's `recovery-key`: an older build that followed on writes it
/// back as it was (decision 185).
const FOLLOWED_FROM: &str = "followed-from";
/// A second recovery from the key followed from, in `hub-recoveries`' line
/// format, then when the machine first saw it; optional, so not in `KNOWN`.
const FORK: &str = "fork";

/// How long after a token paired this machine its pairing is fresh: while
/// the hub holds it pending then, it asks again every few seconds, so its
/// person's approval reaches it at once (§7.2; #1665).
pub const FRESH_PAIRING: SignedDuration = SignedDuration::from_mins(15);

/// The names this build reads, in the order it writes them.
const KNOWN: [&str; 6] = [
    HUB_KEY,
    TLS,
    RECOVERY_KEY,
    RECOVERY_NUMBER,
    GENERATION,
    ADDRESS,
];

/// The value of `tls` for a hub behind a certificate authority's
/// certificate; a pinned certificate's is its fingerprint in full hex.
const TLS_CA: &str = "ca";

/// What an agent pins of its hub.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HubPin {
    /// The hub key every message of the hub is checked against.
    pub hub_key: PublicKey,
    /// How the hub's TLS certificate is checked at the token's address,
    /// and at the address the person gave unless a key was pinned there
    /// alone.
    pub tls: TokenTls,
    /// The recovery key, which only a rotation it signs itself replaces.
    pub recovery_key: PublicKey,
    /// The highest recovery number followed; 0 before any.
    pub recovery_number: u32,
    /// The hub's generation floor for the pinned key: a lower one is
    /// refused (`generation-lower`).
    pub generation: u64,
    /// The address in the pairing token.
    pub address: HubAddress,
    /// The address the person gave this machine for its hub after pairing
    /// (`ladderback pair <address>`), kept once the hub proved its key
    /// there. It is tried before the token's, with the same `tls` unless a
    /// key was pinned there alone.
    pub given_address: Option<HubAddress>,
    /// The certificate key pinned at the given address alone, once a new
    /// key at one of the two addresses was pinned (§16, decision 186).
    given_tls: Option<Fingerprint>,
    /// When a token last paired this machine with this hub, on the
    /// machine's clock; none in a pin kept before it was.
    pub paired_at: Option<Timestamp>,
    /// The recovery key the machine followed from, bound to the recovery
    /// key it led to: [`HubPin::followed_from`] reads it only while that
    /// is the pinned one.
    followed_from: Option<(PublicKey, PublicKey)>,
    /// The first forked recovery the machine saw, kept until a token pairs
    /// it again.
    fork: Option<KeptFork>,
    /// The lines whose names this build doesn't know, in their order.
    unknown: Vec<(String, String)>,
}

/// A forked recovery a machine saw: a second recovery from the recovery
/// key it followed from, which hands the hub over to another key, and when
/// the machine first saw it, on its own clock (decision 185). Its rotation
/// is kept whole, so it can be checked again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptFork {
    pub recovery: Recovery,
    pub seen_at: Timestamp,
}

/// Why text isn't a pin this build can read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinRefused {
    /// More than [`MAX_PIN_BYTES`], as read or as it would be written.
    TooLong,
    /// The line, counted from 1, isn't blank and isn't `name = value` with
    /// a name of lower-case letters, digits and hyphens.
    Malformed { line: usize },
    /// A name this build reads is given twice.
    Repeated { name: &'static str },
    /// A name this build needs is missing.
    Missing { name: &'static str },
    /// A name this build reads has a value it can't read.
    Unreadable { name: &'static str },
    /// A name's value contradicts the pin's other lines: a `given-tls`
    /// with no `given-address`, or with the token's own (decision 186).
    Contradicts { name: &'static str },
}

impl HubPin {
    /// A pin made at pairing: no recovery followed yet, and the hub's first
    /// generation, 1 (§16, decision 120, "Scope").
    pub fn new(
        hub_key: PublicKey,
        tls: TokenTls,
        recovery_key: PublicKey,
        address: HubAddress,
    ) -> Self {
        Self {
            hub_key,
            tls,
            recovery_key,
            recovery_number: 0,
            generation: 1,
            address,
            given_address: None,
            given_tls: None,
            paired_at: None,
            followed_from: None,
            fork: None,
            unknown: Vec::new(),
        }
    }

    /// Reads a pin. Blank lines are skipped; a name this build doesn't
    /// know is kept with its value, which [`HubPin::to_text`] writes back.
    /// A pin whose text as written would be past [`MAX_PIN_BYTES`] is
    /// refused too, so every pin read can be written and read again.
    pub fn parse(text: &str) -> Result<Self, PinRefused> {
        if text.len() > MAX_PIN_BYTES {
            return Err(PinRefused::TooLong);
        }
        let mut read = Read::default();
        for (index, line) in text.split('\n').enumerate() {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.trim().is_empty() {
                continue;
            }
            let malformed = PinRefused::Malformed { line: index + 1 };
            let (name, value) = line.split_once('=').ok_or(malformed)?;
            let (name, value) = (name.trim(), value.trim());
            if !is_name(name) {
                return Err(malformed);
            }
            read.line(name, value)?;
        }
        let pin = read.finish()?;
        if pin.to_text().len() > MAX_PIN_BYTES {
            return Err(PinRefused::TooLong);
        }
        Ok(pin)
    }

    /// The pin's text: the names this build knows in a fixed order, then
    /// every line it didn't know, as it was read, each ended by a line break.
    pub fn to_text(&self) -> String {
        let tls = match &self.tls {
            TokenTls::Ca => TLS_CA.to_owned(),
            TokenTls::Pinned(fingerprint) => fingerprint.full_hex(),
        };
        let known = [
            (HUB_KEY, self.hub_key.to_hex()),
            (TLS, tls),
            (RECOVERY_KEY, self.recovery_key.to_hex()),
            (RECOVERY_NUMBER, self.recovery_number.to_string()),
            (GENERATION, self.generation.to_string()),
            (ADDRESS, self.address.as_str().to_owned()),
        ];
        let given = self
            .given_address
            .iter()
            .map(|address| (GIVEN_ADDRESS, address.as_str().to_owned()));
        let given_tls = self.given_tls.iter().map(|key| (GIVEN_TLS, key.full_hex()));
        let paired = self.paired_at.iter().map(|at| (PAIRED_AT, at.to_string()));
        let unknown = self
            .unknown
            .iter()
            .map(|(name, value)| (name.as_str(), value.clone()));
        known
            .into_iter()
            .chain(given)
            .chain(given_tls)
            .chain(paired)
            .chain(unknown)
            .map(|(name, value)| format!("{name} = {value}\n"))
            .collect()
    }

    /// The addresses to try, in order: the one the person gave, then the
    /// token's, which nothing removes (decision 120, "Addresses and the
    /// transport statement").
    pub fn addresses(&self) -> impl Iterator<Item = &HubAddress> {
        self.given_of_its_own()
            .into_iter()
            .chain(std::iter::once(&self.address))
    }

    /// The address the person gave, unless it is the token's own: a pin
    /// read with that as its given address holds the token's alone.
    fn given_of_its_own(&self) -> Option<&HubAddress> {
        self.given_address
            .as_ref()
            .filter(|given| **given != self.address)
    }

    /// Keeps `address` as the one the person gave; the token's own address
    /// is always kept, so giving it drops the other. A newly given address
    /// is checked with the pin's `tls`. Says whether the pin changed; one
    /// that would be written past [`MAX_PIN_BYTES`] is refused and kept as
    /// it was.
    pub fn give_address(&mut self, address: HubAddress) -> Result<bool, PinRefused> {
        let given = (address != self.address).then_some(address);
        if given == self.given_address {
            return Ok(false);
        }
        self.replace_with(Self {
            given_address: given,
            given_tls: None,
            ..self.clone()
        })?;
        Ok(true)
    }

    /// Keeps `at` as when a token last paired this machine with the hub. A
    /// pin that would be written past [`MAX_PIN_BYTES`] is refused and kept
    /// as it was.
    pub fn mark_paired(&mut self, at: Timestamp) -> Result<(), PinRefused> {
        let kept = self.paired_at.replace(at);
        if self.to_text().len() > MAX_PIN_BYTES {
            self.paired_at = kept;
            return Err(PinRefused::TooLong);
        }
        Ok(())
    }

    /// Follows `followed`, the recovery the chain from the pinned recovery
    /// key reaches (§16, decision 120, "Rotation, recovery and the handover
    /// chain"): its hub key, recovery key and number take the pinned ones'
    /// place, and the generation floor starts again at the first
    /// generation, so a floor a leaked key raised is gone. The token's
    /// address, the one the person gave and when it paired stay. A pin that
    /// would be written past [`MAX_PIN_BYTES`] is refused and kept as it
    /// was.
    pub fn follow(&mut self, followed: Followed) -> Result<(), PinRefused> {
        self.replace_with(Self {
            hub_key: followed.hub_key,
            recovery_key: followed.recovery_key,
            recovery_number: followed.number,
            generation: 1,
            ..self.clone()
        })
    }

    /// The recovery key the machine followed from to the pinned one, none
    /// when it didn't keep one, or the one it kept led to another key than
    /// the pinned one.
    pub fn followed_from(&self) -> Option<PublicKey> {
        let _ = (FOLLOWED_FROM, FORK);
        todo!()
    }

    /// Learns the recovery key the machine followed from out of
    /// `recoveries`, the list of a hub that proved the pinned hub key on
    /// this connection: the key that signed the last recovery handing over
    /// to the pinned recovery key, when the pin keeps none for it. A machine
    /// paired with a token after a recovery so knows the kit it came from.
    /// Says whether the pin changed; one that would be written past
    /// [`MAX_PIN_BYTES`] is refused and kept as it was.
    pub fn learn_followed_from(&mut self, recoveries: &[Recovery]) -> Result<bool, PinRefused> {
        let _ = recoveries;
        todo!()
    }

    /// The forked recovery the machine saw, while it keeps it.
    pub fn fork(&self) -> Option<&KeptFork> {
        todo!()
    }

    /// Keeps `recovery`, a forked recovery first seen `at`, unless the pin
    /// keeps one already: the first is kept, as a second changes nothing
    /// the person does. Says whether the pin changed; one that would be
    /// written past [`MAX_PIN_BYTES`] is refused and kept as it was.
    pub fn keep_fork(&mut self, recovery: Recovery, at: Timestamp) -> Result<bool, PinRefused> {
        let _ = (recovery, at);
        todo!()
    }

    /// Lets go of the forked recovery, as a token pairing the machine again
    /// says which hub the person keeps. Says whether the pin kept one.
    pub fn end_fork(&mut self) -> bool {
        todo!()
    }

    /// Becomes `pin`, unless its text is past [`MAX_PIN_BYTES`].
    fn replace_with(&mut self, pin: Self) -> Result<(), PinRefused> {
        if pin.to_text().len() > MAX_PIN_BYTES {
            return Err(PinRefused::TooLong);
        }
        *self = pin;
        Ok(())
    }

    /// Whether the pairing is fresh at `now`: less than [`FRESH_PAIRING`]
    /// after it, and not before it, as on a clock set back since. A pin
    /// that doesn't say when it paired is never fresh.
    pub fn fresh_at(&self, now: Timestamp) -> bool {
        self.paired_at.is_some_and(|at| {
            let since = now.duration_since(at);
            !since.is_negative() && since < FRESH_PAIRING
        })
    }

    /// How the hub's TLS certificate is checked at `address`: the key
    /// pinned at the address the person gave alone, when one was, and the
    /// pin's `tls` at any other.
    pub fn tls_at(&self, address: &HubAddress) -> TokenTls {
        match (self.tls, self.given_tls) {
            (TokenTls::Pinned(_), Some(key)) if self.given_of_its_own() == Some(address) => {
                TokenTls::Pinned(key)
            }
            (tls, _) => tls,
        }
    }

    /// Pins `key` as the hub's certificate key at `address`, one of the
    /// pin's own, once the hub's proof on a session that presented it held
    /// (§16, decision 186); the pin's other address keeps the key it had.
    /// An address the pin doesn't hold, or a pin behind a CA certificate,
    /// is never pinned. Says whether the pin changed; one that would be
    /// written past [`MAX_PIN_BYTES`] is refused and kept as it was.
    pub fn repin(&mut self, address: &HubAddress, key: Fingerprint) -> Result<bool, PinRefused> {
        let TokenTls::Pinned(pinned) = self.tls else {
            return Ok(false);
        };
        let mut pin = self.clone();
        if *address == self.address {
            if self.given_of_its_own().is_some() {
                pin.given_tls = Some(self.given_tls.unwrap_or(pinned));
            }
            pin.tls = TokenTls::Pinned(key);
        } else if self.given_of_its_own() == Some(address) {
            pin.given_tls = Some(key);
        } else {
            return Ok(false);
        }
        if pin.given_tls.map(TokenTls::Pinned) == Some(pin.tls) {
            pin.given_tls = None;
        }
        if pin == *self {
            return Ok(false);
        }
        self.replace_with(pin)?;
        Ok(true)
    }
}

/// A name of lower-case ASCII letters, digits and hyphens.
fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// What a pin's lines have given so far.
#[derive(Default)]
struct Read {
    hub_key: Option<PublicKey>,
    tls: Option<TokenTls>,
    recovery_key: Option<PublicKey>,
    recovery_number: Option<u32>,
    generation: Option<u64>,
    address: Option<HubAddress>,
    given_address: Option<HubAddress>,
    given_tls: Option<Fingerprint>,
    paired_at: Option<Timestamp>,
    unknown: Vec<(String, String)>,
}

impl Read {
    fn line(&mut self, name: &str, value: &str) -> Result<(), PinRefused> {
        if name == GIVEN_ADDRESS {
            let unreadable = PinRefused::Unreadable {
                name: GIVEN_ADDRESS,
            };
            let address = HubAddress::parse(value).map_err(|_| unreadable)?;
            return set(&mut self.given_address, GIVEN_ADDRESS, address);
        }
        if name == GIVEN_TLS {
            let unreadable = PinRefused::Unreadable { name: GIVEN_TLS };
            let Some(TokenTls::Pinned(key)) = tls(value) else {
                return Err(unreadable);
            };
            return set(&mut self.given_tls, GIVEN_TLS, key);
        }
        if name == PAIRED_AT {
            let unreadable = PinRefused::Unreadable { name: PAIRED_AT };
            let at = value.parse().map_err(|_| unreadable)?;
            return set(&mut self.paired_at, PAIRED_AT, at);
        }
        let Some(known) = KNOWN.into_iter().find(|known| *known == name) else {
            self.unknown.push((name.to_owned(), value.to_owned()));
            return Ok(());
        };
        let unreadable = PinRefused::Unreadable { name: known };
        match known {
            HUB_KEY => set(&mut self.hub_key, known, key(value).ok_or(unreadable)?),
            TLS => set(&mut self.tls, known, tls(value).ok_or(unreadable)?),
            RECOVERY_KEY => set(&mut self.recovery_key, known, key(value).ok_or(unreadable)?),
            RECOVERY_NUMBER => set(
                &mut self.recovery_number,
                known,
                number(value).ok_or(unreadable)?,
            ),
            GENERATION => set(
                &mut self.generation,
                known,
                number(value).ok_or(unreadable)?,
            ),
            _ => set(
                &mut self.address,
                known,
                HubAddress::parse(value).map_err(|_| unreadable)?,
            ),
        }
    }

    /// The pin the lines gave. A `given-tls` needs a `given-address` other
    /// than the token's: the key is pinned there alone.
    fn finish(self) -> Result<HubPin, PinRefused> {
        let missing = |name| PinRefused::Missing { name };
        let pin = HubPin {
            hub_key: self.hub_key.ok_or(missing(HUB_KEY))?,
            tls: self.tls.ok_or(missing(TLS))?,
            recovery_key: self.recovery_key.ok_or(missing(RECOVERY_KEY))?,
            recovery_number: self.recovery_number.ok_or(missing(RECOVERY_NUMBER))?,
            generation: self.generation.ok_or(missing(GENERATION))?,
            address: self.address.ok_or(missing(ADDRESS))?,
            given_address: self.given_address,
            given_tls: self.given_tls,
            paired_at: self.paired_at,
            followed_from: None,
            fork: None,
            unknown: self.unknown,
        };
        if pin.given_tls.is_some() && pin.given_of_its_own().is_none() {
            return Err(PinRefused::Contradicts { name: GIVEN_TLS });
        }
        Ok(pin)
    }
}

/// Sets a name's value, refusing it a second time.
fn set<T>(slot: &mut Option<T>, name: &'static str, value: T) -> Result<(), PinRefused> {
    if slot.is_some() {
        return Err(PinRefused::Repeated { name });
    }
    *slot = Some(value);
    Ok(())
}

fn key(value: &str) -> Option<PublicKey> {
    PublicKey::from_hex(value).ok()
}

fn tls(value: &str) -> Option<TokenTls> {
    if value == TLS_CA {
        return Some(TokenTls::Ca);
    }
    let mut digest = [0; 32];
    decode_hex32(value, &mut digest).then(|| TokenTls::Pinned(Fingerprint::from_digest(digest)))
}

/// Decimal digits alone, as a `u64`.
fn number<T: std::str::FromStr>(value: &str) -> Option<T> {
    if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    value.parse().ok()
}

#[cfg(test)]
mod tests;

//! The agent's pin of its hub (§16, decision 120, "The hub key"): what the
//! agent learned at pairing and keeps in `hub-pin`, a text file of
//! `name = value` lines in its data folder, never its database. A reader
//! keeps the names it doesn't know and writes them back, so a newer agent's
//! file survives an older agent that rewrites it.

use super::fingerprint::Fingerprint;
use super::hostname::Hostname;
use super::keys::{PublicKey, Signature, decode_hex32};
use super::recovery::Recovery;
use super::recovery_chain::{Followed, fork_against};
use super::signed::SignedBytes;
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
/// This machine's consent to the pinned hub's commands, bound to the hub
/// key's fingerprint; optional, so not in `KNOWN`. A pin written before
/// consent was kept has none, and takes no commands until consent is given.
const CONSENT: &str = "consent";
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
/// The name the hub registered this machine under when a token last paired
/// it, which its `Hello` carries (#2179); optional, as a pin written before
/// it was kept has none, so not in `KNOWN`.
const PAIRED_AS: &str = "paired-as";
/// The recovery key the machine followed from, then the one it led to,
/// then the number of the recovery that led to it; optional, so not in
/// `KNOWN`. A reader uses it only while the second is the pin's
/// `recovery-key`: an older build that followed on writes it back as it
/// was (decision 212).
const FOLLOWED_FROM: &str = "followed-from";
/// A second recovery from the key followed from, in `hub-recoveries`' line
/// format, then when the machine first saw it, then, when the machine
/// followed one of the two hubs, the branch it followed; optional, so not
/// in `KNOWN`.
const FORK: &str = "fork";
/// Beside a `fork`, the recovery of the other hub of two the machine
/// followed neither of, in `hub-recoveries`' line format (decision 212).
const FORK_BESIDE: &str = "fork-beside";
/// The last fork a token ended: the recovery key the hub the person stopped
/// was recovered from, then the one it was handed to (decision 212).
const FORK_ENDED: &str = "fork-ended";
/// That the machine told its notification rules of the fork it keeps: the
/// fork's identity, [`ForkId`], as the two recovery keys in ascending
/// order, then when it was first seen. Read only while it is the kept
/// fork's; an unreadable value reads as none (decision 212).
const FORK_TOLD: &str = "fork-told";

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
    /// The fingerprint of the hub key this machine consents to commands
    /// from; `None` before the person gives consent, and bound to one hub
    /// key so a recovery to another key starts with none.
    consent: Option<Fingerprint>,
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
    /// The name the hub registered this machine under when a token last
    /// paired it; none in a pin kept before it was.
    paired_as: Option<Hostname>,
    /// A `paired-as` value this build doesn't read as a hostname, as a
    /// later build's rules may name none: read as no name, and written back
    /// as it was until the machine pairs under another.
    paired_as_unread: Option<String>,
    /// The recovery key the machine followed from, bound to the recovery
    /// key it led to, with the number of the recovery that led to it:
    /// [`HubPin::followed_from`] reads it only while that is the pinned
    /// one.
    followed_from: Option<(PublicKey, PublicKey, u32)>,
    /// The first forked recovery the machine saw, kept until a token pairs
    /// it again.
    fork: Option<Box<KeptFork>>,
    /// The recovery beside the fork, when the machine followed neither of
    /// two hubs: a token from either hub ends the fork.
    fork_beside: Option<Box<Recovery>>,
    /// Beside a fork with nothing beside it, the branch the machine
    /// followed of the two, as the recovery key it was recovered from and
    /// the one it was handed to, kept in the `fork` line: a token from the
    /// fork's hub stops that branch, whatever the machine followed on to
    /// since.
    fork_followed: Option<(PublicKey, PublicKey)>,
    /// The last fork a token ended, as the recovery key the stopped hub was
    /// recovered from and the one it was handed to: never raised again.
    fork_ended: Option<(PublicKey, PublicKey)>,
    /// The fork the machine told its rules of, from a `fork-told` line.
    fork_told: Option<ForkId>,
    /// The lines whose names this build doesn't know, in their order.
    unknown: Vec<(String, String)>,
}

/// A forked recovery a machine saw: a second recovery from the recovery
/// key it followed from, which hands the hub over to another key, and when
/// the machine first saw it, on its own clock (decision 212). Its rotation
/// is kept whole, so it can be checked again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeptFork {
    pub recovery: Recovery,
    pub seen_at: Timestamp,
}

/// The two hubs of a forked recovery the machine keeps, as everything that
/// tells the person names them (decision 212): the hub it follows, or, when
/// it follows neither, the hub beside the fork, with its recovery's number,
/// then the fork's hub and number, and when the machine first saw them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForkedHubs {
    pub hub: PublicKey,
    pub number: u32,
    pub other: PublicKey,
    pub other_number: u32,
    pub seen_at: Timestamp,
    pub follows_neither: bool,
}

/// Which fork a machine kept, as `hub.forked` is told once for it: the
/// recovery keys the two recoveries handed over to, in ascending order,
/// and when the machine first saw them. Settling which hub it follows
/// keeps the same two keys, and two forks seen at one instant differ by
/// their keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ForkId {
    keys: (PublicKey, PublicKey),
    seen_at: Timestamp,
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
            consent: None,
            given_address: None,
            given_tls: None,
            paired_at: None,
            paired_as: None,
            paired_as_unread: None,
            followed_from: None,
            fork: None,
            fork_beside: None,
            fork_followed: None,
            fork_ended: None,
            fork_told: None,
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
        let paired_as = self
            .paired_as
            .as_ref()
            .map(|name| name.as_str().to_owned())
            .or_else(|| self.paired_as_unread.clone())
            .map(|name| (PAIRED_AS, name));
        let consent = self
            .consent
            .map(|fingerprint| (CONSENT, fingerprint.full_hex()));
        let followed_from = self.followed_from.iter().map(|(from, to, number)| {
            let value = format!("{} {} {number}", from.to_hex(), to.to_hex());
            (FOLLOWED_FROM, value)
        });
        let fork = self.fork.iter().map(|fork| {
            let line = fork.recovery.line(None);
            let line = line.strip_suffix('\n').unwrap_or(&line);
            let followed = self.fork_followed.map_or_else(String::new, |(from, to)| {
                format!(", {} {}", from.to_hex(), to.to_hex())
            });
            (FORK, format!("{line}, {}{followed}", fork.seen_at))
        });
        let beside = self.fork_beside.iter().map(|beside| {
            let line = beside.line(None);
            (
                FORK_BESIDE,
                line.strip_suffix('\n').unwrap_or(&line).to_owned(),
            )
        });
        let ended = self.fork_ended.iter().map(|(old, new)| {
            let value = format!("{} {}", old.to_hex(), new.to_hex());
            (FORK_ENDED, value)
        });
        // Only while it marks the fork kept: one left after the fork ended,
        // or naming another, would mark nothing, and is dropped.
        let told = self
            .fork_told
            .filter(|told| self.fork_id() == Some(*told))
            .map(|told| {
                let (low, high) = told.keys;
                let value = format!("{} {} {}", low.to_hex(), high.to_hex(), told.seen_at);
                (FORK_TOLD, value)
            });
        let unknown = self
            .unknown
            .iter()
            .map(|(name, value)| (name.as_str(), value.clone()));
        known
            .into_iter()
            .chain(given)
            .chain(given_tls)
            .chain(paired)
            .chain(paired_as)
            .chain(consent)
            .chain(followed_from)
            .chain(fork)
            .chain(beside)
            .chain(ended)
            .chain(told)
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
            consent: None,
            followed_from: Some((followed.from, followed.recovery_key, followed.number)),
            ..self.clone()
        })
    }

    /// The recovery key the machine followed from to the pinned one, none
    /// when it didn't keep one, or the one it kept led to another key than
    /// the pinned one.
    pub fn followed_from(&self) -> Option<PublicKey> {
        self.followed().map(|(from, _)| from)
    }

    /// The number of the recovery that led from [`HubPin::followed_from`]
    /// to the pinned recovery key, while that is kept.
    pub fn followed_number(&self) -> Option<u32> {
        self.followed().map(|(_, number)| number)
    }

    fn followed(&self) -> Option<(PublicKey, u32)> {
        self.followed_from
            .filter(|(_, to, _)| *to == self.recovery_key)
            .map(|(from, _, number)| (from, number))
    }

    /// Learns the recovery key the machine followed from out of
    /// `recoveries`, the list of the hub a token just paired it with, which
    /// proved its hub key there: the key that signed the last recovery
    /// handing over to the pinned recovery key, when the pin keeps none for
    /// it. A machine paired with a token after a recovery so knows the kit
    /// it came from; an ordinary connection learns nothing, so a leaked hub
    /// key can't plant a key (decision 212). Says whether the pin changed;
    /// one that would be written past [`MAX_PIN_BYTES`] is refused and kept
    /// as it was.
    pub fn learn_followed_from(&mut self, recoveries: &[Recovery]) -> Result<bool, PinRefused> {
        if self.followed_from().is_some() {
            return Ok(false);
        }
        let Some(last) = recoveries
            .iter()
            .rfind(|recovery| recovery.new_recovery_key == self.recovery_key)
        else {
            return Ok(false);
        };
        self.replace_with(Self {
            followed_from: Some((last.old_recovery_key, self.recovery_key, last.number)),
            ..self.clone()
        })?;
        Ok(true)
    }

    /// The recovery of `recoveries`, a hub's list, that forks the chain at
    /// the key the machine followed from ([`fork_against`]), but for the
    /// fork a token ended, which the person settled (decision 212).
    pub fn fork_in(
        &self,
        recoveries: &[Recovery],
        verifies: impl Fn(&PublicKey, &SignedBytes, &Signature) -> bool,
    ) -> Option<Recovery> {
        let from = self.followed_from()?;
        let unsettled = recoveries
            .iter()
            .filter(|recovery| self.fork_ended != Some(branch(recovery)));
        fork_against(from, self.recovery_key, unsettled, verifies)
    }

    /// The forked recovery the machine saw, while it keeps it.
    pub fn fork(&self) -> Option<&KeptFork> {
        self.fork.as_deref()
    }

    /// The recovery beside the fork, of the other of two hubs the machine
    /// followed neither of, while it keeps it.
    pub fn fork_beside(&self) -> Option<&Recovery> {
        self.fork_beside.as_deref()
    }

    /// The two hubs of the forked recovery the machine keeps, none while
    /// it keeps none.
    pub fn forked_hubs(&self) -> Option<ForkedHubs> {
        let fork = self.fork()?;
        let (hub, number, follows_neither) = match self.fork_beside() {
            Some(beside) => (beside.new_hub_key, beside.number, true),
            None => (
                self.hub_key,
                self.followed_number().unwrap_or(self.recovery_number),
                false,
            ),
        };
        Some(ForkedHubs {
            hub,
            number,
            other: fork.recovery.new_hub_key,
            other_number: fork.recovery.number,
            seen_at: fork.seen_at,
            follows_neither,
        })
    }

    /// The identity of the fork the pin keeps, none while it keeps none:
    /// the fork's recovery key and the other hub's, the one beside it or
    /// the branch followed, in ascending order, with when it was first
    /// seen. A `fork` line kept with neither, as one edited by hand, gives
    /// its own key twice.
    pub fn fork_id(&self) -> Option<ForkId> {
        let fork = self.fork()?;
        let ours = fork.recovery.new_recovery_key;
        let theirs = self
            .fork_beside()
            .map(|beside| beside.new_recovery_key)
            .or(self.fork_followed.map(|(_, to)| to))
            .unwrap_or(ours);
        let keys = if ours.as_bytes() <= theirs.as_bytes() {
            (ours, theirs)
        } else {
            (theirs, ours)
        };
        Some(ForkId {
            keys,
            seen_at: fork.seen_at,
        })
    }

    /// The fork the pin keeps and hasn't marked told, with its two hubs:
    /// a `fork-told` of another fork counts as none.
    pub fn fork_to_tell(&self) -> Option<(ForkId, ForkedHubs)> {
        let id = self.fork_id()?;
        if self.fork_told == Some(id) {
            return None;
        }
        Some((id, self.forked_hubs()?))
    }

    /// Marks `id` told, while it is the kept fork's. Says whether the pin
    /// changed; one that would be written past [`MAX_PIN_BYTES`] is refused
    /// and kept as it was.
    pub fn mark_fork_told(&mut self, id: ForkId) -> Result<bool, PinRefused> {
        if self.fork_id() != Some(id) || self.fork_told == Some(id) {
            return Ok(false);
        }
        self.replace_with(Self {
            fork_told: Some(id),
            ..self.clone()
        })?;
        Ok(true)
    }

    /// Keeps `recovery`, a forked recovery first seen `at`, unless the pin
    /// keeps one already: the first is kept, as a second changes nothing
    /// the person does. Says whether the pin changed; one that would be
    /// written past [`MAX_PIN_BYTES`] is refused and kept as it was.
    pub fn keep_fork(&mut self, recovery: Recovery, at: Timestamp) -> Result<bool, PinRefused> {
        self.keep_fork_beside(recovery, None, at)
    }

    /// [`HubPin::keep_fork`], with `beside`, the recovery of the other of
    /// two hubs the machine followed neither of, so a token from either
    /// ends the fork (decision 212).
    pub fn keep_fork_beside(
        &mut self,
        recovery: Recovery,
        beside: Option<Recovery>,
        at: Timestamp,
    ) -> Result<bool, PinRefused> {
        if self.fork.is_some() {
            return Ok(false);
        }
        let followed = match beside {
            Some(_) => None,
            None => self.followed_from().map(|from| (from, self.recovery_key)),
        };
        self.replace_with(Self {
            fork: Some(Box::new(KeptFork {
                recovery,
                seen_at: at,
            })),
            fork_beside: beside.map(Box::new),
            fork_followed: followed,
            ..self.clone()
        })?;
        Ok(true)
    }

    /// Once the machine follows `recoveries`, the list of one of two hubs
    /// it followed neither of, the fork it keeps is the other's: the
    /// recovery it now follows gives way to the one beside it, and is kept
    /// as the branch followed (decision 212). The pin only shrinks.
    pub fn settle_fork(&mut self, recoveries: &[Recovery]) {
        let Some(beside) = self.fork_beside.take() else {
            return;
        };
        let Some(fork) = self.fork.as_mut() else {
            return;
        };
        if recoveries.contains(&fork.recovery) {
            self.fork_followed = Some(branch(&fork.recovery));
            fork.recovery = *beside;
        } else {
            self.fork_followed = Some(branch(&beside));
        }
    }

    /// Whether a token for the hub of `hub_key` pairs this machine again
    /// without `ladderback unpair`: the pinned hub, or, while it keeps a
    /// fork, either hub of it (decision 212).
    pub fn pairs_with(&self, hub_key: &PublicKey) -> bool {
        *hub_key == self.hub_key
            || self
                .fork
                .as_ref()
                .is_some_and(|fork| fork.recovery.new_hub_key == *hub_key)
            || self
                .fork_beside
                .as_ref()
                .is_some_and(|beside| beside.new_hub_key == *hub_key)
    }

    /// Lets go of the forked recovery, as a token from the pinned hub says
    /// the person keeps it, and remembers the other hub's recovery, so it
    /// is never raised again. Says whether the pin kept one.
    pub fn end_fork(&mut self) -> bool {
        let Some(fork) = self.fork.take() else {
            return false;
        };
        self.fork_beside = None;
        self.fork_followed = None;
        self.fork_ended = Some(branch(&fork.recovery));
        self.fork_told = None;
        true
    }

    /// For a new pin a token made for a hub of the fork `before` kept:
    /// remembers the recovery of the hub the person stops, the other one,
    /// so it is never raised again (decision 212). That is the branch the
    /// machine followed when it kept the fork, not the one it follows now:
    /// a recovery of that hub since doesn't make the fork new.
    pub fn moved_from(&mut self, before: &Self) {
        let Some(fork) = before.fork() else {
            return;
        };
        self.fork_ended = if fork.recovery.new_hub_key == self.hub_key {
            before.fork_beside().map(branch).or(before.fork_followed)
        } else {
            Some(branch(&fork.recovery))
        };
    }

    /// Becomes `pin`, unless its text is past [`MAX_PIN_BYTES`].
    fn replace_with(&mut self, pin: Self) -> Result<(), PinRefused> {
        if pin.to_text().len() > MAX_PIN_BYTES {
            return Err(PinRefused::TooLong);
        }
        *self = pin;
        Ok(())
    }

    /// Whether this pin lets its pinned hub run and cancel backups and
    /// read their run logs: its `consent` line names that hub's key's
    /// fingerprint.
    pub fn consents_to_commands(&self) -> bool {
        self.consent == Some(Fingerprint::of_key(&self.hub_key))
    }

    /// Whether this pin lets the hub of `hub_key` run and cancel backups
    /// and read their run logs: it pins that hub, and consents to it. A hub
    /// the machine no longer pins is never let by the consent to the one
    /// that took its place (decision 259).
    pub fn consents_to_commands_of(&self, hub_key: &PublicKey) -> bool {
        self.hub_key == *hub_key && self.consents_to_commands()
    }

    /// Grants or withdraws this machine's consent to its pinned hub's
    /// commands, binding a grant to that hub's key's fingerprint. Says
    /// whether the pin changed.
    pub fn set_commands_consent(&mut self, granted: bool) -> Result<bool, PinRefused> {
        let consent = granted.then(|| Fingerprint::of_key(&self.hub_key));
        if consent == self.consent {
            return Ok(false);
        }
        self.replace_with(Self {
            consent,
            ..self.clone()
        })?;
        Ok(true)
    }

    /// The name the hub registered this machine under when a token last
    /// paired it, which its `Hello` carries (#2179); none in a pin kept
    /// before it was.
    pub fn paired_as(&self) -> Option<&Hostname> {
        self.paired_as.as_ref()
    }

    /// The `paired-as` value this build doesn't read as a hostname, which
    /// [`HubPin::paired_as`] then reads as none, so the machine keeps its
    /// pin over a name (#2179).
    pub fn paired_as_unread(&self) -> Option<&str> {
        self.paired_as_unread.as_deref()
    }

    /// Keeps `hostname` as the name the hub registered this machine under.
    /// Says whether the pin changed; one that would be written past
    /// [`MAX_PIN_BYTES`] is refused and kept as it was.
    pub fn pair_as(&mut self, hostname: Hostname) -> Result<bool, PinRefused> {
        if self.paired_as.as_ref() == Some(&hostname) {
            return Ok(false);
        }
        self.replace_with(Self {
            paired_as: Some(hostname),
            paired_as_unread: None,
            ..self.clone()
        })?;
        Ok(true)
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
    consent: Option<Fingerprint>,
    paired_at: Option<Timestamp>,
    paired_as: Option<Hostname>,
    paired_as_unread: Option<String>,
    followed_from: Option<(PublicKey, PublicKey, u32)>,
    fork: Option<Box<KeptFork>>,
    fork_beside: Option<Box<Recovery>>,
    fork_followed: Option<(PublicKey, PublicKey)>,
    fork_ended: Option<(PublicKey, PublicKey)>,
    fork_told: Option<ForkId>,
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
        if name == CONSENT {
            let unreadable = PinRefused::Unreadable { name: CONSENT };
            let fingerprint = consent_fingerprint(value).ok_or(unreadable)?;
            return set(&mut self.consent, CONSENT, fingerprint);
        }
        if name == PAIRED_AT {
            let unreadable = PinRefused::Unreadable { name: PAIRED_AT };
            let at = value.parse().map_err(|_| unreadable)?;
            return set(&mut self.paired_at, PAIRED_AT, at);
        }
        if name == PAIRED_AS {
            if self.paired_as_unread.is_some() {
                return Err(PinRefused::Repeated { name: PAIRED_AS });
            }
            return match Hostname::parse(value) {
                Ok(hostname) => set(&mut self.paired_as, PAIRED_AS, hostname),
                Err(_) if self.paired_as.is_some() => Err(PinRefused::Repeated { name: PAIRED_AS }),
                Err(_) => {
                    self.paired_as_unread = Some(value.to_owned());
                    Ok(())
                }
            };
        }
        if name == FOLLOWED_FROM {
            let unreadable = PinRefused::Unreadable {
                name: FOLLOWED_FROM,
            };
            let mut parts = value.split(' ');
            let (Some(from), Some(to), Some(led), None) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                return Err(unreadable);
            };
            let followed = (
                key(from).ok_or(unreadable)?,
                key(to).ok_or(unreadable)?,
                number(led).ok_or(unreadable)?,
            );
            return set(&mut self.followed_from, FOLLOWED_FROM, followed);
        }
        if let Some(read) = self.fork_line(name, value) {
            return read;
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

    /// Reads a line of the fork the pin keeps, none when `name` isn't one.
    fn fork_line(&mut self, name: &str, value: &str) -> Option<Result<(), PinRefused>> {
        let read = match name {
            FORK => kept_fork(value)
                .ok_or(PinRefused::Unreadable { name: FORK })
                .and_then(|(fork, followed)| {
                    set(&mut self.fork, FORK, Box::new(fork))?;
                    self.fork_followed = followed;
                    Ok(())
                }),
            FORK_BESIDE => match Recovery::parse_line(value) {
                Some((beside, None)) => set(&mut self.fork_beside, FORK_BESIDE, Box::new(beside)),
                _ => Err(PinRefused::Unreadable { name: FORK_BESIDE }),
            },
            FORK_TOLD => {
                // One repeated alert is better than a pin refused whole.
                self.fork_told = fork_told(value);
                Ok(())
            }
            FORK_ENDED => {
                let unreadable = PinRefused::Unreadable { name: FORK_ENDED };
                value
                    .split_once(' ')
                    .and_then(|(old, new)| Some((key(old)?, key(new)?)))
                    .ok_or(unreadable)
                    .and_then(|ended| set(&mut self.fork_ended, FORK_ENDED, ended))
            }
            _ => return None,
        };
        Some(read)
    }

    /// The pin the lines gave. A `given-tls` needs a `given-address` other
    /// than the token's: the key is pinned there alone; a `fork-beside`
    /// needs the `fork` it is beside.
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
            consent: self.consent,
            paired_at: self.paired_at,
            paired_as: self.paired_as,
            paired_as_unread: self.paired_as_unread,
            followed_from: self.followed_from,
            fork: self.fork,
            fork_beside: self.fork_beside,
            fork_followed: self.fork_followed,
            fork_ended: self.fork_ended,
            fork_told: self.fork_told,
            unknown: self.unknown,
        };
        if pin.given_tls.is_some() && pin.given_of_its_own().is_none() {
            return Err(PinRefused::Contradicts { name: GIVEN_TLS });
        }
        if pin.fork_beside.is_some() && pin.fork.is_none() {
            return Err(PinRefused::Contradicts { name: FORK_BESIDE });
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

/// A `fork` line's value: a recovery in `hub-recoveries`' line format,
/// with no old hub key, then a comma, a space and when it was first seen,
/// then, where it keeps one, a comma, a space and the branch followed.
fn kept_fork(value: &str) -> Option<(KeptFork, Option<(PublicKey, PublicKey)>)> {
    let mut parts = value.split(", ");
    let (Some(line), Some(seen_at), followed, None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    let (recovery, None) = Recovery::parse_line(line)? else {
        return None;
    };
    let followed = match followed {
        Some(followed) => {
            let (from, to) = followed.split_once(' ')?;
            Some((key(from)?, key(to)?))
        }
        None => None,
    };
    let fork = KeptFork {
        recovery,
        seen_at: seen_at.parse().ok()?,
    };
    Some((fork, followed))
}

/// A `fork-told` line's value: two recovery keys, then when the fork
/// was first seen; none when it doesn't read.
fn fork_told(value: &str) -> Option<ForkId> {
    let mut parts = value.split(' ');
    let (Some(low), Some(high), Some(seen_at), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return None;
    };
    Some(ForkId {
        keys: (key(low)?, key(high)?),
        seen_at: seen_at.parse().ok()?,
    })
}

/// A recovery's branch: the recovery key it was signed by, then the one it
/// hands over to.
fn branch(recovery: &Recovery) -> (PublicKey, PublicKey) {
    (recovery.old_recovery_key, recovery.new_recovery_key)
}

fn key(value: &str) -> Option<PublicKey> {
    PublicKey::from_hex(value).ok()
}

fn consent_fingerprint(value: &str) -> Option<Fingerprint> {
    let mut digest = [0_u8; 32];
    decode_hex32(value, &mut digest).then(|| Fingerprint::from_digest(digest))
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

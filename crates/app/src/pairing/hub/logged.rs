//! The lines the hub logs when a machine pairs (#1307), when a person
//! approves or removes one, when a waiting one lapses (decision 154), when
//! an approved one first connects (#1342), when it first lets go of an
//! agent's reports past the cap (§7.2), when it tells an agent to start a
//! new epoch (decision 177), and when an agent first sends a report its
//! outbox numbered again from an older place (#1387).

use domain::fleet::{
    AgentRecord, AgentStatus, Fingerprint, IntakeEntry, IntakeRequest, MAX_REPORTS_HELD,
    MachineVersion, Older, PairRequest, Pairing, ReportSeq, Tombstone, VersionMismatch,
};
use domain::maintenance::OldHubGone;
use domain::{AgentId, RepositoryId, Timestamp};

/// The line for each time the hub tells `agent` to start a new epoch: the
/// hub took the place its outbox gives next already, as when its database
/// was restored from an older copy (decision 177). It names the agent
/// only, nothing a report says (I4).
pub(super) fn new_epoch(agent: AgentId) -> String {
    format!(
        "agent {} numbers its reports from a place the hub took already: its database may \
         have been restored from an older copy; the hub told it to start a new epoch, so the \
         hub keeps its reports from now on",
        agent.as_uuid(),
    )
}

/// The line for the first time `agent` sends a report the hub took before,
/// at `seq` of its outbox, further behind the last the hub took of its
/// epoch than a report sent again lies: its outbox numbers its reports
/// again from an older place, as one restored from an older database does,
/// and the hub keeps none of them (#1387). Since decision 177 the hub tells
/// an agent whose `Hello` states its outbox to start a new epoch, at its
/// `Hello` when the hub took its next place and at the first report other
/// than the one taken at its place, so such an agent sends them only as
/// the reports the hub took, sent again. A 0.6.0 agent, which states
/// nothing, can't start one. It names the agent and the place only,
/// nothing a report says (I4).
pub(super) fn reports_behind(agent: AgentId, seq: ReportSeq) -> String {
    format!(
        "agent {} sent a report at place {} of its outbox, far behind the last the hub took \
         of it: its database may have been restored from an older copy; the hub takes such \
         reports as held already, keeps none of them, and doesn't log the next ones",
        agent.as_uuid(),
        seq.get(),
    )
}

/// The line for the first time `agent`, whose `Hello` states nothing of its
/// outbox, as 0.6.0's, sends at `seq` of its outbox a report other than
/// the one the hub took there: its outbox gave the place again, as one
/// restored from an older database does, and it can't start a new epoch,
/// so the hub keeps none of them (decision 177). It names the agent and the
/// place only, nothing a report says (I4).
pub(super) fn reports_diverged(agent: AgentId, seq: ReportSeq) -> String {
    format!(
        "agent {} sent a report at place {} of its outbox other than the one the hub took \
         there: its database may have been restored from an older copy, and its version \
         can't start a new epoch; the hub takes such reports as held already, keeps none of \
         them, and doesn't log the next ones",
        agent.as_uuid(),
        seq.get(),
    )
}

/// What a person at the hub's terminal or in its log matches against the
/// machine's own screen: the machine's hostname, between double quotes and
/// escaped with `escape_debug` as the other-hosts warning escapes a host
/// name from outside, its agent ID and key fingerprint, and whether it waits
/// for approval. The hostname is the one the hub holds, which its pages
/// list, followed by the one asked for when that isn't it, as the machine's
/// own line names both (#1342). The token, the pairing key and every seed
/// stay out (I4).
pub(super) fn paired(request: &PairRequest, outcome: &Pairing) -> String {
    let (what, then) = match outcome {
        Pairing::New(_) => ("paired", "it waits for approval"),
        Pairing::Again(agent) => (
            "paired again",
            match agent.status {
                AgentStatus::Pending { .. } => "it still waits for approval",
                AgentStatus::Approved { .. } => "it is approved already",
            },
        ),
        Pairing::Repeated(_) => ("repeated its pairing", "nothing changed"),
    };
    let held = &outcome.record().hostname;
    let name = if *held == request.hostname {
        format!("\"{}\"", held.as_str().escape_debug())
    } else {
        format!(
            "\"{}\" (asked as \"{}\")",
            held.as_str().escape_debug(),
            request.hostname.as_str().escape_debug(),
        )
    };
    format!(
        "machine {name} {what} as agent {} with key {}; {then}",
        request.agent_id.as_uuid(),
        Fingerprint::of_key(&request.agent_key),
    )
}

/// The line for `agent`, which a person has just approved, named as a
/// pairing names it, so it reads beside the line of that pairing.
pub(super) fn approved(agent: &AgentRecord) -> String {
    format!("{} approved as {}", machine(agent), identity(agent))
}

/// The line for the agent a person has just removed, or rejected while it
/// waited, named as a pairing names it: the hub keeps its tombstone and
/// refuses its connections from now on.
pub(super) fn removed(tombstone: &Tombstone) -> String {
    format!(
        "machine \"{}\" removed as agent {} with key {}; the hub refuses its connections and \
         its pairings with an ordinary token",
        tombstone.hostname.as_str().escape_debug(),
        tombstone.agent_id.as_uuid(),
        Fingerprint::of_key(&tombstone.key),
    )
}

/// The line for `agent`, dropped because nobody approved it within 7 days:
/// its hostname is free, and it may pair again with a new token.
pub(super) fn lapsed(agent: &AgentRecord) -> String {
    format!(
        "{} ({}) lapsed: nobody approved it within 7 days; it may pair again with a new token",
        machine(agent),
        identity(agent),
    )
}

/// The line for `agent`'s first connection since a person approved it,
/// named as a pairing names it.
pub(super) fn connected(agent: &AgentRecord) -> String {
    format!(
        "{} connected as {}, its first connection since it was approved",
        machine(agent),
        identity(agent),
    )
}

/// The line for the first time the hub lets go of `agent`'s oldest reports
/// to keep its last [`MAX_REPORTS_HELD`], `dropped` of them so far. It
/// names the agent and the count only, nothing a report says (I4).
pub(super) fn reports_dropped(agent: AgentId, dropped: u64) -> String {
    format!(
        "agent {} has more reports than the {MAX_REPORTS_HELD} the hub keeps of one machine: \
         its oldest {dropped} were let go of; the hub counts the next ones without logging each",
        agent.as_uuid(),
    )
}

/// The line for a floor `agent` reported on `repository` whose proof isn't
/// a lease entry this hub key signed: it doesn't count (decision 137). It
/// names the agent, the repository and the epoch claimed, never the proof.
pub(super) fn floor_unproven(agent: AgentId, repository: &RepositoryId, epoch: u64) -> String {
    format!(
        "agent {} reported an epoch floor of {epoch} on repository {} without a lease entry \
         this hub signed: the floor doesn't count",
        agent.as_uuid(),
        repository.as_str(),
    )
}

/// The line for the hub entering recovery mode at `agent`'s report: it
/// grants and renews no lease until a person confirms the old hub is
/// stopped or gone.
pub(super) fn recovering(agent: AgentId) -> String {
    format!(
        "agent {} proved a lease above what this hub counts, as after a restore from an older \
         copy: the hub grants and renews no lease until a person confirms on the Machines tab \
         that the old hub is stopped or gone",
        agent.as_uuid(),
    )
}

/// The hub's answer to `agent`'s report, of `grants` grants, `refused`
/// refusals and `deferred` deferrals, needs more pages than an answer may
/// take, so the machine is answered with nothing and its connection ends
/// (#2213).
pub(super) fn answer_past_pages(
    agent: AgentId,
    grants: usize,
    refused: usize,
    deferred: usize,
) -> String {
    format!(
        "the answer to agent {}'s report, of {grants} grants, {refused} refusals and {deferred} \
         deferrals, needs more than {} pages: the connection ends, and the hub counts the leases \
         it granted until they run out",
        agent.as_uuid(),
        domain::maintenance::MAX_REPORT_PAGES,
    )
}

/// The line for the first grants the hub's recovery hold withholds since
/// its start, at `agent`'s report: it grants and renews no lease until the
/// hold has run, and nothing ends it early (decision 185).
pub(super) fn held(agent: AgentId) -> String {
    format!(
        "agent {} asked for its leases while this hub's recovery hold runs: the hub grants and \
         renews no lease, moves no owner and runs no maintenance of its own until the hold has \
         run 7 days and an hour on its monotonic clock, and the machine keeps the leases it holds \
         until they run out",
        agent.as_uuid(),
    )
}

/// The line for a person ending recovery mode.
pub(super) const fn recovered() -> &'static str {
    "a person confirmed the old hub is stopped or gone: recovery mode ended, and each \
     repository's epochs continue above the floors its machines proved"
}

/// The line for the first time the hub refuses a second computer under
/// `agent`'s ID since it started, as a copied data folder makes (decision
/// 150). It names the machine and the way back: the computer that should
/// keep the ID is taken once a person forgets the one the hub took. The
/// fingerprints stay out: they tell a person nothing.
pub(super) fn second_machine(agent: &AgentRecord) -> String {
    let hostname = agent.hostname.as_str().escape_debug();
    format!(
        "refused a second computer connecting as {} ({}): the hub took another computer under \
         this machine ID first, as when a data folder is copied, and takes no reports from \
         this one; the next refusals aren't logged. If the computer refused is a copy, take a \
         new machine ID on its start page and pair it again. If it is the one that should keep \
         the ID, stop Ladderback on the other one or give that one a new ID, then stop the \
         hub's daemon and run `ladderback pairing-token --forget-computer {hostname}` on the hub",
        machine(agent),
        identity(agent),
    )
}

/// The line for a person forgetting the computer the hub took under
/// `agent`'s ID: the next to connect is taken in its place.
pub(super) fn forgot_machine(agent: &AgentRecord) -> String {
    format!(
        "{} ({}): the hub forgot the computer it took under this machine ID, and takes the \
         next one to connect",
        machine(agent),
        identity(agent),
    )
}

/// The line for `entry`, a machine the hub took in to wait for approval
/// after its recovery from the Recovery Kit (decision 185), named as a
/// pairing names it, so a person compares its key fingerprint with the one
/// the machine's own page shows before approving it. Where it connected
/// from stays out.
pub(super) fn waiting_after_recovery(entry: &IntakeEntry) -> String {
    format!(
        "machine \"{}\" waits for approval after the hub's recovery from its Recovery Kit, as \
         agent {} with key {}; it used no pairing token, so approve it only once its key \
         fingerprint matches the one its own page shows",
        entry.hostname.as_str().escape_debug(),
        entry.agent_id.as_uuid(),
        Fingerprint::of_key(&entry.key),
    )
}

/// The line for `entry`, dropped because nobody approved it within 7 days
/// of its wait after the recovery: while the hub's recovery hold runs it
/// waits again at its next connection, and after that it pairs again with
/// a token.
pub(super) fn waiting_lapsed(entry: &IntakeEntry) -> String {
    format!(
        "machine \"{}\" (agent {} with key {}) waited 7 days after the hub's recovery and \
         nobody approved it, so the hub dropped it; while the recovery hold runs it waits again \
         at its next connection, and after that it pairs again with a token",
        entry.hostname.as_str().escape_debug(),
        entry.agent_id.as_uuid(),
        Fingerprint::of_key(&entry.key),
    )
}

/// The line for `count` entries of machines waiting after the recovery
/// that the hub couldn't read and dropped as they lapsed: none for none.
pub(super) fn unreadable_lapsed(count: usize) -> Option<String> {
    (count > 0).then(|| {
        format!(
            "the hub dropped {count} lapsed entries of machines waiting after its recovery that \
             it couldn't read"
        )
    })
}

/// The line for `count` entries of machines waiting after the recovery
/// that the hub couldn't read when it listed them: none for none. Each
/// still holds a place until it lapses.
pub(super) fn unreadable_listed(count: usize) -> Option<String> {
    (count > 0).then(|| {
        format!(
            "the hub can't read {count} entries of machines waiting after its recovery: it \
             lists them as nothing, and each holds a place among the waiting until it lapses, 7 \
             days after it began waiting"
        )
    })
}

/// The line for `entry`, a machine waiting after the hub's recovery that a
/// person's approval dropped: `approved`, the machine approved under its
/// name or its machine ID, or none when the approval of `entry` itself was
/// refused because its machine ID is registered, or a person removed its ID
/// or its key on this hub (decision 185).
pub(super) fn dropped_waiting(entry: &IntakeEntry, approved: Option<&AgentRecord>) -> String {
    let because = approved.map_or_else(
        || {
            "its machine ID is registered, or a person removed its machine ID or its key on \
             this hub"
                .to_owned()
        },
        |agent| {
            format!(
                "a person approved {} ({}) under its name or its machine ID",
                machine(agent),
                identity(agent),
            )
        },
    );
    format!(
        "machine \"{}\" (agent {} with key {}) no longer waits after the hub's recovery: \
         {because}",
        entry.hostname.as_str().escape_debug(),
        entry.agent_id.as_uuid(),
        Fingerprint::of_key(&entry.key),
    )
}

/// The line for `entry`, a machine waiting after the hub's recovery that a
/// person rejected or removed: it is dropped with no tombstone, so it
/// waits again at its next connection while the recovery hold runs
/// (decision 185).
pub(super) fn rejected_waiting(entry: &IntakeEntry) -> String {
    format!(
        "machine \"{}\" (agent {} with key {}) was rejected or removed while it waited after \
         the hub's recovery: the hub dropped it and keeps no tombstone, so it waits again at its \
         next connection while the recovery hold runs",
        entry.hostname.as_str().escape_debug(),
        entry.agent_id.as_uuid(),
        Fingerprint::of_key(&entry.key),
    )
}

/// The line for the first time the hub refuses a second computer under the
/// machine ID and key of a machine waiting after its recovery, as a copied
/// data folder makes (decision 150), named as the waiting machine is.
pub(super) fn second_waiting(request: &IntakeRequest) -> String {
    format!(
        "refused a second computer connecting as machine \"{}\" (agent {} with key {}): another \
         computer waits for approval under this machine ID and key after the hub's recovery, as \
         when a data folder is copied; the next refusals aren't logged. If the computer refused \
         is a copy, take a new machine ID on its start page and pair it with a token. If it is \
         the one that should keep the ID, reject the waiting one on the hub's page, and this one \
         waits in its place at its next connection",
        request.hostname.as_str().escape_debug(),
        request.agent_id.as_uuid(),
        Fingerprint::of_key(&request.key),
    )
}

/// The line for the first time the hub refuses `request`, a machine whose
/// own entry waiting after the hub's recovery it can't read (decision
/// 185): it can't tell the machine from a copy by a fingerprint it can't
/// read. Named by hostname and agent ID; the key and where it connected
/// from stay out.
pub(super) fn unreadable_waiting(request: &IntakeRequest) -> String {
    format!(
        "refused machine \"{}\" (agent {}): the hub can't read the entry it keeps for this \
         machine ID and key, waiting for approval after the hub's recovery, so it can't tell \
         this computer from a copy of its data folder; it is refused until that entry lapses, 7 \
         days after it began waiting, and then waits again at its next connection while the \
         recovery hold runs; the next refusals aren't logged",
        request.hostname.as_str().escape_debug(),
        request.agent_id.as_uuid(),
    )
}

/// The line for the first time the hub can't read the pairing summary it
/// keeps for the machine `agent` (#2218), without what the row holds.
pub(super) fn unreadable_summary(agent: AgentId) -> String {
    format!(
        "the hub can't read what it keeps of what pairing changes on agent {}, as when a later \
         build of Ladderback wrote it: it shows the machine as not having said, until the \
         machine's next connection says it again",
        agent.as_uuid(),
    )
}

fn machine(agent: &AgentRecord) -> String {
    format!("machine \"{}\"", agent.hostname.as_str().escape_debug())
}

fn identity(agent: &AgentRecord) -> String {
    format!(
        "agent {} with key {}",
        agent.agent_id.as_uuid(),
        Fingerprint::of_key(&agent.key),
    )
}

#[cfg(test)]
mod tests;

/// The line for the first time the hub hears `agent` say its person said
/// the hub it left before is gone (#2078): their word, not proof, with when
/// they said it on the machine's clock and the key of the hub it names.
pub(super) fn old_hub_gone(agent: &AgentRecord, said: &OldHubGone) -> String {
    let hub = said.hub.as_ref().map_or_else(
        || "a hub it couldn't name".to_owned(),
        |key| format!("the hub with key {}", Fingerprint::of_key(key)),
    );
    format!(
        "{} ({}) says its person said at {}, by its clock, that {hub}, which it left, is gone \
         for good and that no other machine still maintains under that hub's leases",
        machine(agent),
        identity(agent),
        said.stated_at,
    )
}

/// The line for the first time the hub hears `agent` say it is held after
/// leaving its previous hub (#2078): until `until`, on this hub's clock,
/// the hub maintains none of the repositories the machine reported, nor
/// any until it reports.
pub(super) fn held_after_leaving(agent: &AgentRecord, until: Timestamp) -> String {
    format!(
        "{} ({}) says it is held after leaving its previous hub, whose other machines may still \
         maintain under that hub's leases: until {until}, by this hub's clock, this hub maintains \
         none of the repositories the machine reported, nor any before its next report",
        machine(agent),
        identity(agent),
    )
}

/// The line for the first connection of `agent` the hub refuses because
/// their builds don't read each other's frames (#2031), naming both builds
/// and which side to upgrade; the next refusals until a later connection
/// goes live or sends any frame after the `Welcome` (a waiting machine's:
/// until the hub sends its `Welcome`) aren't logged.
pub(super) fn refused_connection(agent: AgentId, mismatch: &VersionMismatch) -> String {
    let named = |version: Option<&MachineVersion>| {
        version.map_or_else(
            || "a build older than this check".to_owned(),
            |version| version.as_str().escape_debug().to_string(),
        )
    };
    let upgrade = match mismatch.older() {
        Older::Machine | Older::BeforeTheCheck => "upgrade the machine to the hub's build",
        Older::Hub => "upgrade the hub to the machine's build",
        Older::AnotherBuild => "run one build on both",
    };
    format!(
        "refused the connection of machine {}: it runs {} and the hub runs {}, which don't read \
         each other's messages; {upgrade}. The next refusals aren't logged",
        agent.as_uuid(),
        named(mismatch.machine.as_ref()),
        named(mismatch.hub.as_ref()),
    )
}

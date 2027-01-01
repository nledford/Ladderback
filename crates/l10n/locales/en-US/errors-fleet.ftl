# The pairing token was already spent. The hub answers the same machine with
# the same key as before, so a pairing whose answer was lost can be repeated.
# `pair` is typed as it is: keep it a string literal.
error-token-used = This token was already used. If this { -machine } paired a moment ago and the reply was lost, run { "pair" } again with the same token: the { -hub } recognizes the same { -machine } and key and answers as before. If it says this again, another { -machine } may have used the token first: look at the list of { -machine(form: "other") } on the { -hub }, reject any { -machine } you don't know, then make a new token.

# The pairing token lapsed before anyone used it.
error-token-expired = This token lapsed. Make a new one on the { -hub }.

# Someone canceled the pairing token on the hub.
error-token-revoked = This token was canceled on the { -hub }. Make a new one.

# The text isn't a whole pairing token: cut short, or changed by a wrapped
# line or a chat app.
error-token-malformed = That isn't a whole token. Copy all of it again: a wrapped line or a chat app may have cut or changed it.

# The pairing token was made by a newer hub than this machine's version of Ladderback can read.
error-token-unsupported = This token was made by a newer { -brand-name } than this { -machine } runs. Update { -brand-name } here, then pair.

# Another machine of the hub already has this machine's hostname. The token
# stays good.
# $hostname (text): the hostname the other machine registered, as it was given.
# $last_seen (text): when the hub last heard from it, such as "3 days ago".
# `--hostname` is typed as it is: keep it a string literal.
error-hostname-taken = The { -hub } already has a { -machine } named { $hostname } (last seen { $last_seen }). If this is a different { -machine }, pair under another name: add { "--hostname" }. If it is the same { -machine } and its data folder was lost, don't rename it: remove the old { -machine } on the { -hub }, then pair with this same token.

# A person approved, on the hub's page, a machine waiting for approval after
# the hub was rebuilt from its Recovery Kit, but a machine the hub has
# registered, pending or approved, already has its name, so nothing was
# approved and the waiting machine stays waiting. If the registered one is
# the same machine, paired again with a token since the rebuild, the waiting
# one is rejected; otherwise the registered one is removed first. Shown in
# the waiting machine's approval on the Machines tab.
# $holder (text): the hostname of the registered machine, as it paired.
# $last_seen (instant): when the hub last heard from it, read in the viewer's zone.
error-waiting-name-taken = Nothing was approved: the { -hub } already has a { -machine } named { $holder }, last seen { DATETIME($last_seen, dateStyle: "medium", timeStyle: "short") }, so this { -machine } stays waiting. If { $holder } is this same { -machine }, paired again with a token, reject this one. Otherwise remove { $holder } on this page first, then approve this one.

# A person chose several machines waiting for approval after the hub was
# rebuilt from its Recovery Kit and approved them in one list, but one of
# them no longer waits: it was approved, rejected or removed, or it lapsed
# while the list was open. The list is approved whole or not at all, so
# nothing was approved. Shown in the list's review on the Machines tab,
# where each box says its machine's ID under its name.
# $machine_id (text): the machine ID (a UUID) of the machine that no longer waits.
error-approval-not-waiting = Nothing was approved: one of the { -machine(form: "other") } chosen no longer waits for approval. It was approved, rejected or removed, or it lapsed. Clear the box of the { -machine } with the machine ID { $machine_id } and approve the others.

# A person approved several machines waiting after the hub's recovery in one
# list, but two of those chosen share a name, and only one of them can ever
# be approved, so nothing was approved. Shown in the list's review on the
# Machines tab.
# $hostname (text): the name of the later of the two machines, as it connected.
error-approval-selection-shared = Nothing was approved: two of the { -machine(form: "other") } chosen share the name of { $hostname }, and only one of them can be approved. Choose one of them.

# A person approved several machines waiting after the hub's recovery in one
# list, but a machine the hub has registered, pending or approved, already
# has the name of one of them, so nothing was approved. If the registered one
# is the same machine, paired again with a token since the rebuild, the
# waiting one is rejected; otherwise the registered one is removed first.
# Shown in the list's review on the Machines tab.
# $machine_id (text): the machine ID (a UUID) of the waiting machine whose name is taken.
# $hostname (text): the name of that waiting machine, as it connected.
# $holder (text): the name of the registered machine, as it paired.
# $last_seen (instant): when the hub last heard from the registered machine, read in the viewer's zone.
error-approval-name-taken = Nothing was approved: the { -hub } already has a { -machine } named { $holder }, last seen { DATETIME($last_seen, dateStyle: "medium", timeStyle: "short") }, so { $hostname } can't be approved under that name. Clear its box to approve the others. If { $holder } is the same { -machine }, paired again with a token, reject { $hostname }. Otherwise remove { $holder } on this page first. (Its machine ID is { $machine_id }.)

# The hub has another machine under this machine's ID.
error-machine-key-mismatch = The { -hub } has another { -machine } under this { -machine }'s ID. Don't pair again; ask whoever runs the { -hub }.

# The hub removed, or someone rejected, a machine that held this machine's
# key, and refuses that key under any machine ID. A machine that takes a new
# machine ID after its hub removed it makes a new key too, so this one holds
# a removed machine's key, as a copy of its data folder would. The token
# stays good.
error-machine-key-removed = The { -hub } removed a { -machine } that held this { -machine }'s key, and refuses that key under any machine ID: this data folder may have been copied from that { -machine }. Ask whoever runs the { -hub } before you pair from it again.

# The hub's key isn't the one this machine trusts or its token names. Nothing
# of the token was sent.
error-hub-key-mismatch = This { -hub }'s key isn't the one this { -machine } trusts. If you reset or reinstalled the { -hub } on purpose, make a new token on the { -hub } and pair again, and compare the { -hub } key's fingerprint on both screens first. If you didn't, don't pair again: someone may be posing as it.

# The hub didn't prove it holds its key on this connection. Nothing of the
# token was sent.
error-hub-proof-invalid = The { -hub } didn't prove its key. If you reset or reinstalled the { -hub } on purpose, make a new token on the { -hub } and pair again, and compare the { -hub } key's fingerprint on both screens first. If you didn't, don't pair again: someone may be posing as it.

# The hub refused this machine's proof. The hub gives one answer for every
# cause, so the message names them all.
error-proof-refused = The { -hub } refused this { -machine }. It may have been removed, or its key may have changed. Look at the list of { -machine(form: "other") } on the { -hub }. If this { -machine } was never approved, its wait may have lapsed: make a new token and pair again.

# The hub already has as many machines waiting for approval as it allows. The
# token stays good.
error-pending-limit = The { -hub } already has 20 { -machine(form: "other") } waiting for approval. Approve or reject some, then pair again with this token.

# The hub was rebuilt from its Recovery Kit, and its list of machines waiting
# for approval after that recovery is full: 20 in all, or 4 from this
# machine's address (every machine behind a proxy shares one). The machine
# keeps backing up and tries again by itself; it doesn't pair again.
error-waiting-list-full = The { -hub } was rebuilt from its Recovery Kit, and its list of { -machine(form: "other") } waiting for approval is full. This { -machine } keeps backing up and tries again by itself. To make room, approve or reject the waiting { -machine(form: "other") } on the { -hub }'s page.

# The hub removed this machine, or someone rejected it while it waited for
# approval: it refuses the machine's connections and any token under its ID.
# The way back is a new machine ID, taken from the start page and paired
# again with a new token, which the hub's owner approves again. A machine
# whose computer's identifier couldn't be read is never offered one; the
# daemon's log says why. A paired machine maintains only under its hub's
# lease, so it runs none.
error-machine-removed = The { -hub } removed this { -machine }, or someone rejected it while it waited for approval, and no longer accepts its ID. It keeps backing up and runs no maintenance. To report to the { -hub } again, take a new machine ID from the start page, restart { -brand-name } and pair it again with a new token. If the start page offers no new machine ID, this computer's identifier couldn't be read: { -brand-name }'s log says why.

# The hub closed the connection before proving itself: it can't offer the
# kind of connection this machine's token names, as when a proxy ends TLS in
# front of it. This build makes only tokens of CA-checked addresses, so the
# way on is a token for the address of a proxy that serves https with a
# certificate an authority signed.
error-binding-unavailable = Not connected: the { -hub } closed the connection because it can't offer this machine's kind of connection. Make a new token for the { -hub }'s https address, served by a proxy with a certificate that a certificate authority signed, and pair again with it. Update the { -hub } if it is old.

# The hub refused this machine because it took another computer under this
# machine's ID first, as when a data folder was copied from one computer to
# another or the system was reinstalled. Backups still run here, and their
# reports wait on this machine. The way back is in the message: a copy takes
# a new machine ID from the start page and pairs again; the computer that
# should keep the ID has the hub forget the one it took.
# `ladderback pairing-token --forget-computer` is typed as it is: keep it a string literal.
error-identity-conflict = The { -hub } refused this computer: it took another computer as this { -machine } first, as happens when a data folder is copied or the system is reinstalled. Backups still run here, and their reports wait. If this computer is the copy, take a new machine ID from the start page, restart { -brand-name } and pair it again. If it is the computer that should keep this ID, stop { -brand-name } on the other one or give that one a new ID, then stop the { -hub }'s daemon and run { "ladderback pairing-token --forget-computer" } with this { -machine }'s name on the { -hub }.

# No hub answered at the token's address: the connection was refused, the
# name didn't resolve, or nothing answered in 10 seconds. Nothing was sent.
# $address (text): the hub's address, as the token or the command names it.
# $detail (text): the system's own words for the failure.
# `ladderback pair <address>` is typed as it is: keep it a string literal.
error-hub-unreachable = This machine couldn't reach the { -hub } at { $address } (connection refused, or no answer in 10 seconds). Check the address and that the { -hub } is running. If the address is wrong, give the right one: { "ladderback pair <address>" }.
    .with-detail = This machine couldn't reach the { -hub } at { $address } ({ $detail }). Check the address and that the { -hub } is running. If the address is wrong, give the right one: { "ladderback pair <address>" }.

# The hub's certificate at a pinned address isn't the one its token names.
# Nothing was sent.
# $address (text): the hub's address.
error-hub-pin-mismatch = The { -hub } at { $address } showed a certificate that isn't the one its token names. Don't pair. Check the address with whoever runs the { -hub }; if they replaced the { -hub }'s certificate key, make a new token and compare the fingerprint.

# This machine is paired with another hub than the token's, and pairs with no
# other hub until it leaves its own. Nothing was sent. `ladderback unpair` is
# the command, typed as it is.
# $pinned (text): the key fingerprint of the hub this machine is paired with.
# $token (text): the key fingerprint of the hub the token is for.
error-pinned-to-another-hub = This { -machine } is paired with another { -hub }, whose key is { $pinned }, so it didn't use this token, which is for the { -hub } whose key is { $token }. If the { -hub } it's paired with is lost or replaced, stop this { -machine }'s daemon and run { "ladderback unpair" } to leave it, then pair again.

# This machine saw two hubs recovered from one Recovery Kit: two recoveries
# signed by one recovery key that hand the hub over to two different keys
# (decision 212). It proved itself to neither on this connection, keeps the
# other recovery, and runs nothing in its repositories but checks until a
# token pairs it again.
# $hub (text): the key fingerprint of the hub this machine follows, or reached first.
# $number (number): the number of the recovery that led to that hub's key.
# $other (text): the key fingerprint of the other hub.
# $other_number (number): the other hub's recovery number.
error-hub-forked = This { -machine } found that two { -hub(form: "other") } were recovered from one Recovery Kit: the { -hub } whose key is { $hub }, under recovery { $number }, and the { -hub } whose key is { $other }, under recovery { $other_number }. Until one is stopped, each may let a different { -machine } maintain the same { -repository }, so this { -machine } runs nothing in its repositories but checks. Stop the { -hub } you don't keep, then pair this { -machine } with a token from the { -hub } you keep.

# A machine paired with a hub can't serve as a hub, and a hub pairs with no
# other hub: the daemon didn't start as a hub while this machine is paired,
# or `ladderback pair` sent nothing while it serves as a hub. Machines paired
# with a hub keep its hub mode on, so turning hub mode off alone isn't
# enough while any is. The command is typed as it is: keep it a string
# literal. $detail is the system's own words for a record of its hub that
# can't be read.
error-hub-paired-with-a-hub = A { -hub } can't be paired with another { -hub }, so nothing changed. A { -machine } leaves its { -hub } with { "ladderback unpair" }, run while its daemon is stopped, before it serves as a { -hub }, and a { -machine } serving as a { -hub } turns hub mode off, and removes the { -machine(form: "other") } paired with it, before it pairs.
    .with-detail = A { -hub } can't be paired with another { -hub }, and this { -machine } couldn't read which { -hub } it's paired with ({ $detail }), so it didn't start as a { -hub }. Stop its daemon and run { "ladderback unpair" } to leave any { -hub } it's paired with, then start it as a { -hub } again.

# A prune on this machine is deleting, and a pairing waits for it to end:
# the new hub could otherwise let another machine maintain the repository
# while the prune still deletes. Nothing was sent.
# $repository (text): the alias of the repository the prune runs on.
# $operation (text): the prune's operation ID.
error-pair-maintenance-deleting = A prune of { $repository } (operation { $operation }) is deleting, so this { -machine } wasn't paired and nothing was sent. Pair it once the prune ends.

# This machine couldn't read from its database whether a prune is deleting,
# so it can't tell whether pairing now is safe. Nothing was sent. A daemon
# from before the upgrade, still running, keeps the database as it was.
error-pair-maintenance-unreadable = This { -machine } couldn't read whether a prune is deleting, so it wasn't paired and nothing was sent. If you have just upgraded Ladderback, restart its daemon, then pair again; otherwise, try again in a moment.

# Another pairing of this machine is under way, from its page or from a
# terminal: one pairs at a time. Nothing was sent.
error-pair-underway = Another pairing of this { -machine } is under way, so this one didn't start and nothing was sent. Pair again once it ends; a pairing that was stopped before it ended blocks the next for ten minutes at most.

# After this machine sent its request to the hub, a prune of it began
# deleting, another pairing took this one's place, or the pairing waited
# longer than its attempt lasts (as when the machine slept), so it didn't
# finish pairing. The hub may list it already.
error-pair-stopped-after-sending = This { -machine } stopped pairing after the { -hub } received its request: a prune began deleting, another pairing started, or it waited too long, as when the { -machine } slept, before it could finish. The { -hub } may list this { -machine } already: remove it there, then pair again with a new token once any prune or other pairing ends.

# After this machine sent its request to the hub, it couldn't read from its
# database whether a prune is deleting, so it didn't finish pairing. The hub
# may list it already.
error-pair-stopped-unreadable = This { -machine } stopped pairing after the { -hub } received its request: it couldn't read whether a prune is deleting from its database. The { -hub } may list this { -machine } already: remove it there, then pair again with a new token. If you have just upgraded Ladderback, restart its daemon first.

# The hub's certificate at an https address isn't one this machine's trust
# store accepts for the address's name. Nothing was sent.
# $address (text): the hub's address.
# $detail (text): the TLS library's own words for the refusal.
error-hub-untrusted = The { -hub } at { $address } showed a certificate this machine doesn't trust for that name. Don't pair. Check the address with whoever runs the { -hub }: the { -hub } or the proxy in front of it has to serve a certificate that a certificate authority this machine trusts signed for that name.
    .with-detail = The { -hub } at { $address } showed a certificate this machine doesn't trust for that name ({ $detail }). Don't pair. Check the address with whoever runs the { -hub }: the { -hub } or the proxy in front of it has to serve a certificate that a certificate authority this machine trusts signed for that name.

# The TLS handshake with the hub failed on its version or its key exchange.
# Nothing was sent.
# $address (text): the hub's address.
# $detail (text): the TLS library's own words for the failure.
error-hub-tls-refused = The { -hub } at { $address }, or a proxy in front of it, doesn't speak TLS 1.3, or, for a pinned address, the hybrid key exchange X25519MLKEM768 this machine needs. Update the proxy or the { -hub }. Don't pair over anything lower.
    .with-detail = The { -hub } at { $address }, or a proxy in front of it, doesn't speak TLS 1.3, or, for a pinned address, the hybrid key exchange X25519MLKEM768 this machine needs ({ $detail }). Update the proxy or the { -hub }. Don't pair over anything lower.

# The token's address is plain http:// and not this computer. Nothing was
# sent.
# `http://`, `https://` and `ladderback pair https://…` are typed as they
# are: keep them string literals.
error-plain-address = This address starts with { "http://" }, which shows the token to the network. This machine pairs only over { "https://" } or to localhost. Use the { -hub }'s https address ({ "ladderback pair https://…" }), served by a proxy with a certificate that a certificate authority signed.

# The connection to the hub ended before the hub answered the pairing, or
# the hub sent what isn't the next message of the handshake.
error-hub-connection-lost = The connection to the { -hub } ended before the pairing was answered. Check that the { -hub } is running, then pair again with the same token: a token is used only once the { -hub } answers.

# The connection to the hub ended after this machine paired, or the hub
# sent what isn't the next message, or one it didn't sign on this
# connection. Nothing in it was acted on.
# $detail (text): the code of the hub's signed refusal, such as
# hostname-taken, shown as it came so it can be reported.
error-hub-link-lost = The connection to the { -hub } ended, or the { -hub } sent something this machine can't trust, so nothing it sent was acted on. This machine keeps backing up. Check that the { -hub } is running, then try again.
    .with-detail = The connection to the { -hub } ended, or the { -hub } sent something this machine can't trust, so nothing it sent was acted on. This machine keeps backing up. Check that the { -hub } is running, then try again. The { -hub } said: { $detail }

# Once the hub proved itself, it closed the connection because its build
# and this machine's can't read each other's messages, or it sent what
# this build can't read.
# $older (text): which side is older: machine or hub by release;
# another-build when neither is (two builds of one release, or a version
# that isn't a release number); unnamed-hub when the hub named no build, as
# a release from before builds were named does, which is older than this
# machine's; unknown when the hub named a build this machine can't read.
# $hub (text, optional): the hub's build, such as 0.7.0; given with
# machine, hub and another-build, none with the others. Selected on only
# where $older says nothing of it.
# $machine (text): this machine's build, such as 0.8.0+3f937cf.
error-hub-version-mismatch = { $older ->
    [machine] { $hub ->
        [none] This machine runs { -brand-name } { $machine }, and the { -hub } runs a build this machine can't read the name of; the two can't read each other's messages. This machine keeps backing up. Run the same release on both.
       *[other] This machine runs { -brand-name } { $machine }, older than the { -hub }'s { $hub }, and the two can't read each other's messages. It keeps backing up. Upgrade this machine to { $hub }.
    }
    [hub] { $hub ->
        [none] This machine runs { -brand-name } { $machine }, and the { -hub } runs a build this machine can't read the name of; the two can't read each other's messages. This machine keeps backing up. Run the same release on both.
       *[other] The { -hub } runs { -brand-name } { $hub }, older than this machine's { $machine }, and the two can't read each other's messages. This machine keeps backing up. Upgrade the { -hub } to { $machine }.
    }
    [another-build] { $hub ->
        [none] This machine runs { -brand-name } { $machine }, and the { -hub } runs a build this machine can't read the name of; the two can't read each other's messages. This machine keeps backing up. Run the same release on both.
       *[other] This machine runs { -brand-name } { $machine }, and the { -hub } runs a build of { $hub } other than this machine's; the two can't read each other's messages. This machine keeps backing up. Run the same build on both.
    }
    [unnamed-hub] The { -hub } runs a release of { -brand-name } older than this machine's { $machine }, and the two can't read each other's messages. This machine keeps backing up. Upgrade the { -hub } to { $machine }.
   *[unknown] { $hub ->
        [none] This machine runs { -brand-name } { $machine }, and the { -hub } runs a build this machine can't read the name of; the two can't read each other's messages. This machine keeps backing up. Run the same release on both.
       *[other] This machine runs { -brand-name } { $machine } and the { -hub } runs { $hub }, builds that can't read each other's messages. This machine keeps backing up. Run the same build on both.
    }
}

# The hub offered a lower generation than this machine has already seen.
# `ladderback hub-recover` is a command: keep it a string literal.
error-generation-lower = The { -hub } offered an older state than this machine has already seen, so it ignored it. It keeps backing up. If you restored the { -hub } from a backup, or moved it, ask whoever runs it. If you didn't, the { -hub }'s key may be leaked: on the { -hub }'s machine run { "ladderback hub-recover" } with the recovery kit. A leaked key always needs a recovery or a reset of the { -hub } key.

# The hub and this machine share no protocol: one is on an older release
# than the other can use.
error-protocol-out-of-date = The { -hub } is on an older release than this machine can use, or a newer one. This machine keeps backing up. Update whichever side is older.

# A pairing token, an approval, a removal, or the revoke or cancel of a
# pairing token was asked for on the hub's page from another computer while
# sign-in is off, or a pairing on the machine's own page was, so there is no
# password to confirm it with.
error-pairing-needs-sign-in = Pairing, approving or removing a { -machine }, or revoking a pairing token, from another computer needs sign-in to be on, so nothing was done. Set an admin password under Settings, start { -brand-name } again, then sign in and try again.

# This computer's name can't name the machine to a hub: it is empty, too
# long, or holds a character that shows as nothing. Nothing was sent.
# $name (text): the computer's name, as the system gives it.
error-hostname-unusable = This computer's name, { $name }, can't name this { -machine } to a { -hub }: it is empty, too long, or holds a character that shows as nothing. Nothing was sent. Give the computer another name in its system settings, then pair again.

# A key file in the data folder was refused because other users of this
# machine can read or change it. It was not used and was left as it is.
# $file (text): the file's name in the data folder, such as machine-key.
# $mode (text): the file's permissions in octal, such as 0644.
# `chmod 600` is typed as it is: keep it a string literal.
error-key-file-exposed = The key file { $file } in the data folder was not used, because other users of this computer can read or change it (permissions { $mode }). If you copied or restored it yourself, run { "chmod 600" } on it and try again. If you didn't, someone else may hold this key.

# The address for a pairing token isn't one a machine can use.
error-hub-address-invalid = That address isn't one a { -machine } can use. Type it as { "https://" }, then the host name and the port, such as { "https://hub.example:9443" }.

# A pairing token's life outside what the hub allows was asked for.
error-pairing-token-life = A pairing token lives from 5 minutes to 24 hours. Choose a life in that range.

# As many pairing tokens as the hub keeps are unused already.
error-pairing-token-limit = The { -hub } has as many unused pairing tokens as it keeps. Wait until one lapses, then make the new one.

# No unused pairing token has the ID asked for.
error-pairing-token-unknown = That pairing token isn't waiting any more: it was used, it lapsed or it was canceled already.

# No machine is registered under the agent ID and the key asked for, to
# approve or to remove.
error-machine-unknown = No { -machine } is registered under that ID with that key: it never paired, it was removed, rejected or dropped, or it holds another key now. Read the list again and compare the key with the one on the { -machine }'s own screen.

# The machine asked to be approved, or rejected while it waited, is approved
# already: another page approved it first.
error-machine-approved-already = That { -machine } is approved already.

# A confirmation that the old hub is stopped or gone didn't end recovery
# mode: the hub runs on another computer than its data folder records, where
# only the recovery handover, `ladderback hub-recover` with the recovery
# seed, ends it. The command is typed as it is: keep it a string literal.
error-recovery-needs-handover = This { -hub } runs on another computer than its data folder was last used on, so a confirmation doesn't end recovery mode here. Stop the { -hub }, run { "ladderback hub-recover" } with the seed from your Recovery Kit, then start the { -hub } again.

# The hub couldn't read or keep its key or its tokens.
error-hub-unavailable = The { -hub } couldn't read or keep its key or its pairing tokens. Its log says why.

# The hub asked a machine to run a plan or cancel a backup, and the machine
# isn't connected, so nothing was sent or kept to send later.
error-machine-offline = That { -machine } isn't connected to the { -hub }, so nothing was sent. Nothing waits to be sent when it connects again.

# As error-machine-offline, for a run of a plan with a next scheduled run.
# $plan (text): the plan's ID, such as home.
# $next-run (time): the plan's next scheduled run on that machine.
error-machine-offline-next-run = That { -machine } isn't connected to the { -hub }, so nothing was sent. Plan { $plan } runs next on its schedule at { $next-run }.

# The machine runs a release that takes no commands from its hub.
error-machine-commands-unsupported = That { -machine } runs a release that takes no commands from the { -hub }. Update Ladderback on it first.

# The machine said, when it last connected, that it takes no commands from
# its hub, or refused this one: it holds no consent to this hub's commands.
# Its person refused them, or an upgrade or a recovery of the hub left it
# with no answer: the hub can't tell which. A person may have given consent
# since, which takes effect when it connects again.
# `ladderback pair` and `--hub-commands` are typed as they are: keep them
# string literals.
error-machine-commands-off = That { -machine } refuses commands from the { -hub }: they were refused there, or not allowed again since its Ladderback was upgraded or the { -hub } was recovered. To allow them, on a newer machine run { "ladderback pair" } with the { -hub }'s address and { "--hub-commands" }; on an earlier release, set { "allow-hub-commands = true" } in its config.toml. They work once it connects to the { -hub } again.

# The Recovery Kit holds the hub's recovery seed, its root key. The web page
# shows it only with sign-in on, over a connection that used the hybrid key
# exchange, and for 7 days after the seed was made; otherwise only the
# command, run on the hub's own machine, shows it. The kit is confirmed on
# the page under the same rules but the 7 days; otherwise only by the
# command with `--confirm`.
error-kit-command-only = This page can't show or confirm the Recovery Kit now. On the { -hub }'s own computer, run { "ladderback recovery-kit" } to show it, or { "ladderback recovery-kit --confirm" } to confirm it.

# The person confirmed the Recovery Kit, so the hub deleted its copy of the
# recovery seed.
error-recovery-kit-confirmed = The Recovery Kit was confirmed, so this { -hub } no longer holds its recovery seed and can't show it.

# The hub keeps a record of each view of the Recovery Kit, and of its confirmation, in a file in its data folder, and shows or confirms the kit only once that is recorded. That file holds something else, so the kit wasn't shown or confirmed. A new file is started once it is moved.
# `hub-recovery-kit-views` is the file's name: keep it a string literal.
error-recovery-kit-views-damaged = The Recovery Kit wasn't shown or confirmed: the file { "hub-recovery-kit-views" } in the { -hub }'s data folder, where each view of the kit is recorded, can't be read. Move it aside, for instance by renaming it, and try again.

# The person typed one group of four characters from the Recovery Kit's
# recovery seed to confirm they kept it, and it isn't the group the hub
# asked for. Like a wrong password, it makes the next try wait a little.
error-recovery-kit-group-wrong = That isn't the group the { -hub } asked for. Check it against your copy of the Recovery Kit and try again.

# The hub asked the page for one group of the recovery seed some minutes
# ago, or before it restarted, and no longer holds that ask. The page asks
# for a new group.
error-recovery-kit-group-lapsed = The { -hub } no longer waits for that group. Ask for a new one and type it from your copy of the Recovery Kit.

# `ladderback recovery-kit` shows or confirms the hub's Recovery Kit, whose seed is the hub's root key, only for the operating-system user who owns the hub's data folder. Another user ran it, so it did nothing.
error-recovery-kit-not-owner = The Recovery Kit wasn't shown or confirmed: only the user who owns the { -hub }'s data folder, the user the { -hub } runs as, may do that. Run the command as that user.

# The hub keeps no opening of the Recovery Kit's page for this session: the
# admin password opened it more than 10 minutes ago, in another session,
# before the hub restarted, or more sessions opened it since. So the hub
# made no Download. The page then asks for the password again.
error-recovery-kit-not-open = The Recovery Kit wasn't downloaded. Open it again with your password to download it.

# The machine didn't answer the hub's command in time, or its connection
# ended first, so whether it acted isn't known.
error-machine-no-answer = That { -machine } didn't answer in time, so whether it acted isn't known. Its page on the { -hub } shows what it runs once it reports.

# The command reached the machine more than 15 minutes from when it was asked.
error-command-expired = The request reached the { -machine } too late, more than 15 minutes after it was made, so nothing ran. Ask again.

# The machine took a request with this ID before, so it did nothing again.
error-command-replayed = The { -machine } already took this request, so it did nothing again.

# The hub asked the machine for more runs than it takes for now: one run of a
# plan every 5 minutes, and 12 runs an hour.
# $retry-at (time): when the hub may run the plan on that machine again.
error-command-rate-limited = The { -hub } started as many backups on that { -machine } as it may for now. You can run this plan from the { -hub } again at { $retry-at }.

# The machine couldn't start the backup the hub asked for.
# $plan (text): the plan's ID, such as home.
error-machine-run-refused = The { -machine } couldn't start a backup of plan { $plan }. Its own page and its log say why.

# The hub asked to cancel an operation that isn't a backup.
# $operation (text): the operation's ID.
error-command-backups-only = The { -hub } can cancel only a { -machine }'s backups, and operation { $operation } isn't one. Cancel it on the { -machine }'s own page.

# The machine couldn't cancel the backup the hub asked it to cancel.
# $operation (text): the operation's ID.
error-machine-cancel-refused = The { -machine } couldn't cancel backup { $operation }. Its own page and its log say why.

# The hub can read a run's log only while the machine that ran it is
# connected: the machine keeps the log, and the hub keeps none of it.
error-run-log-on-machine = This run's log is on the { -machine }, which isn't connected to the { -hub }. Read it here once the { -machine } connects again, or on the { -machine }'s own Operations page.

# The machine runs a release that doesn't send its runs' logs to the hub.
error-run-log-unsupported = That { -machine } runs a release that can't send its logs to the { -hub }. Update { -brand-name } on it, or read the log on the { -machine }'s own Operations page.

# The machine holds no consent to its hub's commands, which also keeps the
# hub from reading its runs' logs.
error-run-log-not-sent = That { -machine } doesn't send its logs to the { -hub }: it refuses commands from the { -hub }. Read the log on the { -machine }'s own Operations page.

# The hub asked the machine for a page of a run's log and heard nothing
# within 15 seconds, or the machine's connection ended first.
error-run-log-no-answer = That { -machine } didn't send the log in time. Try again, or read it on the { -machine }'s own Operations page.

# The hub asked the machine for something the machine doesn't send it, so
# the machine sent nothing.
error-read-kind-not-accepted = That { -machine } doesn't send this to the { -hub }. Update { -brand-name } on both, or read it on the { -machine }'s own page.

# The machine was already holding as many of the hub's reads as it takes,
# so it refused this one at once.
error-read-busy = That { -machine } is still answering the { -hub }'s other reads. Try again in a moment.


# The hub

One of your machines can be the **hub**. The others pair with it, and its **Dashboard** shows each of them: whether it is online, its plans, and its latest operations. Each machine still runs its own Ladderback, with its own plans, schedules and web UI, and keeps backing up when it can't reach the hub. The hub also decides which one machine maintains each repository, as [Maintenance with a hub](hub-maintenance.md) says.

The MVP's release is the first with hubs ([decision 122](https://github.com/nledford/Ladderback/blob/main/docs/design/decisions/122-hub-out-of-releases-until-m8.md)); an earlier release can't pair, so update every machine first. Turning a machine into the hub is a few lines of `config.toml`; pairing a machine takes its terminal and the hub's web UI.

## What crosses the network

A paired machine tells its hub its hostname, its time zone, its clock and its version of Ladderback, with a fingerprint of its computer's identifier that tells two computers apart but never gives the identifier back; when each of its operations started and ended and how it came out, with a failure's error code but never its arguments; its plans' names, with how and when each last ran and when it runs next; the progress of the operation it runs; and which of the hub's commands it takes.

For each repository it uses, the machine sends the repository's ID, whether it asks to maintain it, whether it holds another machine's recent snapshots, and the highest lease the hub granted it there, with the hub's signature. The hub answers with its approval and its leases, and, when you ask it to, with a command to run or cancel a backup ([The hub's commands](hub-commands.md)).

No password, secret key, file name or path crosses: the hub never asks a machine for its secrets, and keeps its own. The two exchange only the public halves of their keys, at pairing. Both sides prove who they are on every connection, and every message after that is signed ([decision 120](https://github.com/nledford/Ladderback/blob/main/docs/design/decisions/120-agent-hub-connection-security.md) has the details).

## Turning a machine into the hub

Choose a machine that is on whenever the others are: it keeps their reports and grants their leases. Any installed machine can become the hub in place.

1. **Turn sign-in on** ([Sign-in](remote-access.md#sign-in)) if you will use the hub's web UI from another computer: from there, it makes a pairing token, approves, rejects or removes a machine, or ends recovery mode only with sign-in on.
2. **Add the `[serve]` table** to the hub's `config.toml`, in its settings folder ([Install](install.md#where-ladderback-keeps-your-files) lists it), with the address it listens on and the names your browser reaches it by:

   ```toml
   [serve]
   hub = true
   listen = "0.0.0.0:9898"
   allowed-hosts = ["nas.example.com"]
   ```

3. **Restart Ladderback**: **Restart Ladderback** in Settings, or `ladderback install-service` again.

[Settings in config.toml](remote-access.md#settings-in-configtoml) says how the table and the flags `--hub`, `--listen` and `--allowed-host` of `ladderback serve` go together, and what turning hub mode off does once machines are paired.

On its first start as the hub, Ladderback makes the hub key, its recovery key and the hub's TLS key in its data folder, and its log names the hub key by its fingerprint, such as `7K3Q-M9XD-2RTV-8HFA-QW5N`. That fingerprint is how you tell the hub apart from anything else that answers at its address.

### The hub's address

The hub serves its own TLS. On the address it listens on, it answers `https://` with a certificate of its own, which names `localhost`, `127.0.0.1` and `::1`, the listening address unless it is `0.0.0.0`, and each allowed host, such as `https://nas.example.com:9898`. It closes a plain `http://` connection from any other computer; on its own computer `http://127.0.0.1:9898` still works. Your browser doesn't know the certificate, so it warns the first time you open the hub's `https://` address; use that address in your bookmarks. The machines need no certificate authority: a pairing token made with the hub's own certificate pins it.

A reverse proxy in front of the hub is optional; [A hub behind a reverse proxy](remote-access.md#a-hub-behind-a-reverse-proxy) says what one needs.

### Keeping the hub's keys

The files `hub-key` and `hub-tls-key` in the hub's data folder are what every paired machine knows the hub by, and `hub-recovery-seed` beside them holds the seed of the hub's recovery key. Anyone who copies them can pose as the hub, and without the first two no paired machine accepts the hub. Copy all three somewhere only you can read, as you would a password. A plan of Ladderback's that backs up the data folder leaves them out, with the machine key, so that no repository another machine can read holds them, and its form on the **Plans** page says so.

A hub whose `hub-key` is gone while machines are paired with it makes no new one, and a hub whose `hub-tls-key` is gone serves only its own computer. Either way its log says the file is missing and to restore it from your copy; its own backups go on meanwhile.

### The Recovery Kit

The recovery seed takes the hub back if its key is lost or leaked, so keep it somewhere other than the hub, on paper or an encrypted drive. On the hub's computer, `ladderback recovery-kit` shows it as a Recovery Kit: the seed in 13 groups of four characters, the recovery key's fingerprint, the hub key's fingerprint when the kit was made, when it was made and its recovery number. It shows the kit only on a terminal, and warns that the terminal's scrollback, a `tmux` or `screen` log and a session recording keep it. With `--out <file>`, it writes the kit to a new file only you can read instead, and never replaces a file; move that file off the computer, then delete it. Each time the kit is shown, the hub sends `hub.recovery_kit_viewed` to your notification rules, naming the user who ran the command, never the seed.

For 7 days after the hub made its seed, with sign-in on, the web UI shows the kit too: while the kit waits, a banner on the hub's pages links to it, and Settings → Machines says whether it waits and when it was last viewed. The kit's page asks for the admin password each time it opens, and prints as the kit and nothing else. Over the hub's built-in TLS it opens only on a connection that negotiated the hybrid key exchange, and through a proxy only from a page served over HTTPS to a session you signed in with the password; otherwise, with a session the trusted proxy signed in, with sign-in off, or after the 7 days, the page says only `ladderback recovery-kit` shows it.

After the 7 days, the banner and Settings say the kit still waits to be confirmed and that only `ladderback recovery-kit` shows it now, and the banner links to the confirmation. The kit leaves the page when your session ends, before the page asks you to sign in again, and when you leave the page. If the file `hub-recovery-kit-views` in the hub's data folder can't be read, Settings says so and the kit isn't shown or confirmed in a browser until you move that file aside. On the confirmation's page, a group that isn't the one asked for is the group field's own error.

Once the kit is stored away from the hub, confirm it: on the kit's page, follow **Confirm the Recovery Kit**, type the group the page names from your copy, and type the admin password again. Or in a terminal on the hub's computer, run `ladderback recovery-kit --confirm`. It names one of the seed's 13 groups, chosen at random, and you type that group from your copy of the kit, in any case and with or without spaces; what you type isn't shown. A wrong group changes nothing. The right one makes the hub send `hub.recovery_kit_confirmed` to your notification rules and delete its own copy of the seed, so from then on only your copy can take the hub back, and `ladderback recovery-kit` says the kit was confirmed. Both commands work only for the user who owns the hub's data folder, the user the hub runs as.

### Recovering the hub

If the hub key leaks or is lost, recover the hub with the recovery seed from its Recovery Kit. Stop the hub's Ladderback first; the command refuses while it runs. Then, in a terminal on the hub's computer, as the user who owns its data folder, run `ladderback hub-recover`. It asks for the seed at a prompt that doesn't show what you type, or reads it from standard input, as `ladderback hub-recover < seed.txt`; it never takes the seed on the command line. Before it changes anything, it checks that the seed makes the recovery key the hub keeps, and a seed that doesn't changes nothing.

The hub then gets a new hub key and a new recovery seed, and shows the new seed as a new Recovery Kit with the next recovery number, on the terminal or, with `--out <file>`, in a new file only you can read. Store that kit and confirm it as above: the old seed recovers the hub no more. Start the hub again.

Each paired machine follows the recovery the next time it connects: it checks that the recovery key it pinned when it paired signed the hub's new key, then trusts the new key and the new recovery key in place of the old ones, and keeps the hub's addresses it knew. Nothing needs doing on the machines, which must run the same release as the hub. The hub keeps its last 8 recoveries: a machine that missed more than that can't follow, and must leave the hub and pair again ([Leaving a hub](#leaving-a-hub)).

A machine stays with the old key until it reaches the recovered hub, so someone holding the leaked key can still answer it until then. It tries every address it knows, the one you gave it and its token's, so a leaked key answering at one of them doesn't keep it from the recovered hub at the other. If the recovered hub answers at neither, give the machine an address where it does with `ladderback pair <address>`: the machine follows the recovery there and keeps that address.

#### Recovering the hub onto an empty data folder

If the hub's disk is lost and its data folder has no backup, recover the hub onto a new, empty data folder from its Recovery Kit. Run `ladderback hub-recover` there as above, as the user the hub runs as and with its `LADDERBACK_DATA_DIR` if it sets one: the command makes the data folder if it isn't there, so run as anyone else it would recover into another folder. It first asks whether the old hub is stopped or gone for good, since two hubs would both grant leases, and names the data folder the recovery goes into.

It then asks for the recovery number the kit shows, at a prompt that shows what you type: never type or paste the seed there, where it would stay on the screen. Only then does it ask for the seed, at a prompt that doesn't show it. It shows the fingerprint of the recovery key the seed makes beside the number, and asks you to check both against the kit. An answer other than `y` changes nothing.

Where no terminal can ask, give the number with `--number 2` and the fingerprint printed on the kit with `--fingerprint`; a seed whose key doesn't match it changes nothing. `--yes` answers only whether the old hub is gone: it never confirms the fingerprint. A number that leaves fewer than 1000 recovery numbers above the recovery is refused. A data folder that holds the keys of a hub that has never been used, as when Ladderback started as a hub there first, is taken as empty: the command says it replaces those keys. A data folder that has been used is refused and left as it is: move it aside and run the command again on an empty one.

One Recovery Kit recovers a hub once: once the new kit is stored and confirmed, and the data folder the command named is the hub's, destroy the old one. For 7 days and an hour of running after the recovery, while the old hub's leases run out, the hub grants no lease and Settings shows the time left; backups go on meanwhile.

If two hubs are recovered from one Recovery Kit, as when the old computer comes back and is recovered again, each grants leases of its own, and two machines could maintain one repository. A machine that reaches both, at the address you gave it and its token's, says two hubs were recovered from one Recovery Kit, naming both hubs' key fingerprints. From then on it runs only checks in its repositories, and the repository list and the Snapshots page say why; it keeps its leases, so its hub grants them to no other machine. Its Settings, in the Pair with a hub tab, names both hubs by their key fingerprints and recovery numbers, says when the machine first saw them, and says when it follows neither; `ladderback hub-status` names them too.

Stop the hub you don't keep, then pair each such machine with a pairing token from the hub you keep ([Pairing a machine](#pairing-a-machine)), whichever of the two it was paired with: no `ladderback unpair` first. That ends the pause, and the stopped hub doesn't raise it again. A machine that moves to the other hub this way drops the leases it held from the stopped one and maintains under the new hub's grants alone. A prune or forget already deleting when the machine saw the two hubs runs to its end.

Each machine that followed the old hub connects to the recovered one by itself and waits for approval under its own machine ID and key, with no pairing token. At most 20 wait at once, 4 from one address; a machine turned away tries again by itself. A machine that waited 7 days unapproved waits again at its next connection while the recovery hold runs, and pairs with a token after it.

On the hub's **Machines** tab, each such machine's row says **Back after the recovery**. Nothing vouches for it, since a device on your network can copy a machine's name and machine ID, so approve it only if its key fingerprint is the one the machine shows in its own Settings, on its **Pair with a hub** tab, or that `ladderback hub-status` prints there, and reject any other. A row that shares its name or its machine ID with another says so, and its **Approve** and **Reject** buttons name the first group of its key fingerprint, such as **Approve laptop, key 7K3Q**, or more groups when two keys begin alike; the review shows the fingerprint in full; approving one drops the others under that name or ID. A name that only looks like another machine's is noted too. A rejected machine may connect and wait again while the hold runs.

While two or more such machines wait, **Approve several machines** above the table opens one review of them all, each with a checkbox, its machine ID, the same warnings and its key fingerprint in full. Tick only the machines whose fingerprints you compared, type the step-up once, and approve: the hub approves every machine ticked, or none, and says why when it approves none. A machine approved, rejected or removed elsewhere while the review is open is marked **No longer waits** on its box: clear its box to approve the others. The box of a machine the hub refuses says why, and takes focus.

A machine that can't follow, as one that missed the old hub's last recovery, leaves the old hub instead: stop its Ladderback, run `ladderback unpair` ([Leaving a hub](#leaving-a-hub)), then pair it with a new pairing token from the recovered hub ([Pairing a machine](#pairing-a-machine)). You can unpair at once: a machine that leaves a hub maintains nothing for 7 days and an hour, until every lease the old hub granted has run out, so no two machines maintain one repository.

## Pairing a machine

Pairing takes two steps: a pairing token from the hub, given to the machine, at its terminal with `ladderback pair` or in its own web UI; then your approval on the hub, once you have compared the machine's key. Each token pairs one machine, once.

### Making a pairing token

In the hub's web UI, press **Add a machine**: the first button of the **Machines** tab in **Settings**, and a link on the **Dashboard** while no machine is approved. It leads to **Make a pairing token**.

When you opened the hub at an `https://` address another machine can reach, as `https://nas.example.com:9898`, the form names that address and the certificate the token will trust, and asks for neither; press **Change** to edit them. When you opened it at a loopback address, as `http://127.0.0.1:9898`, or over plain `http://`, the form asks for the address at once, since another machine can't use that one. The form holds:

- **Address machines will use**: the hub's address as the machine reaches it, such as `https://nas.example.com:9898`. The field warns when an address is loopback, which another machine can't reach, or plain `http://`, which a machine refuses.
- **Certificate the token trusts**: **The hub's own certificate** when the hub serves the address itself, as it does for its `https://` address; it is chosen at first when you opened the page at the hub's own address: a name its certificate carries (loopback, or an allowed host, and the listening address when it's a specific one) at the port it listens on, as `https://nas.example.com:9898`. **A certificate authority's certificate**, chosen at first when you opened the page through a proxy, at another name or port, or over `http://127.0.0.1`, is for a proxy in front of the hub whose certificate a certificate authority signed.
- **Life in minutes**: from 5 to 1440, and 15 unless you change it.
- To confirm, the admin password, or with sign-in off, the **Hub key fingerprint**, which the tab shows beside **Copy the fingerprint**.

The first choice of certificate can be wrong in two cases; press **Change** to correct it. A proxy that uses the hub's exact name and port gets the hub's own certificate at first: choose a certificate authority's, or the machine's pairing fails. When the hub is reached at another port, as through a port forward, the form chooses a certificate authority's at first: choose the hub's own.

Press **Make a pairing token**. The dialog **Copy the pairing token** shows the token once, with the hub key's fingerprint in full and when the token lapses; **Copy the token** copies it. Closing the dialog keeps the token until it lapses, though its text isn't shown again. **Cancel this token** ends it at once.

**Unused pairing tokens**, under the form, lists each token no machine has used yet by its token ID, with when it was made and when it lapses, never its text. **Revoke token** ends one: a review asks first, and starts on **Cancel**. Beyond the hub's own computer, revoking needs sign-in on.

At the hub's terminal, `ladderback pairing-token --address https://nas.example.com:9898` makes a token too, and prints the hub key's fingerprint before it; `--ttl` sets its life in minutes, `--list` lists the unused tokens and `--revoke` revokes one by its token ID. It runs only while the hub's Ladderback is stopped; while it runs, the Machines tab does each.

### Pairing on the machine

On the machine, run this as yourself, not under `sudo`:

```sh
ladderback pair
```

Paste the token at `Paste the pairing token:`; it isn't shown as you paste. `pair` then says what it read: the hub's address and the hub key's fingerprint. Compare the fingerprint with the one on the hub's screen, and answer `y` to `Pair? [y/N]` only when they match: another fingerprint means something else answers at that address. Nothing is sent before you answer.

Before it asks, `pair` also says what pairing changes on this machine, from its `config.toml`:

- **Maintenance.** The repositories set to be maintained from this machine. Once paired, it maintains them only while the hub grants it, which the hub does only for a machine someone approved there and a repository the machine's report names ([Maintenance with a hub](hub-maintenance.md)).
- **The hub's commands.** Whether the hub can run and cancel this machine's backups and read their run logs while the machine is approved there, or that `pair` asks you once you confirm the pairing. `--hub-commands` and `--hub-commands=false` answer without being asked ([The hub's commands](hub-commands.md)).
- **What the hub isn't told of.** The repositories this machine's report to the hub leaves out. The hub grants no maintenance of a repository while it is left out.

Each list names four repositories and counts the rest. A machine that is paired with another hub, serves as a hub itself or has a `config.toml` that can't be used is refused before any of this, and `pair` asks nothing.

Once the hub has taken the pairing, `pair` says `Paired. The hub holds this machine pending until someone approves it there.` and prints this machine's key fingerprint. Keep it on screen: it is what you compare on the hub. Ladderback can run on the machine meanwhile; it finds the pairing within 30 seconds.

- **The hostname.** The machine pairs under the one `--hostname` gives, or else the `[agent] hostname` its `config.toml` sets, or else its computer's name. It keeps that name, `paired-as` in its `hub-pin` file, and connects under it from then on, even after a hub recovery; pairing the same hub again without `--hostname` or `[agent] hostname` keeps it. The hub refuses a name another machine holds, naming that machine, and keeps the name a machine first paired under.
- **The address.** An address after `pair`, as in `ladderback pair https://192.0.2.10:9898`, replaces the token's when the machine reaches the hub another way. `pair` refuses a plain `http://` address on another computer, which would show the token to the network.
- **In a script.** `pair` reads the token as standard input too; `--yes` then answers its question, once you have compared the fingerprint, and takes the answer of `allow-hub-commands` on the hub's commands unless you give `--hub-commands`.
- **While a prune deletes.** A machine doesn't pair while one of its prunes is deleting: `pair`, and the web UI, say which repository and which operation, and you pair once the prune ends. A daemon that stopped mid-prune leaves that note behind; its next start clears it, and so does `pair` run while the daemon is stopped, once the prune's own process has ended too. If you have just upgraded Ladderback and `pair` says it couldn't read whether a prune is deleting, restart the daemon, then pair again. Each prune keeps a file in the data folder's `deleting` folder while it may delete; if your user can't write that folder or a file in it (after copying the data folder as another user, say), pairing stays refused until you give them back to your user.
- **One pairing at a time.** While a pairing of a machine is under way, from its page or from `pair`, a second is refused: wait for the first to end, then pair again. A pairing that was stopped before it ended blocks the next for ten minutes at most. If `pair` says it stopped after the hub received its request, the hub may list the machine already: remove it there, then pair again with a new token. A prune that comes to delete while a pairing is under way deletes nothing and says so; it runs again at its next scheduled run.
- **With the daemon stopped.** `pair` then holds the data folder, as the daemon does, until it ends, up to about 40 s: a daemon started meanwhile is refused as the folder is in use. Start it again once `pair` has finished.

### Pairing from the machine's web UI

A machine that isn't the hub can pair from its own web UI instead: open **Settings**, then **Pair with a hub**. Paste the token in **Pairing token** and press **Read the token**. The review **Pair with this hub?** shows the hub's address, the hub key's fingerprint and the certificate the machine will trust, and asks whether this hub may run and cancel backups on this machine and read their run logs, offering the configured default; before anything is sent to the hub, it starts on **Cancel**. Compare the fingerprint with the one on the hub's screen, set the checkbox to your answer, and press **Pair** only when they match.

With sign-in on, the review asks for the admin password first. With sign-in off, pressing **Pair** confirms the fingerprint the review showed, and only works when you opened the web UI on the machine itself, at a loopback address such as `http://127.0.0.1:9898`.

Under **What pairing changes on this machine**, the review lists the maintenance and left-out changes; the checkbox above it carries the answer about the hub's commands. While Ladderback can't read `config.toml` or the leases the machine keeps, the review says it can't tell, and **Pair** can't be pressed. Mend that first, then read the token again.

Once the hub has taken the pairing, the tab says **Waiting for approval** and shows this machine's key fingerprint, which you compare on the hub. A failure is said in the same words as `ladderback pair` says it. A machine paired with another hub refuses the token and names both hubs' key fingerprints and `ladderback unpair` ([Leaving a hub](#leaving-a-hub)). While the machine waits for approval, the tab follows the hub by itself; **Pause live updates** holds it still until you press it again. The hub's own web UI has no **Pair with a hub** tab.

### Approving it on the hub

The hub's **Machines** tab lists the machine under **Waiting for approval**, with its hostname, its machine ID (the **Machine ID** column), its key fingerprint and how long it has waited. A name that looks like another machine's, as `lаptop` with a Cyrillic `а` looks like `laptop`, is noted on its row. Press **Approve** on the machine's row: the review shows its key fingerprint in full. Compare it with the one `ladderback pair`, or the machine's **Pair with a hub** tab, showed on that machine, confirm as for a token, and approve it.

If the dialog **Copy the pairing token** is still open when a machine pairs with its token and waits for approval, the machine takes the token's place there: its hostname, machine ID and key fingerprint in full, with **Approve** and **Reject** named for it. An approved machine that pairs again isn't shown there, since it doesn't wait. **Approve** asks you to confirm in the same place; **Escape** or **Cancel** goes back. **Reject** asks once more, starting on **Keep waiting**. If another page approves, rejects or removes the machine meanwhile, the dialog says it no longer waits, and its buttons no longer act. A machine that paired with another token isn't shown in the dialog; approve it on the tab.

With sign-in on, **Approve** in that dialog approves the machine at once, once you have compared its fingerprint with the one `ladderback pair` printed: the admin password you gave to make the token also approves the machine that paired with it, once, in the same session, before the token lapses. In another session, after the token lapsed, or after the hub restarted, **Approve** asks for the password in the same place.

The machine moves to **Approved machines**, and shows on the Dashboard at once. For the first 15 minutes after it paired, a machine the hub answers with "still waiting" asks again every 5 seconds, so one approved then usually learns of it within seconds. A machine waiting longer asks less often, at most 5 minutes apart. It shows **Online now** once it knows. A machine nobody approves within 7 days lapses: the hub drops it and frees its hostname, and the machine pairs again with a new token. **Reject** turns away a machine you don't recognize.

Approval can take longer to reach a machine:
- A daemon finds a new pairing within 30 seconds.
- One that was already retrying when its machine paired again first waits out its current wait, up to 5 minutes.
- A machine that can't reach the hub at all tries again as after any failed connection, less and less often, even in its first 15 minutes.
- A machine paired by an earlier version of Ladderback, and upgraded while it waits, asks as that version did, less and less often.

`ladderback hub-status` on the machine checks its link to the hub: it says the hub holds it waiting for approval, or `Connected. The hub approved this machine.` At the hub's terminal, while its Ladderback is stopped, `ladderback pairing-token --pending` lists the machines waiting, and `ladderback pairing-token --approve <hostname>` shows one's machine ID and key fingerprint and asks before it approves it.

## The Dashboard

The hub's **Dashboard** is its start page, with a card for each machine, the hub's own first. [The hub's dashboard](hub-dashboard.md) says what each card and each machine's page shows.

## Removing a machine

On the hub's **Machines** tab, **Remove** on an approved machine's row opens a review with its key fingerprint, and **Reject** does the same for a waiting one. Neither asks for a password, since each only takes authority away. Once confirmed, the machine can't sync with the hub, or pair with it again under its machine ID. It keeps backing up, and maintains nothing once the leases it holds run out, within 7 days. Its hostname is free for another machine.

The removed machine's start page says **Your hub removed this computer** once it next connects. To pair it again, press **Take a new machine ID** there, restart Ladderback, and pair it with a new token, which the hub approves as a new machine. A new ID turns maintenance off on every repository the machine maintained: turn it back on for each one it should maintain. The snapshots made under the old ID stay under it until you adopt them into a plan.

## Leaving a hub

A machine pairs with one hub, and refuses another hub's token while it is paired: `ladderback pair` names both hubs' key fingerprints and stops. When its hub is lost or replaced, or the hub removed it and it should stand alone, leave the hub at the machine:

1. Stop the machine's Ladderback: `unpair` refuses while it runs, since it holds the hub's leases.
2. Run `ladderback unpair`. It names the hub by its address and key fingerprint and asks before it changes anything; with no terminal to ask on, `--yes` answers.
3. Start Ladderback again as you started it before.

The machine drops the leases it held from that hub and forgets the hub's key. It also drops the reports of its runs that hub hadn't acknowledged, so neither that hub nor the next shows them. For 7 days and an hour after it left, until every lease that hub could have granted any machine has run out, it maintains nothing, on any repository: `unpair` says when that ends, and the repository list and the **Snapshots** page say the maintenance is held until then. A new hub's lease doesn't end it sooner, and leaving again never shortens it. After that, the machine maintains each repository whose maintenance is set to this machine, under its new hub's lease or as a machine with no hub does. `ladderback pair` pairs it with any hub's token at once.

The hub isn't told: a hub that still runs lists the machine, and alerts that it is offline, until you remove it on its **Machines** tab, and gives the repositories the machine maintained to no other machine before the leases it held run out. After that, if another of its machines also maintains one of them, two machines do: turn maintenance off on one of them.

The hub it pairs with next is told. Each time the machine connects to it, it says how long its hold still runs, and that hub maintains nothing of its own on the repositories the machine uses until the hold has run on the hub's own clock: a forget, prune or check asked of it there is refused, naming the machine and when the hold ends. Until the machine has told the new hub which repositories it uses, which it does once it is approved and connected, that hub maintains none of its own. Removing the machine from the new hub ends that wait, but not the hold on the repositories it already named. If the machine's person says the old hub is gone, as [Ending the hold sooner](#ending-the-hold-sooner) says, the new hub maintains again from the machine's next connection.

While the hold runs, the new hub's Settings → **Machines** says so in the note under the machine's row, whether it waits for approval or is approved, with when the hold ends by the hub's clock.

### Ending the hold sooner

If the hub the machine left is gone for good, the machine needn't wait out the hold. It is safe when no other machine still maintains under that hub's leases: the hub was lost 7 days and an hour ago or more, every other machine paired with it has left it too, or this machine shares no repository with them. Stop the machine's Ladderback, run `ladderback old-hub-gone`, and start it again. The command names the hub and when the hold would end, and asks you to confirm; with no terminal to ask on, `--yes` answers. It maintains again at once, keeps that you said so, says so in its log at each start until the hold would have ended, and tells the next hub it pairs with, whose Settings → Machines shows it in that machine's note for up to 7 days and an hour after each statement.

The command ends the hold only: a machine paired with a new hub still needs that hub's lease to maintain, and a machine with no hub maintains as its maintenance settings ask.

If the machine left more than one hub while held, the hold names none, and you confirm that every hub it left since the hold began is gone. If it can't read the hold, you confirm that every hub it has left is gone.

If you were wrong and the old hub still runs, pair the machine with that hub again: its leases then decide, and the statement is dropped. The next `unpair` drops it too. A machine paired since with a newer hub refuses the old hub's token, so leave the newer hub first, as [Leaving a hub](#leaving-a-hub) says: that starts another hold of 7 days and an hour, which the old hub's lease doesn't end, and the machine maintains nothing until it ends.

## Upgrading before 1.0

Until 1.0.0, a release may change how machines and the hub talk to each other, as [the README's warning](https://github.com/nledford/Ladderback/blob/main/README.md) says. Such a release raises the minor version, as 0.6 to 0.7, and its entry in [CHANGELOG.md](https://github.com/nledford/Ladderback/blob/main/CHANGELOG.md) lists the change under **Breaking**, with the steps to upgrade, which may be pairing each machine again. Read it before you upgrade the hub or any machine.

**From 0.9.0 to 0.10.0,** upgrade the hub first, then its machines: an earlier hub tells you to change what a 0.10.0 machine takes in its `config.toml`, which no longer changes it. Each paired machine then takes one more step before its hub can run or cancel its backups or read their run logs again: run the migration script on it, or pair it again ([Consent to the commands](hub-commands.md#consent-to-the-commands)). Until then the machine refuses its hub's commands; its schedules, its reports and its maintenance go on. Going back to 0.9.0 afterward brings the old switch back: that release ignores the answer you gave and follows `allow-hub-commands`, on unless you set it to `false`, so set that before you start it on a machine that refused the commands.

**From 0.8.0 to 0.9.0,** upgrade the hub first, then every machine, in one sitting. A 0.8.0 machine and a 0.9.0 hub can't read each other's messages: until both run 0.9.0, the machine keeps backing up on its schedule, but it sends the hub nothing and can't renew its leases, so its prunes and checks stop once those run out. No machine needs pairing again. On its first start, 0.9.0 migrates its database, and first keeps a copy of it as it was; going back to 0.8.0 afterward starts from that copy ([Going back to an earlier release](running-as-a-service.md#going-back-to-an-earlier-release)).

**From 0.7.0 to 0.8.0,** upgrade the hub first, then its machines; a 0.7.0 machine keeps working with a 0.8.0 hub with no change, so its upgrade can wait. On its first start, 0.8.0 adds what scheduled maintenance keeps to its database, with every existing row kept. Going back to 0.7.0 afterward needs a copy of the data folder made before the upgrade ([operations §12.1](https://github.com/nledford/Ladderback/blob/main/docs/design/operations.md#121-versioning-and-releases)).

**From 0.6.0 to 0.7.0,** install 0.7.0 and start it; there are no other steps. A hub and its machines can be upgraded in any order, and a 0.6.0 machine pairs and reports to a 0.7.0 hub as before, but takes none of [the hub's commands](hub-commands.md) until it is upgraded too. Going back to 0.6.0 afterward needs a copy of the data folder made before the upgrade ([operations §12.1](https://github.com/nledford/Ladderback/blob/main/docs/design/operations.md#121-versioning-and-releases)).

**From 0.5.0 to 0.6.0,** install 0.6.0 and start it; there are no other steps. On its first start, each machine keeps its machine ID and key, and copies its operation log into the new schema. The old log is kept beside the new one as `ladderback.db.before-baseline`, which you can delete once you no longer want it. A log that can't be copied is left as it was, and Ladderback says why: a full disk or a busy file is tried again at the next start, while a log whose own rows can't be copied fails the same way every time, and the message asks you to report it. A command such as `ladderback pair` or `ladderback hub-status`, run while 0.5.0 still runs, is refused and changes nothing: stop 0.5.0 first.

Snapshots 0.5.0 took carry the tag `ladderback-agent:<id>`, where 0.6.0 writes `ladderback-machine:<id>`. Those snapshots list as orphaned, and a repository holding recent ones counts as shared, and a plan's first backup on 0.6.0 finds no parent among them and reads its sources in full. Don't retag them with the rustic command line: retagging rewrites snapshots, and no program but Ladderback may rewrite a repository Ladderback maintains ([decision 222](https://github.com/nledford/Ladderback/blob/main/docs/design/decisions/222-no-program-but-the-owner-maintains-a-repository.md)).

## Known limits

- **Losing the hub's machine.** Machines keep backing up, and within 7 days their leases run out, after which they maintain nothing ([Maintenance with a hub](hub-maintenance.md)). `ladderback hub-recover` replaces a leaked or lost hub key ([Recovering the hub](#recovering-the-hub)), and recovers onto an empty data folder from the Recovery Kit ([Recovering the hub onto an empty data folder](#recovering-the-hub-onto-an-empty-data-folder)), after which each machine that follows the recovery waits on the Machines tab until you approve it; there is no way yet to move a hub to a new machine with its registry ([#1466](https://github.com/nledford/Ladderback/issues/1466)). Pair its machines with a new hub once each has left the old one ([Leaving a hub](#leaving-a-hub)). Keep your copy of the hub's key files ([Keeping the hub's keys](#keeping-the-hubs-keys)).
- **A removed machine doesn't leave its hub by itself.** It keeps its hub's key and maintains nothing once its leases run out, until you run `ladderback unpair` on it, or take a new machine ID and pair it again ([Leaving a hub](#leaving-a-hub)).
- **Pairing tokens at the hub's terminal.** `--list` and `--revoke` work only while the hub's Ladderback is stopped. While it runs, use **Unused pairing tokens** on the Machines tab.
- **An address that doesn't answer slows each sync.** A machine with two addresses, the one you gave it and its token's, tries both on every connection. When its token's address takes the connection but never answers, each sync waits up to 5 seconds for it; when the address you gave does, up to 15 seconds before it tries the token's. Give the machine an address that answers with `ladderback pair <address>`.

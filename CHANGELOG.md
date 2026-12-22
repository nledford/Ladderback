# Changelog

All notable changes to Ladderback are listed here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and Ladderback uses
[Semantic Versioning](https://semver.org/spec/v2.0.0.html) as described in
[docs/design/operations.md §12.1](docs/design/operations.md#121-versioning-and-releases).

## [Unreleased]

## [0.9.0](https://github.com/nledford/Ladderback/compare/v0.8.0...v0.9.0) - 2026-12-22

### Upgrading from 0.8.0

Upgrade the hub first, then every machine, in one sitting. A 0.8.0 machine and a 0.9.0 hub can't read each other's messages: until both run 0.9.0, the machine keeps backing up on its schedule, but it sends the hub nothing and can't renew its leases, so its prunes and checks stop once those run out. No machine needs pairing again.

On its first start, 0.9.0 migrates its database, and first keeps a copy of it as it was. Going back to 0.8.0 afterward starts from that copy ([Going back to an earlier release](https://github.com/nledford/Ladderback/blob/main/docs/guide/running-as-a-service.md#going-back-to-an-earlier-release)).

A script or AI agent that reads a repository's `maintenance-paused-since` finds `maintenance-standing` in its place.

### Breaking

- Machines follow a recovered hub's recovery chain ([#1987](https://github.com/nledford/Ladderback/pull/1987))
- A machine follows its hub's recovery numbered above the next, and sends its key when it connects ([#2024](https://github.com/nledford/Ladderback/pull/2024))
- A paired machine says why its maintenance is paused, naming the machine that holds it ([#2084](https://github.com/nledford/Ladderback/pull/2084))

### Added

- On a hub the header's first link is Machines, and a page not found marks no link current ([#1928](https://github.com/nledford/Ladderback/pull/1928))
- Decide whether a machine needs attention by whether its plans are covered (#1880, slices 1-2) ([#1929](https://github.com/nledford/Ladderback/pull/1929))
- Pair a machine with its hub from its own page (#1665, slice 5) ([#1932](https://github.com/nledford/Ladderback/pull/1932))
- A hub shows a paired machine's failure in the machine's own words, with its warnings ([#1958](https://github.com/nledford/Ladderback/pull/1958))
- Read the hub dashboard's times as ages ([#1933](https://github.com/nledford/Ladderback/pull/1933))
- Under systemd, restart a hung daemon with a watchdog its scheduler feeds ([#1959](https://github.com/nledford/Ladderback/pull/1959))
- Tell a machine's own rules when its hub has been unreachable for 15 minutes ([#1957](https://github.com/nledford/Ladderback/pull/1957))
- Carry when each plan becomes overdue to the hub ([#1881](https://github.com/nledford/Ladderback/pull/1881)) ([#1931](https://github.com/nledford/Ladderback/pull/1931))
- The hub and the status answer say whether a machine is covered ([#1961](https://github.com/nledford/Ladderback/pull/1961))
- The header counts machines needing attention in words, lists its narrow panel in Tab order, and holds still ([#1960](https://github.com/nledford/Ladderback/pull/1960))
- The password that made a pairing token approves its machine in the same sitting ([#1962](https://github.com/nledford/Ladderback/pull/1962))
- Show the hub's Recovery Kit behind a step-up and with `ladderback recovery-kit` ([#1963](https://github.com/nledford/Ladderback/pull/1963))
- The hub's dashboard shows the hub's coverage verdict for each machine ([#1964](https://github.com/nledford/Ladderback/pull/1964))
- Confirm the Recovery Kit by a random group, on the page's API and with `ladderback recovery-kit --confirm` ([#1968](https://github.com/nledford/Ladderback/pull/1968))
- Announce the hub's dashboard changes to screen readers, settled and summed ([#1969](https://github.com/nledford/Ladderback/pull/1969))
- The hub's dashboard says where things stand first ([#1977](https://github.com/nledford/Ladderback/pull/1977))
- Recover a hub whose key was lost or leaked, with its Recovery Kit seed (hub side) ([#1985](https://github.com/nledford/Ladderback/pull/1985))
- Notify open pages when the daemon is updated ([#2007](https://github.com/nledford/Ladderback/pull/2007))
- A recovered hub's chain proves the floors its earlier keys signed ([#2011](https://github.com/nledford/Ladderback/pull/2011))
- The Recovery Kit's pages in the browser, with a banner while it waits ([#2012](https://github.com/nledford/Ladderback/pull/2012))
- Hub-recover ends recovery mode on another machine ([#2017](https://github.com/nledford/Ladderback/pull/2017))
- Keep each run's log on its machine and show it on the operation's page ([#2016](https://github.com/nledford/Ladderback/pull/2016))
- Download the Recovery Kit as a file, with the seed's QR code ([#2021](https://github.com/nledford/Ladderback/pull/2021))
- The hub holds every lease and its own maintenance for 7 days and an hour after a recovery ([#2026](https://github.com/nledford/Ladderback/pull/2026))
- The hub shows a machine's run log, read a page at a time over the link ([#2029](https://github.com/nledford/Ladderback/pull/2029))
- A machine follows its hub to a new TLS key only on proof ([#2058](https://github.com/nledford/Ladderback/pull/2058))
- Warn when the system doesn't lower a worker's or a hook's priority ([#2077](https://github.com/nledford/Ladderback/pull/2077))
- Recover a hub onto an empty data folder (#1468, slice 5c) ([#2091](https://github.com/nledford/Ladderback/pull/2091))
- Sign in through a trusted reverse proxy on the same machine ([#2097](https://github.com/nledford/Ladderback/pull/2097))
- A machine that sees two hubs recovered from one Recovery Kit stops maintaining ([#2109](https://github.com/nledford/Ladderback/pull/2109))
- The hub tells when a machine's maintenance claim is refused ([#2132](https://github.com/nledford/Ladderback/pull/2132))
- The hub's dashboard shows the claims it refused each machine ([#2136](https://github.com/nledford/Ladderback/pull/2136))
- A machine's page says when two hubs were recovered from one Recovery Kit ([#2137](https://github.com/nledford/Ladderback/pull/2137))
- A machine tells its notification rules when two hubs were recovered from one Recovery Kit ([#2139](https://github.com/nledford/Ladderback/pull/2139))
- Offer Japanese in development builds ([#2121](https://github.com/nledford/Ladderback/pull/2121))
- Say at a machine's terminal that the hub it left is gone, ending its hold ([#2144](https://github.com/nledford/Ladderback/pull/2144))
- The next hub doesn't maintain what a machine still held after leaving its hub reports ([#2157](https://github.com/nledford/Ladderback/pull/2157))
- The next hub's Machines page shows a machine held after leaving, and until when ([#2162](https://github.com/nledford/Ladderback/pull/2162))
- Translate backup notifications into Japanese ([#2122](https://github.com/nledford/Ladderback/pull/2122))
- Translate status notifications into Japanese ([#2123](https://github.com/nledford/Ladderback/pull/2123))
- Translate display settings into Japanese ([#2124](https://github.com/nledford/Ladderback/pull/2124))
- Translate command help into Japanese ([#2125](https://github.com/nledford/Ladderback/pull/2125))
- Translate the start page into Japanese ([#2126](https://github.com/nledford/Ladderback/pull/2126))
- A recovered hub keeps an unknown machine waiting for approval ([#2191](https://github.com/nledford/Ladderback/pull/2191))
- A person approves or rejects a machine waiting after a recovery ([#2192](https://github.com/nledford/Ladderback/pull/2192))
- The Machines tab shows a waiting machine's flags ([#2198](https://github.com/nledford/Ladderback/pull/2198))
- A hub says when it refuses a machine's connection, and why ([#2203](https://github.com/nledford/Ladderback/pull/2203))
- A check tells data no index file lists from data waiting for the next prune ([#2204](https://github.com/nledford/Ladderback/pull/2204))
- A hub's registry approves a list of machines waiting after a recovery, all or none ([#2256](https://github.com/nledford/Ladderback/pull/2256))
- A connection the hub refuses for its build says which side to upgrade ([#2265](https://github.com/nledford/Ladderback/pull/2265))
- Approve several machines waiting after a recovery in one list with one step-up ([#2267](https://github.com/nledford/Ladderback/pull/2267))
- A repository left out of the report to the hub says so on its row ([#2270](https://github.com/nledford/Ladderback/pull/2270))
- A machine's page says which side to upgrade while its hub refuses its build ([#2281](https://github.com/nledford/Ladderback/pull/2281))
- A machine tells its own rules when its hub refuses its build ([#2286](https://github.com/nledford/Ladderback/pull/2286))
- Approve several machines back after a recovery in one list on the Machines tab ([#2287](https://github.com/nledford/Ladderback/pull/2287))
- A hub says when a machine can't read the hub's frames ([#2291](https://github.com/nledford/Ladderback/pull/2291))
- Approving machines in one list marks each box that keeps the list from being approved ([#2324](https://github.com/nledford/Ladderback/pull/2324))
- The start page says which scheduled plans no notification rule would tell of a failed backup ([#2350](https://github.com/nledford/Ladderback/pull/2350))
- Each side of a hub connection lists the message shapes it reads ([#2359](https://github.com/nledford/Ladderback/pull/2359))
- Go back to the previous release after an update whose migration it can't read ([#2369](https://github.com/nledford/Ladderback/pull/2369))
- Name the plan in each reply about a backup ([#2423](https://github.com/nledford/Ladderback/pull/2423))
- Say what a plan's Start button does ([#2381](https://github.com/nledford/Ladderback/pull/2381))
- A repository whose index is incomplete needs attention until a check finds it whole ([#2394](https://github.com/nledford/Ladderback/pull/2394))

### Fixed

- A rejection removes only a machine that still waits, and the pairing dialog keeps its answer through Escape ([#1918](https://github.com/nledford/Ladderback/pull/1918))
- Keep focus in sight as a table replaces its skeleton in WebKit ([#1934](https://github.com/nledford/Ladderback/pull/1934))
- Size a disclosure menu's panel to its rows and open it upward at the window's foot ([#1930](https://github.com/nledford/Ladderback/pull/1930))
- Stop the clock from the start without racing real time ([#1876](https://github.com/nledford/Ladderback/pull/1876)) ([#1966](https://github.com/nledford/Ladderback/pull/1966))
- Prevent cookies from masking a live session ([#1967](https://github.com/nledford/Ladderback/pull/1967))
- Copy the footer's version without invisible isolation marks ([#1972](https://github.com/nledford/Ladderback/pull/1972))
- After a plan is deleted, focus waits on the page's heading ([#1973](https://github.com/nledford/Ladderback/pull/1973))
- The hub's own card says how a Back up start stands ([#1989](https://github.com/nledford/Ladderback/pull/1989))
- Mask secrets quoted by older rclone builds ([#2010](https://github.com/nledford/Ladderback/pull/2010))
- Keep keyboard focus when an Operations row disappears ([#2025](https://github.com/nledford/Ladderback/pull/2025))
- Bound retention reads through an unresponsive rclone server ([#2033](https://github.com/nledford/Ladderback/pull/2033))
- Keep punctuation with paths and addresses in table cells ([#2035](https://github.com/nledford/Ladderback/pull/2035))
- Stop wrapped rclone after retention evaluation ([#2034](https://github.com/nledford/Ladderback/pull/2034))
- The hub's own maintenance claims its lease in the hub's registry ([#2043](https://github.com/nledford/Ladderback/pull/2043))
- Return focus as a dialog closes, so a quick Tab after Escape keeps its place ([#2053](https://github.com/nledford/Ladderback/pull/2053))
- Run backups, maintenance and hooks in the background, honoring nice ([#2051](https://github.com/nledford/Ladderback/pull/2051))
- Show the daemon log's times in the viewer's locale and zone ([#2066](https://github.com/nledford/Ladderback/pull/2066))
- Fit the hub's machine page operations table at 1280 px ([#2069](https://github.com/nledford/Ladderback/pull/2069))
- Hand focus to a table's heading as a focused row leaves, while the row still stands ([#2074](https://github.com/nledford/Ladderback/pull/2074))
- Keep a recovery kit answer that lands as its context closes ([#2100](https://github.com/nledford/Ladderback/pull/2100))
- Keep keyboard focus on the Pending changes page when a decided proposal leaves ([#2102](https://github.com/nledford/Ladderback/pull/2102))
- Leaving a hub drops the reports meant for it rather than sending them to the next hub ([#2105](https://github.com/nledford/Ladderback/pull/2105))
- Avoid creating missing OpenDAL directories ([#2116](https://github.com/nledford/Ladderback/pull/2116))
- A machine that leaves its hub holds its repositories until the hub's leases would have run out ([#2108](https://github.com/nledford/Ladderback/pull/2108))
- Check offered translations in release builds ([#2119](https://github.com/nledford/Ladderback/pull/2119))
- Report an unreadable operation history ([#2115](https://github.com/nledford/Ladderback/pull/2115))
- A paused repository's row says why its maintenance is paused ([#2134](https://github.com/nledford/Ladderback/pull/2134))
- Report when notifications cannot read the operation log ([#2140](https://github.com/nledford/Ladderback/pull/2140))
- Tell a later forked recovery with the same keys and instant ([#2149](https://github.com/nledford/Ladderback/pull/2149))
- Keep a slow hub.forked from delaying hub.unreachable and the next connection ([#2151](https://github.com/nledford/Ladderback/pull/2151))
- The next hub grants no other machine a repository a machine held after leaving reports ([#2158](https://github.com/nledford/Ladderback/pull/2158))
- Upgrade croner to 5, which reads SUN-SUN as Sundays and refuses day names and L where they don't belong ([#2161](https://github.com/nledford/Ladderback/pull/2161))
- A machine's report to its hub names the repositories it maintains itself first ([#2193](https://github.com/nledford/Ladderback/pull/2193))
- No check finding or history row sends a person to a rustic command ([#2194](https://github.com/nledford/Ladderback/pull/2194))
- A check's findings say in Ladderback's words what they mean ([#2195](https://github.com/nledford/Ladderback/pull/2195))
- Red-first judges only tests that run, not ignored ones ([#2197](https://github.com/nledford/Ladderback/pull/2197))
- A forget preview's rclone stops when the daemon dies by any cause ([#2206](https://github.com/nledford/Ladderback/pull/2206))
- An exported rustic profile says Ladderback maintains its repository ([#2258](https://github.com/nledford/Ladderback/pull/2258))
- A backup that reads unchanged files again because the index lost their data ends with a warning, not green ([#2266](https://github.com/nledford/Ladderback/pull/2266))
- A running hook stops when the daemon dies by any cause ([#2269](https://github.com/nledford/Ladderback/pull/2269))
- A backup whose parent tree no index file lists warns that the index is incomplete ([#2283](https://github.com/nledford/Ladderback/pull/2283))
- A password command stops when the daemon dies by any cause ([#2284](https://github.com/nledford/Ladderback/pull/2284))
- A restore or download that meets data missing from the index fails with its own code ([#2289](https://github.com/nledford/Ladderback/pull/2289))
- The "Pair with a hub" tab's live updates can be paused ([#2290](https://github.com/nledford/Ladderback/pull/2290))
- A prune on a repository whose index lost data fails with its own error and deletes nothing ([#2341](https://github.com/nledford/Ladderback/pull/2341))
- A machine that can't read the hub's Welcome on each retry stays one refusal ([#2339](https://github.com/nledford/Ladderback/pull/2339))
- A machine paired under --hostname comes back after a hub recovery under that name ([#2349](https://github.com/nledford/Ladderback/pull/2349))
- Refuse a restore or download of data missing from the index with 422, not 503 ([#2351](https://github.com/nledford/Ladderback/pull/2351))
- A prune preview, or a prune refused for damage, leaves stale temporary files in the repository ([#2358](https://github.com/nledford/Ladderback/pull/2358))
- A prune leaves every pack younger than the longest backup budget ([#2352](https://github.com/nledford/Ladderback/pull/2352))
- Measure a running step's time left by the daemon's clock ([#2363](https://github.com/nledford/Ladderback/pull/2363))
- Read the hub's log on a fresh connection, not one the daemon is closing ([#2364](https://github.com/nledford/Ladderback/pull/2364))
- Start a progress bar's time left again when its card turns to another operation ([#2366](https://github.com/nledford/Ladderback/pull/2366))
- Tell the hub a running operation's progress again when the machine reconnects ([#2379](https://github.com/nledford/Ladderback/pull/2379))
- Preserve standings during unpair refresh ([#2386](https://github.com/nledford/Ladderback/pull/2386))
- Seed demo hub backup history ([#2376](https://github.com/nledford/Ladderback/pull/2376))
- State damaged prune deletion guarantee ([#2389](https://github.com/nledford/Ladderback/pull/2389))
- Install the cached browser packages past a Breaks, and read only the distribution's apt sources ([#2387](https://github.com/nledford/Ladderback/pull/2387))
- The Operations page says it cannot reach Ladderback when the daemon stops while its events stream opens ([#2419](https://github.com/nledford/Ladderback/pull/2419))
- Unlock file locks before closing ([#2430](https://github.com/nledford/Ladderback/pull/2430))
- Refuse prune while restic is active ([#2391](https://github.com/nledford/Ladderback/pull/2391))
- Date maintenance refusals from hub answers ([#2388](https://github.com/nledford/Ladderback/pull/2388))
- A prune that needs a pack file gone from storage is refused with its own code ([#2431](https://github.com/nledford/Ladderback/pull/2431))

### Thanks

- @fred-vu ([#2095](https://github.com/nledford/Ladderback/pull/2095)), their first contribution

## [0.9.0-rc.3](https://github.com/nledford/Ladderback/compare/v0.9.0-rc.2...v0.9.0-rc.3) - 2026-12-17

### Added

- Go back to the previous release after an update whose migration it can't read ([#2369](https://github.com/nledford/Ladderback/pull/2369))
- Name the plan in each reply about a backup ([#2423](https://github.com/nledford/Ladderback/pull/2423))
- Say what a plan's Start button does ([#2381](https://github.com/nledford/Ladderback/pull/2381))
- A repository whose index is incomplete needs attention until a check finds it whole ([#2394](https://github.com/nledford/Ladderback/pull/2394))

### Fixed

- Start a progress bar's time left again when its card turns to another operation ([#2366](https://github.com/nledford/Ladderback/pull/2366))
- Tell the hub a running operation's progress again when the machine reconnects ([#2379](https://github.com/nledford/Ladderback/pull/2379))
- Preserve standings during unpair refresh ([#2386](https://github.com/nledford/Ladderback/pull/2386))
- Seed demo hub backup history ([#2376](https://github.com/nledford/Ladderback/pull/2376))
- State damaged prune deletion guarantee ([#2389](https://github.com/nledford/Ladderback/pull/2389))
- Install the cached browser packages past a Breaks, and read only the distribution's apt sources ([#2387](https://github.com/nledford/Ladderback/pull/2387))
- The Operations page says it cannot reach Ladderback when the daemon stops while its events stream opens ([#2419](https://github.com/nledford/Ladderback/pull/2419))
- Unlock file locks before closing ([#2430](https://github.com/nledford/Ladderback/pull/2430))
- Refuse prune while restic is active ([#2391](https://github.com/nledford/Ladderback/pull/2391))
- Date maintenance refusals from hub answers ([#2388](https://github.com/nledford/Ladderback/pull/2388))
- A prune that needs a pack file gone from storage is refused with its own code ([#2431](https://github.com/nledford/Ladderback/pull/2431))

## [0.9.0-rc.2](https://github.com/nledford/Ladderback/compare/v0.9.0-rc.1...v0.9.0-rc.2) - 2026-12-15

### Added

- A hub says when a machine can't read the hub's frames ([#2291](https://github.com/nledford/Ladderback/pull/2291))
- Approving machines in one list marks each box that keeps the list from being approved ([#2324](https://github.com/nledford/Ladderback/pull/2324))
- The start page says which scheduled plans no notification rule would tell of a failed backup ([#2350](https://github.com/nledford/Ladderback/pull/2350))
- Each side of a hub connection lists the message shapes it reads ([#2359](https://github.com/nledford/Ladderback/pull/2359))

### Fixed

- A prune on a repository whose index lost data fails with its own error and deletes nothing ([#2341](https://github.com/nledford/Ladderback/pull/2341))
- A machine that can't read the hub's Welcome on each retry stays one refusal ([#2339](https://github.com/nledford/Ladderback/pull/2339))
- A machine paired under --hostname comes back after a hub recovery under that name ([#2349](https://github.com/nledford/Ladderback/pull/2349))
- Refuse a restore or download of data missing from the index with 422, not 503 ([#2351](https://github.com/nledford/Ladderback/pull/2351))
- A prune preview, or a prune refused for damage, leaves stale temporary files in the repository ([#2358](https://github.com/nledford/Ladderback/pull/2358))
- A prune leaves every pack younger than the longest backup budget ([#2352](https://github.com/nledford/Ladderback/pull/2352))
- Measure a running step's time left by the daemon's clock ([#2363](https://github.com/nledford/Ladderback/pull/2363))
- Read the hub's log on a fresh connection, not one the daemon is closing ([#2364](https://github.com/nledford/Ladderback/pull/2364))

## [0.9.0-rc.1](https://github.com/nledford/Ladderback/compare/v0.8.0...v0.9.0-rc.1) - 2026-12-13

### Breaking

- Machines follow a recovered hub's recovery chain ([#1987](https://github.com/nledford/Ladderback/pull/1987))
- A machine follows its hub's recovery numbered above the next, and sends its key when it connects ([#2024](https://github.com/nledford/Ladderback/pull/2024)): a 0.8.0 machine's Proof has no machine_key, and the hub
closes its connection; as since the recovery chain joined Challenge,
upgrade the hub first, then its machines.
- A paired machine says why its maintenance is paused, naming the machine that holds it ([#2084](https://github.com/nledford/Ladderback/pull/2084))

### Added

- On a hub the header's first link is Machines, and a page not found marks no link current ([#1928](https://github.com/nledford/Ladderback/pull/1928))
- Decide whether a machine needs attention by whether its plans are covered (#1880, slices 1-2) ([#1929](https://github.com/nledford/Ladderback/pull/1929))
- Pair a machine with its hub from its own page (#1665, slice 5) ([#1932](https://github.com/nledford/Ladderback/pull/1932))
- A hub shows a paired machine's failure in the machine's own words, with its warnings ([#1958](https://github.com/nledford/Ladderback/pull/1958))
- Read the hub dashboard's times as ages ([#1933](https://github.com/nledford/Ladderback/pull/1933))
- Under systemd, restart a hung daemon with a watchdog its scheduler feeds ([#1959](https://github.com/nledford/Ladderback/pull/1959))
- Tell a machine's own rules when its hub has been unreachable for 15 minutes ([#1957](https://github.com/nledford/Ladderback/pull/1957))
- Carry when each plan becomes overdue to the hub ([#1881](https://github.com/nledford/Ladderback/pull/1881)), stacked on #1929 ([#1931](https://github.com/nledford/Ladderback/pull/1931))
- The hub and the status answer say whether a machine is covered ([#1961](https://github.com/nledford/Ladderback/pull/1961))
- The header counts machines needing attention in words, lists its narrow panel in Tab order, and holds still ([#1960](https://github.com/nledford/Ladderback/pull/1960))
- The password that made a pairing token approves its machine in the same sitting ([#1962](https://github.com/nledford/Ladderback/pull/1962))
- Show the hub's Recovery Kit behind a step-up and with `ladderback recovery-kit` ([#1963](https://github.com/nledford/Ladderback/pull/1963))
- The hub's dashboard shows the hub's coverage verdict for each machine ([#1964](https://github.com/nledford/Ladderback/pull/1964))
- Confirm the Recovery Kit by a random group, on the page's API and with `ladderback recovery-kit --confirm` ([#1968](https://github.com/nledford/Ladderback/pull/1968))
- Announce the hub's dashboard changes to screen readers, settled and summed ([#1969](https://github.com/nledford/Ladderback/pull/1969))
- The hub's dashboard says where things stand first ([#1977](https://github.com/nledford/Ladderback/pull/1977))
- Recover a hub whose key was lost or leaked, with its Recovery Kit seed (hub side) ([#1985](https://github.com/nledford/Ladderback/pull/1985))
- Notify open pages when the daemon is updated ([#2007](https://github.com/nledford/Ladderback/pull/2007))
- A recovered hub's chain proves the floors its earlier keys signed ([#2011](https://github.com/nledford/Ladderback/pull/2011))
- The Recovery Kit's pages in the browser, with a banner while it waits ([#2012](https://github.com/nledford/Ladderback/pull/2012))
- Hub-recover ends recovery mode on another machine ([#2017](https://github.com/nledford/Ladderback/pull/2017))
- Keep each run's log on its machine and show it on the operation's page ([#2016](https://github.com/nledford/Ladderback/pull/2016))
- Download the Recovery Kit as a file, with the seed's QR code ([#2021](https://github.com/nledford/Ladderback/pull/2021))
- The hub holds every lease and its own maintenance for 7 days and an hour after a recovery ([#2026](https://github.com/nledford/Ladderback/pull/2026))
- The hub shows a machine's run log, read a page at a time over the link ([#2029](https://github.com/nledford/Ladderback/pull/2029))
- A machine follows its hub to a new TLS key only on proof ([#2058](https://github.com/nledford/Ladderback/pull/2058))
- Warn when the system doesn't lower a worker's or a hook's priority ([#2077](https://github.com/nledford/Ladderback/pull/2077))
- Recover a hub onto an empty data folder (#1468, slice 5c) ([#2091](https://github.com/nledford/Ladderback/pull/2091))
- Sign in through a trusted reverse proxy on the same machine ([#2097](https://github.com/nledford/Ladderback/pull/2097))
- A machine that sees two hubs recovered from one Recovery Kit stops maintaining ([#2109](https://github.com/nledford/Ladderback/pull/2109))
- The hub tells when a machine's maintenance claim is refused ([#2132](https://github.com/nledford/Ladderback/pull/2132))
- The hub's dashboard shows the claims it refused each machine ([#2136](https://github.com/nledford/Ladderback/pull/2136))
- A machine's page says when two hubs were recovered from one Recovery Kit ([#2137](https://github.com/nledford/Ladderback/pull/2137))
- A machine tells its notification rules when two hubs were recovered from one Recovery Kit ([#2139](https://github.com/nledford/Ladderback/pull/2139))
- Offer Japanese in development builds ([#2121](https://github.com/nledford/Ladderback/pull/2121))
- Say at a machine's terminal that the hub it left is gone, ending its hold ([#2144](https://github.com/nledford/Ladderback/pull/2144))
- The next hub doesn't maintain what a machine still held after leaving its hub reports ([#2157](https://github.com/nledford/Ladderback/pull/2157))
- The next hub's Machines page shows a machine held after leaving, and until when ([#2162](https://github.com/nledford/Ladderback/pull/2162))
- Translate backup notifications into Japanese (stacked on #2121) ([#2122](https://github.com/nledford/Ladderback/pull/2122))
- Translate status notifications into Japanese (stacked on #2121) ([#2123](https://github.com/nledford/Ladderback/pull/2123))
- Translate display settings into Japanese (stacked on #2121) ([#2124](https://github.com/nledford/Ladderback/pull/2124))
- Translate command help into Japanese ([#2125](https://github.com/nledford/Ladderback/pull/2125))
- Translate the start page into Japanese ([#2126](https://github.com/nledford/Ladderback/pull/2126))
- A recovered hub keeps an unknown machine waiting for approval ([#2191](https://github.com/nledford/Ladderback/pull/2191))
- A person approves or rejects a machine waiting after a recovery ([#2192](https://github.com/nledford/Ladderback/pull/2192))
- The Machines tab shows a waiting machine's flags ([#2198](https://github.com/nledford/Ladderback/pull/2198))
- A hub says when it refuses a machine's connection, and why ([#2203](https://github.com/nledford/Ladderback/pull/2203))
- A check tells data no index file lists from data waiting for the next prune ([#2204](https://github.com/nledford/Ladderback/pull/2204))
- A hub's registry approves a list of machines waiting after a recovery, all or none ([#2256](https://github.com/nledford/Ladderback/pull/2256))
- A connection the hub refuses for its build says which side to upgrade ([#2265](https://github.com/nledford/Ladderback/pull/2265))
- Approve several machines waiting after a recovery in one list with one step-up ([#2267](https://github.com/nledford/Ladderback/pull/2267))
- A repository left out of the report to the hub says so on its row ([#2270](https://github.com/nledford/Ladderback/pull/2270))
- A machine's page says which side to upgrade while its hub refuses its build ([#2281](https://github.com/nledford/Ladderback/pull/2281))
- A machine tells its own rules when its hub refuses its build ([#2286](https://github.com/nledford/Ladderback/pull/2286))
- Approve several machines back after a recovery in one list on the Machines tab ([#2287](https://github.com/nledford/Ladderback/pull/2287))

### Fixed

- A rejection removes only a machine that still waits, and the pairing dialog keeps its answer through Escape ([#1918](https://github.com/nledford/Ladderback/pull/1918))
- Keep focus in sight as a table replaces its skeleton in WebKit ([#1934](https://github.com/nledford/Ladderback/pull/1934))
- Size a disclosure menu's panel to its rows and open it upward at the window's foot ([#1930](https://github.com/nledford/Ladderback/pull/1930))
- Stop the clock from the start without racing real time ([#1876](https://github.com/nledford/Ladderback/pull/1876)) ([#1966](https://github.com/nledford/Ladderback/pull/1966))
- Prevent cookies from masking a live session ([#1967](https://github.com/nledford/Ladderback/pull/1967))
- Copy the footer's version without invisible isolation marks ([#1972](https://github.com/nledford/Ladderback/pull/1972))
- After a plan is deleted, focus waits on the page's heading ([#1973](https://github.com/nledford/Ladderback/pull/1973))
- The hub's own card says how a Back up start stands ([#1989](https://github.com/nledford/Ladderback/pull/1989))
- Mask secrets quoted by older rclone builds ([#2010](https://github.com/nledford/Ladderback/pull/2010))
- Keep keyboard focus when an Operations row disappears ([#2025](https://github.com/nledford/Ladderback/pull/2025))
- Bound retention reads through an unresponsive rclone server ([#2033](https://github.com/nledford/Ladderback/pull/2033))
- Keep punctuation with paths and addresses in table cells ([#2035](https://github.com/nledford/Ladderback/pull/2035))
- Stop wrapped rclone after retention evaluation ([#2034](https://github.com/nledford/Ladderback/pull/2034))
- The hub's own maintenance claims its lease in the hub's registry ([#2043](https://github.com/nledford/Ladderback/pull/2043))
- Return focus as a dialog closes, so a quick Tab after Escape keeps its place ([#2053](https://github.com/nledford/Ladderback/pull/2053))
- Run backups, maintenance and hooks in the background, honoring nice ([#2051](https://github.com/nledford/Ladderback/pull/2051))
- Show the daemon log's times in the viewer's locale and zone ([#2066](https://github.com/nledford/Ladderback/pull/2066))
- Fit the hub's machine page operations table at 1280 px ([#2069](https://github.com/nledford/Ladderback/pull/2069))
- Hand focus to a table's heading as a focused row leaves, while the row still stands ([#2074](https://github.com/nledford/Ladderback/pull/2074))
- Keep a recovery kit answer that lands as its context closes ([#2100](https://github.com/nledford/Ladderback/pull/2100))
- Keep keyboard focus on the Pending changes page when a decided proposal leaves ([#2102](https://github.com/nledford/Ladderback/pull/2102))
- Leaving a hub drops the reports meant for it rather than sending them to the next hub ([#2105](https://github.com/nledford/Ladderback/pull/2105))
- Avoid creating missing OpenDAL directories ([#2116](https://github.com/nledford/Ladderback/pull/2116))
- A machine that leaves its hub holds its repositories until the hub's leases would have run out ([#2108](https://github.com/nledford/Ladderback/pull/2108))
- Check offered translations in release builds ([#2119](https://github.com/nledford/Ladderback/pull/2119))
- Report an unreadable operation history ([#2115](https://github.com/nledford/Ladderback/pull/2115))
- A paused repository's row says why its maintenance is paused ([#2134](https://github.com/nledford/Ladderback/pull/2134))
- Report when notifications cannot read the operation log ([#2140](https://github.com/nledford/Ladderback/pull/2140))
- Tell a later forked recovery with the same keys and instant ([#2149](https://github.com/nledford/Ladderback/pull/2149))
- Keep a slow hub.forked from delaying hub.unreachable and the next connection ([#2151](https://github.com/nledford/Ladderback/pull/2151))
- The next hub grants no other machine a repository a machine held after leaving reports (stacked on #2157) ([#2158](https://github.com/nledford/Ladderback/pull/2158))
- Upgrade croner to 5, which reads SUN-SUN as Sundays and refuses day names and L where they don't belong ([#2161](https://github.com/nledford/Ladderback/pull/2161))
- A machine's report to its hub names the repositories it maintains itself first ([#2193](https://github.com/nledford/Ladderback/pull/2193))
- No check finding or history row sends a person to a rustic command ([#2194](https://github.com/nledford/Ladderback/pull/2194))
- A check's findings say in Ladderback's words what they mean ([#2195](https://github.com/nledford/Ladderback/pull/2195))
- Red-first judges only tests that run, not ignored ones ([#2197](https://github.com/nledford/Ladderback/pull/2197))
- A forget preview's rclone stops when the daemon dies by any cause ([#2206](https://github.com/nledford/Ladderback/pull/2206))
- An exported rustic profile says Ladderback maintains its repository ([#2258](https://github.com/nledford/Ladderback/pull/2258))
- A backup that reads unchanged files again because the index lost their data ends with a warning, not green ([#2266](https://github.com/nledford/Ladderback/pull/2266))
- A running hook stops when the daemon dies by any cause ([#2269](https://github.com/nledford/Ladderback/pull/2269))
- A backup whose parent tree no index file lists warns that the index is incomplete ([#2283](https://github.com/nledford/Ladderback/pull/2283))
- A password command stops when the daemon dies by any cause ([#2284](https://github.com/nledford/Ladderback/pull/2284))
- A restore or download that meets data missing from the index fails with its own code ([#2289](https://github.com/nledford/Ladderback/pull/2289))
- The "Pair with a hub" tab's live updates can be paused ([#2290](https://github.com/nledford/Ladderback/pull/2290))

## [0.8.0](https://github.com/nledford/Ladderback/compare/v0.7.0...v0.8.0) - 2026-12-01

### Upgrading from 0.7.0

Upgrade the hub first, then its machines. A 0.7.0 machine keeps working with a 0.8.0 hub, with no change on the machine, so they can follow at your own pace. On its first start, 0.8.0 adds what scheduled maintenance keeps to its database, with every existing row kept. Going back to 0.7.0 afterward needs a copy of the data folder made before the upgrade ([Upgrading before 1.0](https://github.com/nledford/Ladderback/blob/main/docs/guide/hub.md#upgrading-before-10)).

Existing repositories keep the maintenance they had: only a repository you create in 0.8.0 gets the weekly check and the prune after it.

### Breaking

- A restored hub renews a lease only when its holder proves it still holds it ([#1899](https://github.com/nledford/Ladderback/pull/1899))

### Added

- Run a repository's check on its own schedule ([#1783](https://github.com/nledford/Ladderback/pull/1783))
- A card's status follows its title, its title links to its page, and a menu ends its actions ([#1793](https://github.com/nledford/Ladderback/pull/1793))
- The hub's dashboard first loads as still cards ([#1799](https://github.com/nledford/Ladderback/pull/1799))
- Prune a repository on its own schedule, waiting for backups and recording skips ([#1807](https://github.com/nledford/Ladderback/pull/1807))
- Back up a fresh copy of the database with the data folder ([#1853](https://github.com/nledford/Ladderback/pull/1853))
- Show each repository's last check and the attention three skipped runs need ([#1831](https://github.com/nledford/Ladderback/pull/1831))
- Add a machine from the Machines tab and the empty Dashboard ([#1855](https://github.com/nledford/Ladderback/pull/1855))
- A machine waiting for approval asks its hub every 5 seconds for 15 minutes ([#1860](https://github.com/nledford/Ladderback/pull/1860))
- Keep a closed pairing dialog's token, and list and revoke unused tokens on the Machines tab ([#1872](https://github.com/nledford/Ladderback/pull/1872))
- Offer the hub's own certificate first only when the page is at the hub's own address ([#1877](https://github.com/nledford/Ladderback/pull/1877))
- The form of a plan over the data folder names what its backups leave out ([#1874](https://github.com/nledford/Ladderback/pull/1874))
- The pairing dialog turns to the machine that paired with its token, to approve or reject it ([#1905](https://github.com/nledford/Ladderback/pull/1905))
- Check a new repository every week, prune it after, and say when maintenance is next due ([#1906](https://github.com/nledford/Ladderback/pull/1906))
- A machine whose scheduler stops lets go of its hub, so the hub shows it offline ([#1923](https://github.com/nledford/Ladderback/pull/1923))

### Fixed

- A narrow card keeps its words whole, its facts a ledger, and a running card says Running once ([#1806](https://github.com/nledford/Ladderback/pull/1806))
- Say sign-in off on the API tokens tab as information ([#1816](https://github.com/nledford/Ladderback/pull/1816))
- Keep the dashboard's attention links, and their focus, across changes ([#1820](https://github.com/nledford/Ladderback/pull/1820))
- Move focus to the heading when Back or Forward changes one machine's page to another's ([#1826](https://github.com/nledford/Ladderback/pull/1826))
- Name every empty required field of the plan form at once ([#1856](https://github.com/nledford/Ladderback/pull/1856))
- Say a plan saved without a schedule runs only when started ([#1857](https://github.com/nledford/Ladderback/pull/1857))
- Clear the repository form's problems as its request is sent ([#1861](https://github.com/nledford/Ladderback/pull/1861))
- Kill a daemon at exit even when the run hasn't read its worker's news ([#1870](https://github.com/nledford/Ladderback/pull/1870))
- A hub's clock set forward or back no longer hastens or delays a machine's offline alert ([#1913](https://github.com/nledford/Ladderback/pull/1913))
- Scheduled maintenance follows config changes during its wait, is skipped when held at its turn, and records a restart ([#1911](https://github.com/nledford/Ladderback/pull/1911))
- A scheduled prune waits while its repository's scheduled check waits ([#1924](https://github.com/nledford/Ladderback/pull/1924))

## [0.7.0](https://github.com/nledford/Ladderback/compare/v0.6.0...v0.7.0) - 2026-11-29

### Upgrading from 0.6.0

Install 0.7.0 and start it; there are no other steps. A hub and its machines can be upgraded in any order: a 0.6.0 machine pairs and reports to a 0.7.0 hub as before, but takes none of the hub's commands until it runs 0.7.0 too. Going back to 0.6.0 afterward needs a copy of the data folder made before the upgrade ([Upgrading before 1.0](https://github.com/nledford/Ladderback/blob/main/docs/guide/hub.md#upgrading-before-10)).

### Added

- Keep a daily copy of the database ([#1677](https://github.com/nledford/Ladderback/pull/1677))
- Maintenance runs wait their turn under maintenance-concurrency, so a long prune no longer holds up backups ([#1682](https://github.com/nledford/Ladderback/pull/1682))
- The hub's dashboard shows a card for each machine, the hub's own first ([#1694](https://github.com/nledford/Ladderback/pull/1694), [#1716](https://github.com/nledford/Ladderback/pull/1716))
- The hub starts and cancels a machine's backups ([#1683](https://github.com/nledford/Ladderback/pull/1683))
- Each machine card shows its version, and notes one older or newer than the hub ([#1717](https://github.com/nledford/Ladderback/pull/1717))
- Live updates catch up on what they missed after the connection comes back ([#1742](https://github.com/nledford/Ladderback/pull/1742))

### Fixed

- A machine restored from an older database starts a new epoch, so the hub keeps its reports ([#1684](https://github.com/nledford/Ladderback/pull/1684))
- A paired machine without its hub's lease shows maintenance as paused at once ([#1696](https://github.com/nledford/Ladderback/pull/1696))
- Wrap a wide table's caption within its frame on a small screen ([#1697](https://github.com/nledford/Ladderback/pull/1697))
- A machine tells its hub its plans again each time it reconnects ([#1704](https://github.com/nledford/Ladderback/pull/1704))
- The Repositories page says who maintains each repository with the Password column hidden ([#1688](https://github.com/nledford/Ladderback/pull/1688))
- A restarted hub waits for every approved machine before it grants maintenance ([#1708](https://github.com/nledford/Ladderback/pull/1708))
- Operations started in the same millisecond keep their order in the history ([#1735](https://github.com/nledford/Ladderback/pull/1735))
- A failed operation keeps its failure when a late update arrives after the history is read again ([#1737](https://github.com/nledford/Ladderback/pull/1737))
- A machine reports the plans that fit one message and counts the rest as left out ([#1702](https://github.com/nledford/Ladderback/pull/1702))
- A parked run and a resumed run tell a moved plan by one rule ([#1740](https://github.com/nledford/Ladderback/pull/1740))
- Show the hub's machines when it doesn't say which it is, and say when a backup's start goes unanswered ([#1715](https://github.com/nledford/Ladderback/pull/1715))
- A paired machine's card keeps its last backup while its plan runs again ([#1700](https://github.com/nledford/Ladderback/pull/1700))
- A repository's page warns that restic mustn't maintain it ([#1739](https://github.com/nledford/Ladderback/pull/1739))
- A hub command asked as its machine reconnects hears its answer ([#1741](https://github.com/nledford/Ladderback/pull/1741))
- A backup an update or restart cut off runs again once, and one it can't make up is reported missed ([#1759](https://github.com/nledford/Ladderback/pull/1759))
- A machine card shows its last good backup after a failed run ([#1758](https://github.com/nledford/Ladderback/pull/1758))

## [0.6.0](https://github.com/nledford/Ladderback/compare/v0.5.0...v0.6.0) - 2026-11-27

### Upgrading from 0.5.0

Install 0.6.0 and start it: that is the whole upgrade for the program (#1648).

- **Stop 0.5.0 first.** A 0.6.0 start beside a running 0.5.0 daemon is refused, and so is a command, with a message saying another Ladderback holds the data folder.
- **On its first start**, 0.6.0 renames `agent-id` and `agent-key` to `machine-id` and `machine-key`, keeping the machine's ID and key. It copies the operation log into the new baseline schema and keeps the old log beside it as `ladderback.db.before-baseline`. The copy needs about three times the log's size free in the data folder. To go back to 0.5.0, put `ladderback.db.before-baseline` back as `ladderback.db` and install 0.5.0.
- **Retag the snapshots 0.5.0 took.** Their tag `ladderback-agent:<id>` is now `ladderback-machine:<id>` (#1631), and Ladderback doesn't rewrite your repositories itself. Until they are retagged, those snapshots list as orphaned history of an unknown machine, a plan's next backup finds no parent among them and reads its sources in full, and the repository counts as shared with another machine for 30 days.

  For each repository, and each machine that backs up to it, with `<id>` from that machine's `machine-id` file (on macOS in `~/Library/Application Support/ladderback`), run these four commands in order. rustic 0.11 refuses `--add` together with `--remove`, so it takes two passes, each tried with `--dry-run` first:

  ```sh
  rustic --no-cache --dry-run tag --filter-tags ladderback-agent:<id> --add ladderback-machine:<id>
  rustic --no-cache tag --filter-tags ladderback-agent:<id> --add ladderback-machine:<id>
  rustic --no-cache --dry-run tag --filter-tags ladderback-agent:<id> --remove ladderback-agent:<id>
  rustic --no-cache tag --filter-tags ladderback-agent:<id> --remove ladderback-agent:<id>
  ```

- **An exported rustic profile** that filters on `ladderback-agent:` is refused on import; export it again from 0.6.0.

### Breaking

- The wire and stored names say machine where they said agent: the snapshot tag, the sync protocol, the API's error and warning codes, and the key files in the data folder (#1631). API clients that match on a code that said `agent` must use the new one.
- Hub mode is set in `config.toml`'s `[serve]` table, with the address and the allowed host names; `serve --hub` takes an optional `=false` (#1634).
- One reviewed baseline schema replaces the 29 migrations (#1635). A 0.5.0 operation log is copied into it on the first start (see above); a build from before the baseline can't open the copy.
- A prune waits while another machine backs up to its repository (#1636).
- Every build ships the hub; the `hub` Cargo feature is gone (#1645).

### Added

- A Docker image of the release binary, for an agent or a hub, not yet supported ([#1196](https://github.com/nledford/Ladderback/pull/1196))
- Connect a paired machine to its hub and check it with hub-status ([#1199](https://github.com/nledford/Ladderback/pull/1199))
- Give each API token its own permissions ([#1214](https://github.com/nledford/Ladderback/pull/1214))
- Mark a changed live table row until it is seen ([#1218](https://github.com/nledford/Ladderback/pull/1218))
- Say when a run with no total last reported, and draw a still spinner as dots ([#1217](https://github.com/nledford/Ladderback/pull/1217))
- AI agents can list a snapshot's folder and find a file across snapshots through MCP ([#1201](https://github.com/nledford/Ladderback/pull/1201))
- An AI agent can read the daemon's log through MCP, filtered and paged ([#1232](https://github.com/nledford/Ladderback/pull/1232))
- Describe every command and option of --help in the reader's language ([#1239](https://github.com/nledford/Ladderback/pull/1239))
- Make a pairing token in the hub's Settings, shown once with the hub key's fingerprint ([#1231](https://github.com/nledford/Ladderback/pull/1231))
- Choose each API token's permissions and what AI agents may do without a token ([#1244](https://github.com/nledford/Ladderback/pull/1244))
- A hub serves its own TLS, and its pairing tokens pin its certificate ([#1254](https://github.com/nledford/Ladderback/pull/1254))
- Build demo and test repositories from a declared snapshot history ([#1266](https://github.com/nledford/Ladderback/pull/1266))
- Flag lookalike machine hostnames and refuse invisible ones ([#1260](https://github.com/nledford/Ladderback/pull/1260))
- Approve a waiting machine from the hub's terminal ([#1275](https://github.com/nledford/Ladderback/pull/1275))
- A paired machine follows its hub to a new address ([#1270](https://github.com/nledford/Ladderback/pull/1270))
- An AI agent can read the pairing steps and this machine's hub through MCP ([#1273](https://github.com/nledford/Ladderback/pull/1273))
- Name the before-hook that stopped a backup and show its warnings live ([#1286](https://github.com/nledford/Ladderback/pull/1286))
- A paired machine tells its hub its time zone ([#1285](https://github.com/nledford/Ladderback/pull/1285))
- Warn on a hub's Machines tab and in the guide that a hub behind a reverse proxy must turn sign-in on ([#1288](https://github.com/nledford/Ladderback/pull/1288))
- Approve a waiting machine on the hub's Settings page ([#1279](https://github.com/nledford/Ladderback/pull/1279))
- Name each restore by its entry and target, and end a backup that gave way to a newer run as superseded ([#1297](https://github.com/nledford/Ladderback/pull/1297))
- Let readers hide, show and reorder a table's columns ([#1292](https://github.com/nledford/Ladderback/pull/1292))
- Show the running version in a footer at the foot of every page ([#1350](https://github.com/nledford/Ladderback/pull/1350))
- Stand the header's content in the page's frame and draw the pages' links in the text's color ([#1322](https://github.com/nledford/Ladderback/pull/1322))
- Put the pages' links behind a menu button below 41rem ([#1347](https://github.com/nledford/Ladderback/pull/1347))
- Send the web UI's files precompressed and answer a handler's panic with 500 ([#1388](https://github.com/nledford/Ladderback/pull/1388))
- Stop maintaining in a data folder copied from another computer ([#1410](https://github.com/nledford/Ladderback/pull/1410))
- Paired machines send their operations' starts and ends to the hub, replayed in order after outages ([#1436](https://github.com/nledford/Ladderback/pull/1436))
- The hub gives each repository at most one maintenance owner ([#1451](https://github.com/nledford/Ladderback/pull/1451))
- Take one computer under each machine ID, and forget it at the hub's terminal ([#1477](https://github.com/nledford/Ladderback/pull/1477))
- The hub's dashboard of its approved machines, followed live ([#1483](https://github.com/nledford/Ladderback/pull/1483))
- A paired machine maintains a repository only while it holds its hub's lease ([#1485](https://github.com/nledford/Ladderback/pull/1485))
- A machine its hub refused as a second computer can take a new machine ID ([#1487](https://github.com/nledford/Ladderback/pull/1487))
- A paired machine reports its plans and progress to the hub's dashboard ([#1494](https://github.com/nledford/Ladderback/pull/1494))
- Remove or reject a machine on the hub, and let a waiting one lapse after 7 days ([#1492](https://github.com/nledford/Ladderback/pull/1492))
- A hub that starts moves no repository to a new owner until its machines report ([#1499](https://github.com/nledford/Ladderback/pull/1499))
- A one-line header with a Settings menu, and links standing alone without an underline ([#1496](https://github.com/nledford/Ladderback/pull/1496))
- A paired machine tells its hub when a repository holds another machine's snapshots ([#1510](https://github.com/nledford/Ladderback/pull/1510))
- A paired machine shows and alerts when its maintenance is paused for want of a lease ([#1512](https://github.com/nledford/Ladderback/pull/1512))
- A machine its hub removed or rejected can take a new machine ID and ask again ([#1515](https://github.com/nledford/Ladderback/pull/1515))
- End hub recovery mode from the Machines page ([#1602](https://github.com/nledford/Ladderback/pull/1602))
- The hub's Machines tab flags a machine whose ID it refused for a second computer ([#1605](https://github.com/nledford/Ladderback/pull/1605))
- A paired machine stays connected to its hub, and the hub shows it online ([#1611](https://github.com/nledford/Ladderback/pull/1611))
- A shared navigation bar whose small-screen menu opens over the page and closes on a press outside ([#1614](https://github.com/nledford/Ladderback/pull/1614))
- The hub alerts when a paired machine stays offline 15 minutes ([#1641](https://github.com/nledford/Ladderback/pull/1641))
- A machine leaves a lost or replaced hub with `ladderback unpair` ([#1643](https://github.com/nledford/Ladderback/pull/1643))
- A machine running 0.5.0 upgrades by installing 0.6.0 and starting it ([#1648](https://github.com/nledford/Ladderback/pull/1648))
- A hub's start page is its dashboard ([#1667](https://github.com/nledford/Ladderback/pull/1667))

### Changed

- Sort every table's rows with one sort function ([#1441](https://github.com/nledford/Ladderback/pull/1441))
- The web UI downloads 28% less, its wasm built for size ([#1442](https://github.com/nledford/Ladderback/pull/1442))

### Fixed

- A toast no longer moves what follows it on the page ([#1209](https://github.com/nledford/Ladderback/pull/1209))
- Steadier loading, progress and tooltip motion ([#1213](https://github.com/nledford/Ladderback/pull/1213))
- Refuse a second waiting backup of a plan started by hand ([#1211](https://github.com/nledford/Ladderback/pull/1211))
- Import-profile lists a profile's commands and asks before writing them ([#1219](https://github.com/nledford/Ladderback/pull/1219))
- Log a failing session store again only after a write changed the sessions ([#1228](https://github.com/nledford/Ladderback/pull/1228))
- Advise ftps:// in the plain-FTP warning ([#1229](https://github.com/nledford/Ladderback/pull/1229))
- Drop the stale note under the Propose permission ([#1230](https://github.com/nledford/Ladderback/pull/1230))
- Escape the import's notices and the service manager's words on the command line ([#1235](https://github.com/nledford/Ladderback/pull/1235))
- Log a failing API-token store again only after a write changed the tokens ([#1236](https://github.com/nledford/Ladderback/pull/1236))
- Say why a snapshot listing failed in rustic's own words, as maintenance does ([#1252](https://github.com/nledford/Ladderback/pull/1252))
- A run whose keyring is locked waits for it to be unlocked ([#1233](https://github.com/nledford/Ladderback/pull/1233))
- Read the admin password and its file safely: named pipes, permissions and terminal echo ([#1257](https://github.com/nledford/Ladderback/pull/1257))
- Say the keyring is locked when its unlock prompt was dismissed ([#1268](https://github.com/nledford/Ladderback/pull/1268))
- Show the pairing token's lapse time in the viewer's time zone ([#1276](https://github.com/nledford/Ladderback/pull/1276))
- Refuse relative option paths at job start and ignore relative XDG folders ([#1284](https://github.com/nledford/Ladderback/pull/1284))
- Compare, log and cancel repository locations as decisions 49 and 80 say ([#1289](https://github.com/nledford/Ladderback/pull/1289))
- The pairing steps say to approve on the hub's Settings page ([#1298](https://github.com/nledford/Ladderback/pull/1298))
- Settings → Machines speaks through the screen-reader announcer ([#1296](https://github.com/nledford/Ladderback/pull/1296))
- Read cargo tree without color in the release-test plan ([#1304](https://github.com/nledford/Ladderback/pull/1304))
- A wrong step-up and "Copied." are read once on Settings → Machines and Pending changes ([#1313](https://github.com/nledford/Ladderback/pull/1313))
- Log when a machine pairs with the hub ([#1315](https://github.com/nledford/Ladderback/pull/1315))
- A backup that waited for its keyring and never ran says why ([#1318](https://github.com/nledford/Ladderback/pull/1318))
- Write pairing-token's times in the person's own time zone ([#1316](https://github.com/nledford/Ladderback/pull/1316))
- A wrong admin password on Settings → AI agents is read once ([#1321](https://github.com/nledford/Ladderback/pull/1321))
- Make the hub's keys at its first start ([#1319](https://github.com/nledford/Ladderback/pull/1319))
- Say which hostname the hub holds when a machine pairs again ([#1323](https://github.com/nledford/Ladderback/pull/1323))
- How queued and keyring-waiting backups end when the history, a cancel or a deleted plan gets in the way ([#1331](https://github.com/nledford/Ladderback/pull/1331))
- Refuse every character that hides in a machine's hostname ([#1348](https://github.com/nledford/Ladderback/pull/1348))
- An approved machine that pairs again is told so, and the hub logs approvals ([#1363](https://github.com/nledford/Ladderback/pull/1363))
- Confirm a step-up by the hub key's fingerprint, the one ID every screen shows ([#1364](https://github.com/nledford/Ladderback/pull/1364))
- Bound request heads and served connections, and close the hub's front door on shutdown ([#1370](https://github.com/nledford/Ladderback/pull/1370))
- Pairing over a plain http address names no certificate ([#1376](https://github.com/nledford/Ladderback/pull/1376))
- Set-password and pair turn core dumps off before they prompt, and Ctrl-\ puts echo back ([#1379](https://github.com/nledford/Ladderback/pull/1379))
- Point the start page and sign-in notices to the web UI's own pages ([#1382](https://github.com/nledford/Ladderback/pull/1382))
- Check-keyring says when the macOS keychain asks, and install-restart waits for the answer ([#1412](https://github.com/nledford/Ladderback/pull/1412))
- Keep a panic's message out of the daemon's log and the commands' stderr ([#1417](https://github.com/nledford/Ladderback/pull/1417))
- Point set-password notices to the Admin password tab ([#1414](https://github.com/nledford/Ladderback/pull/1414))
- Leave a panic's message out of the web UI's console line ([#1422](https://github.com/nledford/Ladderback/pull/1422))
- Pairing_state names no certificate for a plain http address ([#1423](https://github.com/nledford/Ladderback/pull/1423))
- Say when install-service starts a service another daemon will block ([#1424](https://github.com/nledford/Ladderback/pull/1424))
- Clear a step-up field's wrong-password error when a later try is refused for another reason ([#1433](https://github.com/nledford/Ladderback/pull/1433))
- Show a repeated row once and sort times by instant ([#1435](https://github.com/nledford/Ladderback/pull/1435))
- Announce a second wrong try in the gallery's step-up demos ([#1438](https://github.com/nledford/Ladderback/pull/1438))
- Read a debug build's UI files off the async runtime ([#1446](https://github.com/nledford/Ladderback/pull/1446))
- Say what each pairing-token use would do while the hub runs ([#1448](https://github.com/nledford/Ladderback/pull/1448))
- A machine paired with a new hub takes that hub's lease grants ([#1493](https://github.com/nledford/Ladderback/pull/1493))
- Drop the replacement token from the proof-refused message ([#1497](https://github.com/nledford/Ladderback/pull/1497))
- Maintenance on a paired machine judges its leases by the floor its hub sync sets, so a clock set back can't lengthen one ([#1519](https://github.com/nledford/Ladderback/pull/1519))
- Sign development installs on macOS ([#1600](https://github.com/nledford/Ladderback/pull/1600))
- Keep a plan's interval schedule when its form is saved, and say how often it runs ([#1608](https://github.com/nledford/Ladderback/pull/1608))
- Each repository's row says who maintains it ([#1615](https://github.com/nledford/Ladderback/pull/1615))
- Say when an imported plan has no schedule, at the import and on the start page ([#1616](https://github.com/nledford/Ladderback/pull/1616))
- A prune deletes nothing once its machine's hub lease has lapsed (#1482, #573 slice 1) ([#1617](https://github.com/nledford/Ladderback/pull/1617))
- A lease the hub grants, or a machine gives up, survives a crash or, on Linux, a power cut ([#1632](https://github.com/nledford/Ladderback/pull/1632))
- The Machines table and pairing-token say machine ID, not agent ID ([#1640](https://github.com/nledford/Ladderback/pull/1640))

### Known limits

- With a hub, a repository several machines back up to is maintained by none of them: the hub leases a repository only to a machine alone in using it, and choosing a shared repository's owner on the hub comes in M9 (#1445). A machine that asks to maintain such a repository is refused with `maintenance-no-lease`, and nothing changes in it.
- That machine's Repositories and Snapshots pages don't yet say its maintenance is paused, and still offer the maintenance buttons (#1671).

## [0.6.0-rc.2](https://github.com/nledford/Ladderback/compare/v0.6.0-rc.1...v0.6.0-rc.2) - 2026-11-26

### Upgrading

From 0.6.0-rc.1: install this release and restart Ladderback; nothing else changes. From 0.5.0: follow "Upgrading from 0.5.0" in the 0.6.0-rc.1 notes, which holds for this release too.

### Added

- A hub's start page is its dashboard ([#1667](https://github.com/nledford/Ladderback/pull/1667))

## [0.6.0-rc.1](https://github.com/nledford/Ladderback/compare/v0.5.0...v0.6.0-rc.1) - 2026-11-26

### Upgrading from 0.5.0

Install 0.6.0 and start it: that is the whole upgrade for the program (#1648).

- **Stop 0.5.0 first.** A 0.6.0 start beside a running 0.5.0 daemon is refused, and so is a command, with a message saying another Ladderback holds the data folder.
- **On its first start**, 0.6.0 renames `agent-id` and `agent-key` to `machine-id` and `machine-key`, keeping the machine's ID and key. It copies the operation log into the new baseline schema and keeps the old log beside it as `ladderback.db.before-baseline`. The copy needs about three times the log's size free in the data folder. To go back to 0.5.0, put `ladderback.db.before-baseline` back as `ladderback.db` and install 0.5.0.
- **Retag the snapshots 0.5.0 took.** Their tag `ladderback-agent:<id>` is now `ladderback-machine:<id>` (#1631), and Ladderback doesn't rewrite your repositories itself. Until they are retagged, those snapshots list as orphaned history of an unknown machine, a plan's next backup finds no parent among them and reads its sources in full, and the repository counts as shared with another machine for 30 days.

  For each repository, and each machine that backs up to it, with `<id>` from that machine's `machine-id` file (on macOS in `~/Library/Application Support/ladderback`), run these four commands in order. rustic 0.11 refuses `--add` together with `--remove`, so it takes two passes, each tried with `--dry-run` first:

  ```sh
  rustic --no-cache --dry-run tag --filter-tags ladderback-agent:<id> --add ladderback-machine:<id>
  rustic --no-cache tag --filter-tags ladderback-agent:<id> --add ladderback-machine:<id>
  rustic --no-cache --dry-run tag --filter-tags ladderback-agent:<id> --remove ladderback-agent:<id>
  rustic --no-cache tag --filter-tags ladderback-agent:<id> --remove ladderback-agent:<id>
  ```

- **An exported rustic profile** that filters on `ladderback-agent:` is refused on import; export it again from 0.6.0.

### Breaking

- The wire and stored names say machine where they said agent: the snapshot tag, the sync protocol, the API's error and warning codes, and the key files in the data folder (#1631). API clients that match on a code that said `agent` must use the new one.
- Hub mode is set in `config.toml`'s `[serve]` table, with the address and the allowed host names; `serve --hub` takes an optional `=false` (#1634).
- One reviewed baseline schema replaces the 29 migrations (#1635). A 0.5.0 operation log is copied into it on the first start (see above); a build from before the baseline can't open the copy.
- A prune waits while another machine backs up to its repository (#1636).
- Every build ships the hub; the `hub` Cargo feature is gone (#1645).

### Added

- A Docker image of the release binary, for an agent or a hub, not yet supported ([#1196](https://github.com/nledford/Ladderback/pull/1196))
- Connect a paired machine to its hub and check it with hub-status ([#1199](https://github.com/nledford/Ladderback/pull/1199))
- Give each API token its own permissions ([#1214](https://github.com/nledford/Ladderback/pull/1214))
- Mark a changed live table row until it is seen ([#1218](https://github.com/nledford/Ladderback/pull/1218))
- Say when a run with no total last reported, and draw a still spinner as dots ([#1217](https://github.com/nledford/Ladderback/pull/1217))
- AI agents can list a snapshot's folder and find a file across snapshots through MCP ([#1201](https://github.com/nledford/Ladderback/pull/1201))
- An AI agent can read the daemon's log through MCP, filtered and paged ([#1232](https://github.com/nledford/Ladderback/pull/1232))
- Describe every command and option of --help in the reader's language ([#1239](https://github.com/nledford/Ladderback/pull/1239))
- Make a pairing token in the hub's Settings, shown once with the hub key's fingerprint ([#1231](https://github.com/nledford/Ladderback/pull/1231))
- Choose each API token's permissions and what AI agents may do without a token ([#1244](https://github.com/nledford/Ladderback/pull/1244))
- A hub serves its own TLS, and its pairing tokens pin its certificate ([#1254](https://github.com/nledford/Ladderback/pull/1254))
- Build demo and test repositories from a declared snapshot history ([#1266](https://github.com/nledford/Ladderback/pull/1266))
- Flag lookalike machine hostnames and refuse invisible ones ([#1260](https://github.com/nledford/Ladderback/pull/1260))
- Approve a waiting machine from the hub's terminal ([#1275](https://github.com/nledford/Ladderback/pull/1275))
- A paired machine follows its hub to a new address ([#1270](https://github.com/nledford/Ladderback/pull/1270))
- An AI agent can read the pairing steps and this machine's hub through MCP ([#1273](https://github.com/nledford/Ladderback/pull/1273))
- Name the before-hook that stopped a backup and show its warnings live ([#1286](https://github.com/nledford/Ladderback/pull/1286))
- A paired machine tells its hub its time zone ([#1285](https://github.com/nledford/Ladderback/pull/1285))
- Warn on a hub's Machines tab and in the guide that a hub behind a reverse proxy must turn sign-in on ([#1288](https://github.com/nledford/Ladderback/pull/1288))
- Approve a waiting machine on the hub's Settings page ([#1279](https://github.com/nledford/Ladderback/pull/1279))
- Name each restore by its entry and target, and end a backup that gave way to a newer run as superseded ([#1297](https://github.com/nledford/Ladderback/pull/1297))
- Let readers hide, show and reorder a table's columns ([#1292](https://github.com/nledford/Ladderback/pull/1292))
- Show the running version in a footer at the foot of every page ([#1350](https://github.com/nledford/Ladderback/pull/1350))
- Stand the header's content in the page's frame and draw the pages' links in the text's color ([#1322](https://github.com/nledford/Ladderback/pull/1322))
- Put the pages' links behind a menu button below 41rem ([#1347](https://github.com/nledford/Ladderback/pull/1347))
- Send the web UI's files precompressed and answer a handler's panic with 500 ([#1388](https://github.com/nledford/Ladderback/pull/1388))
- Stop maintaining in a data folder copied from another computer ([#1410](https://github.com/nledford/Ladderback/pull/1410))
- Paired machines send their operations' starts and ends to the hub, replayed in order after outages ([#1436](https://github.com/nledford/Ladderback/pull/1436))
- The hub gives each repository at most one maintenance owner ([#1451](https://github.com/nledford/Ladderback/pull/1451))
- Take one computer under each machine ID, and forget it at the hub's terminal ([#1477](https://github.com/nledford/Ladderback/pull/1477))
- The hub's dashboard of its approved machines, followed live ([#1483](https://github.com/nledford/Ladderback/pull/1483))
- A paired machine maintains a repository only while it holds its hub's lease ([#1485](https://github.com/nledford/Ladderback/pull/1485))
- A machine its hub refused as a second computer can take a new machine ID ([#1487](https://github.com/nledford/Ladderback/pull/1487))
- A paired machine reports its plans and progress to the hub's dashboard ([#1494](https://github.com/nledford/Ladderback/pull/1494))
- Remove or reject a machine on the hub, and let a waiting one lapse after 7 days ([#1492](https://github.com/nledford/Ladderback/pull/1492))
- A hub that starts moves no repository to a new owner until its machines report ([#1499](https://github.com/nledford/Ladderback/pull/1499))
- A one-line header with a Settings menu, and links standing alone without an underline ([#1496](https://github.com/nledford/Ladderback/pull/1496))
- A paired machine tells its hub when a repository holds another machine's snapshots ([#1510](https://github.com/nledford/Ladderback/pull/1510))
- A paired machine shows and alerts when its maintenance is paused for want of a lease ([#1512](https://github.com/nledford/Ladderback/pull/1512))
- A machine its hub removed or rejected can take a new machine ID and ask again ([#1515](https://github.com/nledford/Ladderback/pull/1515))
- End hub recovery mode from the Machines page ([#1602](https://github.com/nledford/Ladderback/pull/1602))
- The hub's Machines tab flags a machine whose ID it refused for a second computer ([#1605](https://github.com/nledford/Ladderback/pull/1605))
- A paired machine stays connected to its hub, and the hub shows it online ([#1611](https://github.com/nledford/Ladderback/pull/1611))
- A shared navigation bar whose small-screen menu opens over the page and closes on a press outside ([#1614](https://github.com/nledford/Ladderback/pull/1614))
- The hub alerts when a paired machine stays offline 15 minutes ([#1641](https://github.com/nledford/Ladderback/pull/1641))
- A machine leaves a lost or replaced hub with `ladderback unpair` ([#1643](https://github.com/nledford/Ladderback/pull/1643))
- A machine running 0.5.0 upgrades by installing 0.6.0 and starting it ([#1648](https://github.com/nledford/Ladderback/pull/1648))

### Changed

- Sort every table's rows with one sort function ([#1441](https://github.com/nledford/Ladderback/pull/1441))
- The web UI downloads 28% less, its wasm built for size ([#1442](https://github.com/nledford/Ladderback/pull/1442))

### Fixed

- A toast no longer moves what follows it on the page ([#1209](https://github.com/nledford/Ladderback/pull/1209))
- Steadier loading, progress and tooltip motion ([#1213](https://github.com/nledford/Ladderback/pull/1213))
- Refuse a second waiting backup of a plan started by hand ([#1211](https://github.com/nledford/Ladderback/pull/1211))
- Import-profile lists a profile's commands and asks before writing them ([#1219](https://github.com/nledford/Ladderback/pull/1219))
- Log a failing session store again only after a write changed the sessions ([#1228](https://github.com/nledford/Ladderback/pull/1228))
- Advise ftps:// in the plain-FTP warning ([#1229](https://github.com/nledford/Ladderback/pull/1229))
- Drop the stale note under the Propose permission ([#1230](https://github.com/nledford/Ladderback/pull/1230))
- Escape the import's notices and the service manager's words on the command line ([#1235](https://github.com/nledford/Ladderback/pull/1235))
- Log a failing API-token store again only after a write changed the tokens ([#1236](https://github.com/nledford/Ladderback/pull/1236))
- Say why a snapshot listing failed in rustic's own words, as maintenance does ([#1252](https://github.com/nledford/Ladderback/pull/1252))
- A run whose keyring is locked waits for it to be unlocked ([#1233](https://github.com/nledford/Ladderback/pull/1233))
- Read the admin password and its file safely: named pipes, permissions and terminal echo ([#1257](https://github.com/nledford/Ladderback/pull/1257))
- Say the keyring is locked when its unlock prompt was dismissed ([#1268](https://github.com/nledford/Ladderback/pull/1268))
- Show the pairing token's lapse time in the viewer's time zone ([#1276](https://github.com/nledford/Ladderback/pull/1276))
- Refuse relative option paths at job start and ignore relative XDG folders ([#1284](https://github.com/nledford/Ladderback/pull/1284))
- Compare, log and cancel repository locations as decisions 49 and 80 say ([#1289](https://github.com/nledford/Ladderback/pull/1289))
- The pairing steps say to approve on the hub's Settings page ([#1298](https://github.com/nledford/Ladderback/pull/1298))
- Settings → Machines speaks through the screen-reader announcer ([#1296](https://github.com/nledford/Ladderback/pull/1296))
- Read cargo tree without color in the release-test plan ([#1304](https://github.com/nledford/Ladderback/pull/1304))
- A wrong step-up and "Copied." are read once on Settings → Machines and Pending changes ([#1313](https://github.com/nledford/Ladderback/pull/1313))
- Log when a machine pairs with the hub ([#1315](https://github.com/nledford/Ladderback/pull/1315))
- A backup that waited for its keyring and never ran says why ([#1318](https://github.com/nledford/Ladderback/pull/1318))
- Write pairing-token's times in the person's own time zone ([#1316](https://github.com/nledford/Ladderback/pull/1316))
- A wrong admin password on Settings → AI agents is read once ([#1321](https://github.com/nledford/Ladderback/pull/1321))
- Make the hub's keys at its first start ([#1319](https://github.com/nledford/Ladderback/pull/1319))
- Say which hostname the hub holds when a machine pairs again ([#1323](https://github.com/nledford/Ladderback/pull/1323))
- How queued and keyring-waiting backups end when the history, a cancel or a deleted plan gets in the way ([#1331](https://github.com/nledford/Ladderback/pull/1331))
- Refuse every character that hides in a machine's hostname ([#1348](https://github.com/nledford/Ladderback/pull/1348))
- An approved machine that pairs again is told so, and the hub logs approvals ([#1363](https://github.com/nledford/Ladderback/pull/1363))
- Confirm a step-up by the hub key's fingerprint, the one ID every screen shows ([#1364](https://github.com/nledford/Ladderback/pull/1364))
- Bound request heads and served connections, and close the hub's front door on shutdown ([#1370](https://github.com/nledford/Ladderback/pull/1370))
- Pairing over a plain http address names no certificate ([#1376](https://github.com/nledford/Ladderback/pull/1376))
- Set-password and pair turn core dumps off before they prompt, and Ctrl-\ puts echo back ([#1379](https://github.com/nledford/Ladderback/pull/1379))
- Point the start page and sign-in notices to the web UI's own pages ([#1382](https://github.com/nledford/Ladderback/pull/1382))
- Check-keyring says when the macOS keychain asks, and install-restart waits for the answer ([#1412](https://github.com/nledford/Ladderback/pull/1412))
- Keep a panic's message out of the daemon's log and the commands' stderr ([#1417](https://github.com/nledford/Ladderback/pull/1417))
- Point set-password notices to the Admin password tab ([#1414](https://github.com/nledford/Ladderback/pull/1414))
- Leave a panic's message out of the web UI's console line ([#1422](https://github.com/nledford/Ladderback/pull/1422))
- Pairing_state names no certificate for a plain http address ([#1423](https://github.com/nledford/Ladderback/pull/1423))
- Say when install-service starts a service another daemon will block ([#1424](https://github.com/nledford/Ladderback/pull/1424))
- Clear a step-up field's wrong-password error when a later try is refused for another reason ([#1433](https://github.com/nledford/Ladderback/pull/1433))
- Show a repeated row once and sort times by instant ([#1435](https://github.com/nledford/Ladderback/pull/1435))
- Announce a second wrong try in the gallery's step-up demos ([#1438](https://github.com/nledford/Ladderback/pull/1438))
- Read a debug build's UI files off the async runtime ([#1446](https://github.com/nledford/Ladderback/pull/1446))
- Say what each pairing-token use would do while the hub runs ([#1448](https://github.com/nledford/Ladderback/pull/1448))
- A machine paired with a new hub takes that hub's lease grants ([#1493](https://github.com/nledford/Ladderback/pull/1493))
- Drop the replacement token from the proof-refused message ([#1497](https://github.com/nledford/Ladderback/pull/1497))
- Maintenance on a paired machine judges its leases by the floor its hub sync sets, so a clock set back can't lengthen one ([#1519](https://github.com/nledford/Ladderback/pull/1519))
- Sign development installs on macOS ([#1600](https://github.com/nledford/Ladderback/pull/1600))
- Keep a plan's interval schedule when its form is saved, and say how often it runs ([#1608](https://github.com/nledford/Ladderback/pull/1608))
- Each repository's row says who maintains it ([#1615](https://github.com/nledford/Ladderback/pull/1615))
- Say when an imported plan has no schedule, at the import and on the start page ([#1616](https://github.com/nledford/Ladderback/pull/1616))
- A prune deletes nothing once its machine's hub lease has lapsed (#1482, #573 slice 1) ([#1617](https://github.com/nledford/Ladderback/pull/1617))
- A lease the hub grants, or a machine gives up, survives a crash or, on Linux, a power cut ([#1632](https://github.com/nledford/Ladderback/pull/1632))
- The Machines table and pairing-token say machine ID, not agent ID ([#1640](https://github.com/nledford/Ladderback/pull/1640))

## [0.5.0](https://github.com/nledford/Ladderback/compare/v0.4.0...v0.5.0) - 2026-11-20

### Added

- Add a shared tabs component ([#921](https://github.com/nledford/Ladderback/pull/921))
- Show what a proposal would forget, before and after, on the Pending changes page ([#915](https://github.com/nledford/Ladderback/pull/915))
- Say on the Repositories page when the keyring can't be started on demand ([#946](https://github.com/nledford/Ladderback/pull/946))
- Add a shared alert component ([#964](https://github.com/nledford/Ladderback/pull/964))
- Give Success, Warning and Error a color pair every component can use ([#966](https://github.com/nledford/Ladderback/pull/966))
- Add vertical and responsive orientations to tabs ([#965](https://github.com/nledford/Ladderback/pull/965))
- Approve a proposal that could delete snapshots from its forget preview ([#971](https://github.com/nledford/Ladderback/pull/971))
- Show the Log and Plans pages' refusals as error alerts ([#984](https://github.com/nledford/Ladderback/pull/984))
- Choose a narrow or full-width page in Settings ([#950](https://github.com/nledford/Ladderback/pull/950))
- Draw the progress bar in the shared tone and size ([#987](https://github.com/nledford/Ladderback/pull/987))
- Add a shared banner component that remembers its dismissal ([#1005](https://github.com/nledford/Ladderback/pull/1005))
- Add a shared badge component ([#990](https://github.com/nledford/Ladderback/pull/990))
- Move the toast onto the shared look, with a tone, an icon and a Dismiss button ([#1007](https://github.com/nledford/Ladderback/pull/1007))
- Show refusals on the Snapshots page and in a snapshot's restore and download dialogs as error alerts ([#1018](https://github.com/nledford/Ladderback/pull/1018))
- Show the Settings sections as tabs, each with an address ([#1031](https://github.com/nledford/Ladderback/pull/1031))
- Show an operation that succeeded with warnings in the Warning tone ([#1028](https://github.com/nledford/Ladderback/pull/1028))
- Draw the checkbox and radio group from the tokens ([#1027](https://github.com/nledford/Ladderback/pull/1027))
- Show the Pending changes page's refusals as error alerts ([#1032](https://github.com/nledford/Ladderback/pull/1032))
- Propose, read and withdraw setup changes from an AI agent ([#1049](https://github.com/nledford/Ladderback/pull/1049))
- Draw every page link with the shared link ([#1017](https://github.com/nledford/Ladderback/pull/1017))
- Draw every page-wide notice with the shared banner ([#1033](https://github.com/nledford/Ladderback/pull/1033))
- Dry_run_plan counts what a draft plan would back up, within folders a person allows ([#1064](https://github.com/nledford/Ladderback/pull/1064))
- Publish .deb and .rpm packages with each release ([#1085](https://github.com/nledford/Ladderback/pull/1085))
- Show each page's first load in the shape of what is coming ([#1089](https://github.com/nledford/Ladderback/pull/1089))
- Settings lists and edits the dry-run allowlist ([#1077](https://github.com/nledford/Ladderback/pull/1077))
- Answer your own actions with a toast where the page shows nothing else ([#1090](https://github.com/nledford/Ladderback/pull/1090))
- Warn of missing Full Disk Access on every page ([#1087](https://github.com/nledford/Ladderback/pull/1087))
- Switch the Settings tab when only the address's fragment changes ([#1105](https://github.com/nledford/Ladderback/pull/1105))
- Add a shared Steps component ([#1095](https://github.com/nledford/Ladderback/pull/1095))
- Every table scrolls in a frame of its own, words whole, times as their words ([#1119](https://github.com/nledford/Ladderback/pull/1119))
- Show every page's messages in the shared alert ([#1143](https://github.com/nledford/Ladderback/pull/1143))
- A status summary for AI agents, with overdue plans and unreadable repositories ([#1130](https://github.com/nledford/Ladderback/pull/1130))
- Warn when an rclone-command gives a flag a credential as text ([#1162](https://github.com/nledford/Ladderback/pull/1162))

### Fixed

- Name a restore's and a download's row on the Operations page by its repository and its kind ([#943](https://github.com/nledford/Ladderback/pull/943))
- Time out a hook that can't get the spawn gate in time ([#988](https://github.com/nledford/Ladderback/pull/988))
- Say a locked keyring is locked, with how to unlock it ([#1010](https://github.com/nledford/Ladderback/pull/1010))
- Wrap an alert's words whole at 320 px with 200 % text ([#1012](https://github.com/nledford/Ladderback/pull/1012))
- Read a forget preview's repositories at once, in the listings' turns ([#1009](https://github.com/nledford/Ladderback/pull/1009))
- Line up the words of tabs in a column at its start ([#1021](https://github.com/nledford/Ladderback/pull/1021))
- Say the keyring is locked when it couldn't keep a typed password ([#1034](https://github.com/nledford/Ladderback/pull/1034))
- Make Warning badges and toasts read at least as strongly as Success, with Error stronger still ([#1061](https://github.com/nledford/Ladderback/pull/1061))
- Answer 404 for an API path no route serves, not the web UI's page ([#1074](https://github.com/nledford/Ladderback/pull/1074))
- Restart the installed service after another program stops it (run install-service again) ([#1088](https://github.com/nledford/Ladderback/pull/1088))
- Keep a badge's and an alert's words beside their icon ([#1084](https://github.com/nledford/Ladderback/pull/1084))
- Show "Loading…" just before the busy region, outside it ([#1102](https://github.com/nledford/Ladderback/pull/1102))
- Install-restart replaces the installed binary only once the daemon is idle ([#1118](https://github.com/nledford/Ladderback/pull/1118))
- Keep a snapshot's ID on one line in narrow tables ([#1149](https://github.com/nledford/Ladderback/pull/1149))
- Give the systemd service a 0077 umask ([#1158](https://github.com/nledford/Ladderback/pull/1158))
- Warn about a secret file other users can change, and refuse a key file others can read or change ([#1154](https://github.com/nledford/Ladderback/pull/1154))
- Log when the session store keeps failing to write ([#1168](https://github.com/nledford/Ladderback/pull/1168))
- Use rustic_core 0.14.0, where a pack a snapshot uses again is recovered one prune later ([#1155](https://github.com/nledford/Ladderback/pull/1155))
- Show the mcp command's description in the reader's language ([#1173](https://github.com/nledford/Ladderback/pull/1173))
- Escape control characters in refusals the command line prints ([#1174](https://github.com/nledford/Ladderback/pull/1174))
- Log when an API token's last use can't be saved ([#1176](https://github.com/nledford/Ladderback/pull/1176))

## [0.4.0](https://github.com/nledford/Ladderback/compare/v0.3.1...v0.4.0) - 2026-11-17

### Breaking

- MCP tools refuse a bad argument as a result the agent reads, take an operation as `operation`, and narrow their input schemas ([#751](https://github.com/nledford/Ladderback/pull/751)): an MCP tool call with an argument the tool cannot take
is now a tool result marked as an error (invalid-arguments), not
JSON-RPC error -32602.

* fix!: the tools that take an operation take it as `operation`

`get_operation`, `wait_operation` and `cancel_operation` took the
operation's ID as `id`, while `run_plan` and `cancel_operation` return
it as `operation`: an agent passing back what a run gave it was refused.
Each now takes it under the name a run returns it.

### Added

- Install from the release archive on Linux, building from source only as the fallback ([#607](https://github.com/nledford/Ladderback/pull/607))
- Scoped API tokens, created and revoked in Settings ([#608](https://github.com/nledford/Ladderback/pull/608))
- Icons and a favicon, with unhashed files revalidated ([#629](https://github.com/nledford/Ladderback/pull/629))
- Say in Settings when an admin password waits for a restart to turn sign-in on ([#632](https://github.com/nledford/Ladderback/pull/632))
- Restart Ladderback from Settings ([#636](https://github.com/nledford/Ladderback/pull/636))
- Set and change the admin password in Settings ([#639](https://github.com/nledford/Ladderback/pull/639))
- Create, edit and delete plans on the Plans page ([#643](https://github.com/nledford/Ladderback/pull/643))
- Choose how long signing in lasts, and keep sessions across restarts ([#641](https://github.com/nledford/Ladderback/pull/641))
- Wipe resolved secrets from memory when they are dropped ([#702](https://github.com/nledford/Ladderback/pull/702))
- `ladderback mcp`, an MCP server through which AI agents check on, run and preview backups ([#640](https://github.com/nledford/Ladderback/pull/640))
- Snapshots name the Ladderback build that made them ([#720](https://github.com/nledford/Ladderback/pull/720))
- Show an icon for each state in status badges ([#717](https://github.com/nledford/Ladderback/pull/717))
- No core dumps or debugger attach for the daemon and its workers ([#701](https://github.com/nledford/Ladderback/pull/701))
- Browse a snapshot's folders and files in an accessible tree ([#729](https://github.com/nledford/Ladderback/pull/729))
- Show a repository's stats, read when asked and after each check ([#760](https://github.com/nledford/Ladderback/pull/760))
- Tell the user when a newer release is available ([#802](https://github.com/nledford/Ladderback/pull/802))
- Run MCP tools once from the command line with `ladderback mcp call` ([#803](https://github.com/nledford/Ladderback/pull/803))
- Give the shared components one vocabulary of tones, sizes and placements ([#807](https://github.com/nledford/Ladderback/pull/807))
- MCP refusals say what to do next in the catalog's words ([#808](https://github.com/nledford/Ladderback/pull/808))
- Add a shared spinner for work in progress ([#816](https://github.com/nledford/Ladderback/pull/816))
- Restore an entry of a snapshot from the web UI, into a new folder by default ([#819](https://github.com/nledford/Ladderback/pull/819))
- Show the daemon's recent log on a Log page of the web UI ([#823](https://github.com/nledford/Ladderback/pull/823))
- Let an AI agent propose plans for a person to confirm ([#820](https://github.com/nledford/Ladderback/pull/820))
- Sign macOS builds from source with a code-signing identity you name ([#828](https://github.com/nledford/Ladderback/pull/828))
- Keep a typed repository password in the system keyring ([#817](https://github.com/nledford/Ladderback/pull/817))
- Turn maintenance from this agent on or off from the Snapshots page ([#825](https://github.com/nledford/Ladderback/pull/825))
- Add a shared icon component ([#834](https://github.com/nledford/Ladderback/pull/834))
- Add a shared button component ([#848](https://github.com/nledford/Ladderback/pull/848))
- Detect a missing Full Disk Access grant on macOS and guide the person to grant it ([#852](https://github.com/nledford/Ladderback/pull/852))
- Add a shared tooltip component ([#855](https://github.com/nledford/Ladderback/pull/855))
- Download a file or folder of a snapshot from its page ([#845](https://github.com/nledford/Ladderback/pull/845))
- List stale translations and offer only the listed languages in a release ([#859](https://github.com/nledford/Ladderback/pull/859))
- Add a shared text field component ([#875](https://github.com/nledford/Ladderback/pull/875))
- Leave the commands out of a profile exported for an AI agent or an API token ([#879](https://github.com/nledford/Ladderback/pull/879))
- Draw every button with the shared button ([#883](https://github.com/nledford/Ladderback/pull/883))
- Wait for the keyring at login before a scheduled run gives up on it ([#885](https://github.com/nledford/Ladderback/pull/885))
- Review, approve and reject an AI agent's proposed plan changes on a Pending changes page ([#858](https://github.com/nledford/Ladderback/pull/858))
- Add a shared table component ([#890](https://github.com/nledford/Ladderback/pull/890))
- Accept only unreviewed translations with accept-translations --all, never stale ones ([#895](https://github.com/nledford/Ladderback/pull/895))
- Choose the web UI's language in Settings ([#899](https://github.com/nledford/Ladderback/pull/899))
- Draw the Pending changes page's buttons with the shared button, busy while the daemon answers ([#901](https://github.com/nledford/Ladderback/pull/901))
- Add a shared link component ([#905](https://github.com/nledford/Ladderback/pull/905))
- Read each keyring entry once with the new build before install-restart restarts ([#910](https://github.com/nledford/Ladderback/pull/910))
- Name the file or folder a restore or a download read on the Operations page ([#916](https://github.com/nledford/Ladderback/pull/916))
- Add a shared skeleton component ([#920](https://github.com/nledford/Ladderback/pull/920))

### Fixed

- A stop signal just after start stops the daemon in order instead of killing it ([#630](https://github.com/nledford/Ladderback/pull/630))
- A plan whose retention keeps everything forgets nothing instead of failing ([#635](https://github.com/nledford/Ladderback/pull/635))
- Say on Linux when a keyring password can't be read before login, and how to choose a Secret Service ([#644](https://github.com/nledford/Ladderback/pull/644))
- A location rule holds on a mixed IPv4 and IPv6 link only if it holds for both ([#646](https://github.com/nledford/Ladderback/pull/646))
- A snapshot whose owner tags disagree is orphaned, never forgotten by a plan ([#713](https://github.com/nledford/Ladderback/pull/713))
- Let just install-restart wait for operations and confirm the build while sign-in is on ([#709](https://github.com/nledford/Ladderback/pull/709))
- The focus ring shows under forced colors in Firefox, and the version wraps in a narrow Safari window ([#631](https://github.com/nledford/Ladderback/pull/631))
- Move focus to the sign-in page after Sign out everywhere in Safari ([#763](https://github.com/nledford/Ladderback/pull/763))
- Keep a repository's further locations with it when a save adds it to config.toml ([#765](https://github.com/nledford/Ladderback/pull/765))
- Tidy the header bar: Sign out's place, its size and the brand's mark ([#770](https://github.com/nledford/Ladderback/pull/770))
- Refuse core dumps and debugger attach in the MCP server ([#806](https://github.com/nledford/Ladderback/pull/806))
- Word the sign-in, token, operation and cursor errors so a program can act on them ([#827](https://github.com/nledford/Ladderback/pull/827))
- Name the right protocol and advice in a location's plain-credentials warning ([#830](https://github.com/nledford/Ladderback/pull/830))
- Tell a missing repository config, a refused hot/cold half and a listing's failure by their own codes ([#835](https://github.com/nledford/Ladderback/pull/835))
- Mask a secret written with TOML's escapes ([#857](https://github.com/nledford/Ladderback/pull/857))
- Keep the reader's place on the Plans page once a plan is saved ([#868](https://github.com/nledford/Ladderback/pull/868))
- Mask the run's secrets and proxy credentials in its hooks' output ([#870](https://github.com/nledford/Ladderback/pull/870))
- Mask the rest of a secret a TOML line-ending backslash pushes onto the next line ([#878](https://github.com/nledford/Ladderback/pull/878))
- Keep an rclone command line out of a failure's detail ([#881](https://github.com/nledford/Ladderback/pull/881))
- End a download in the history when its browser hangs up after its minute ([#887](https://github.com/nledford/Ladderback/pull/887))
- Keep a post-create or post-delete command line out of the daemon's log ([#889](https://github.com/nledford/Ladderback/pull/889))
- Move focus to the Plans heading when a form's opener went with the list ([#898](https://github.com/nledford/Ladderback/pull/898))
- Say when a keyring or password file doesn't answer in time, and how to answer a keychain prompt ([#900](https://github.com/nledford/Ladderback/pull/900))
- Keep Sign in again closed after Escape until the person makes a request ([#917](https://github.com/nledford/Ladderback/pull/917))
- Give back expired downloads' turns before writing their history ([#922](https://github.com/nledford/Ladderback/pull/922))

## [0.3.1](https://github.com/nledford/Ladderback/compare/v0.3.0...v0.3.1) - 2026-11-14

### Before you upgrade

- **Installing from source now needs Node.js 26 or newer.** `scripts/install.sh` refuses an older Node.js and says which version it found; install Node.js 26 first (on Debian and Ubuntu, from NodeSource). Linux means 64-bit x86_64 or aarch64 with glibc 2.35 or newer.
- **Linux release archives:** each release now attaches x86_64 and aarch64 archives and a `SHA256SUMS` file. The install guide's "Download a release (Linux)" section shows how to check and install one.
- **Stops:** an orderly stop (a restart, a reboot, `systemctl stop`) is now recorded as a daemon shutdown and isn't announced, and the daemon is down within 65 s. A crash or power cut is still announced when the daemon starts again.

### Added

- Publish the Linux release archives with checksums ([#599](https://github.com/nledford/Ladderback/pull/599))

### Fixed

- Notify of an operation the daemon stopped during when it starts again ([#588](https://github.com/nledford/Ladderback/pull/588))
- Name a warning's codes in notifications and title ntfy messages in words ([#591](https://github.com/nledford/Ladderback/pull/591))
- Install trunk from its checked prebuilt release instead of building it ([#586](https://github.com/nledford/Ladderback/pull/586))
- Hint at lingering only when it is off, and log secret-file warnings met before a failing secret ([#595](https://github.com/nledford/Ladderback/pull/595))
- Require Node.js 26 and bound the installer's downloads ([#596](https://github.com/nledford/Ladderback/pull/596))
- Link the header's product name to the start page ([#597](https://github.com/nledford/Ladderback/pull/597))
- Stop the daemon within 65 s and let a stopped backup wind down ([#589](https://github.com/nledford/Ladderback/pull/589))

## [0.3.0](https://github.com/nledford/Ladderback/compare/v0.2.0...v0.3.0) - 2026-11-14

Fixes and polish from running 0.2.0 every day on real machines: Linux servers, a Mac and a Raspberry Pi. Ladderback installs with one command; a repository can be reached at several locations, chosen by the network you are on; the Operations page says which step a run is in and why one failed; refusals name the password or credential that was refused; and the header names the running build. There is still no restore: use the `rustic` CLI, and try a restore before relying on the backups. Restore comes in 0.4.

### Upgrading

- **From a checkout of v0.2.0:** run `git checkout -- crates/web/tw-out.css` before `git pull`. Building 0.2.0 rewrote that file, which is no longer tracked, and git won't remove a changed file.
- **On macOS,** a locally built binary is signed ad hoc, so each install is a new program to macOS: it asks again for the keychain, and for Photos or Full Disk Access if Ladderback had them. Choose Always Allow and Allow, or the next backup reads less than it should (it says so with a warning).

### Breaking

- A repository password the repository refuses now answers `503` with the code `password-not-accepted`, where it answered `422` with `operation-failed`. A client that checks for the old code should check for the new one too ([#520](https://github.com/nledford/Ladderback/pull/520))

### Added

- Install Ladderback with one command ([#419](https://github.com/nledford/Ladderback/pull/419))
- Show which step a running operation is in ([#436](https://github.com/nledford/Ladderback/pull/436))
- Reach a repository at several locations, chosen by network ([#443](https://github.com/nledford/Ladderback/pull/443))
- Tell a wired network link on macOS ([#454](https://github.com/nledford/Ladderback/pull/454))
- Warn that a network rule can't keep a plain-HTTP location's credentials from an impostor ([#470](https://github.com/nledford/Ladderback/pull/470))
- Guide a first plan from the start page and the README ([#487](https://github.com/nledford/Ladderback/pull/487))
- Show why an operation failed on the Operations page ([#496](https://github.com/nledford/Ladderback/pull/496))
- Try a repository's HTTPS and local locations at the same time ([#500](https://github.com/nledford/Ladderback/pull/500))
- Keep a scheduled run refused for its secret as a failed backup ([#501](https://github.com/nledford/Ladderback/pull/501))
- Show the running version in the web UI's header ([#507](https://github.com/nledford/Ladderback/pull/507))
- Allow listening on the network with sign-in off, as Backrest does ([#509](https://github.com/nledford/Ladderback/pull/509))
- Name the build beside the version, with the commit between releases ([#541](https://github.com/nledford/Ladderback/pull/541))

### Fixed

- Build with the pinned Rust whatever RUSTUP_TOOLCHAIN says, and install it explicitly ([#427](https://github.com/nledford/Ladderback/pull/427))
- Give the first job of a newly added repository its cache and its repository ([#435](https://github.com/nledford/Ladderback/pull/435))
- Show a running operation of unknown size as working, not 0% ([#434](https://github.com/nledford/Ladderback/pull/434))
- Make the progress bar focusable and calm for screen readers ([#439](https://github.com/nledford/Ladderback/pull/439))
- Keep keyboard focus on the row when a run's Cancel button goes away ([#441](https://github.com/nledford/Ladderback/pull/441))
- Keep a Linux backup running when the thread that started its worker ends ([#449](https://github.com/nledford/Ladderback/pull/449))
- Warn about and mask a location's userinfo given by a ${file:…} reference ([#467](https://github.com/nledford/Ladderback/pull/467))
- Report a locked keyring as unavailable, not as a missing entry ([#491](https://github.com/nledford/Ladderback/pull/491))
- Say when a REST server refuses the repository's credentials ([#489](https://github.com/nledford/Ladderback/pull/489))
- Warn when an exclude with a slash in the middle can never match ([#511](https://github.com/nledford/Ladderback/pull/511))
- Warn about every plain-HTTP location that sends credentials ([#514](https://github.com/nledford/Ladderback/pull/514))
- Name a refused password or credential as such, and keep a resumed run's refusal ([#520](https://github.com/nledford/Ladderback/pull/520))
- Give the Result column room, keep addresses whole and name tables by the heading ([#523](https://github.com/nledford/Ladderback/pull/523))
- Name warnings on history rows, keep API answers out of caches, and warn of readable secret files and proxied hosts ([#540](https://github.com/nledford/Ladderback/pull/540))
- Reinstalling or removing the service on macOS waits for the old daemon to stop ([#545](https://github.com/nledford/Ladderback/pull/545))

## [0.2.0](https://github.com/nledford/Ladderback/compare/v0.1.1...v0.2.0) - 2026-11-12

The first release worth using on your own machines: plans run on their schedules, with catch-up after sleep, cron in a time zone, a choice of skipping or queuing a run while the last one is going, a limit on how many run at once, and retries of a failed scheduled backup. Notifications go to webhooks, ntfy and healthchecks. Ladderback installs as a systemd user service or launchd agent, and an optional sign-in protects the web UI. There is still no restore: use the `rustic` CLI, and try a restore before relying on the backups. Restore comes in 0.3.

### Breaking

- Run maintenance only on repositories this agent maintains ([#201](https://github.com/nledford/Ladderback/pull/201))
- Refuse a second name for a configured repository ([#213](https://github.com/nledford/Ladderback/pull/213))
- Refuse a relative glob file in a plan or an imported profile ([#242](https://github.com/nledford/Ladderback/pull/242))
- Refuse a location or option over 64 KiB and more than 64 options, and mask in linear time ([#251](https://github.com/nledford/Ladderback/pull/251)): a `config.toml` whose `repository` or `repo-hot`, or one of whose option values, is longer than 64 KiB, or whose `options`, `options-hot` or `options-cold` holds more than 64 options, no longer loads, and the repository routes refuse such settings with `invalid-body`. Shorten the location or value (keep credentials in a secret reference or rclone's own config), and split or drop options.
- Refuse a relative path a repository, a hook or a password command names ([#250](https://github.com/nledford/Ladderback/pull/250))

### Added

- Warn when a repository maintained here holds snapshots from other hosts ([#235](https://github.com/nledford/Ladderback/pull/235))
- Record a saved repository's ID the first time a job opens it ([#269](https://github.com/nledford/Ladderback/pull/269))
- Say when Linux has no keyring service to ask, and warn when an export's keyring command is missing ([#288](https://github.com/nledford/Ladderback/pull/288))
- Work out when a plan runs next, with catch-up, jitter and changes of the clocks ([#294](https://github.com/nledford/Ladderback/pull/294))
- A save keeps what a person wrote in config.toml around its change ([#335](https://github.com/nledford/Ladderback/pull/335))
- Read the machine's power source, network state and wakes for the conditions before a scheduled run ([#301](https://github.com/nledford/Ladderback/pull/301))
- Let a reader pause the Operations page's live updates ([#303](https://github.com/nledford/Ladderback/pull/303))
- Install and remove Ladderback as a user service ([#304](https://github.com/nledford/Ladderback/pull/304))
- Read and write a schedule's interval and time zone, and a plan's overlap policy, in config.toml ([#349](https://github.com/nledford/Ladderback/pull/349))
- Tidy the workers' rustic cache each time the daemon starts ([#295](https://github.com/nledford/Ladderback/pull/295))
- Show each listed snapshot's time as its own clock read it ([#311](https://github.com/nledford/Ladderback/pull/311))
- Run scheduled plans, and queued backups again after a restart ([#390](https://github.com/nledford/Ladderback/pull/390))
- Skip or queue a scheduled backup while its last run is going, and limit how many run at once ([#404](https://github.com/nledford/Ladderback/pull/404))
- Send notifications to webhooks, ntfy and healthchecks ([#405](https://github.com/nledford/Ladderback/pull/405))
- Optional sign-in with an admin password ([#395](https://github.com/nledford/Ladderback/pull/395))
- Retry a failed scheduled backup with a doubling back-off ([#414](https://github.com/nledford/Ladderback/pull/414))

### Fixed

- Keep the packs a cancelled backup finished ([#211](https://github.com/nledford/Ladderback/pull/211))
- Let go of the operation log's file when the store closes ([#210](https://github.com/nledford/Ladderback/pull/210))
- Show what a repository check found ([#225](https://github.com/nledford/Ladderback/pull/225))
- Close the operation log when the daemon stops ([#227](https://github.com/nledford/Ladderback/pull/227))
- Let a backup stopped at its deadline keep its finished packs ([#226](https://github.com/nledford/Ladderback/pull/226))
- Warn about credentials kept in a repository's location ([#230](https://github.com/nledford/Ladderback/pull/230))
- Mask output cut off by a timeout as cut text ([#231](https://github.com/nledford/Ladderback/pull/231))
- Mask credentials written in an rclone connection string ([#239](https://github.com/nledford/Ladderback/pull/239))
- Show what each operation did on the Operations page ([#241](https://github.com/nledford/Ladderback/pull/241))
- Mask cut output whoever cut it, and never quote a cut secret ([#238](https://github.com/nledford/Ladderback/pull/238))
- Create an imported repository from its row on the Repositories page ([#253](https://github.com/nledford/Ladderback/pull/253))
- Never use or quote against a secret command's stdout cut partway through a line ([#254](https://github.com/nledford/Ladderback/pull/254))
- Refuse a job whose secrets come to more than 256 KiB to mask ([#264](https://github.com/nledford/Ladderback/pull/264))
- Start every child process through one spawn gate ([#270](https://github.com/nledford/Ladderback/pull/270))
- Keep rustic's cache between jobs in the agent's cache folder ([#282](https://github.com/nledford/Ladderback/pull/282))
- Keep the Operations table's columns still and its sort button apart from the header's text ([#293](https://github.com/nledford/Ladderback/pull/293))
- Let button labels and other form controls grow with the text size ([#298](https://github.com/nledford/Ladderback/pull/298))
- Name the repository a first job opened when it starts ([#307](https://github.com/nledford/Ladderback/pull/307))
- Refuse a repository location a reference resolves to a relative path ([#313](https://github.com/nledford/Ladderback/pull/313))
- Open the e2e steps' HTTP connections only once they are connected ([#318](https://github.com/nledford/Ladderback/pull/318))
- Let a stopped backup wind down when its events went unread ([#322](https://github.com/nledford/Ladderback/pull/322))
- Refuse a backup start whose secret can't be resolved with the secret's code ([#327](https://github.com/nledford/Ladderback/pull/327))
- Keep repository credentials out of the daemon's log during retention ([#334](https://github.com/nledford/Ladderback/pull/334))
- Mask credentials where rclone quotes them as Go's %q does ([#336](https://github.com/nledford/Ladderback/pull/336))
- Refuse rclone locations and flags that name a relative path ([#323](https://github.com/nledford/Ladderback/pull/323))
- Hold the spawn gate only while rclone starts, not until it serves ([#329](https://github.com/nledford/Ladderback/pull/329))
- Announce a run's start only once the history has it running ([#332](https://github.com/nledford/Ladderback/pull/332))
- Stop an rclone that never serves at a start deadline, rather than leaving it running ([#348](https://github.com/nledford/Ladderback/pull/348))
- Warn when another agent recently wrote to a repository maintained here under this machine's name ([#297](https://github.com/nledford/Ladderback/pull/297))
- Keep a starting child from holding the server's connections on macOS ([#320](https://github.com/nledford/Ladderback/pull/320))
- Say where config.toml is wrong on every page and route that reads it ([#391](https://github.com/nledford/Ladderback/pull/391))
- Show the warnings a run recorded before the Operations page was listening ([#389](https://github.com/nledford/Ladderback/pull/389))
- Stop the Operations page's live updates when you leave it ([#392](https://github.com/nledford/Ladderback/pull/392))
- Mask secrets as rclone quotes them whatever Rust toolchain builds Ladderback ([#407](https://github.com/nledford/Ladderback/pull/407))

### Changed

- Building Ladderback from source needs Rust 1.100.0 or newer, and the checkout pins that version for rustup ([#411](https://github.com/nledford/Ladderback/pull/411))

## [0.1.1](https://github.com/nledford/Ladderback/compare/v0.1.0...v0.1.1) - 2026-11-11

### Fixed

- Apply a plan's source filter and host to its backups ([#197](https://github.com/nledford/Ladderback/pull/197))
- Name each plan's start backup button with its plan ([#203](https://github.com/nledford/Ladderback/pull/203))

### Changed

- Building Ladderback from source needs Rust 1.94 or newer ([#196](https://github.com/nledford/Ladderback/pull/196))

## [0.1.0](https://github.com/nledford/Ladderback/releases/tag/v0.1.0) - 2026-11-11

The first release: Ladderback on a single machine. Connect or initialize repositories, plan backups in `config.toml`, import and export rustic profiles, and run backups by hand with live progress in the web UI. Snapshots, unmanaged and orphaned groups (with adoption) and the operation history are listed. Forget, prune and check run by hand on this machine, the repository's one maintenance owner, and prune never deletes instantly. Secrets come from a command, the keyring, a file or the environment, and are masked wherever output appears, even where a cap cuts it. A second daemon on the same data folder is refused. Scheduling and notifications come in 0.2, restore in 0.3.

### Added

- Run backup, prune, check and identify jobs in a rustic worker (M1a) ([#2](https://github.com/nledford/Ladderback/pull/2))
- Refuse web requests that fail the request checks (§10.1) ([#7](https://github.com/nledford/Ladderback/pull/7))
- Record every operation in a SQLite operation log, and time out stuck workers ([#8](https://github.com/nledford/Ladderback/pull/8))
- Read repository secrets from files, commands and the keyring, and keep them out of everything reported ([#21](https://github.com/nledford/Ladderback/pull/21))
- Render every error code and daemon message through an en-US Fluent catalog ([#20](https://github.com/nledford/Ladderback/pull/20))
- Render the web UI through the catalog, and add the en-XA and ar-XB pseudolocales ([#42](https://github.com/nledford/Ladderback/pull/42))
- Pass a repository's hot and cold fields to rustic ([#41](https://github.com/nledford/Ladderback/pull/41))
- Serialize maintenance operations per repository (I7) ([#52](https://github.com/nledford/Ladderback/pull/52))
- Write numbers and instants per locale in daemon text with ICU4X ([#54](https://github.com/nledford/Ladderback/pull/54))
- The configuration model and its ConfigStore port ([#56](https://github.com/nledford/Ladderback/pull/56))
- Write numbers and instants per locale in the web UI with the browser's Intl ([#63](https://github.com/nledford/Ladderback/pull/63))
- Config.toml with a schema version, migrations and version history ([#64](https://github.com/nledford/Ladderback/pull/64))
- Routes with focus on arrival, and a live-region announcer ([#70](https://github.com/nledford/Ladderback/pull/70))
- Initialise, test and connect a repository ([#71](https://github.com/nledford/Ladderback/pull/71))
- The accessible component set, its gallery and a token contrast gate ([#72](https://github.com/nledford/Ladderback/pull/72))
- Run plan, repository and agent hooks around a backup ([#73](https://github.com/nledford/Ladderback/pull/73))
- List a repository's snapshots ([#77](https://github.com/nledford/Ladderback/pull/77))
- Wire the daemon and stream events to the UI ([#79](https://github.com/nledford/Ladderback/pull/79))
- The operation lifecycle over HTTP ([#81](https://github.com/nledford/Ladderback/pull/81))
- The UI runs and watches backups ([#82](https://github.com/nledford/Ladderback/pull/82))
- Forget, prune and check run manually on the local owner ([#84](https://github.com/nledford/Ladderback/pull/84))
- Adopt orphaned and unmanaged history into a plan ([#85](https://github.com/nledford/Ladderback/pull/85))
- A Repositories page that tests, connects and creates repositories ([#102](https://github.com/nledford/Ladderback/pull/102))
- Import and export rustic profiles ([#105](https://github.com/nledford/Ladderback/pull/105))
- Warn of a secret written in the config, in the log and on the repository's row ([#130](https://github.com/nledford/Ladderback/pull/130))
- Refuse each secret and template failure with a code of its own ([#133](https://github.com/nledford/Ladderback/pull/133))
- --plain and import-profile --json, and a quiet stop when nobody reads the output ([#137](https://github.com/nledford/Ladderback/pull/137))
- Review maintenance before it runs (previews, held selections, history groups) ([#155](https://github.com/nledford/Ladderback/pull/155))

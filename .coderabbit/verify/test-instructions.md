Start at http://127.0.0.1:9899/ (the startup script starts Ladderback there, on loopback; its log is /tmp/ladderback-verify.log). There is no sign-in: the demo daemon keeps no admin password, so every page opens directly. No credentials or secrets are needed or provided.

Ladderback is a self-hosted backup manager for rustic: it schedules backups of folders into rustic repositories, keeps or prunes snapshots by policy, and restores files. Its web UI is a Leptos app the daemon serves; the daemon runs the operations and the UI shows and controls them.

Demo data: one repository, "demo", on this sandbox's disk, holding months of history from the machine "demo-host": plan "demo-home" (nightly, about four months, one missed night) and plan "demo-photos" (weekly, about six months), both with a keep policy (14 daily, 8 weekly, 6 monthly). Its password is in a file the configuration names; you never need to type it. The operation log starts empty.

Pages: Dashboard (/dashboard), Plans (/plans), Snapshots (/snapshots, and one snapshot at /snapshots/<repository>/<snapshot>), Repositories (/repositories), Operations (/operations), Log (/log), Settings (/settings). The machine and proposal pages (/machines/<id>, /proposals) belong to a hub and stay empty here.

What matters most, in this order:
1. Keyboard use and focus: every workflow can be done with the keyboard alone, in a logical order; focus is always visible, never hidden behind sticky UI, never trapped, and returns to a sensible place after a dialog closes.
2. The accessibility invariants A1 to A6 (docs/design/README.md, §0): A1 keyboard and focus as above; A2 every control, image, chart and status has a role and an accessible name containing its visible label, and status is never shown by color alone; A3 unrequested changes (progress, an operation finishing) reach screen readers through one announcer without flooding them, and live updates can be paused; A4 text contrast 4.5:1 and components 3:1, pages reflow at 320 x 256 CSS px without two-way scrolling, text resizes to 200%, and text-spacing overrides don't break layout; A5 destructive actions can be reviewed and canceled before they run, and confirmation never blocks paste or password managers; A6 form errors are stated in text, with a suggestion where one is known, and announced on submit.
3. Calm and exact wording: text says what happened and what to do, without alarm, blame or vagueness; numbers, dates and sizes are exact and consistent between pages.

What not to do:
- No real repositories or data: use the demo repository and the demo folders the configuration names. A new repository or plan, if a scenario needs one, is a local folder under /tmp; never a cloud or remote backend, and never a folder outside /tmp and the demo.
- Don't enter real passwords, tokens or other secrets anywhere; there are none to find. A password field that needs a value takes a made-up one such as "example-password".
- Don't run `ladderback install-service`, `remove-service`, `set-password`, `pair` or `unpair`, and don't restart the daemon on another address: they reach beyond the demo, or turn sign-in on with a password you'd then need.
- Backups, checks and prunes on the demo repository are fine to start, and so is a restore into a new folder under /tmp; they change only the sandbox.

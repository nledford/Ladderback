# Decision 193: How the hub guides a person through pairing a machine

**Pairing starts from "Add a machine", the first action of Settings' Machines tab and a link on the Dashboard while no machine is approved. The form names the address and certificate it guessed from the page, with Change. The step-up that makes a token also stands for the approval of the machine that uses it, in the same session, before the token lapses: the person still compares the machine's fingerprint and presses Approve, without a second password. With sign-in off on loopback, a machine confirms the hub's fingerprint in a Review dialog that starts on Cancel. Closing the token's dialog keeps the token, which Settings lists with Revoke. Approval reaches the machine through frequent checks** (recorded 2026-11-30, #1665; the maintainer's answers of 2026-11-30 to the five questions of the issue's design draft). It amends [decision 120](120-agent-hub-connection-security.md) and partly supersedes [decision 121](121-pairing-a-machine-with-its-hub.md).

## Why

Pairing took nine steps across two screens, and the person had to find each one. The token form stood below the machines' tables, and the Dashboard's empty state only said to approve a machine on the Machines tab. The address field asked for an address even on the hub's own `https://` page, whose address was already the right one. Each approval asked for a second step-up minutes after the token's. Closing the token's dialog canceled the token, so a person who closed it before pairing had to start again. A machine found its approval within 30 seconds at first, then less often.

A same-sitting approval is safe for the step-up but not for the comparison. The password given minutes before proves the same person in the same session, so asking for it again adds nothing; it covers only the token it made, so a stolen session can approve only that token's machine, and only before the token lapses. A thief who spends a leaked token first appears in the same place as the person's own machine, so the person still compares the fingerprint before Approve.

## Decided

Each answer, and the slice of #1665 that builds it. The slices are built in their numbers' order: 1, 2, 3, 5, 6 (slice 4, the dialog that follows its token, answers none of the questions).

| # | Answer | Built by |
|---|---|---|
| 1 | The second password given to make a token also approves the machine that uses it, in the same session, before the token lapses. The person still compares the machine's fingerprint and presses Approve; only the second password goes. | Slice 6, same-sitting approval |
| 2 | With sign-in off on loopback, the machine confirms the hub's fingerprint in a Review dialog that starts on Cancel, rather than typing it. | Slice 5, pairing from the machine's web UI |
| 3 | Closing the token's dialog keeps the token until it lapses. Settings lists unused tokens with Revoke, which covers #1272 part 2. | Slice 3, tokens kept and listed |
| 4 | Pairing starts from the Machines tab's first action and the empty Dashboard. | Slice 1, "Add a machine" |
| 5 | Approval reaches the machine through frequent checks, every 5 seconds for 15 minutes after a fresh pairing, with no protocol change. | Slice 2, approval reaches the machine at once |

### Answer 4, as slice 1 builds it

- **"Add a machine" is the Machines tab's first button.** It moves focus to the token form's first control: Change where the form guessed the address, the address field where it asks for one.
- **The empty Dashboard links to it.** While no machine but the hub is approved, a link "Add a machine" stands under the Dashboard's sentence that says so, and leads to the Machines tab.
- **The form guesses the address from the page.** On an `https://` page beyond loopback, the form names the page's address and the certificate the token will trust, the one decision 121 offers first, and asks for neither. **Change** opens the address field and the certificate choice. On a loopback or plain `http://` page, the form asks for the address at once, with its warning.
- **The token is unchanged.** What a token carries, its life, the step-up that makes it and every check the hub and the machine make stay as decisions 120 and 121 say.

### Answer 5, as slice 2 builds it

- **Only the hub's "pending" brings the next ask 5 seconds later.** A connection that fails keeps backing off from 1 s, even inside the 15 minutes.
- **The 15 minutes count from `paired-at` in `hub-pin`.** Every token pairing writes it, including pairing again with the same hub. It is written after the hub's new address, and only if there is room, so it never crowds out an address. A pin without `paired-at`, or one whose time is after the clock's now, never counts as fresh.
- **After the 15 minutes the wait doubles up to 5 minutes**: from 10 s in a daemon that was asking every 5 s, and from 1 s in one started later.
- **The hub's added load is bounded.** Its 20 waiting places cap it at about 240 handshakes a minute.
- **Known limits, kept on purpose with no wake-up built:**
  - A daemon already backing off when its machine pairs again, after a lapse or with `pair <address>`, waits out its current wait, up to 5 minutes.
  - The 30-second check for a new pairing delays an approval given in the first seconds.

## Chosen here, not by the maintainer

- **A guided `/machines/add` page** waits for trials, as the maintainer's answer 4 says: the tab's action and the Dashboard's link come first.
- **"Add a machine" moves focus rather than opening a panel.** The form stays where it was, so a person who knows it finds it there. The draft's question after an edited address, "Does a reverse proxy serve this address?", isn't asked: the certificate choice decision 121 shows after Change already asks it.

## Amends

- **Decision 120, "Who may make a token, approve or re-key"** (answers 1 and 2): a step-up stands for its own action, except that the step-up that made a token also stands for the approval of the machine that uses it, in the same session, before the token lapses. The person still compares the machine's fingerprint and presses Approve. On loopback with sign-in off, a machine that pairs confirms the hub key's fingerprint in a Review dialog that starts on Cancel, rather than typing it.
- **Decision 121, "The hub's dialog"** (answer 4): pairing starts from "Add a machine", and the address is guessed with Change rather than always shown in an editable field.

## Supersedes

- **Decision 121's rule that closing the dialog cancels an unused token** (answer 3). Closing keeps the token until it lapses, and Settings lists unused tokens with Revoke. Until slice 3 is built, Close and Escape still cancel the token, and the dialog says so.

## Rejected

- **A link that carries the token,** which leaks through the browser's history (I4).
- **Joining without a token,** which trusts on first use and lets anyone fill the 20 waiting places.
- **Holding the pending connection open and sending `Welcome` on approval,** which changes the protocol decision 159 fixed; frequent checks reach the machine as fast without it.
- **Asking whether to keep or cancel the token on close,** a question at the moment a person wants to leave.

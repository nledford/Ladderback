# Decision 189: A card's status stands right after its title, its title is the link to the thing's own page, and a disclosure menu ends its actions

**The shared `Card` takes a typed status, `CardStatus { badge, attention }`, and draws it right after its title: the shared status badge, then the attention mark that says why. In a list of cards, each card's title, status, body and actions stand on rows the list shares, so the badges line up across a row whatever the titles hold. Given the thing's own page, `to`, the title's words are a link standing alone to it, the card's first stop for Tab, and the machine card's "Open ⁨hostname⁩" link goes. The card's actions row ends with its disclosure menu, which `Card` places last, so no caller pushes it to the end. The maintainer decided this on 2026-11-29 (#1785, #1786, #1789); it amends [decision 175](175-a-card-per-machine-on-the-hubs-dashboard.md), points 3, 4 and 5 and its rejected clickable card.**

## Why

- **The badge stood at a different height on every card.** `Card` took only a heading, a body and actions, so the machine card put its badge in its body, under "This hub", the attention mark and the connection's line. On one row at 1440 px the three demo cards' badges stood at about 155, 179 and 235 px, so a reader scanning for a failure looked somewhere different on each card, though a card exists to answer "is this one all right?" (The Summary Card Rule).
- **The way into a machine was its card's last stop.** "Open ⁨hostname⁩" stood at the card's foot and its inline end, its last stop for Tab, while a reader clicks the hostname, which did nothing. A link inside the heading avoids what decision 175 rejected in a clickable card: its name is the title's words, not every word of the card.
- **Each caller ordered the actions its own way.** The dashboard put the Back up menu last, pushed to the end with `ms-auto`; the gallery's demo put it first; decision 175 listed "Back up" before "Open". The next card's caller would have guessed a fourth way.

## Decided

1. **A typed status slot.** `Card` takes `status: Option<CardStatus>` (a `Signal` of one, so it follows the thing it sums up), where `CardStatus { badge: (BadgeState, String), attention: Option<String> }`. `Card` draws the shared `StatusBadge` and the attention mark ("Needs attention:" in bold, then the reason, after a Warning icon a screen reader doesn't hear) itself, so a caller can't put a tone, a second badge or other words there, as `Card` already takes no tone or size. The mark moves from `MachineCard` into `Card`, so a later card can use it.
2. **The order.** The title; then the badge; then the attention mark, whose reason explains the badge; then the body; then the actions. This amends decision 175 points 3 and 4, which put the mark before the badge, first after the heading.
3. **Aligned across a row.** `CARDS` lays each card's four parts, title, status, body and actions, on rows of its own grid, handed to the card through its `<li>` with `grid-template-rows: subgrid`, a nested subgrid; never `display: contents`, which has cost list semantics in Safari. A card's status then starts at one height on every card of a row, however tall a title is ("This hub", a wrapped hostname), as the table's columns already use subgrid.
4. **The title is the link.** `Card` takes an optional `to: Destination`. With one, the title's words are a `Link` (`LinkPlacement::Alone`) to the thing's own page, the card's first stop for Tab, and the heading keeps `tabindex="-1"` as a script's focus target. Words that name the card but not the page, "This hub", stand in the heading after the link, outside it, so the link's name is the hostname and the article's name, from the heading, is unchanged: a link "demo-laptop" inside an article "demo-laptop" meets 2.4.4 in its context. With no `to`, the title is plain words, as on the gallery's plain card, and as a standalone start page's card will be (#1681), which is the page itself.
5. **"Open ⁨hostname⁩" goes.** A machine card's only action is **Back up ⁨hostname⁩**, on the hub's own card (on every card after #1464). This amends decision 175 point 5 and its rejected clickable card: the title is a link; the card still isn't one.
6. **A disclosure menu ends the actions.** The actions row stays at the card's foot and its inline end. A disclosure menu is always its last control, since the menu's panel ends at its button's end and grows toward the start. `Card` takes the menu apart from the other actions and draws it last, so callers no longer wrap it in `ms-auto`. The gallery's machine card demo follows the dashboard.

## Chosen here, not by the maintainer

The maintainer's decision is silent on these. Each is the safest option found in the spike that came first (three engines, 1440, 390 and 320 px, 100 and 200 % text); the maintainer may change any of them.

- **No gap between a card's rows; each part's margin sets it off.** The list's rows and the card's rows have no gap. Each part after the title takes 0.5rem of margin before it, and each `<li>` takes 1rem after it, the space between rows of cards, which the list takes back after its last row. Overriding the subgrid's own `row-gap` instead, as the decision's spike note asked, left half the list's gap around a row a card leaves empty in all three engines: 0.5rem more at the foot of a card without actions, 1rem more under the title of one without a status.
- **Every row holds a part, empty where the card has none.** The status's row and the actions' row are drawn on every card, empty where it has no status or no actions. With an empty last row, WebKit dropped the card's padding at its foot, so its body ran 16 px into it; with the row's part drawn, all three engines keep the padding.
- **`heading_note`, a string.** "This hub" reaches `Card` as words it draws in the heading, after the link, in Slate Note under the title, rather than as a free view, so a caller can't put a control or a second link there.
- **`menu`, a slot of its own.** The disclosure menu is a part of `Card` of its own, drawn after the other actions, rather than a rule each caller keeps.
- **An actions row with nothing in it takes no room.** A menu drawn only while it has rows, as the hub's Back up menu is while the hub has a plan, can leave the actions empty; they are then hidden, so the cards beside it keep no space at their foot.

## Consequences

- **A reader finds each machine's status at one height** across a row of cards, and Tab reaches each card's hostname first.
- **A paired machine's card has one stop for Tab,** its title's link (two while its machine runs an operation, the progress bar after it), and the hub's own card two, the link then its Back up menu.
- **The cards' grid** is `CARDS` with `CARD_ITEM` on each item; a card outside such a list lays its parts out on rows of its own, in the same order.

## Scenario

```gherkin
  Scenario: A card's hostname is its first stop for Tab and leads to its machine's page by keyboard
    Given a hub with sign-in off
    And a machine named "demo-laptop" is approved on the hub
    When I open the web UI
    And I skip to the content
    And I press Tab until focus is on the link "demo-laptop"
    Then the link "demo-laptop" is the title of the card "demo-laptop", its first stop for Tab
    When I press Enter
    Then focus is on the main heading "demo-laptop"
```

## Amends

- **Decision 175,** points 3 and 4: the status badge comes first after the heading, then the attention mark. Point 5: the hostname is the link to the machine's page, "Open ⁨hostname⁩" goes, and the Back up menu ends the card's actions. Its rejected clickable card: the title is a link; the card isn't.
- **DESIGN.md,** The Summary Card Rule: a card is not a control; its title may link to the thing's own page.

## Rejected

- **A free status slot** (`Option<ViewFnOnce>`), which brings back by review the rules the type now keeps.
- **The badge on the heading's line,** which still moves with the hostname's length.
- **The title's link with "Open" kept:** two links to one page, and one more stop for Tab.
- **A link stretched over the whole card:** a clickable card by another name, which decision 175 rejected; it also breaks selecting the card's text, and the menu inside would need its own stacking.

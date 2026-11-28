# Decision 181: What runs in a browser

**An `@ui` scenario checks what only a browser can see or do; what a pure function decides is a host test, and one `@ui` row stays as the check that the function reaches the page. An `@ui` outline has at most 6 rows unless a comment directly above each of its Examples names the browser axis its rows vary, which `just lint` checks. The gallery checks each demo's address, axe-core scan and ARIA snapshot in one scenario** (recorded 2026-11-28, the maintainer's decision; [development.md §13.2](../development.md#132-behavior-first-bdd)).

## Why

The `@ui` suite was the largest share of CI's runner time: 1,070 scenarios an engine, about 3.7 s each a worker, each a page load in a real browser. Most check what only a browser can: focus, keyboard walks, axe-core, the accessibility tree, computed style and emulated media, layout at 320 px with 200% text, live regions, routing and the daemon's round trip. Some rows checked a pure function's answer one page load at a time, which a host test checks in milliseconds, and the gallery loaded each demo three times for three checks of the same page.

- **The cap is 6.** On 2026-11-28, 105 of the 116 `@ui` Examples tables had at most 4 rows. Of the four at 6, three vary colors, direction or a rendered size, and one pages and a grant's state. Of the seven over 6, three were the gallery's, one row a demo; two vary a page, one the colors, and one mapped an address to a tab, which a host-tested function decides. A cap at 6 passes the tables that vary an axis and stops the next one that grows by logic.
- **The comment names the axis from a fixed list** (`ui-tests/scripts/outline-rows.ts`: colors, forced colors, reduced motion, direction, width, text size, engine input, locale layout, page, component) and says why after a semicolon, so a reviewer reads the claim beside the rows it covers.
- **One scenario a demo.** The three checks read the same page, and each keeps its own step, so a failure still names the demo and the check that failed. Focus is checked last, so a demo whose address loses focus still has its scan and its snapshot checked.

## Consequences

- The gallery's 103 scenarios become 35. Settings' 8 section addresses become 1 row, and `settings_tabs::tests::a_section_s_address_opens_settings_at_its_tab` checks every address's tab on the host. The suite goes from 1,070 scenarios an engine to 995.
- Every A1–A6 check and every BDD journey stays in the browser. An assertion is never deleted: it moves to a cheaper runner that checks the same thing, or into a scenario that visits the same page.
- The lint checks that an axis is named, not that the rows vary it: that stays the reviewer's judgment.

## Rejected

- **The rule in prose alone:** the gallery's outlines grew by a row with each component, one review at a time.
- **A cap with no escape:** a component's or a page's own row is the browser check, and splitting the rows into scenarios costs the same page loads.
- **One scenario for every demo:** its first failure would hide the rest.

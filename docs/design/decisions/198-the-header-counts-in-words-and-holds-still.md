# Decision 198: The header counts in words and holds still

**Below 58rem the header's panel lists its rows in one column, the order the eye reads them the order Tab reaches them, with a hairline before the Settings menu's rows whether or not Sign out follows them. The current page's link, and the Settings button on its pages, are drawn heavier by a stroke round their letters rather than in bold, so moving between pages moves no link** (recorded 2026-12-01, decided with the maintainer, §4.4 and §4.5, #1898; amends [decision 160](160-the-navigation-bar-is-a-shared-component.md)).

## Why

An Impeccable critique of the header (2026-12-01, #1898) walked it from 1440 px to 320 px with 200 % text. The panel laid its rows out in as many 10em columns as fit: at 768 px four pages, then Pending changes alone on a row, then Settings and Log; at 390 px two columns, which the eye reads down while Tab goes across. Signed out, only an empty cell set the Settings rows apart from the pages (#1895).

The one-line bar stands at its line's end, and the current link turned bold, which is wider: Operations stood at x=578 on `/`, 572 on `/operations` and 570 on `/proposals` (#1896).

## Decided

1. **One column below 58rem.** The panel's rows stand in one column at any width it has, each at least 2.75rem tall, so reading and Tab meet them in one order (1.3.2). A hub's nine rows, signed in, take 396 px, under the brand's line of a 390 × 844 screen; at 320 px with 200 % text the panel was one column already (#1624).
2. **A hairline before the group.** The Settings menu's rows start under a hairline in `--field-edge`, signed in or not; Sign out has a hairline of its own after Log.

3. **A stroke, not bold, on the bar's line.** The current page's link and the Settings button on its pages take `-webkit-text-stroke: 0.04em currentColor` (Chromium, Firefox and WebKit draw it), heavier to the eye and still more than color (A2), with the 3px bar as before; their font's weight is the text's, so they take no more room than at rest. Under forced colors the stroke takes the system's text color with the letters. The panel's rows take the same stroke.

## Considered and rejected

- **Reserving each link's bold width** (an unseen bold copy of its words, as a tab has). Bold is about 13 % wider in DejaVu Sans, CI's Linux font: a hub's line on `/operations` would need about 908 px of the 896 px frame at 58rem, so it would wrap on Linux, and even in Narrow's 928 px it fits by 2 %, short of the 5 % AGENTS.md asks for.

- **Two columns filled top to bottom** (`grid-auto-flow: column`). Reading and Tab would agree, but the column break falls wherever the count of rows puts it, between pages that belong together, and a hub's extra row moves it.

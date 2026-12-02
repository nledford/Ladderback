# Decision 200: The header counts in words and holds still

**On a hub the Machines link says in words how many machines need attention, by the dashboard's rule, the header's one count and never red: live on the dashboard and a machine's page, whose pause holds it, and on any other page read as the page opens and held while the reader is there. Below 58rem the header's panel lists its rows in one column, the order the eye reads them the order Tab reaches them, with a hairline before the Settings menu's rows whether or not Sign out follows them. The current page's link, and the Settings button on its pages, are drawn heavier by a stroke round their letters rather than in bold, so moving between pages moves no link** (recorded 2026-12-01, decided with the maintainer, §4.4 and §4.5, #1894, #1898; amends [decision 160](160-the-navigation-bar-is-a-shared-component.md)).

## Why

An Impeccable critique of the header (2026-12-01, #1898) walked it from 1440 px to 320 px with 200 % text. The panel laid its rows out in as many 10em columns as fit: at 768 px four pages, then Pending changes alone on a row, then Settings and Log; at 390 px two columns, which the eye reads down while Tab goes across. Signed out, only an empty cell set the Settings rows apart from the pages (#1895).

The one-line bar stands at its line's end, and the current link turned bold, which is wider: Operations stood at x=578 on `/`, 572 on `/operations` and 570 on `/proposals` (#1896).

## Decided

1. **One column below 58rem.** The panel's rows stand in one column at any width it has, each at least 2.75rem tall, so reading and Tab meet them in one order (1.3.2). A hub's nine rows, signed in, take 396 px, under the brand's line of a 390 × 844 screen; at 320 px with 200 % text the panel was one column already (#1624).
2. **A hairline before the group.** The Settings menu's rows start under a hairline in `--field-edge`, signed in or not; Sign out has a hairline of its own after Log.

3. **A stroke, not bold, on the bar's line.** The current page's link and the Settings button on its pages take `-webkit-text-stroke: 0.04em currentColor` (Chromium, Firefox and WebKit draw it), heavier to the eye and still more than color (A2), with the 3px bar as before; their font's weight is the text's, so they take no more room than at rest. Under forced colors the stroke takes the system's text color with the letters. The panel's rows take the same stroke.
4. **The Machines count.** A hub's Machines link reads "Machines (N need attention)" while N machines need attention by the hub's coverage verdict (decision 198; amended 2026-12-02, it counted by the cards' rule of decision 175 before #1881), and "Machines" while none do: in its words and so its name, in the text's color, never red or a badge (#1898, the maintainer's choice). A machine whose answer carries no verdict counts as needing attention. The app keeps one fleet on a hub (`dashboard::Fleet`, followed while the pages show), so the dashboard's sentence and the link count alike. With a count the line wraps whole under the brand (decision 197, amended).
5. **The count holds while the reader is on a page.** It follows the fleet live only on the dashboard and a machine's page, whose own "Pause live updates" holds it with the cards (A3). On any other page it is read as the page opens, or once the fleet's first read lands, and stays as it is until another page opens (`Fleet::header_attention`, the maintainer's choice after the review of #1894). So nothing in the header changes under the reader on a page that offers no pause or whose pause is its own table's (2.2.2), and the header's height, which a count coming or going changes by a line, holds while they read. A pause ends with its page. Signing out resets the fleet, so the next session waits for its own read.

## Considered and rejected

- **Reserving each link's bold width** (an unseen bold copy of its words, as a tab has). Bold is about 13 % wider in DejaVu Sans, CI's Linux font: a hub's line on `/operations` would need about 908 px of the 896 px frame at 58rem, so it would wrap on Linux, and even in Narrow's 928 px it fits by 2 %, short of the 5 % AGENTS.md asks for.

- **A live count on every page, held by each page's pause.** Operations and Settings → Machines pause their own tables, Plans, Snapshots, Settings and the Log have no pause, and an app-wide pause would hold pages that don't change by themselves. A count read as the page opens needs no pause at all.

- **Two columns filled top to bottom** (`grid-auto-flow: column`). Reading and Tab would agree, but the column break falls wherever the count of rows puts it, between pages that belong together, and a hub's extra row moves it.

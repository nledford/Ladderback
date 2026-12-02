# Decision 197: A hub's header names its machines

**On a hub, the navigation's first link is Machines, to the dashboard at the start page (`/`), marked `aria-current="page"` there and on each machine's page (`/machines/<machine-id>`). The product's name still leads to the start page, but is never the current page on a hub. A daemon that isn't a hub keeps its links as they were. The header's switch from one line to the hamburger moves from 54rem to 58rem on every daemon, and the bar's page links keep 0.25rem of inline padding rather than 0.5rem, so a hub's longer line fits. A page not found marks no link of the header current, and not the Settings menu's button, whatever its path** (recorded 2026-12-01, decided with the maintainer, §4.4, #1893; amends [decision 149](149-the-hubs-dashboard.md), [decision 152](152-a-one-line-header-with-a-settings-menu.md) and [decision 173](173-a-hubs-start-page-is-its-dashboard.md)).

**Amended by [decision 200](200-the-header-counts-in-words-and-holds-still.md)** (2026-12-01, #1894): while machines need attention, the Machines link says how many in words ("Machines (2 need attention)"), the header's one count, in the text's color. With it the hub's line no longer fits at 58rem in DejaVu Sans, so the navigation wraps whole under the brand while a count shows (#1584's fallback); the one-line checks stay those of a hub with no count.

## Why

A hub's first job is telling the person that every machine is backed up, and its dashboard was reached only through the product's name (decision 173). Decision 141 draws that name unmarked, so nothing visible said where the reader was, and a screen reader heard "Ladderback, link, current page" on a page titled Dashboard. On a machine's page nothing in the header was current at all. Decision 173 records that the maintainer looked for the dashboard in the header and couldn't find it; making the name stand in for it still relied on knowing that "Ladderback" means the dashboard.

Separately, the header's links matched their section by path alone, so `/snapshots/demo`, a page not found, marked Snapshots current.

## Decided

1. **Machines first, on a hub.** Its words are the glossary's term ("Machines", `ui-nav-machines`), not "Dashboard", which the glossary doesn't hold: the page is about the machines the hub serves. It is current on `/` and below `/machines`, on a page that is one.
2. **The brand.** It keeps decision 141's unmarked look and still leads to the start page. On a hub it is never current: Machines is the dashboard's link. On any other daemon it is the start page's current link, as before.
3. **Only on a hub.** The link shows once the page knows the daemon is a hub (`settings::agents::hub_known`); the bar's pages are a memo of it (`header_pages` in `main.rs`, tested on the host), so a standalone daemon's bar never changes, and its links aren't built again when the read answers. Until the read answers on a page load a hub's bar is the standalone one.
4. **A page not found is in no section.** The page shown decides, not its path: each `routes::NotFound` counts itself in `NotFoundShown` while it shows, and while one does the header marks no link current and not the Settings menu's button. So a path below a navigation page that nothing serves (`/snapshots/demo`) marks nothing, and nor does a machine's address that names a machine the hub hasn't approved, which a path alone can't tell from a machine's page.
5. **One switch, at 58rem, and narrower links.** The bar's page links keep 0.25rem of inline padding, not 0.5rem, so their words stand 12 px apart rather than 20; the hamburger's panel keeps its rows' 1rem.
   - Measured in Chromium on `/operations`, a hub's line then needs 768 px on macOS (the brand 114, the navigation with Machines 654) and 838 px in DejaVu Sans, CI's Linux font (129 and 709); with 0.5rem it needed 816 and 886. The page's frame holds 832 px at 54rem, 896 px at 58rem and never more than 928 px (Narrow's 60rem less its 1rem at each side). At 58rem (928 px) the line fits by 128 px (16.7 %) on macOS and by 58 px (7.0 %) in DejaVu Sans, more than the 5 % AGENTS.md asks for; with 0.5rem it fitted DejaVu Sans by 10 px (1.2 %) alone.
   - The switch stays one for every daemon, the boring choice: every later header change is tested at one width. A daemon that isn't a hub shows the hamburger between 864 and 927 px, where its line would fit.

## Considered and rejected

- **"Dashboard" as the link's words.** Not a glossary term, and the page's subject is the machines; its heading and title stay "Dashboard".
- **Keeping the brand current beside Machines.** Two current links on one page, and the brand's still says "current page" where its look doesn't.
- **A switch of its own for a hub's header** (58rem on a hub, 54rem elsewhere). A second layout rule in `style.css` that every later header change has to test twice.
- **A switch at 60rem, with 0.5rem of padding.** A hub's line fits DejaVu Sans by 42 px (4.8 %), still short of 5 %, and a standalone daemon shows the hamburger up to 959 px.
- **"Changes" for Pending changes' words.** It saves room but loses the glossary's term, and the link no longer matches its page's title.
- **Keeping 54rem and letting a hub's line wrap on Linux.** A layout that fails on CI's fonts isn't accepted (AGENTS.md, "Known traps").

## Known limits

- The line's room: decision 149 rejected a hub-only link for its room in a pseudolocale. `en-XA` already wraps the whole navigation onto a line of its own under the brand (#1584), where it still fits with Machines.
- Until the hub's read answers on a page load, a hub's bar has no Machines link and its product's name is current on `/`.
- The Machines count (decision 200) wraps the line: "Machines (1 needs attention)" is 234 px in DejaVu Sans against 75 for "Machines", so the navigation stands on a line of its own under the brand while it shows, at every width from 58rem up.
- The Pending changes count (#1476, not built yet) leaves the line short of room in DejaVu Sans, and may wrap it. With "Pending changes (12)" the line needs 876 px on `/operations`, which fits by 20 px (2.3 %) at 58rem, and 886 px on `/proposals`, where that link is bold, which fits by 10 px (1.1 %) at 58rem and 42 px (4.7 %) from 60rem up; a longer count or language wraps it. On macOS it fits by 91 px (11.3 %) or more. The wrap is the designed fallback: the navigation moves whole onto a line of its own under the brand, nothing clipped and no sideways scroll. #1476 makes room for its count, measured in DejaVu Sans (2026-12-01).

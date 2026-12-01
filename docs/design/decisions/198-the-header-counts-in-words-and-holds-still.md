# Decision 198: The header counts in words and holds still

**Below 58rem the header's panel lists its rows in one column, the order the eye reads them the order Tab reaches them, with a hairline before the Settings menu's rows whether or not Sign out follows them** (recorded 2026-12-01, decided with the maintainer, §4.4 and §4.5, #1898; amends [decision 160](160-the-navigation-bar-is-a-shared-component.md)).

## Why

An Impeccable critique of the header (2026-12-01, #1898) walked it from 1440 px to 320 px with 200 % text. The panel laid its rows out in as many 10em columns as fit: at 768 px four pages, then Pending changes alone on a row, then Settings and Log; at 390 px two columns, which the eye reads down while Tab goes across. Signed out, only an empty cell set the Settings rows apart from the pages (#1895).

## Decided

1. **One column below 58rem.** The panel's rows stand in one column at any width it has, each at least 2.75rem tall, so reading and Tab meet them in one order (1.3.2). A hub's nine rows, signed in, take 396 px, under the brand's line of a 390 × 844 screen; at 320 px with 200 % text the panel was one column already (#1624).
2. **A hairline before the group.** The Settings menu's rows start under a hairline in `--field-edge`, signed in or not; Sign out has a hairline of its own after Log.

## Considered and rejected

- **Two columns filled top to bottom** (`grid-auto-flow: column`). Reading and Tab would agree, but the column break falls wherever the count of rows puts it, between pages that belong together, and a hub's extra row moves it.

// The journey lint's cap on the rows of an `@ui` outline (development.md
// §13.2, decision 181). Each row is a page load in a real browser, so the
// rows vary what only a browser shows: an outline over MAX_UI_ROWS rows
// passes only when a comment directly above each of its Examples names the
// browser axis the rows vary, from AXES, and why:
//
//     # Browser axis: width; each row is one of the header's breakpoints.
//     Examples:
//
// Rows that vary only logic (an order, a format, a wording) are host tests.

/** The most rows an `@ui` outline has without an axis comment: on
 *  2026-11-28, 104 of the 115 tables had at most 4, and the four at 6 each
 *  vary a browser axis (decision 181). */
export const MAX_UI_ROWS = 6;

/** What an `@ui` outline's rows may vary: what only a browser renders or
 *  does differently. */
export const AXES = [
  "colors",
  "forced colors",
  "reduced motion",
  "direction",
  "width",
  "text size",
  "engine input",
  "locale layout",
  "page",
  "component",
] as const;

const AXIS_COMMENT = new RegExp(`^#\\s*Browser axis:\\s*(?:${AXES.join("|")})(?:\\s*,\\s*(?:${AXES.join("|")}))*\\s*;\\s*\\S`);

export interface Oversized {
  /** The line of the `Examples:` that needs an axis comment. */
  line: number;
  /** The rows of its whole outline. */
  rows: number;
}

interface Table {
  line: number;
  rows: number;
  axis: boolean;
}

/** The Examples tables of `feature`'s `@ui` outlines over MAX_UI_ROWS rows
 *  that have no axis comment directly above them (above their tags too). */
export function oversizedOutlines(feature: string): Oversized[] {
  const lines = feature.split("\n").map((text) => text.trim());
  const findings: Oversized[] = [];
  let featureTags = "";
  let ruleTags = "";
  let pending = "";
  let outline: { ui: boolean; tables: Table[] } | undefined;
  let table: Table | undefined;
  let header = false;

  const close = (): void => {
    if (outline === undefined) return;
    const rows = outline.tables.reduce((sum, { rows }) => sum + rows, 0);
    if (rows > MAX_UI_ROWS) for (const { line, axis } of outline.tables) if (!axis) findings.push({ line, rows });
    outline = undefined;
  };

  lines.forEach((text, index) => {
    if (text.startsWith("|")) {
      if (table === undefined) return;
      if (header) header = false;
      else table.rows += 1;
      return;
    }
    if (text.startsWith("#") || text === "") return;
    table = undefined;
    if (text.startsWith("@")) {
      pending += ` ${text}`;
      return;
    }
    const keyword = /^(Feature|Rule|Background|Scenario Outline|Scenario Template|Scenario|Example|Examples|Scenarios):/.exec(
      text,
    )?.[1];
    if (keyword === "Feature") featureTags = pending;
    if (keyword === "Rule") ruleTags = pending;
    if (keyword === "Scenario Outline" || keyword === "Scenario Template") {
      close();
      outline = { ui: /@ui\b/.test(featureTags + ruleTags + pending), tables: [] };
    } else if (keyword === "Examples" || keyword === "Scenarios") {
      if (outline !== undefined && (outline.ui || /@ui\b/.test(pending))) {
        let above = index - 1;
        while (above >= 0 && (lines[above] ?? "").startsWith("@")) above -= 1;
        table = { line: index + 1, rows: 0, axis: AXIS_COMMENT.test(lines[above] ?? "") };
        outline.tables.push(table);
        header = true;
      }
    } else if (keyword !== undefined) {
      close();
    }
    pending = "";
  });
  close();
  return findings;
}

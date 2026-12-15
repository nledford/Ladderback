// The card (features/ui/components/card.feature; DESIGN.md, The Summary Card
// Rule; §16, decision 189): an article named by its heading, whose words may
// link to the thing's own page; its status, a badge then the attention mark,
// first after its heading; its actions, a disclosure menu last; never a
// control, drawn flat. Cards are found by role and accessible name, the
// status badge, which has no role, by its words; only the attributes that
// name a card and make it a control, boxes, computed styles, and the order a
// card's structure sets are read. What the machine card's and the
// dashboard's steps share of it is here.

import assert from "node:assert/strict";

import { Then } from "@cucumber/cucumber";
import type { Locator } from "playwright";

import { expect } from "../support/expect.ts";
import { demoSection } from "../support/gallery.ts";
import { ISOLATION, namePattern } from "../support/keyboard.ts";
import type { BrowserWorld } from "../support/world.ts";

// Layout rounds to fractions of a pixel; anything within this is one place.
const ROUNDING_PX = 1;

/** What the attention mark starts with, before the reason's own words. */
const MARK = "Needs attention:";

/** The words of `text` as a pattern, isolation marks aside, unanchored. */
function wordsOf(text: string): string {
  return [...text].map((ch) => ch.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join(ISOLATION);
}

/** A card's status badge reading `status`: the paragraph that holds only
 *  its words. The badge has no role (badge.rs), so it is found by them. */
export function statusOf(card: Locator, status: string): Locator {
  return card.getByRole("paragraph").filter({ hasText: namePattern(status) });
}

/** A card's attention mark: its paragraph that starts with the mark's words. */
export function attentionMark(card: Locator): Locator {
  return card.getByRole("paragraph").filter({ hasText: new RegExp(`^${ISOLATION}${wordsOf(MARK)}`) });
}

/** The words of a card's attention mark, `words` after the mark's lead. */
function markPattern(words: string): RegExp {
  return new RegExp(`^${ISOLATION}${wordsOf(MARK)}\\s*${ISOLATION}${wordsOf(words)}`);
}

/** What holds a card's words after its heading, in their order: for each
 *  run of words, the paragraph, term, definition or control around it, or
 *  `the title` while still in the heading, each named once in a row. The
 *  first parts are `parts` (each named by its key) when the card puts them
 *  there. Isolation marks aren't words. */
async function wordsInOrder(card: Locator, parts: Record<string, Locator>): Promise<string[]> {
  const named = await Promise.all(Object.entries(parts).map(async ([key, part]) => ({ key, element: await part.elementHandle() })));
  return card.evaluate((article, named) => {
    const heading = article.querySelector("h2, h3, h4, h5, h6");
    const owners: string[] = [];
    const walker = document.createTreeWalker(article, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) {
      const words = (node.textContent ?? "").replace(/[\s\u2066-\u2069]/g, "");
      if (words === "") continue;
      const part = named.find(({ element }) => element?.contains(node));
      const holder = node.parentElement?.closest("p, dt, dd, button, a, [role='progressbar']");
      const owner = heading?.contains(node)
        ? "the title"
        : (part?.key ?? `"${(holder ?? node.parentElement)?.textContent?.trim().slice(0, 40) ?? words}"`);
      if (owners.at(-1) !== owner) owners.push(owner);
    }
    return owners;
  }, named);
}

/** That `card`'s first words after its heading are its status badge's,
 *  reading `status`, then, where `mark` is given, its attention mark's,
 *  which `mark` starts with the mark's lead; or no mark at all where it
 *  isn't. */
export async function statusComesFirst(card: Locator, status: string, mark?: string): Promise<void> {
  const badge = statusOf(card, status);
  await expect(badge).toHaveCount(1);
  const marks = attentionMark(card);
  const parts: Record<string, Locator> = { "the badge": badge };
  if (mark === undefined) {
    await expect(marks).toHaveCount(0);
  } else {
    assert.ok(mark.startsWith(MARK), `the words "${mark}" aren't an attention mark's`);
    await expect(marks).toHaveCount(1);
    await expect(marks).toHaveText(markPattern(mark.slice(MARK.length).trim()));
    parts["the attention mark"] = marks;
  }
  const expected = ["the title", ...Object.keys(parts)];
  const order = await wordsInOrder(card, parts);
  assert.deepEqual(order.slice(0, expected.length), expected, `the card's words run: ${order.join(", ")}`);
}

/** That the card is marked as needing attention, its words starting
 *  `words`, the mark right after the card's status badge, which is first
 *  after its heading: the mark's words are the second part's after the
 *  heading's, and the first part's words are no mark's. */
export async function markedWith(card: Locator, words: string): Promise<void> {
  const mark = attentionMark(card);
  await expect(mark).toHaveCount(1);
  await expect(mark).toHaveText(markPattern(words));
  const order = await wordsInOrder(card, { "the attention mark": mark });
  assert.equal(order[0], "the title", `the card's words don't start with its title: ${order.join(", ")}`);
  assert.equal(order[2], "the attention mark", `the attention mark isn't right after the card's status: ${order.join(", ")}`);
}

/** That the card is marked as needing attention once for each of `words`,
 *  each mark's words starting with its own, in that order, the marks right
 *  after the card's status badge (§16, decision 231). */
export async function markedWithEach(card: Locator, words: string[]): Promise<void> {
  const marks = attentionMark(card);
  await expect(marks).toHaveCount(words.length);
  const named: Record<string, Locator> = {};
  for (const [index, said] of words.entries()) {
    await expect(marks.nth(index)).toHaveText(markPattern(said));
    named[`attention mark ${index + 1}`] = marks.nth(index);
  }
  const order = await wordsInOrder(card, named);
  assert.deepEqual(order.slice(2, 2 + words.length), Object.keys(named), `the card's words run: ${order.join(", ")}`);
}

/** That the attention mark of `card` holds one icon, hidden from a screen
 *  reader: the icon is decoration beside the words, which say it all (1.1.1). */
export async function markIconHidden(card: Locator): Promise<void> {
  const mark = attentionMark(card);
  await expect(mark).toHaveCount(1);
  const icons = await mark.evaluate((paragraph) =>
    [...paragraph.querySelectorAll("svg")].map((svg) => svg.closest("[aria-hidden='true']") !== null),
  );
  assert.deepEqual(icons, [true], "the mark holds no icon, more than one, or one a screen reader hears");
}

/** Where `part` stands among the stops for Tab inside `card` that show,
 *  in their order, and how many there are. The controls a closed menu's
 *  hidden panel holds aren't among them, nor those in the panel `part`
 *  shows (`aria-controls`) while it is open. */
async function placeAmongStops(card: Locator, part: Locator): Promise<{ place: number; stops: number }> {
  return card.evaluate(
    (article, part) => {
      const shows = part.getAttribute("aria-controls");
      const panel = shows === null ? null : document.getElementById(shows);
      const stops = [
        ...article.querySelectorAll<HTMLElement | SVGElement>("a[href], button, input, select, textarea, summary, [tabindex]"),
      ].filter(
        (stop) =>
          stop.tabIndex >= 0 &&
          !(stop as HTMLButtonElement).disabled &&
          stop.getClientRects().length > 0 &&
          !(panel?.contains(stop) ?? false),
      );
      return { place: stops.indexOf(part), stops: stops.length };
    },
    await part.elementHandle(),
  );
}

/** That the link named `name`, alone, is `card`'s title: in its heading,
 *  the card's first stop for Tab, leading to `href` where given (§16,
 *  decision 189). */
export async function titleLinks(card: Locator, name: string, href?: string): Promise<void> {
  const link = card.getByRole("heading").getByRole("link", { name: namePattern(name) });
  await expect(link).toHaveCount(1);
  if (href !== undefined) await expect(link).toHaveAttribute("href", href);
  const { place } = await placeAmongStops(card, link);
  assert.equal(place, 0, `the link "${name}" isn't the card's first stop for Tab`);
}

/** That `card` holds no link but the one in its heading, its title's: no
 *  "Open" link to the page its title leads to (§16, decision 189). */
export async function onlyTitleLinks(card: Locator): Promise<void> {
  await expect(card.getByRole("heading").getByRole("link")).toHaveCount(1);
  await expect(card.getByRole("link")).toHaveCount(1);
}

/** That the button `name` is a disclosure menu's, which says whether its
 *  panel shows and names it, and the last control of `card`, ending its
 *  actions (§16, decision 189). */
export async function menuEnds(card: Locator, name: string): Promise<void> {
  const button = card.getByRole("button", { name: namePattern(name) });
  await expect(button).toHaveCount(1);
  await expect(button).toHaveAttribute("aria-expanded", /^(true|false)$/);
  await expect(button).toHaveAttribute("aria-controls", /\S/);
  const { place, stops } = await placeAmongStops(card, button);
  assert.equal(place, stops - 1, `the button "${name}" isn't the last control of the card`);
}

/** That each part of `card` that shows stands inside its content, rather
 *  than past its edge (1.4.10): its title and link, its status badge and
 *  mark, its words and its controls. A part drawn for a screen reader
 *  alone, clipped to nothing, isn't drawn, and a part is only as wide as
 *  the parts around it that clip what overflows them show of it, as a
 *  progress bar's track shows of its fill. */
export async function partsStandInside(card: Locator): Promise<void> {
  await expect(card).toBeVisible();
  const outside = await card.evaluate((article) => {
    const style = getComputedStyle(article);
    const box = article.getBoundingClientRect();
    const px = (value: string) => Number.parseFloat(value) || 0;
    const left = box.left + px(style.borderLeftWidth) + px(style.paddingLeft);
    const right = box.right - px(style.borderRightWidth) - px(style.paddingRight);
    return [...article.querySelectorAll<HTMLElement>("*")]
      .filter((part) => {
        if (part.closest("svg") !== null && part.tagName.toLowerCase() !== "svg") return false;
        const drawn = getComputedStyle(part);
        const clipped = drawn.position === "absolute" && (drawn.clip !== "auto" || drawn.clipPath !== "none");
        const shown = part.getBoundingClientRect();
        let [from, to] = [shown.left, shown.right];
        for (let around = part.parentElement; around !== null && around !== article; around = around.parentElement) {
          if (getComputedStyle(around).overflowX === "visible") continue;
          const kept = around.getBoundingClientRect();
          [from, to] = [Math.max(from, kept.left), Math.min(to, kept.right)];
        }
        return !clipped && to > from && (from < left - 1 || to > right + 1);
      })
      .map((part) => part.outerHTML.slice(0, 80));
  });
  assert.deepEqual(outside, [], "parts of the card stand outside its content");
}

/** That `badges`, each a card's and its status, stand at one height, their
 *  cards on one line, side by side, so a reader scanning a row of cards
 *  finds each status in one place, whatever stands above it. */
export async function badgesAtOneHeight(badges: { card: Locator; status: string }[]): Promise<void> {
  const tops: { card: number; badge: number }[] = [];
  for (const { card, status } of badges) {
    const badge = statusOf(card, status);
    await expect(badge).toHaveCount(1);
    const [cardBox, badgeBox] = await Promise.all([card.boundingBox(), badge.boundingBox()]);
    assert.ok(cardBox && badgeBox, `the card with the status "${status}" has no box`);
    tops.push({ card: cardBox.y, badge: badgeBox.y });
  }
  const [first] = tops;
  assert.ok(first && tops.length >= 2, "fewer than two badges to compare");
  for (const [place, top] of tops.entries()) {
    assert.ok(Math.abs(top.card - first.card) <= ROUNDING_PX, `card ${place + 1} isn't on the first card's line`);
    assert.ok(
      Math.abs(top.badge - first.badge) <= ROUNDING_PX,
      `badge ${place + 1} stands ${Math.round(top.badge - first.badge)}px from the first card's`,
    );
  }
}

/** The card named `name` in the card's demo. */
function demoCard(world: BrowserWorld, name: string): Locator {
  return demoSection(world.page, "Card").getByRole("article", { name: namePattern(name) });
}

/** That `card` is drawn flat (the Flat Ledger Rule; The Summary Card Rule):
 *  no fill, image, stripe or filter of its own, so the page's color shows
 *  through; a 1px solid edge all round in the token `edge`; each corner the
 *  token `corner`'s radius, where one is given; and no shadow. Each token is
 *  read through a probe, as the page resolves it, with a fallback no token
 *  has, so a token style.css lacks fails here. */
export async function drawnFlat(card: Locator, edge: string, corner?: string): Promise<void> {
  const missing = { color: "rgb(1, 2, 3)", radius: "1234px" };
  const drawn = await card.evaluate(
    (element, { edge, corner, missing }) => {
      const probe = document.createElement("span");
      document.body.append(probe);
      probe.style.color = `var(${edge}, ${missing.color})`;
      probe.style.borderTopLeftRadius = corner === null ? "" : `var(${corner}, ${missing.radius})`;
      const probed = getComputedStyle(probe);
      const expected = { color: probed.color, radius: probed.borderTopLeftRadius };
      probe.remove();
      const style = getComputedStyle(element);
      // A stripe drawn beside the content, in a box of its own.
      const generated = ["::before", "::after"].filter((part) => getComputedStyle(element, part).content !== "none");
      return {
        expected,
        fill: style.backgroundColor,
        image: style.backgroundImage,
        filter: style.filter,
        generated,
        edges: [style.borderTopWidth, style.borderRightWidth, style.borderBottomWidth, style.borderLeftWidth],
        styles: [style.borderTopStyle, style.borderRightStyle, style.borderBottomStyle, style.borderLeftStyle],
        colors: [style.borderTopColor, style.borderRightColor, style.borderBottomColor, style.borderLeftColor],
        corners: [style.borderTopLeftRadius, style.borderTopRightRadius, style.borderBottomRightRadius, style.borderBottomLeftRadius],
        shadow: style.boxShadow,
      };
    },
    { edge, corner: corner ?? null, missing },
  );
  assert.notEqual(drawn.expected.color, missing.color, `${edge} is not defined`);
  assert.equal(drawn.fill, "rgba(0, 0, 0, 0)", "a card has a fill of its own");
  assert.equal(drawn.image, "none", "a card has a background image, such as a stripe");
  assert.deepEqual(drawn.generated, [], "a card draws a part of its own beside its content, such as a stripe");
  assert.deepEqual(drawn.edges, ["1px", "1px", "1px", "1px"], "a card's edge isn't 1px all round");
  assert.deepEqual(drawn.styles, ["solid", "solid", "solid", "solid"], "a card's edge isn't solid");
  const { color, radius } = drawn.expected;
  assert.deepEqual(drawn.colors, [color, color, color, color], `a card's edge isn't in ${edge} all round`);
  if (corner !== undefined) {
    assert.notEqual(radius, missing.radius, `${corner} is not defined`);
    assert.deepEqual(drawn.corners, [radius, radius, radius, radius], `a card's corners aren't ${corner}`);
  }
  assert.equal(drawn.shadow, "none", "a card casts a shadow");
  assert.equal(drawn.filter, "none", "a card is filtered, as by a drop shadow");
}

// The card's role is its element's, and its name its heading's words: the
// article is named by the heading inside it (`aria-labelledby`), at the
// level its caller gave.
Then(
  "the demo's card {string} is an article named by its heading at level {int}",
  async function (this: BrowserWorld, name: string, level: number) {
    const card = demoCard(this, name);
    await expect(card).toHaveCount(1);
    const heading = card.getByRole("heading", { level, name: namePattern(name) });
    await expect(heading).toHaveCount(1);
    const named = await card.evaluate(
      (article, shown) => shown !== null && shown.id !== "" && article.getAttribute("aria-labelledby") === shown.id,
      await heading.elementHandle(),
    );
    assert.ok(named, `the card "${name}" isn't named by its heading`);
  },
);

// A script, as when a part of the card that held focus goes, can hand focus
// to the card's heading: a `tabindex` of -1 lets it, and keeps the heading
// out of Tab's order (the Tab walk checks that order). The steps never move
// focus themselves (scripts/lint-journeys.ts), so the attribute is read.
Then("the heading of the demo's card {string} takes focus from a script", async function (this: BrowserWorld, name: string) {
  const heading = demoCard(this, name).getByRole("heading", { name: namePattern(name) });
  await expect(heading).toHaveCount(1);
  await expect(heading).toHaveAttribute("tabindex", "-1");
});

// The card itself is never a control (The Summary Card Rule): not a link or
// a button, inside none, given no role, handler or Tab stop of one, no place
// in Tab's order, and no pointer over it that would offer a press. A handler
// added by a script leaves no attribute, but a card that took a press would
// show the pointer a control does.
Then("the demo's card {string} is no control and takes no focus", async function (this: BrowserWorld, name: string) {
  const card = demoCard(this, name);
  await expect(card).toHaveCount(1);
  const found = await card.evaluate((article) => {
    const faults: string[] = [];
    const control = article.parentElement?.closest(
      "a[href], button, label, summary, [role='link'], [role='button'], [tabindex]:not([tabindex='-1'])",
    );
    if (control) faults.push(`it stands inside a ${control.tagName.toLowerCase()}`);
    for (const attribute of ["role", "tabindex", "href", "onclick", "contenteditable"]) {
      if (article.hasAttribute(attribute)) faults.push(`it has a ${attribute}`);
    }
    if ((article as HTMLElement).tabIndex >= 0) faults.push("it is a stop for Tab");
    if (getComputedStyle(article).cursor === "pointer") faults.push("it shows a pointer that offers a press");
    return faults;
  });
  assert.deepEqual(found, [], `the card "${name}" is a control`);
});

// A card with no actions has no stop for Tab inside it, nor anything else a
// press or a script's focus would land on, but its heading, which only a
// script focuses.
Then("the demo's card {string} holds nothing that takes focus", async function (this: BrowserWorld, name: string) {
  const card = demoCard(this, name);
  await expect(card).toHaveCount(1);
  await expect(card.getByRole("button")).toHaveCount(0);
  await expect(card.getByRole("link")).toHaveCount(0);
  const stops = await card.evaluate((article) =>
    [...article.querySelectorAll<HTMLElement>("*")]
      .filter((part) => part.tabIndex >= 0 || part.isContentEditable)
      .map((part) => part.outerHTML.slice(0, 80)),
  );
  assert.deepEqual(stops, [], `the card "${name}" holds a stop for Tab`);
});

// The actions are the card's controls but its title's link, found by role:
// they stand after the body's words, at the card's foot, each inside the
// card's padding, the last ending at the inline end of its content (the
// right, left to right), wrapping onto more lines rather than standing out
// of it (1.4.10).
Then(
  "the actions of the demo's card {string} stand at its foot and its inline end, each inside it",
  async function (this: BrowserWorld, name: string) {
    const card = demoCard(this, name);
    const actions = card.getByRole("button").or(card.getByRole("link"));
    await expect(actions.first()).toBeVisible();
    const words = card.getByRole("paragraph");
    await expect(words.first()).toBeVisible();
    const placed = await card.evaluate(
      (article, { actions, words }) => {
        const style = getComputedStyle(article);
        const box = article.getBoundingClientRect();
        const px = (value: string) => Number.parseFloat(value) || 0;
        const content = {
          left: box.left + px(style.borderLeftWidth) + px(style.paddingLeft),
          right: box.right - px(style.borderRightWidth) - px(style.paddingRight),
        };
        const boxes = actions
          .filter((action) => (action as Element).closest("h2, h3, h4, h5, h6") === null)
          .map((action) => (action as Element).getBoundingClientRect());
        const bodyEnd = Math.max(...words.map((paragraph) => (paragraph as Element).getBoundingClientRect().bottom));
        const rtl = style.direction === "rtl";
        return {
          outside: boxes.filter((one) => one.left < content.left - 1 || one.right > content.right + 1).length,
          aboveBody: boxes.filter((one) => one.top < bodyEnd - 1).length,
          endGap: rtl
            ? Math.min(...boxes.map((one) => one.left)) - content.left
            : content.right - Math.max(...boxes.map((one) => one.right)),
        };
      },
      { actions: await actions.elementHandles(), words: await words.elementHandles() },
    );
    assert.equal(placed.outside, 0, `${placed.outside} of the card's actions stand outside its content`);
    assert.equal(placed.aboveBody, 0, `${placed.aboveBody} of the card's actions stand above the end of its body`);
    assert.ok(Math.abs(placed.endGap) <= 1, `the card's actions end ${Math.round(placed.endGap)}px before its inline end`);
  },
);

Then(
  "each card of the {string} demo is drawn on the page's background inside a 1px edge in {string} with the corner {string}, and no shadow",
  async function (this: BrowserWorld, demo: string, edge: string, corner: string) {
    const cards = demoSection(this.page, demo).getByRole("article");
    await expect(cards.first()).toBeVisible();
    for (const card of await cards.all()) {
      await drawnFlat(card, edge, corner);
    }
  },
);

Then(
  "the demo's card {string} tells its status {string} first after its title, with no attention mark",
  async function (this: BrowserWorld, name: string, status: string) {
    await statusComesFirst(demoCard(this, name), status);
  },
);

Then(
  "the demo's card {string} tells its status {string} first after its title, then the words {string}",
  async function (this: BrowserWorld, name: string, status: string, mark: string) {
    await statusComesFirst(demoCard(this, name), status, mark);
  },
);

Then(
  "the attention mark of the demo's card {string} has an icon hidden from a screen reader",
  async function (this: BrowserWorld, name: string) {
    await markIconHidden(demoCard(this, name));
  },
);

Then("the demo's card {string} holds no link but its title's", async function (this: BrowserWorld, name: string) {
  await onlyTitleLinks(demoCard(this, name));
});

Then(
  "the link {string} is the title of the demo's card {string}, its first stop for Tab",
  async function (this: BrowserWorld, link: string, name: string) {
    await titleLinks(demoCard(this, name), link);
  },
);

Then(
  "the button {string} is a disclosure menu's, the last control of the demo's card {string}",
  async function (this: BrowserWorld, button: string, name: string) {
    await menuEnds(demoCard(this, name), button);
  },
);

Then("each part of the demo's card {string} stands inside it", async function (this: BrowserWorld, name: string) {
  await partsStandInside(demoCard(this, name));
});

// A card's padding follows the window's width as a table's does (DESIGN.md,
// Layout): the most it keeps is 1rem, and on a narrow window a share of its
// width, so a card at 320 px with 200 % text keeps room for its words. Each
// of the four sides is read as the page computed it.
Then(
  "each card of the {string} demo keeps {int} pixels of padding inside its edge",
  async function (this: BrowserWorld, demo: string, padding: number) {
    const cards = demoSection(this.page, demo).getByRole("article");
    await expect(cards.first()).toBeVisible();
    for (const card of await cards.all()) {
      const sides = await card.evaluate((article) => {
        const style = getComputedStyle(article);
        return [style.paddingBlockStart, style.paddingInlineEnd, style.paddingBlockEnd, style.paddingInlineStart].map((side) =>
          Number.parseFloat(side),
        );
      });
      for (const side of sides) {
        assert.ok(Math.abs(side - padding) <= ROUNDING_PX / 2, `a card keeps ${sides.join(", ")}px of padding, not ${padding}px`);
      }
    }
  },
);

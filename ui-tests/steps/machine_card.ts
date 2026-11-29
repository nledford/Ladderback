// The machine card (features/ui/components/machine_card.feature; §16,
// decisions 175 and 189), and what the dashboard's steps share of it: a card
// is an article named by its heading, whose hostname links to the machine's
// page, its facts a description list; its status and attention mark are the
// shared card's (card.ts). Elements are found by role and accessible name,
// and the status badge, which has no role, by its words. Only boxes,
// computed styles, and the order a card's structure sets (its terms with
// their definitions, its parts after its heading) are read.

import assert from "node:assert/strict";

import { type DataTable, Then } from "@cucumber/cucumber";
import type { Locator } from "playwright";

import { expect } from "../support/expect.ts";
import { demoSection, eachOf } from "../support/gallery.ts";
import { namePattern } from "../support/keyboard.ts";
import type { BrowserWorld } from "../support/world.ts";
import {
  attentionMark,
  badgesAtOneHeight,
  drawnFlat,
  markIconHidden,
  menuEnds,
  onlyTitleLinks,
  partsStandInside,
  statusComesFirst,
  titleLinks,
} from "./card.ts";

// Layout rounds to fractions of a pixel; anything within this is one place.
const ROUNDING_PX = 1;

/** The card named `name` inside `within`. */
export function cardIn(within: Locator, name: string): Locator {
  return within.getByRole("article", { name: namePattern(name) });
}

/** The fact a card tells under `term`: the definition after its term. A
 *  card pairs each term with one definition, in one order (the description
 *  list's step checks the pairs), so the term's place among the terms is
 *  its definition's among the definitions. */
export async function factOf(card: Locator, term: string): Promise<Locator> {
  const terms = card.getByRole("term");
  const definitions = card.getByRole("definition");
  await expect(terms.filter({ hasText: namePattern(term) })).toHaveCount(1);
  await expect(definitions).toHaveCount(await terms.count());
  const place = (await terms.allTextContents()).findIndex((words) => namePattern(term).test(words.trim()));
  assert.ok(place >= 0, `the card has no term "${term}"`);
  return definitions.nth(place);
}

/** That `cards` stand one under another, each starting where the first does
 *  and none past the viewport's inline end. */
export async function standInOneColumn(cards: Locator): Promise<void> {
  await expect(cards.first()).toBeVisible();
  const boxes = await cards.evaluateAll((all) =>
    all.map((card) => {
      const box = card.getBoundingClientRect();
      return { left: box.left, right: box.right, top: box.top, bottom: box.bottom };
    }),
  );
  const viewport = await cards.first().evaluate(() => document.documentElement.clientWidth);
  const [first] = boxes;
  assert.ok(first, "no card shows");
  for (const [place, box] of boxes.entries()) {
    assert.ok(
      Math.abs(box.left - first.left) <= ROUNDING_PX,
      `card ${place + 1} starts ${Math.round(box.left - first.left)}px from the first`,
    );
    assert.ok(box.left >= -ROUNDING_PX && box.right <= viewport + ROUNDING_PX, `card ${place + 1} stands outside the page`);
    const before = boxes[place - 1];
    if (before) assert.ok(box.top >= before.bottom - ROUNDING_PX, `card ${place + 1} isn't under card ${place}`);
  }
}

/** That the cards `first` and `second` stand on one line, side by side. */
export async function standSideBySide(first: Locator, second: Locator): Promise<void> {
  await expect(first).toBeVisible();
  await expect(second).toBeVisible();
  const [one, two] = await Promise.all([first.boundingBox(), second.boundingBox()]);
  assert.ok(one && two, "a card has no box");
  assert.ok(Math.abs(one.y - two.y) <= ROUNDING_PX, `the cards start ${Math.round(two.y - one.y)}px apart in height`);
  assert.ok(two.x >= one.x + one.width - ROUNDING_PX || one.x >= two.x + two.width - ROUNDING_PX, "the cards overlap");
}

function demoCards(world: BrowserWorld): Locator {
  return demoSection(world.page, "Machine card").getByRole("article");
}

/** The demo's card named `name`. */
function demoCard(world: BrowserWorld, name: string): Locator {
  return cardIn(demoSection(world.page, "Machine card"), name);
}

Then(
  "the article {string} holds the heading {string} at level {int}",
  async function (this: BrowserWorld, name: string, heading: string, level: number) {
    const card = demoCard(this, name);
    await expect(card).toHaveCount(1);
    await expect(card.getByRole("heading", { level, name: namePattern(heading) })).toHaveCount(1);
  },
);

// Each fact is a term and its definition, read in that order (1.3.1). The
// list is found from its terms; only how they pair with their definitions
// is read from the page's structure. HTML lets a `div` group a term with
// its definitions; then every child is such a group, and each group holds
// its terms, then its definitions, at least one of each.
Then("the article {string} tells its facts in a description list", async function (this: BrowserWorld, name: string) {
  const card = demoCard(this, name);
  const terms = card.getByRole("term");
  await expect(terms.first()).toBeVisible();
  const { lists, grouped, groups } = await terms.first().evaluate((term) => {
    const tags = (element: Element) => [...element.children].map((child) => child.tagName.toLowerCase());
    const lists = term.closest("article")?.querySelectorAll("dl").length ?? 0;
    const list = term.closest("dl");
    if (!list) return { lists, grouped: false, groups: [] };
    const children = [...list.children];
    return children.some((child) => child.tagName === "DIV")
      ? {
          lists,
          grouped: true,
          groups: children.map((child) => (child.tagName === "DIV" ? tags(child) : [child.tagName.toLowerCase()])),
        }
      : { lists, grouped: false, groups: [tags(list)] };
  });
  assert.equal(lists, 1, "the card tells its facts in more than one list, or none");
  assert.ok(groups.length >= 1, "the list tells no fact");
  // A group's terms, then its definitions; a list of no groups, one such
  // run after another.
  const pairs = grouped ? /^dt( dt)* dd( dd)*$/ : /^dt( dt)* dd( dd)*( dt( dt)* dd( dd)*)*$/;
  for (const [place, group] of groups.entries()) {
    assert.match(group.join(" "), pairs, `the list's group ${place + 1} isn't terms then definitions: ${group.join(", ") || "empty"}`);
  }
});

Then(
  "the attention mark of the article {string} has an icon hidden from a screen reader",
  async function (this: BrowserWorld, name: string) {
    await markIconHidden(demoCard(this, name));
  },
);

Then("the article {string} has no attention mark", async function (this: BrowserWorld, name: string) {
  const card = demoCard(this, name);
  await expect(card).toHaveCount(1);
  await expect(attentionMark(card)).toHaveCount(0);
});

// The Flat Ledger Rule, as every shared card is drawn (card.ts), in light
// and dark: no fill or stripe of its own, a 1px edge all round in the
// token, and no shadow.
Then(
  "each card of the demo is drawn on the page's background inside a 1px edge in {string}, with no shadow",
  async function (this: BrowserWorld, token: string) {
    for (const card of await eachOf(demoCards(this), 3)) {
      await drawnFlat(card, token);
    }
  },
);

Then("the demo's cards stand in one column, each inside the page", async function (this: BrowserWorld) {
  await standInOneColumn(demoCards(this));
});

Then("the demo's cards stand side by side", async function (this: BrowserWorld) {
  const cards = demoCards(this);
  await standSideBySide(cards.nth(0), cards.nth(1));
});

Then(
  "the link {string} is the title of the article {string}, its first stop for Tab, leading to {string}",
  async function (this: BrowserWorld, link: string, name: string, href: string) {
    await titleLinks(demoCard(this, name), link, href);
  },
);

Then(
  "the button {string} is a disclosure menu's, the last control of the article {string}",
  async function (this: BrowserWorld, button: string, name: string) {
    await menuEnds(demoCard(this, name), button);
  },
);

// "Open ⁨hostname⁩" left the cards with the hostname as their link (§16,
// decision 189): each card's one link is its title's.
Then("no article of the {string} demo holds a link but its title's", async function (this: BrowserWorld, demo: string) {
  const cards = demoSection(this.page, demo).getByRole("article");
  await expect(cards.first()).toBeVisible();
  for (const card of await cards.all()) {
    await onlyTitleLinks(card);
  }
});

Then(
  "the article {string} tells its status {string} first after its heading, with no attention mark",
  async function (this: BrowserWorld, name: string, status: string) {
    await statusComesFirst(demoCard(this, name), status);
  },
);

Then(
  "the article {string} tells its status {string} first after its heading, then the words {string}",
  async function (this: BrowserWorld, name: string, status: string, mark: string) {
    await statusComesFirst(demoCard(this, name), status, mark);
  },
);

Then("these status badges of the demo's cards stand at one height:", async function (this: BrowserWorld, table: DataTable) {
  await badgesAtOneHeight(table.hashes().map((row) => ({ card: demoCard(this, row.card ?? ""), status: row.status ?? "" })));
});

Then("each part of each card of the {string} demo stands inside it", async function (this: BrowserWorld, demo: string) {
  const cards = demoSection(this.page, demo).getByRole("article");
  await expect(cards.first()).toBeVisible();
  for (const card of await cards.all()) {
    await partsStandInside(card);
  }
});

/** That `card` says `word` once in words, whatever the case: in what it
 *  shows and in what a screen reader hears of its parts, their names and
 *  values, so a running machine's card says it runs in its badge alone and
 *  its progress bar says what runs (#1791). Isolation marks aren't words. */
export async function saysOnce(card: Locator, word: string): Promise<void> {
  await expect(card).toBeVisible();
  const said = await card.evaluate((article) => {
    const named = [...article.querySelectorAll("[aria-label], [aria-valuetext], [title], [alt]")].flatMap((part) =>
      ["aria-label", "aria-valuetext", "title", "alt"].map((attribute) => part.getAttribute(attribute) ?? ""),
    );
    return [(article as HTMLElement).innerText, ...named].join("\n").replace(/[\u2066-\u2069]/g, "");
  });
  const escaped = word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  const found = said.match(new RegExp(`\\b${escaped}\\b`, "giu")) ?? [];
  assert.equal(found.length, 1, `the card says "${word}" ${found.length} times: ${said.replace(/\s+/g, " ")}`);
}

/** The lines of `card`'s words a word stands on, for each word that stands
 *  on more than one: broken inside itself. A word is a run between spaces,
 *  or between a hyphen and what follows it, where a line may end, as in a
 *  hostname such as "demo-desktop". */
async function wordsBroken(card: Locator): Promise<string[]> {
  return card.evaluate((article) => {
    const broken: string[] = [];
    const walker = document.createTreeWalker(article, NodeFilter.SHOW_TEXT);
    for (let node = walker.nextNode(); node !== null; node = walker.nextNode()) {
      const text = node.textContent ?? "";
      for (const match of text.matchAll(/[^\s-]+-?/g)) {
        const range = document.createRange();
        range.setStart(node, match.index);
        range.setEnd(node, match.index + match[0].length);
        const lines = new Set([...range.getClientRects()].filter((rect) => rect.width > 0).map((rect) => Math.round(rect.top)));
        if (lines.size > 1) broken.push(match[0]);
      }
    }
    return broken;
  });
}

// The 320 Rule (DESIGN.md): a long word breaks only where it is longer than
// its line; at 320 px with 200 % text a card's words fit theirs whole, as
// "attention:" beside the mark's icon (#1788).
Then("no word of a card of the {string} demo breaks inside itself", async function (this: BrowserWorld, demo: string) {
  const cards = demoSection(this.page, demo).getByRole("article");
  await expect(cards.first()).toBeVisible();
  for (const card of await cards.all()) {
    assert.deepEqual(await wordsBroken(card), [], "words of a card break inside themselves");
  }
});

// A status badge's icon stands on its words' first line, never wrapped above
// them (#1788). The badge has no role: it is each card's first paragraph,
// its status (card.ts), and its icon the one drawing in it. Its words' first
// line is the first box of its first text with any width.
Then("each status badge of the {string} demo keeps its icon on its word's line", async function (this: BrowserWorld, demo: string) {
  const cards = demoSection(this.page, demo).getByRole("article");
  await expect(cards.first()).toBeVisible();
  for (const card of await cards.all()) {
    const badge = card.getByRole("paragraph").first();
    const placed = await badge.evaluate((paragraph) => {
      const icon = paragraph.querySelector("svg")?.getBoundingClientRect();
      const texts = document.createTreeWalker(paragraph, NodeFilter.SHOW_TEXT);
      const range = document.createRange();
      let words: DOMRect | undefined;
      for (let text = texts.nextNode(); text !== null && words === undefined; text = texts.nextNode()) {
        range.selectNodeContents(text);
        words = [...range.getClientRects()].find((rect) => rect.width > 0);
      }
      return {
        icon: icon === undefined ? null : { top: icon.top, bottom: icon.bottom, left: icon.left, right: icon.right },
        words: words === undefined ? null : { top: words.top, bottom: words.bottom, left: words.left, right: words.right },
        text: (paragraph as HTMLElement).innerText,
      };
    });
    assert.ok(placed.icon, `the status badge "${placed.text}" has no icon`);
    assert.ok(placed.words, "a status badge has no words");
    assert.ok(
      placed.icon.bottom > placed.words.top && placed.icon.top < placed.words.bottom,
      `the icon of the badge "${placed.text}" stands off its words' line: ${JSON.stringify(placed)}`,
    );
  }
});

// A narrow card stays a glance: at 320 px with 200 % text it was 1162 to
// 1642 px tall (#1788). The limit is the one the scenario states, measured
// with room for CI's wider fonts; never raised to fit.
Then(
  "each card of the {string} demo stands at most {int} pixels tall",
  async function (this: BrowserWorld, demo: string, most: number) {
    const cards = demoSection(this.page, demo).getByRole("article");
    await expect(cards.first()).toBeVisible();
    for (const card of await cards.all()) {
      const box = await card.boundingBox();
      assert.ok(box, "a card has no box");
      assert.ok(box.height <= most, `a card stands ${Math.round(box.height)}px tall, past ${most}px`);
    }
  },
);

/** The boxes of `card`'s facts, each term's and its value's, in order. */
async function factBoxes(card: Locator) {
  const terms = card.getByRole("term");
  await expect(terms.first()).toBeVisible();
  const definitions = card.getByRole("definition");
  await expect(definitions).toHaveCount(await terms.count());
  const box = async (part: Locator) => {
    const shown = await part.evaluate((element) => {
      const rect = element.getBoundingClientRect();
      return {
        start: rect.left,
        end: rect.right,
        top: rect.top,
        bottom: rect.bottom,
        rtl: getComputedStyle(element).direction === "rtl",
      };
    });
    return shown.rtl ? { ...shown, start: -shown.end, end: -shown.start } : shown;
  };
  const facts = [];
  for (const [term, value] of (await terms.all()).map((term, place) => [term, definitions.nth(place)] as const)) {
    facts.push({ term: await box(term), value: await box(value), words: (await term.innerText()).trim() });
  }
  return facts;
}

// Where the card is narrow, each term stands above its value, which starts
// where it does (#1787).
Then("each term of each card of the {string} demo stands above its value", async function (this: BrowserWorld, demo: string) {
  for (const card of await demoSection(this.page, demo).getByRole("article").all()) {
    for (const { term, value, words } of await factBoxes(card)) {
      assert.ok(term.bottom <= value.top + ROUNDING_PX, `the term "${words}" doesn't stand above its value`);
      assert.ok(Math.abs(term.start - value.start) <= ROUNDING_PX, `the value of "${words}" doesn't start where its term does`);
    }
  }
});

// The Ledger (DESIGN.md): a card's facts are ruled rows, each value beside
// its term on its line, and every value starting at one inline position,
// after the longest term (#1787).
Then(
  "the values of each card of the {string} demo start at one inline position, each beside its term",
  async function (this: BrowserWorld, demo: string) {
    for (const card of await demoSection(this.page, demo).getByRole("article").all()) {
      const facts = await factBoxes(card);
      const [first] = facts;
      assert.ok(first, "a card tells no fact");
      for (const { term, value, words } of facts) {
        assert.ok(Math.abs(value.start - first.value.start) <= ROUNDING_PX, `the value of "${words}" starts apart from the others`);
        assert.ok(value.start >= term.end - ROUNDING_PX, `the value of "${words}" starts before its term ends`);
        assert.ok(Math.abs(value.top - term.top) <= ROUNDING_PX, `the value of "${words}" isn't on its term's line`);
      }
    }
  },
);

// A card's groups, its name and status, its state, its facts and its
// actions, are set off from each other by more room than the parts within
// a group are (#1787): each part found by its role, the status badge by
// its place as the card's first paragraph, the mark by its words.
Then(
  "the groups of each card of the {string} demo stand farther apart than the parts within them",
  async function (this: BrowserWorld, demo: string) {
    for (const card of await demoSection(this.page, demo).getByRole("article").all()) {
      const paragraphs = await card.getByRole("paragraph").elementHandles();
      const mark = await attentionMark(card).elementHandles();
      const [badge, ...rest] = paragraphs;
      assert.ok(badge, "a card has no status");
      const isMark = await Promise.all(rest.map((part) => part.evaluate((one, marks) => marks.includes(one), mark)));
      const state = [...rest.filter((_, place) => !isMark[place]), ...(await card.getByRole("progressbar").elementHandles())];
      const groups = [
        [await card.getByRole("heading").elementHandle(), badge, ...mark],
        state,
        [...(await card.getByRole("term").elementHandles()), ...(await card.getByRole("definition").elementHandles())],
        await card.getByRole("button").elementHandles(),
      ];
      const gaps = await card.evaluate((_, groups) => {
        // The lines a group's parts stand on, top to bottom: parts that
        // share a line, as a term and its value, are one line.
        const lines = (parts: Node[]) => {
          const found: { top: number; bottom: number }[] = [];
          const boxes = parts
            .filter((part): part is Element => part instanceof Element)
            .map((part) => part.getBoundingClientRect())
            .sort((one, two) => one.top - two.top);
          for (const box of boxes) {
            const last = found.at(-1);
            if (last && box.top < last.bottom - 1) last.bottom = Math.max(last.bottom, box.bottom);
            else found.push({ top: box.top, bottom: box.bottom });
          }
          return found;
        };
        const shown = groups.map(lines).filter((group) => group.length > 0);
        const within = shown.flatMap((group) => group.slice(1).map((line, place) => line.top - (group[place]?.bottom ?? line.top)));
        const between = shown.slice(1).map((group, place) => (group[0]?.top ?? 0) - (shown[place]?.at(-1)?.bottom ?? 0));
        return { within, between };
      }, groups);
      const widest = Math.max(...gaps.within);
      for (const gap of gaps.between) {
        assert.ok(
          gap > widest + ROUNDING_PX,
          `a gap between a card's groups, ${gap}px, isn't wider than those within them: ${JSON.stringify(gaps)}`,
        );
      }
    }
  },
);

Then("the article {string} says {string} once in words", async function (this: BrowserWorld, name: string, word: string) {
  await saysOnce(demoCard(this, name), word);
});

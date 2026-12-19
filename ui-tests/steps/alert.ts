// Journey steps for the shared alert in the gallery (technical design §4.5):
// an inline message about a page's state, an icon that names its tone in
// words, then the words. An alert has no role, so it has no name to find it
// by: it is found by its class inside its demo, which is found by its
// heading, or by its id under a pseudolocale, as a skeleton is. Its Dismiss
// button is found by role and name, by keyboard alone.

import assert from "node:assert/strict";

import type { DataTable } from "@cucumber/cucumber";
import { Then } from "@cucumber/cucumber";
import type { Locator, Page } from "playwright";

import { expect } from "../support/expect.ts";
import { ISOLATION } from "../support/keyboard.ts";
import { patienceMs } from "../support/patience.ts";
import { besideIconProblems, wordsBesideIcon, wordsBrokenInside } from "../support/parts.ts";
import type { BrowserWorld } from "../support/world.ts";
import { demoSection, eachOf, LIVE_REGION } from "../support/gallery.ts";

// The gallery's alerts as it opens (`gallery/alert.rs`): one in each tone, then
// the notice the reader can dismiss.
const ALERTS = 5;

// Half a pixel of rounding in a laid-out length.
const ROUNDING_PX = 0.5;

// The token each tone draws its icon and its edge in (`style.css`).
const TONE_TOKENS: Record<string, string> = {
  primary: "--accent",
  success: "--success",
  warning: "--warning",
  error: "--error",
};

const alerts = (page: Page, component: string): Locator => demoSection(page, component).locator(".alert");

const near = (a: number, b: number, slack = ROUNDING_PX) => Math.abs(a - b) <= slack;

// Not a live region (§4.5): urgent text goes through the announcer, so an
// alert carries no live role and no `aria-live`, nor does anything inside
// it; and it is no stop for Tab itself.
Then("no alert of the {string} demo is a live region, nor holds one", async function (this: BrowserWorld, component: string) {
  for (const alert of await eachOf(alerts(this.page, component), ALERTS)) {
    const found = await alert.evaluate(
      (element, live) => ({
        role: element.getAttribute("role"),
        tabindex: element.getAttribute("tabindex"),
        live: [element, ...element.querySelectorAll("*")].filter((part) => part.matches(live)).length,
      }),
      LIVE_REGION,
    );
    assert.deepEqual(found, { role: null, tabindex: null, live: 0 });
  }
});

// Never color alone (1.4.1): each alert's icon is an image named for its
// tone, which a screen reader hears before its words, and its shape is its
// tone's own.
Then(
  "the alerts of the {string} demo show these icons, each named for its tone, one shape per tone, in this order:",
  async function (this: BrowserWorld, component: string, table: DataTable) {
    const rows = table.hashes() as { tone: string; name: string }[];
    await eachOf(alerts(this.page, component), rows.length);
    const drawn = await demoSection(this.page, component).evaluate((section) =>
      Array.from(section.querySelectorAll(".alert"), (alert) => {
        const icon = alert.querySelector(".alert-icon svg");
        return {
          classes: [...alert.classList],
          role: icon?.getAttribute("role") ?? null,
          name: icon?.getAttribute("aria-label") ?? null,
          shape: icon?.innerHTML ?? "",
        };
      }),
    );
    rows.forEach((row, at) => {
      const alert = drawn[at];
      assert.ok(alert !== undefined, `no alert ${at + 1}`);
      assert.ok(alert.classes.includes(`tone-${row.tone}`), `alert ${at + 1} is ${alert.classes.join(" ")}`);
      assert.equal(alert.role, "img", `alert ${at + 1}'s icon`);
      assert.equal(alert.name, row.name, `alert ${at + 1}'s icon`);
      assert.notEqual(alert.shape, "", `alert ${at + 1}'s icon draws nothing`);
      rows.forEach((other, at2) => {
        const same = drawn[at2]?.shape === alert.shape;
        assert.equal(same, other.tone === row.tone, `alerts ${at + 1} and ${at2 + 1}: one shape per tone`);
      });
    });
  },
);

Then(
  "the {string} demo shows no alert with the words {string}",
  async function (this: BrowserWorld, component: string, words: string) {
    await expect(alerts(this.page, component).filter({ hasText: words })).toHaveCount(0);
  },
);

Then(
  "the {string} demo shows an alert with the words {string}",
  async function (this: BrowserWorld, component: string, words: string) {
    const alert = alerts(this.page, component).filter({ hasText: words });
    await expect(alert).toHaveCount(1);
    await expect(alert).toBeVisible();
  },
);

// Look (§4.5): Ledger Gray, the words and any link in them in the text's
// color, so a failure is not a red banner (DESIGN.md), and the tone in the
// icon and in a thick edge at the start of the line, both of which the
// contrast gate's tone pairs hold to 4.5:1 on Ledger Gray.
Then(
  "every alert of the {string} demo lies on {word} with its words in {word}, its icon and its {float} rem start edge in its tone's color",
  async function (this: BrowserWorld, component: string, surface: string, words: string, edge: number) {
    await eachOf(alerts(this.page, component), ALERTS);
    const drawn = await demoSection(this.page, component).evaluate(
      (section, tokens) => {
        const resolve = (token: string) => {
          const probe = document.createElement("span");
          probe.style.color = `var(${token})`;
          document.body.append(probe);
          const color = getComputedStyle(probe).color;
          probe.remove();
          return color;
        };
        return {
          rem: Number.parseFloat(getComputedStyle(document.documentElement).fontSize),
          surface: resolve(tokens.surface),
          words: resolve(tokens.words),
          tones: Object.fromEntries(Object.entries(tokens.tones).map(([tone, token]) => [tone, resolve(token)])),
          alerts: Array.from(section.querySelectorAll(".alert"), (alert) => {
            const style = getComputedStyle(alert);
            const icon = alert.querySelector(".alert-icon svg");
            const text = alert.querySelector(".alert-words");
            return {
              tone: [...alert.classList].find((name) => name.startsWith("tone-"))?.slice("tone-".length) ?? "",
              background: style.backgroundColor,
              edgeWidth: Number.parseFloat(style.borderInlineStartWidth),
              edgeStyle: style.borderInlineStartStyle,
              edgeColor: style.borderInlineStartColor,
              otherEdges: [style.borderBlockStartWidth, style.borderInlineEndWidth, style.borderBlockEndWidth].map(Number.parseFloat),
              icon: icon === null ? "" : getComputedStyle(icon).stroke,
              words: text === null ? "" : getComputedStyle(text).color,
              links: Array.from(alert.querySelectorAll(".alert-words a"), (link) => getComputedStyle(link).color),
            };
          }),
        };
      },
      { surface, words, tones: TONE_TOKENS },
    );
    assert.match(drawn.surface, /^rgb\(/, `${surface} is ${drawn.surface}, not an opaque color`);
    assert.ok(
      drawn.alerts.some((alert) => alert.links.length > 0),
      "no alert of the demo holds a link",
    );
    for (const alert of drawn.alerts) {
      const tone = drawn.tones[alert.tone];
      assert.ok(tone !== undefined, `an alert in the tone "${alert.tone}"`);
      assert.equal(alert.background, drawn.surface, `the ${alert.tone} alert's fill`);
      assert.equal(alert.words, drawn.words, `the ${alert.tone} alert's words`);
      for (const link of alert.links) assert.equal(link, drawn.words, `a link in the ${alert.tone} alert`);
      assert.equal(alert.icon, tone, `the ${alert.tone} alert's icon`);
      assert.equal(alert.edgeStyle, "solid", `the ${alert.tone} alert's start edge`);
      assert.equal(alert.edgeColor, tone, `the ${alert.tone} alert's start edge`);
      assert.ok(near(alert.edgeWidth, edge * drawn.rem), `the ${alert.tone} alert's start edge is ${alert.edgeWidth}px wide`);
      assert.deepEqual(alert.otherEdges, [0, 0, 0], `the ${alert.tone} alert's other edges`);
    }
  },
);

// Forced colors (§4.5): the system drops the fill, so an edge all round in
// the system's text color keeps the alert's box in view, its start edge
// still the thick one; the icon takes the color of the alert's text, as
// every tone does, which a forced-colors mode makes CanvasText (a WebKit that
// only reports the media query keeps the author's text color).
Then(
  "every alert of the {string} demo is edged {int} pixel(s) wide in CanvasText, its start edge {float} rem, and its icon in the text's color",
  async function (this: BrowserWorld, component: string, width: number, edge: number) {
    for (const alert of await eachOf(alerts(this.page, component), ALERTS)) {
      const drawn = await alert.evaluate((element) => {
        const probe = document.createElement("span");
        probe.style.setProperty("forced-color-adjust", "none");
        probe.style.color = "CanvasText";
        document.body.append(probe);
        const text = getComputedStyle(probe).color;
        probe.remove();
        const style = getComputedStyle(element);
        const start = style.direction === "rtl" ? "right" : "left";
        const icon = element.querySelector(".alert-icon svg");
        return {
          text,
          words: style.color,
          rem: Number.parseFloat(getComputedStyle(document.documentElement).fontSize),
          icon: icon === null ? "" : getComputedStyle(icon).stroke,
          edges: ["top", "right", "bottom", "left"].map((side) => ({
            start: side === start,
            width: Number.parseFloat(style.getPropertyValue(`border-${side}-width`)),
            style: style.getPropertyValue(`border-${side}-style`),
            color: style.getPropertyValue(`border-${side}-color`),
          })),
        };
      });
      assert.equal(drawn.icon, drawn.words, "the icon");
      for (const side of drawn.edges) {
        assert.deepEqual([side.style, side.color], ["solid", drawn.text], JSON.stringify(side));
        const wide = side.start ? edge * drawn.rem : width;
        assert.ok(near(side.width, wide), `an edge ${side.width}px wide, not ${wide}px: ${JSON.stringify(side)}`);
      }
    }
  },
);

// Direction (§4.5, The Logical Rule): the thick edge and the icon stand at
// the start of the line, the left in English and the right in Arabic, and the
// Dismiss button at its end. The demo is found by the id the gallery gives
// it, since a pseudolocale renames its heading.
Then(
  "every alert of the alert demo has its edge on its start side, its icon before its words and its Dismiss button after them, in a page that runs {word} to {word}",
  async function (this: BrowserWorld, from: string, to: string) {
    const direction = from === "right" && to === "left" ? "rtl" : "ltr";
    const found = this.page.locator("#alert-demo .alert");
    await eachOf(found, ALERTS);
    const drawn = await this.page.locator("#alert-demo").evaluate((section) =>
      Array.from(section.querySelectorAll(".alert"), (alert) => {
        const style = getComputedStyle(alert);
        const box = (part: Element | null) => {
          const rect = part?.getBoundingClientRect();
          return rect === undefined ? null : { left: rect.left, right: rect.right };
        };
        return {
          direction: style.direction,
          left: Number.parseFloat(style.borderLeftWidth),
          right: Number.parseFloat(style.borderRightWidth),
          icon: box(alert.querySelector(".alert-icon")),
          words: box(alert.querySelector(".alert-words")),
          dismiss: box(alert.querySelector(".alert-dismiss")),
        };
      }),
    );
    assert.ok(
      drawn.some((alert) => alert.dismiss !== null),
      "no alert of the demo can be dismissed",
    );
    for (const [at, alert] of drawn.entries()) {
      const which = `alert ${at + 1}`;
      assert.equal(alert.direction, direction, which);
      assert.ok(alert.icon !== null && alert.words !== null, `${which} has no icon or no words`);
      if (direction === "ltr") {
        assert.ok(alert.left > alert.right, `${which}'s thick edge is on its right`);
        assert.ok(alert.icon.right <= alert.words.left + ROUNDING_PX, `${which}'s icon is after its words`);
        if (alert.dismiss !== null)
          assert.ok(alert.dismiss.left >= alert.words.right - ROUNDING_PX, `${which}'s Dismiss is before its words`);
      } else {
        assert.ok(alert.right > alert.left, `${which}'s thick edge is on its left`);
        assert.ok(alert.icon.left >= alert.words.right - ROUNDING_PX, `${which}'s icon is after its words`);
        if (alert.dismiss !== null)
          assert.ok(alert.dismiss.right <= alert.words.left + ROUNDING_PX, `${which}'s Dismiss is before its words`);
      }
    }
  },
);

// The 320 Rule (DESIGN.md): on a small screen with larger text, an alert's
// words wrap inside it, a long path too, and its icon and Dismiss button
// stay inside its edge too, beside the words or on lines of their own.
Then(
  "every alert of the {string} demo holds its icon, its words and its Dismiss button inside its edge",
  async function (this: BrowserWorld, component: string) {
    for (const alert of await eachOf(alerts(this.page, component), ALERTS)) {
      const drawn = await alert.evaluate((element) => {
        const outer = element.getBoundingClientRect();
        const words = element.querySelector(".alert-words");
        return {
          text: element.textContent?.trim() ?? "",
          overflows: words === null ? true : words.scrollWidth > words.clientWidth + 1,
          parts: [".alert-icon", ".alert-words", ".alert-dismiss"].flatMap((selector) => {
            const part = element.querySelector(selector);
            if (part === null) return [];
            const rect = part.getBoundingClientRect();
            return [
              {
                selector,
                inside:
                  rect.left >= outer.left - 0.5 &&
                  rect.right <= outer.right + 0.5 &&
                  rect.top >= outer.top - 0.5 &&
                  rect.bottom <= outer.bottom + 0.5,
              },
            ];
          }),
        };
      });
      assert.equal(drawn.overflows, false, `the words of "${drawn.text}" run out of their room`);
      assert.ok(drawn.parts.length >= 2, `"${drawn.text}" has no icon or no words`);
      for (const part of drawn.parts) assert.ok(part.inside, `${part.selector} of "${drawn.text}" lies outside its alert`);
    }
  },
);

// Words wrap whole (#972): on a small screen with larger text an alert's
// words break between words, never inside one that fits on a line of their
// own (the content box of the box that holds them: the widest line they can
// be given, beside the icon); only a word longer than that, as the error's
// long path is, may break inside. The demo is found by its id, since a
// pseudolocale renames its heading.
Then(
  "every alert of the alert demo breaks its words only between them, unless a word is longer than its line",
  async function (this: BrowserWorld) {
    for (const alert of await eachOf(this.page.locator("#alert-demo .alert"), ALERTS)) {
      const room = await alert.locator(".alert-words").evaluate((words) => {
        const holder = words.parentElement;
        const style = holder === null ? null : getComputedStyle(holder);
        return {
          text: words.textContent?.trim() ?? "",
          line:
            holder === null || style === null
              ? 0
              : holder.clientWidth - parseFloat(style.paddingInlineStart) - parseFloat(style.paddingInlineEnd),
        };
      });
      const found = await alert.locator(".alert-words").evaluate(wordsBrokenInside, { line: room.line });
      assert.ok(found.words > 1, `"${room.text}" shows no sentence`);
      assert.deepEqual(found.inside, [], `the words of "${room.text}" break inside a word`);
    }
  },
);

// A long path breaks beside the icon (#1071): every alert keeps its icon at
// the start of its words' first line and each line of its words after it,
// rather than its words going under the icon because a path is wider than
// the room beside it.
Then(
  "every alert of the alert demo keeps its icon at the start of its words' first line, each line of its words after it",
  async function (this: BrowserWorld) {
    for (const alert of await eachOf(this.page.locator("#alert-demo .alert"), ALERTS)) {
      const drawn = await alert.evaluate(wordsBesideIcon, { icon: ".alert-icon", words: ".alert-words" });
      assert.deepEqual(besideIconProblems(drawn), []);
    }
  },
);

// The Dismiss button keeps to the end of its line (#972), beside the words
// or on a line of its own under them: its end edge meets the end of the
// alert's content box, the right in English and the left in Arabic.
Then(
  "the Dismiss button of the alert demo stands at the end of its line, in a page that runs {word} to {word}",
  async function (this: BrowserWorld, from: string, to: string) {
    const rtl = from === "right" && to === "left";
    const alert = this.page.locator("#alert-demo .alert").filter({ has: this.page.locator(".alert-dismiss") });
    await expect(alert).toHaveCount(1);
    const drawn = await alert.evaluate((element) => {
      const style = getComputedStyle(element);
      const outer = element.getBoundingClientRect();
      const dismiss = element.querySelector(".alert-dismiss")?.getBoundingClientRect();
      return {
        direction: style.direction,
        left: outer.left + parseFloat(style.borderLeftWidth) + parseFloat(style.paddingLeft),
        right: outer.right - parseFloat(style.borderRightWidth) - parseFloat(style.paddingRight),
        dismiss: dismiss === undefined ? null : { left: dismiss.left, right: dismiss.right },
      };
    });
    assert.equal(drawn.direction, rtl ? "rtl" : "ltr");
    assert.ok(drawn.dismiss !== null, "the dismissible alert has no Dismiss button");
    if (rtl) {
      assert.ok(
        near(drawn.dismiss.left, drawn.left),
        `Dismiss's left edge at ${drawn.dismiss.left}px, not at the line's end, ${drawn.left}px`,
      );
    } else {
      assert.ok(
        near(drawn.dismiss.right, drawn.right),
        `Dismiss's right edge at ${drawn.dismiss.right}px, not at the line's end, ${drawn.right}px`,
      );
    }
  },
);

const escapeRegExp = (text: string) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");

/** The pattern of an alert's text that holds `needle`: what the catalog
 *  filled in is set apart by bidi isolation marks, which may stand between
 *  any two characters. */
export const alertHolding = (needle: string): string => [...needle].map(escapeRegExp).join(ISOLATION);

// A page's own message (§4.5, #929): an alert of `tone`, found by its
// class, as it has no role. What the catalog filled in is set apart by bidi
// isolation marks, which may stand between any two characters. The alert is
// no live region and holds none. On the page nothing around it is one
// either, so only the announcer says it, once; in a dialog, whose modal page
// silences the announcer, it stands inside the dialog's own `role="alert"`
// (the Dialog contract).
async function pageShowsAlert(world: BrowserWorld, tone: string, needle: string) {
  const alert = world.page.locator(`.alert.tone-${tone}`).filter({ hasText: new RegExp(alertHolding(needle)) });
  await alert.first().waitFor({ state: "visible", timeout: patienceMs() });
  // Shown means seen: nothing stands over it, such as a menu's panel laid
  // over the page (decision 160). Its middle is checked, or the middle of
  // its part inside the window where the window is shorter than it.
  await alert.first().scrollIntoViewIfNeeded();
  const covered = await alert.first().evaluate((element) => {
    const box = element.getBoundingClientRect();
    const top = Math.max(box.top, 0);
    const bottom = Math.min(box.bottom, window.innerHeight);
    const over = document.elementFromPoint(box.left + box.width / 2, (top + bottom) / 2);
    return over === null || !element.contains(over);
  });
  assert.equal(covered, false, "something stands over the alert");
  const found = await alert.first().evaluate((element, live) => {
    const dialog = element.closest("dialog");
    const around = element.parentElement?.closest(live) ?? null;
    return {
      role: element.getAttribute("role"),
      holds: element.querySelectorAll(live).length,
      dialog: dialog !== null,
      around: around === null ? null : { role: around.getAttribute("role"), inDialog: dialog?.contains(around) ?? false },
    };
  }, LIVE_REGION);
  assert.equal(found.role, null, "the alert's own role");
  assert.equal(found.holds, 0, "live regions inside the alert");
  if (found.dialog) {
    assert.deepEqual(found.around, { role: "alert", inDialog: true }, "the dialog's alert around the alert");
  } else {
    assert.equal(found.around, null, "a live region around the alert, which would say it a second time");
  }
}

Then("the page shows an error alert containing {string}", async function (this: BrowserWorld, needle: string) {
  await pageShowsAlert(this, "error", needle);
});

Then("the page shows a success alert containing {string}", async function (this: BrowserWorld, needle: string) {
  await pageShowsAlert(this, "success", needle);
});

// Information is the vocabulary's Primary tone (§4.5).
Then("the page shows an information alert containing {string}", async function (this: BrowserWorld, needle: string) {
  await pageShowsAlert(this, "primary", needle);
});

Then("the page shows a warning alert containing {string}", async function (this: BrowserWorld, needle: string) {
  await pageShowsAlert(this, "warning", needle);
});

// Nothing the page shows now: an alert drawn with the page is there at once.
async function pageShowsNoAlert(world: BrowserWorld, tone: string, needle: string) {
  const alerts = world.page.locator(`.alert.tone-${tone}`).filter({ hasText: new RegExp(alertHolding(needle)) });
  assert.equal(await alerts.count(), 0, `the page shows a ${tone} alert containing "${needle}"`);
}

Then("the page shows no error alert containing {string}", async function (this: BrowserWorld, needle: string) {
  await pageShowsNoAlert(this, "error", needle);
});

Then("the page shows no warning alert containing {string}", async function (this: BrowserWorld, needle: string) {
  await pageShowsNoAlert(this, "warning", needle);
});

Then("the page shows no information alert containing {string}", async function (this: BrowserWorld, needle: string) {
  await pageShowsNoAlert(this, "primary", needle);
});

// An alert the page shows until an answer it waits for takes it away.
Then("the page comes to show no warning alert containing {string}", async function (this: BrowserWorld, needle: string) {
  const alerts = this.page.locator(".alert.tone-warning").filter({ hasText: new RegExp(alertHolding(needle)) });
  await expect(alerts, `the page still shows a warning alert containing "${needle}"`).toHaveCount(0, { timeout: patienceMs() });
});

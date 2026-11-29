// Journey steps for the shared progress bar's look in the gallery (technical
// design §4.5): a fill in its tone on a Ledger Gray track as thick as half
// its size on the shared scale, its words in the text's color. A bar is a
// `progressbar` found by its name, or every one of the gallery's, which a
// pseudolocale renames, by its role alone; its track and fill have no role,
// so they are found by their classes inside it.

import assert from "node:assert/strict";

import type { DataTable } from "@cucumber/cucumber";
import { Then } from "@cucumber/cucumber";
import type { Locator, Page } from "playwright";

import { expect } from "../support/expect.ts";
import { journey, namePattern } from "../support/keyboard.ts";
import type { BrowserWorld } from "../support/world.ts";
import { eachOf } from "../support/gallery.ts";

// The gallery's progress bars (`gallery/progress.rs`): the one the reader advances,
// one of unknown size and one of a step, then one at each size and one in
// each tone, then two given the words of what runs, one of them of unknown
// size; and the Machine card demo's, of the machine that runs.
const BARS = 16;

// The bars that draw no track: the one of unknown size, the one of a step,
// and the one given the words of what runs whose size isn't known.
const TRACKLESS = 3;

// Half a pixel of rounding in a laid-out length.
const ROUNDING_PX = 0.5;

const bar = (page: Page, name: string): Locator => page.getByRole("progressbar", { name: namePattern(name) });

// What each bar showed of when its run was heard of, by the instant: the
// words a sighted reader saw, which its value text, held at most 30 s, says
// later.
const shownInstants = new WeakMap<BrowserWorld, Map<string, string>>();

const withoutMarks = (text: string) => text.replace(/[\u2066-\u2069]/g, "").trim();

// A bar with no total shows when its run was heard of (§4.5): one `<time>`
// inside it that gives the instant to a program and words to a reader,
// which change only when the run reports again. `kind` is how the words
// begin: its last report once its step counts, or since when its step began
// while it has counted nothing.
async function showsInstant(world: BrowserWorld, name: string, at: string, kind: RegExp): Promise<void> {
  const time = bar(world.page, name).locator("time");
  await expect(time).toHaveCount(1);
  await expect(time).toHaveAttribute("datetime", at);
  await expect(time).toBeVisible();
  const words = withoutMarks(await time.innerText());
  assert.match(words, kind, `the progress bar ${name} shows "${words}"`);
  assert.match(words, /\d/, `the progress bar ${name} shows no time`);
  const seen = shownInstants.get(world) ?? new Map<string, string>();
  seen.set(at, words);
  shownInstants.set(world, seen);
}

Then("the progress bar {string} shows its last report at {string}", async function (this: BrowserWorld, name: string, at: string) {
  await showsInstant(this, name, at, /^Last report at /);
});

Then("the progress bar {string} shows its step running since {string}", async function (this: BrowserWorld, name: string, at: string) {
  await showsInstant(this, name, at, /^Since /);
});

// The value text of a bar with no total: its step, or "Working…", then the
// words the bar showed for the instant `at`, so a screen reader hears the
// same instant a sighted reader saw.
async function readsInstant(world: BrowserWorld, name: string, step: string, at: string): Promise<void> {
  const words = shownInstants.get(world)?.get(at);
  assert.ok(words, `no step saw the progress bar ${name} show the instant ${at}`);
  const heard = async () => withoutMarks((await bar(world.page, name).getAttribute("aria-valuetext")) ?? "");
  await expect.poll(heard).toBe(`${step} ${words}`);
}

Then(
  "the progress bar {string} reads {string} and its last report at {string}",
  async function (this: BrowserWorld, name: string, step: string, at: string) {
    await readsInstant(this, name, step, at);
  },
);

Then(
  "the progress bar {string} reads {string} and since {string}",
  async function (this: BrowserWorld, name: string, step: string, at: string) {
    await readsInstant(this, name, step, at);
  },
);

// A bar is a stop for Tab at every size and tone (A1), and its focus ring,
// an outline around the bar, surrounds everything it draws, so a sighted
// keyboard user sees which bar a screen reader is reading.
Then(
  "pressing Tab moves focus to these progress bars in turn, each holding its track and its words inside its focus ring:",
  async function (this: BrowserWorld, table: DataTable) {
    const keys = journey(this.page);
    for (const { bar: name } of table.hashes() as { bar: string }[]) {
      await keys.press("Tab");
      const found = bar(this.page, name);
      await expect(found).toHaveCount(1);
      await keys.assertFocused(found, `the progressbar "${name}"`);
      const drawn = await found.evaluate((element) => {
        const rect = element.getBoundingClientRect();
        const style = getComputedStyle(element);
        return {
          ring: { style: style.outlineStyle, width: Number.parseFloat(style.outlineWidth) },
          box: { left: rect.left, right: rect.right, top: rect.top, bottom: rect.bottom },
          parts: Array.from(element.querySelectorAll(".progress-step, .progress-track, .progress-words"), (part) => {
            const inner = part.getBoundingClientRect();
            return { part: part.className, left: inner.left, right: inner.right, top: inner.top, bottom: inner.bottom };
          }),
        };
      });
      assert.notEqual(drawn.ring.style, "none", `"${name}" draws no focus ring`);
      assert.ok(drawn.ring.width > 0, `"${name}"'s focus ring is ${drawn.ring.width}px wide`);
      assert.ok(
        drawn.parts.some((part) => part.part.includes("progress-track")),
        `"${name}" draws no track`,
      );
      for (const part of drawn.parts) {
        assert.ok(
          part.left >= drawn.box.left - ROUNDING_PX &&
            part.right <= drawn.box.right + ROUNDING_PX &&
            part.top >= drawn.box.top - ROUNDING_PX &&
            part.bottom <= drawn.box.bottom + ROUNDING_PX,
          `"${name}" draws ${JSON.stringify(part)} outside ${JSON.stringify(drawn.box)}`,
        );
      }
    }
  },
);

// A bar's size (technical design §4.5, the shared vocabulary) sets its
// track's thickness, half the shared scale's length, which is in `em`, so it
// grows with the reader's text (1.4.4): compared with the body's text, the
// size every page's text starts from.
Then(
  "the track of the progress bar {string} is {float} times as thick as the page's text",
  async function (this: BrowserWorld, name: string, times: number) {
    const found = bar(this.page, name);
    await expect(found).toHaveCount(1);
    const { thick, text } = await found.evaluate((element) => {
      const track = element.querySelector(".progress-track");
      return {
        thick: track === null ? Number.NaN : track.getBoundingClientRect().height,
        text: Number.parseFloat(getComputedStyle(document.body).fontSize),
      };
    });
    assert.ok(Math.abs(thick - times * text) < ROUNDING_PX, `the track of "${name}" is ${thick}px thick, the page's text ${text}px`);
  },
);

// A bar's tone colors its fill only (technical design §4.5): the track stays
// Ledger Gray and the words the text's color. Each row names a bar and the
// token its tone fills in, or "the text around it" for Inherit, which must
// follow the text around the bar, so the step gives the bar's line two
// colors in turn and reads the fill against each. A token is read through a
// probe, as the page resolves it.
Then(
  "each progress bar fills its track in its tone, the track in {word} and its words in the color of the text around it:",
  async function (this: BrowserWorld, surface: string, table: DataTable) {
    for (const { bar: name, tone } of table.hashes() as { bar: string; tone: string }[]) {
      const found = bar(this.page, name);
      await expect(found).toHaveCount(1);
      const drawn = await found.evaluate(
        (element, { tone, surface }) => {
          const resolve = (token: string) => {
            const probe = document.createElement("span");
            probe.style.color = `var(${token})`;
            document.body.append(probe);
            const color = getComputedStyle(probe).color;
            probe.remove();
            return color;
          };
          const fill = element.querySelector(".progress-fill");
          const track = element.querySelector(".progress-track");
          const line = element.parentElement as HTMLElement | null;
          const filled = () => (fill === null ? "" : getComputedStyle(fill).backgroundColor);
          const words = Array.from(
            element.querySelectorAll(".progress-step, .progress-words"),
            (part) => getComputedStyle(part).color,
          );
          let expected: string[];
          let fills: string[];
          if (tone.startsWith("--")) {
            expected = [resolve(tone)];
            fills = [filled()];
          } else {
            expected = ["rgb(1, 2, 3)", "rgb(200, 100, 50)"];
            fills = [];
            for (const color of expected) {
              line?.style.setProperty("color", color);
              fills.push(filled());
            }
            line?.style.removeProperty("color");
          }
          return {
            expected,
            fills,
            track: track === null ? "" : getComputedStyle(track).backgroundColor,
            surface: resolve(surface),
            words,
            around: line === null ? "" : getComputedStyle(line).color,
          };
        },
        { tone, surface },
      );
      assert.deepEqual(drawn.fills, drawn.expected, `the fill of "${name}"`);
      assert.equal(drawn.track, drawn.surface, `the track of "${name}"`);
      assert.ok(drawn.words.length > 0, `"${name}" shows no words`);
      for (const color of drawn.words) {
        assert.equal(color, drawn.around, `the words of "${name}"`);
      }
    }
  },
);

// Forced colors (the reader's own palette): the fill follows the tone rule
// of the shared vocabulary, every tone the system's text color (CanvasText),
// and the track takes the color of unavailable text, two of the reader's
// colors, which they choose to stand apart, as a spinner's arc and track do.
// A fill the mode turned into the page's background would leave the bar
// empty. Both are measured against the system colors themselves: WebKit's
// emulation only matches the media query and leaves the page's own text
// color, as the tabs' and alerts' steps say.
Then(
  "every progress bar of the gallery fills its track in the color of the text around it, and its track is GrayText",
  async function (this: BrowserWorld) {
    const bars = await eachOf(this.page.getByRole("progressbar"), BARS);
    const [text, gray] = await this.page.evaluate(() =>
      ["CanvasText", "GrayText"].map((system) => {
        const probe = document.createElement("span");
        probe.style.setProperty("forced-color-adjust", "none");
        probe.style.color = system;
        document.body.append(probe);
        const color = getComputedStyle(probe).color;
        probe.remove();
        return color;
      }),
    );
    let tracks = 0;
    for (const found of bars) {
      const drawn = await found.evaluate((element) => {
        const fill = element.querySelector(".progress-fill");
        const track = element.querySelector(".progress-track");
        return {
          name: element.getAttribute("aria-label") ?? "",
          fill: fill === null ? null : getComputedStyle(fill).backgroundColor,
          track: track === null ? null : getComputedStyle(track).backgroundColor,
        };
      });
      if (drawn.track === null) continue;
      tracks += 1;
      assert.equal(drawn.fill, text, `the fill of "${drawn.name}"`);
      assert.equal(drawn.track, gray, `the track of "${drawn.name}"`);
    }
    // Every bar but those that draw no track.
    assert.equal(tracks, BARS - TRACKLESS, "the progress bars of the gallery that draw a track");
  },
);

// The 320 Rule and The Logical Rule (DESIGN.md): on a small screen with
// larger text, a bar's track and words stay inside it, and its fill grows
// from the start of the track, the left in English and the right in Arabic.
Then(
  "every progress bar of the gallery holds its track and its words inside it, its fill at the track's start, in a page that runs {word} to {word}",
  async function (this: BrowserWorld, from: string, to: string) {
    const direction = from === "right" && to === "left" ? "rtl" : "ltr";
    const bars = await eachOf(this.page.getByRole("progressbar"), BARS);
    let fills = 0;
    for (const found of bars) {
      const drawn = await found.evaluate((element) => {
        const box = (part: Element | null) => {
          const rect = part?.getBoundingClientRect();
          return rect === undefined ? null : { left: rect.left, right: rect.right, width: rect.width };
        };
        const rect = element.getBoundingClientRect();
        return {
          name: element.getAttribute("aria-label") ?? "",
          direction: getComputedStyle(element).direction,
          box: { left: rect.left, right: rect.right, top: rect.top, bottom: rect.bottom },
          parts: Array.from(element.querySelectorAll(".progress-step, .progress-track, .progress-words"), (part) => {
            const inner = part.getBoundingClientRect();
            return { part: part.className, left: inner.left, right: inner.right, top: inner.top, bottom: inner.bottom };
          }),
          track: box(element.querySelector(".progress-track")),
          fill: box(element.querySelector(".progress-fill")),
        };
      });
      assert.equal(drawn.direction, direction, drawn.name);
      for (const part of drawn.parts) {
        assert.ok(
          part.left >= drawn.box.left - ROUNDING_PX &&
            part.right <= drawn.box.right + ROUNDING_PX &&
            part.top >= drawn.box.top - ROUNDING_PX &&
            part.bottom <= drawn.box.bottom + ROUNDING_PX,
          `"${drawn.name}" draws ${JSON.stringify(part)} outside ${JSON.stringify(drawn.box)}`,
        );
      }
      if (drawn.track === null || drawn.fill === null) continue;
      fills += 1;
      // The fill reaches back to the track's start or past it, where the
      // track clips it, and its leading end lies short of the track's end.
      const [start, end, lean] = direction === "ltr" ? (["left", "right", 1] as const) : (["right", "left", -1] as const);
      assert.ok(
        lean * (drawn.track[start] - drawn.fill[start]) >= -ROUNDING_PX,
        `the fill of "${drawn.name}" doesn't start at the track's ${start}: ${JSON.stringify(drawn)}`,
      );
      const shown = lean * (drawn.fill[end] - drawn.track[start]);
      assert.ok(shown >= -ROUNDING_PX, `the fill of "${drawn.name}" lies wholly before the track: ${JSON.stringify(drawn)}`);
      assert.ok(shown < drawn.track.width, `the fill of "${drawn.name}" is the whole track`);
    }
    assert.equal(fills, BARS - TRACKLESS, "the progress bars of the gallery that draw a fill");
  },
);

// Transform, not layout (§4.5): the fill is a pill as long as its track,
// and a transform slides it back past the track's start, the left in
// English and the right in Arabic, by the share it doesn't fill, so a report
// never lays the page out again, and the fill's move to it is a transition
// of that transform alone. The track clips what lies past its start, so the
// fill's own round end leads (DESIGN.md: a pill fill).
Then(
  "every progress bar of the gallery slides its fill in from the track's start, the fill a pill as long as the track, which clips the rest, in a page that runs {word} to {word}",
  async function (this: BrowserWorld, from: string, to: string) {
    const direction = from === "right" && to === "left" ? "rtl" : "ltr";
    const bars = await eachOf(this.page.getByRole("progressbar"), BARS);
    let fills = 0;
    for (const found of bars) {
      const drawn = await found.evaluate((element) => {
        const track = element.querySelector<HTMLElement>(".progress-track");
        const fill = element.querySelector<HTMLElement>(".progress-fill");
        if (track === null || fill === null) return null;
        const trackStyle = getComputedStyle(track);
        const fillStyle = getComputedStyle(fill);
        const moved = new DOMMatrixReadOnly(fillStyle.transform === "none" ? undefined : fillStyle.transform);
        return {
          name: element.getAttribute("aria-label") ?? "",
          now: element.getAttribute("aria-valuenow"),
          direction: getComputedStyle(element).direction,
          track: { length: track.getBoundingClientRect().width, thick: track.getBoundingClientRect().height },
          // The fill's own length and thickness, before its transform.
          length: fill.offsetWidth,
          thick: fill.offsetHeight,
          transform: fillStyle.transform,
          slid: moved.is2D && moved.a === 1 && moved.b === 0 && moved.c === 0 && moved.d === 1 && moved.f === 0,
          shift: moved.e,
          transitioned: fillStyle.transitionProperty.split(",").map((property) => property.trim()),
          clip: trackStyle.overflowX,
          radius: Number.parseFloat(trackStyle.borderStartStartRadius),
          fillRadius: Math.min(
            Number.parseFloat(fillStyle.borderStartStartRadius),
            Number.parseFloat(fillStyle.borderStartEndRadius),
            Number.parseFloat(fillStyle.borderEndStartRadius),
            Number.parseFloat(fillStyle.borderEndEndRadius),
          ),
        };
      });
      if (drawn === null) continue;
      fills += 1;
      const about = `the fill of "${drawn.name}": ${JSON.stringify(drawn)}`;
      assert.equal(drawn.direction, direction, drawn.name);
      assert.ok(Math.abs(drawn.length - drawn.track.length) <= 1, `${about} isn't as long as its track`);
      assert.ok(drawn.slid, `${about} is moved by more than a slide along its track`);
      // Back toward the track's start by the share the bar doesn't fill.
      assert.ok(drawn.now !== null, `${about} has no value`);
      const left = ((100 - Number(drawn.now)) / 100) * drawn.length;
      const back = direction === "ltr" ? -drawn.shift : drawn.shift;
      assert.ok(Math.abs(back - left) <= 1, `${about} isn't slid back past the track's start by the share it doesn't fill`);
      assert.deepEqual(drawn.transitioned, ["transform"], `${about} moves by more than its transform`);
      assert.equal(drawn.clip, "clip", `${about}: its track doesn't clip it`);
      assert.ok(drawn.radius >= drawn.track.thick / 2 - ROUNDING_PX, `${about}: its track isn't a pill`);
      assert.ok(drawn.fillRadius >= drawn.thick / 2 - ROUNDING_PX, `${about} isn't a pill, so its leading edge is square`);
    }
    assert.equal(fills, BARS - TRACKLESS, "the progress bars of the gallery that draw a fill");
  },
);

// What a screen reader is told of the bar's value: `aria-valuenow`, which
// changes at most every 30 s while the step stays the same (§4.5).
Then("the progress bar {string} shows {int} percent", async function (this: BrowserWorld, name: string, percent: number) {
  await expect(this.page.getByRole("progressbar", { name: namePattern(name) })).toHaveAttribute("aria-valuenow", String(percent));
});

// What a screen reader reads as the bar's value, `aria-valuetext`, without
// the isolation marks around the values the page put in it, which a reader
// never hears.
Then("the progress bar {string} reads {string}", async function (this: BrowserWorld, name: string, text: string) {
  const bar = this.page.getByRole("progressbar", { name: namePattern(name) });
  const heard = async () => ((await bar.getAttribute("aria-valuetext")) ?? "").replace(/[\u2066-\u2069]/g, "");
  await expect.poll(heard).toBe(text);
});

// The fill a sighted reader sees, drawn to the percentage at every report,
// whatever the bar has told a screen reader so far: the share of its track
// left once its slide (`translateX(calc(var(--progress-lean) * N%))`) takes
// back the N percent it doesn't fill.
const filled = (bar: Locator) =>
  bar.evaluate((element) => {
    const back = (element.querySelector(".progress-fill") as HTMLElement | null)?.style.transform.match(/\*\s*([\d.]+)%\)\)$/);
    return back ? `${100 - Number(back[1])}%` : "";
  });

Then("the progress bar {string} is filled to {int} percent", async function (this: BrowserWorld, name: string, percent: number) {
  await expect.poll(() => filled(this.page.getByRole("progressbar", { name: namePattern(name) }))).toBe(`${percent}%`);
});

// What a sighted reader sees: the fill drawn to the percentage, and the
// percentage written inside the bar beside it. Both follow every report.
Then("the progress bar {string} is drawn at {int} percent", async function (this: BrowserWorld, name: string, percent: number) {
  const bar = this.page.getByRole("progressbar", { name: namePattern(name) });
  await expect.poll(() => filled(bar)).toBe(`${percent}%`);
  await expect.poll(() => bar.evaluate((element) => (element as HTMLElement).innerText)).toContain(`${percent}%`);
});

// How long the fill takes to slide to a new report, as the browser computes
// it under the reader's settings: the duration paired with its slide
// (`transform`, or `all`) in its transition list, "0s" where no transition
// names it, as under the reduced-motion rule (decision 130), which keeps
// only fades.
const moves = (bar: Locator) =>
  bar.evaluate((element) => {
    const fill = element.querySelector(".progress-fill");
    if (fill === null) return "";
    const style = getComputedStyle(fill);
    const properties = style.transitionProperty.split(",").map((property) => property.trim());
    const durations = style.transitionDuration.split(",").map((duration) => duration.trim());
    const at = properties.findIndex((property) => ["transform", "all"].includes(property));
    return at < 0 ? "0s" : (durations[at % durations.length] ?? "0s");
  });

Then("the fill of the progress bar {string} moves smoothly to each report", async function (this: BrowserWorld, name: string) {
  const bar = this.page.getByRole("progressbar", { name: namePattern(name) });
  await expect.poll(() => moves(bar)).toMatch(/^(?!0s$)\d/);
});

Then("the fill of the progress bar {string} jumps to each report", async function (this: BrowserWorld, name: string) {
  const bar = this.page.getByRole("progressbar", { name: namePattern(name) });
  await expect.poll(() => moves(bar)).toBe("0s");
});

// A bar whose size isn't known is indeterminate (WAI-ARIA `progressbar`): it
// has no value to give, so it gives no `aria-valuenow`, rather than a value
// of nothing, and its value text says what the operation is doing, never a
// percentage. What it shows, where a known bar's percentage stands, says the
// same, so a sighted reader sees no "0%" either.
Then("the progress bar {string} shows no percentage", async function (this: BrowserWorld, name: string) {
  const bar = this.page.getByRole("progressbar", { name: namePattern(name) });
  await expect(bar).toHaveCount(1);
  await expect(bar).not.toHaveAttribute("aria-valuenow");
  await expect(bar).toHaveAttribute("aria-valuetext", /^[^%]+$/);
  const shown = () => bar.evaluate((element) => (element as HTMLElement).innerText.trim());
  await expect.poll(shown).not.toBe("");
  await expect.poll(shown).not.toMatch(/%/);
});

// Words a page gives a bar of what runs ("Backing up photos") stand where
// its step's words would, and are its name too, so what a sighted reader
// sees is what a screen reader hears it called (2.5.3; #1791).
Then("the progress bar {string} shows the words it is named by", async function (this: BrowserWorld, name: string) {
  const bar = this.page.getByRole("progressbar", { name: namePattern(name) });
  await expect(bar).toHaveCount(1);
  const shown = () =>
    bar.evaluate((element) =>
      [...element.querySelectorAll("span")].map((span) => span.innerText.replace(/[\u2066-\u2069]/g, "").trim()),
    );
  await expect.poll(shown).toContain(name);
});

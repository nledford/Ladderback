// A dialog's `close` event raised late, as Chromium has been seen to raise
// it: after the reader's next key press (#2039). The browser queues that
// event as the dialog closes, so how late it comes is the browser's timing,
// which a step can't otherwise choose; here it is held back until a step
// raises it. It is the browser's event, not the reader's, so it lives here
// rather than in a journey's steps.

import type { Page } from "playwright";

import { patienceMs, untilSettled } from "./patience.ts";

// The dialogs whose `close` event the page holds back, and the listener that
// holds it: a listener on the window in the capture phase, which the event
// reaches before the dialog's own handler.
type HeldCloses = { ladderbackHeldCloses?: { hold: (event: Event) => void; held: EventTarget[] } };

/** Holds back every dialog's `close` event on `page` from now on, until
 *  {@link raiseHeldCloses} raises them. */
export async function holdDialogCloses(page: Page): Promise<void> {
  await page.evaluate(() => {
    const held: EventTarget[] = [];
    const hold = (event: Event) => {
      if (event.target instanceof HTMLDialogElement) {
        event.stopImmediatePropagation();
        held.push(event.target);
      }
    };
    window.addEventListener("close", hold, true);
    (window as unknown as HeldCloses).ladderbackHeldCloses = { hold, held };
  });
}

/** Waits until a `close` event is held, then stops holding and raises each
 *  held one. Says how focus moved as they came or in the two frames after,
 *  or `null` when it stayed. One deadline, the step's own (`patienceMs`),
 *  covers the wait for the event and both frames: a page hidden after the
 *  raise renders no frame, so the step fails then, never reporting focus as
 *  unchanged. */
export async function raiseHeldCloses(page: Page): Promise<string | null> {
  const raised = (async () => {
    await page.waitForFunction(() => ((window as unknown as HeldCloses).ladderbackHeldCloses?.held.length ?? 0) > 0, undefined, {
      timeout: patienceMs(),
    });
    return page.evaluate(async () => {
      const describe = (el: Element | null) =>
        el === null || el === document.body
          ? "the page body"
          : `<${el.localName}> ${JSON.stringify((el.textContent ?? "").trim().slice(0, 40))}`;
      const holding = (window as unknown as HeldCloses).ladderbackHeldCloses;
      if (holding === undefined) return "nowhere: no close event was held";
      window.removeEventListener("close", holding.hold, true);
      const before = document.activeElement;
      for (const dialog of holding.held) dialog.dispatchEvent(new Event("close"));
      const asItCame = document.activeElement;
      await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
      const after = document.activeElement;
      if (asItCame !== before) return `from ${describe(before)} to ${describe(asItCame)} as it came`;
      if (after !== before) return `from ${describe(before)} to ${describe(after)} two frames later`;
      return null;
    });
  })();
  return untilSettled(
    raised,
    "no dialog's close event was held, or the page drew no two frames after raising it, within the step's limit",
  );
}

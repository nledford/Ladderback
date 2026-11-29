import type { PageScreenshotOptions } from "playwright";

type FailureScreenshotPage = {
  screenshot(options?: PageScreenshotOptions): Promise<Buffer>;
};

const PLAYWRIGHT_SCREENSHOT_CSP =
  /Refused to apply a stylesheet because its hash, its nonce, or 'unsafe-inline' (?:appears in neither|does not appear in) the style-src directive/;

/** Takes a failure screenshot and removes only the known Playwright temporary
 * screenshot stylesheet refusal from the page's content-security-policy
 * diagnostics. A page refusal with identical wording during capture cannot be
 * distinguished from Playwright's refusal. */
export async function screenshotFailureEvidence(page: FailureScreenshotPage, path: string, policyBlocks: string[]): Promise<void> {
  const before = policyBlocks.length;
  try {
    await page.screenshot({ path, timeout: 5_000 });
  } finally {
    const pageBlocks = policyBlocks.slice(before).filter((block) => !PLAYWRIGHT_SCREENSHOT_CSP.test(block));
    policyBlocks.splice(before, policyBlocks.length - before, ...pageBlocks);
  }
}

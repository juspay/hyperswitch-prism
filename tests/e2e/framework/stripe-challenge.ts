import type { FrameLocator, Page } from "@playwright/test";
import { testReturnUrl } from "../test-data.js";
import type { ThreeDsChallenge } from "./types.js";

export async function finishStripeChallenge(
  page: Page,
  challenge: ThreeDsChallenge,
  redirectUrl: string,
): Promise<void> {
  if (!challenge.submitSelector) throw new Error("Configure the Stripe 3DS success button");
  await page.goto(redirectUrl);
  let root: Page | FrameLocator = page;
  for (const selector of challenge.frameSelectors ?? []) {
    root = root.frameLocator(selector);
  }
  await root.locator(challenge.submitSelector).click();
  await page.waitForURL(url => url.origin === new URL(testReturnUrl).origin, { timeout: 90_000 });
}

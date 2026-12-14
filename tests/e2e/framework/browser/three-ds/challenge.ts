import { expect, type FrameLocator, type Page } from "@playwright/test";
import type { ThreeDsChallenge } from "../../connector.js";

export function challengeActionLabel(challenge: ThreeDsChallenge): string {
  return challenge.kind === "submit-form"
    ? "Submit the sandbox challenge form"
    : "Approve the sandbox challenge";
}

export async function expectMerchantReturn(
  page: Page,
  returnUrl: string,
  timeout?: number,
): Promise<void> {
  const target = new URL(returnUrl);
  await expect(page).toHaveURL(
    (url) => url.origin === target.origin && url.pathname === target.pathname,
    { timeout },
  );
}

// Browser interaction only. The spec owns navigation and payment assertions.
export async function completeThreeDsChallenge(
  page: Page,
  challenge: ThreeDsChallenge,
): Promise<void> {
  let root: Page | FrameLocator = page;
  for (const selector of challenge.frameSelectors) {
    root = root.frameLocator(selector);
  }
  if (challenge.kind === "click-approval") {
    await root.locator(challenge.approvalSelector).click();
    return;
  }
  for (const { selector, value } of challenge.fields) {
    await root.locator(selector).fill(value);
  }
  await root.locator(challenge.submitSelector).click();
}

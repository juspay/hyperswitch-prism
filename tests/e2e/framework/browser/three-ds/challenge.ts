import type { FrameLocator, Page } from "@playwright/test";
import type { ThreeDsChallenge } from "../../connector.js";

export function challengeActionLabel(challenge: ThreeDsChallenge): string {
  return challenge.kind === "submit-form"
    ? "Submit the sandbox challenge form"
    : "Approve the sandbox challenge";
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
